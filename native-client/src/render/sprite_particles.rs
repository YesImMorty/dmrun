//! BYOND Sprite-based Particle Engine (`client/src/particles.ts` & `particle-generator.ts` parity).
//!
//! Simulates independent per-atom BYOND particle emitters at decisecond ticks with:
//! - Full `generator(type, a, b, rand)` sampling (`num`, `vector`, `box`, `color`, `circle`,
//!   `sphere`, `square`, `cube` with `UNIFORM_RAND`, `NORMAL_RAND`, `LINEAR_RAND`, `SQUARE_RAND`)
//! - Weighted `icon` and `icon_state` choices
//! - `fade`, `fadein`, `lifespan`, `gravity`, `drift`, `friction`, `scale`, `grow`, `rotation`,
//!   `spin`, `bound1`/`bound2`, `color_change` & `gradient` stops
//! - 2D/3D/4×4/4×5 perspective `transform` projection
//! - Owner `width`/`height` surface clipping rect (fed into `SpriteInstanceCompact::clip_rect`)
//! - Exact plane, layer, and `KEEP_TOGETHER` group depth emission (never drawn blindly over HUD!)

use crate::scene::transform::{Affine2D, compose_transform};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Synthetic Mega-Atlas key for icon-less particles (a crisp 16×16 soft radial dot).
pub const FALLBACK_PARTICLE_DOT_KEY: &str = "__dmrun_particle_dot__";

/// Default per-emitter live particle cap (spawning scales proportionally when `declared_count` exceeds this).
pub const DEFAULT_MAX_LIVE_PARTICLES: usize = 2000;

#[derive(Debug, Clone)]
pub enum ParticleChoice {
    Single(Arc<str>),
    Weighted(Vec<(Arc<str>, f32)>),
}

impl ParticleChoice {
    fn from_json(v: Option<&Value>) -> Self {
        match v {
            Some(Value::String(s)) => Self::Single(s.as_str().into()),
            Some(Value::Object(map)) => {
                let mut choices = Vec::new();
                if let Some(arr) = map.get("choices").and_then(Value::as_array) {
                    for entry in arr {
                        if let Some(pair) = entry.as_array() {
                            if let (Some(text), Some(w)) = (
                                pair.first().and_then(Value::as_str),
                                pair.get(1).and_then(Value::as_f64),
                            ) {
                                choices.push((text.into(), (w as f32).max(0.0)));
                            }
                        }
                    }
                }
                Self::Weighted(choices)
            }
            _ => Self::Single(Arc::default()),
        }
    }

    fn pick(&self, rng: &mut XorShift64) -> Arc<str> {
        match self {
            Self::Single(s) => s.clone(),
            Self::Weighted(list) => {
                let total: f32 = list.iter().map(|(_, w)| (*w).max(0.0)).sum();
                if total <= 0.0 {
                    return Arc::default();
                }
                let mut target = rng.next_f32() * total;
                for (text, w) in list {
                    target -= (*w).max(0.0);
                    if target < 0.0 {
                        return text.clone();
                    }
                }
                list.last().map_or_else(Arc::default, |(t, _)| t.clone())
            }
        }
    }
}

#[derive(Debug, Clone)]
pub enum ParticleVal {
    Num(f32),
    Str(String),
    Vec(Vec<f32>),
    Generator {
        kind: String,
        a: Box<ParticleVal>,
        b: Box<ParticleVal>,
        rand: u8,
    },
    Null,
}

impl ParticleVal {
    fn from_json(v: Option<&Value>) -> Self {
        let Some(v) = v else {
            return Self::Null;
        };
        match v {
            Value::Number(n) => n.as_f64().map_or(Self::Null, |f| Self::Num(f as f32)),
            Value::String(s) => Self::Str(s.clone()),
            Value::Array(arr) => Self::Vec(
                arr.iter()
                    .map(|e| e.as_f64().unwrap_or(0.0) as f32)
                    .collect(),
            ),
            Value::Object(map) => {
                let kind = map
                    .get("gen")
                    .or_else(|| map.get("type"))
                    .and_then(Value::as_str)
                    .unwrap_or("num")
                    .to_ascii_lowercase();
                let a = Box::new(Self::from_json(map.get("a")));
                let b = Box::new(Self::from_json(map.get("b")));
                let rand = map.get("rand").and_then(Value::as_u64).unwrap_or(0) as u8;
                Self::Generator { kind, a, b, rand }
            }
            _ => Self::Null,
        }
    }
}

#[derive(Debug, Clone)]
pub enum GradientStopVal {
    Pos(f32),
    Color(String),
    Loop,
}

#[derive(Debug, Clone)]
pub struct ParticleSpecParsed {
    pub id: u64,
    pub width: f32,
    pub height: f32,
    /// Unclamped `count` declared by the DM `/particles` datum (used for proportional spawning scaling).
    pub declared_count: usize,
    /// Effective clamped live cap (`declared_count.min(DEFAULT_MAX_LIVE_PARTICLES)`).
    pub count: usize,
    pub spawning: f32,
    pub transform: Option<Vec<f32>>,
    pub bound1: ParticleVal,
    pub bound2: ParticleVal,
    pub gravity: ParticleVal,
    pub lifespan: ParticleVal,
    pub fade: ParticleVal,
    pub fadein: ParticleVal,
    pub icon: ParticleChoice,
    pub icon_state: ParticleChoice,
    pub color: ParticleVal,
    pub color_change: ParticleVal,
    pub gradient: Vec<GradientStopVal>,
    pub position: ParticleVal,
    pub velocity: ParticleVal,
    pub scale: ParticleVal,
    pub grow: ParticleVal,
    pub rotation: ParticleVal,
    pub spin: ParticleVal,
    pub friction: ParticleVal,
    pub drift: ParticleVal,
}

impl ParticleSpecParsed {
    pub fn from_json(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        let id = obj.get("id").and_then(Value::as_u64).unwrap_or(0);
        let width = obj
            .get("width")
            .and_then(Value::as_f64)
            .map_or(32.0, |n| (n as f32).clamp(1.0, 2048.0));
        let height = obj
            .get("height")
            .and_then(Value::as_f64)
            .map_or(32.0, |n| (n as f32).clamp(1.0, 2048.0));
        let declared_count = obj
            .get("count")
            .and_then(Value::as_f64)
            .map_or(100, |n| {
                if n.is_finite() {
                    n.floor().max(0.0) as usize
                } else {
                    100
                }
            });
        let count = declared_count.min(DEFAULT_MAX_LIVE_PARTICLES);
        let spawning = obj
            .get("spawning")
            .and_then(Value::as_f64)
            .map_or(1.0, |n| {
                if n.is_finite() {
                    (n as f32).max(0.0)
                } else {
                    1.0
                }
            });
        let transform = obj.get("transform").and_then(Value::as_array).map(|arr| {
            arr.iter()
                .map(|e| e.as_f64().unwrap_or(0.0) as f32)
                .collect()
        });
        let gradient = parse_gradient(obj.get("gradient"));

        Some(Self {
            id,
            width,
            height,
            declared_count,
            count,
            spawning,
            transform,
            bound1: ParticleVal::from_json(obj.get("bound1")),
            bound2: ParticleVal::from_json(obj.get("bound2")),
            gravity: ParticleVal::from_json(obj.get("gravity")),
            lifespan: ParticleVal::from_json(obj.get("lifespan")),
            fade: ParticleVal::from_json(obj.get("fade")),
            fadein: ParticleVal::from_json(obj.get("fadein")),
            icon: ParticleChoice::from_json(obj.get("icon")),
            icon_state: ParticleChoice::from_json(obj.get("icon_state")),
            color: ParticleVal::from_json(obj.get("color")),
            color_change: ParticleVal::from_json(obj.get("color_change")),
            gradient,
            position: ParticleVal::from_json(obj.get("position")),
            velocity: ParticleVal::from_json(obj.get("velocity")),
            scale: ParticleVal::from_json(obj.get("scale")),
            grow: ParticleVal::from_json(obj.get("grow")),
            rotation: ParticleVal::from_json(obj.get("rotation")),
            spin: ParticleVal::from_json(obj.get("spin")),
            friction: ParticleVal::from_json(obj.get("friction")),
            drift: ParticleVal::from_json(obj.get("drift")),
        })
    }
}

fn parse_gradient(v: Option<&Value>) -> Vec<GradientStopVal> {
    let arr = match v {
        Some(Value::Array(a)) => a,
        Some(Value::Object(m)) => match m.get("stops").and_then(Value::as_array) {
            Some(a) => a,
            None => return Vec::new(),
        },
        _ => return Vec::new(),
    };
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        if let Some(n) = item.as_f64() {
            if n.is_finite() {
                out.push(GradientStopVal::Pos(n as f32));
            }
        } else if let Some(s) = item.as_str() {
            if s.eq_ignore_ascii_case("loop") {
                out.push(GradientStopVal::Loop);
            } else {
                out.push(GradientStopVal::Color(s.to_string()));
            }
        }
    }
    out
}

#[derive(Debug, Clone, Copy)]
enum ParticleColorState {
    Hex([f32; 4]),
    GradPos(f32),
}

#[derive(Debug, Clone)]
pub struct LiveParticle {
    pub position: [f32; 3],
    pub prev_position: [f32; 3],
    pub velocity: [f32; 3],
    pub scale: [f32; 2],
    pub prev_scale: [f32; 2],
    pub grow: [f32; 2],
    pub age: f32,
    pub lifespan: f32,
    pub fade: f32,
    pub fadein: f32,
    pub friction: f32,
    pub rotation: f32,
    pub prev_rotation: f32,
    pub prev_alpha: f32,
    pub spin: f32,
    color: ParticleColorState,
    prev_color: ParticleColorState,
    pub color_change: f32,
    pub icon: std::sync::Arc<str>,
    pub state: std::sync::Arc<str>,
    pub just_spawned: bool,
}

impl LiveParticle {
    pub fn alpha(&self) -> f32 {
        let fade_in = if self.fadein > 0.0 {
            self.age / self.fadein
        } else {
            1.0
        };
        let fade_out = if self.fade > 0.0 {
            (self.lifespan - self.age) / self.fade
        } else {
            1.0
        };
        fade_in.min(fade_out).clamp(0.0, 1.0)
    }

    pub fn resolved_color(&self, gradient: &[GradientStopVal]) -> [f32; 4] {
        match self.color {
            ParticleColorState::Hex(c) => c,
            ParticleColorState::GradPos(pos) => sample_gradient(gradient, pos),
        }
    }

    pub fn resolved_color_interpolated(&self, gradient: &[GradientStopVal], frac: f32) -> [f32; 4] {
        if self.just_spawned {
            return self.resolved_color(gradient);
        }
        match (self.prev_color, self.color) {
            (ParticleColorState::GradPos(p0), ParticleColorState::GradPos(p1)) => {
                sample_gradient(gradient, p0 + (p1 - p0) * frac)
            }
            _ => self.resolved_color(gradient),
        }
    }
}

/// One simulated particle quad ready to be batched into the Mega-Atlas pipeline at its owner's
/// exact plane, layer, and group.
#[derive(Debug, Clone)]
pub struct EmittedParticleQuad {
    pub icon: std::sync::Arc<str>,
    pub state: std::sync::Arc<str>,
    /// Center position relative to the owner atom's center (`+Y` up, logical pixels).
    pub rel_x: f32,
    pub rel_y: f32,
    /// Local 2D affine transform combining particle rotation/scale and projection axes.
    pub transform: Affine2D,
    pub color_rgba: [f32; 4],
    pub alpha: f32,
    pub z_depth: f32,
}

/// Maximum per-frame world camera delta (in logical pixels) that counter-shifts
/// `PLANE_MASTER`-anchored weather particles before treating the move as a teleport / z-jump.
const MAX_WORLD_CAMERA_SHIFT_PX: f32 = 512.0;

/// Minimum wrap span on an axis before seamless toroidal recycling activates.
const MIN_WORLD_WRAP_SPAN_PX: f32 = 64.0;

fn extract_val_bounds_2d(val: &ParticleVal) -> Option<([f32; 2], [f32; 2])> {
    match val {
        ParticleVal::Num(n) if n.is_finite() => Some(([*n, *n], [*n, *n])),
        ParticleVal::Vec(v) => {
            let x = v.first().copied().unwrap_or(0.0);
            let y = v.get(1).copied().unwrap_or(0.0);
            if x.is_finite() && y.is_finite() {
                Some(([x, y], [x, y]))
            } else {
                None
            }
        }
        ParticleVal::Generator { kind, a, b, .. } => match kind.as_str() {
            "box" | "vector" | "num" => {
                let (a_min, a_max) = extract_val_bounds_2d(a)?;
                let (b_min, b_max) = extract_val_bounds_2d(b)?;
                Some((
                    [a_min[0].min(b_min[0]), a_min[1].min(b_min[1])],
                    [a_max[0].max(b_max[0]), a_max[1].max(b_max[1])],
                ))
            }
            "circle" | "sphere" | "square" | "cube" => {
                let r_a = match a.as_ref() {
                    ParticleVal::Num(n) if n.is_finite() => n.abs(),
                    ParticleVal::Vec(v) => v.iter().copied().map(f32::abs).fold(0.0f32, f32::max),
                    _ => 0.0,
                };
                let r_b = match b.as_ref() {
                    ParticleVal::Num(n) if n.is_finite() => n.abs(),
                    ParticleVal::Vec(v) => v.iter().copied().map(f32::abs).fold(0.0f32, f32::max),
                    _ => 0.0,
                };
                let r = r_a.max(r_b);
                if r.is_finite() && r > 0.0 {
                    Some(([-r, -r], [r, r]))
                } else {
                    None
                }
            }
            _ => None,
        },
        _ => None,
    }
}

fn wrap_box_2d(spec: &ParticleSpecParsed) -> ([f32; 2], [f32; 2]) {
    let half_w = spec.width.max(1.0) * 0.5;
    let half_h = spec.height.max(1.0) * 0.5;
    let mut min_x = -half_w;
    let mut max_x = half_w;
    let mut min_y = -half_h;
    let mut max_y = half_h;

    if let Some(([sx0, sy0], [sx1, sy1])) = extract_val_bounds_2d(&spec.position) {
        min_x = min_x.min(sx0);
        max_x = max_x.max(sx1);
        min_y = min_y.min(sy0);
        max_y = max_y.max(sy1);
    }
    if let Some(([bx0, by0], _)) = extract_val_bounds_2d(&spec.bound1) {
        min_x = min_x.max(bx0);
        min_y = min_y.max(by0);
    }
    if let Some((_, [bx1, by1])) = extract_val_bounds_2d(&spec.bound2) {
        max_x = max_x.min(bx1);
        max_y = max_y.min(by1);
    }
    ([min_x, min_y], [max_x, max_y])
}

#[inline]
fn invert_2x2_delta(dx: f32, dy: f32, a: f32, b: f32, d: f32, e: f32) -> [f32; 2] {
    let det = a * e - b * d;
    if det.is_finite() && det.abs() > 1e-5 {
        [(e * dx - b * dy) / det, (-d * dx + a * dy) / det]
    } else {
        [dx, dy]
    }
}

fn world_delta_to_emitter_local(
    dx: f32,
    dy: f32,
    spec_tr: Option<&[f32]>,
    owner_tr: Option<Affine2D>,
) -> [f32; 2] {
    let [mut lx, mut ly] = [dx, dy];
    if let Some([a, b, _c, d, e, _f]) = owner_tr {
        [lx, ly] = invert_2x2_delta(lx, ly, a, b, d, e);
    }
    if let Some(m) = spec_tr {
        if m.len() == 6 {
            [lx, ly] = invert_2x2_delta(lx, ly, m[0], m[1], m[3], m[4]);
        } else if (m.len() == 16 || m.len() == 20)
            && m[3] == 0.0
            && m[7] == 0.0
            && m[11] == 0.0
        {
            [lx, ly] = invert_2x2_delta(lx, ly, m[0], m[1], m[4], m[5]);
        }
    }
    [lx, ly]
}

pub struct SpriteParticleEmitter {
    pub spec: ParticleSpecParsed,
    source: Arc<Value>,
    pub particles: Vec<LiveParticle>,
    pub max_live: usize,
    remainder: f64,
    last_tick_ms: f64,
    last_world_cam: Option<([f32; 2], Option<i32>)>,
    rng: XorShift64,
}

impl SpriteParticleEmitter {
    pub fn new(spec: ParticleSpecParsed, now_ms: f64, seed: u64) -> Self {
        Self {
            spec,
            source: Arc::new(Value::Null),
            particles: Vec::new(),
            max_live: DEFAULT_MAX_LIVE_PARTICLES,
            remainder: 0.0,
            last_tick_ms: now_ms,
            last_world_cam: None,
            rng: XorShift64::new(seed.max(1)),
        }
    }

    /// Counter-shift live particles in a `PLANE_MASTER`-anchored emitter (e.g. weather plates
    /// anchored at `CENTER,CENTER`) by the opposite of the world camera displacement so the
    /// storm stays grounded in world space instead of gliding with the player's viewport.
    /// Particles pushed across the trailing edge wrap seamlessly to the leading edge, shifting
    /// `prev_position` identically so sub-decisecond interpolation never streaks across screen.
    pub fn sync_world_camera(
        &mut self,
        world_cam: Option<([f32; 2], Option<i32>)>,
        owner_transform: Option<Affine2D>,
    ) -> bool {
        let Some((cur_pos, cur_cz)) = world_cam else {
            self.last_world_cam = None;
            return false;
        };
        if !cur_pos[0].is_finite() || !cur_pos[1].is_finite() {
            self.last_world_cam = None;
            return false;
        }
        let mut shifted = false;
        if let Some((prev_pos, prev_cz)) = self.last_world_cam {
            if cur_cz == prev_cz {
                let dx = cur_pos[0] - prev_pos[0];
                let dy = cur_pos[1] - prev_pos[1];
                if (dx != 0.0 || dy != 0.0)
                    && dx.abs() <= MAX_WORLD_CAMERA_SHIFT_PX
                    && dy.abs() <= MAX_WORLD_CAMERA_SHIFT_PX
                    && !self.particles.is_empty()
                {
                    let [ldx, ldy] = world_delta_to_emitter_local(
                        dx,
                        dy,
                        self.spec.transform.as_deref(),
                        owner_transform,
                    );
                    let ([min_x, min_y], [max_x, max_y]) = wrap_box_2d(&self.spec);
                    let span_x = max_x - min_x;
                    let span_y = max_y - min_y;
                    let wrap_x = span_x >= MIN_WORLD_WRAP_SPAN_PX;
                    let wrap_y = span_y >= MIN_WORLD_WRAP_SPAN_PX;
                    for p in &mut self.particles {
                        p.position[0] -= ldx;
                        p.position[1] -= ldy;
                        p.prev_position[0] -= ldx;
                        p.prev_position[1] -= ldy;
                        if wrap_x
                            && ((ldx > 0.0 && p.position[0] < min_x)
                                || (ldx < 0.0 && p.position[0] > max_x))
                        {
                            let wrapped = min_x + (p.position[0] - min_x).rem_euclid(span_x);
                            let wrap_delta = wrapped - p.position[0];
                            p.position[0] = wrapped;
                            p.prev_position[0] += wrap_delta;
                        }
                        if wrap_y
                            && ((ldy > 0.0 && p.position[1] < min_y)
                                || (ldy < 0.0 && p.position[1] > max_y))
                        {
                            let wrapped = min_y + (p.position[1] - min_y).rem_euclid(span_y);
                            let wrap_delta = wrapped - p.position[1];
                            p.position[1] = wrapped;
                            p.prev_position[1] += wrap_delta;
                        }
                    }
                    shifted = true;
                }
            }
        }
        self.last_world_cam = Some((cur_pos, cur_cz));
        shifted
    }

    #[inline]
    pub fn effective_count(&self) -> usize {
        if self.spec.declared_count == 0 {
            0
        } else {
            self.spec.declared_count.min(self.max_live.max(1))
        }
    }

    #[inline]
    pub fn effective_spawning(&self) -> f64 {
        let base = f64::from(self.spec.spawning.max(0.0));
        let cap = self.effective_count();
        if self.spec.declared_count > cap && self.spec.declared_count > 0 {
            base * (cap as f64 / self.spec.declared_count as f64)
        } else {
            base
        }
    }

    #[inline]
    pub fn interpolation_frac(&self, now_ms: f64) -> f32 {
        if !now_ms.is_finite() {
            return 0.0;
        }
        ((now_ms - self.last_tick_ms) / 100.0).clamp(0.0, 1.0) as f32
    }

    #[inline]
    pub fn has_live_particles(&self) -> bool {
        !self.particles.is_empty()
    }

    pub fn update_spec(&mut self, spec: ParticleSpecParsed) {
        self.spec = spec;
        let cap = self.effective_count();
        if self.particles.len() > cap {
            self.particles.truncate(cap);
        }
    }

    fn step(&mut self) {
        let gravity = sample_vec3(&self.spec.gravity, [0.0, 0.0, 0.0], &mut self.rng);
        let lo = sample_vec3(&self.spec.bound1, [-1000.0, -1000.0, -1000.0], &mut self.rng);
        let hi = sample_vec3(&self.spec.bound2, [1000.0, 1000.0, 1000.0], &mut self.rng);
        let has_drift = !matches!(self.spec.drift, ParticleVal::Null);

        let mut alive = 0usize;
        for idx in 0..self.particles.len() {
            let drift = if has_drift {
                sample_vec3(&self.spec.drift, [0.0, 0.0, 0.0], &mut self.rng)
            } else {
                [0.0, 0.0, 0.0]
            };
            let p = &mut self.particles[idx];
            // Snapshot previous-tick state for smooth sub-decisecond render interpolation.
            p.prev_position = p.position;
            p.prev_scale = p.scale;
            p.prev_rotation = p.rotation;
            p.prev_alpha = p.alpha();
            p.prev_color = p.color;
            p.just_spawned = false;

            p.age += 1.0;
            if p.age >= p.lifespan {
                continue;
            }
            let mut in_bounds = true;
            for axis in 0..3 {
                p.velocity[axis] =
                    (p.velocity[axis] + drift[axis]) * (1.0 - p.friction) + gravity[axis];
                p.position[axis] += p.velocity[axis];
                if p.position[axis] < lo[axis] || p.position[axis] > hi[axis] {
                    in_bounds = false;
                    break;
                }
            }
            if !in_bounds {
                continue;
            }
            p.scale[0] += p.grow[0];
            p.scale[1] += p.grow[1];
            if p.scale[0] <= 0.0 || p.scale[1] <= 0.0 {
                continue;
            }
            p.rotation += p.spin;
            if let ParticleColorState::GradPos(ref mut gp) = p.color {
                *gp += p.color_change;
            }
            if alive != idx {
                self.particles.swap(alive, idx);
            }
            alive += 1;
        }
        self.particles.truncate(alive);

        // Spawn new particles according to proportionally scaled `spawning` rate up to `effective_count`.
        let sum = self.remainder + self.effective_spawning();
        let requested = sum.floor().max(0.0) as usize;
        self.remainder = sum - requested as f64;
        let avail = self.effective_count().saturating_sub(self.particles.len());
        let to_spawn = requested.min(avail);
        for _ in 0..to_spawn {
            let p = self.spawn_one();
            if p.lifespan > 0.0 {
                self.particles.push(p);
            }
        }
    }

    /// Advance simulation at BYOND's 10 Hz decisecond rate (bounded to 100 catch-up ticks).
    /// Returns `true` when physics stepped OR live particles exist and need continuous
    /// sub-decisecond interpolation redraws at display refresh rate.
    pub fn advance(&mut self, now_ms: f64) -> bool {
        let elapsed = ((now_ms - self.last_tick_ms) / 100.0).floor() as i64;
        if elapsed <= 0 {
            return !self.particles.is_empty();
        }
        let steps = elapsed.min(100) as usize;
        self.last_tick_ms = if elapsed > 100 {
            now_ms
        } else {
            self.last_tick_ms + (steps as f64) * 100.0
        };

        for _ in 0..steps {
            self.step();
        }
        true
    }

    fn spawn_one(&mut self) -> LiveParticle {
        let pos = sample_vec3(&self.spec.position, [0.0, 0.0, 0.0], &mut self.rng);
        let vel = sample_vec3(&self.spec.velocity, [0.0, 0.0, 0.0], &mut self.rng);
        let scale = sample_vec2(&self.spec.scale, [1.0, 1.0], &mut self.rng);
        let grow = sample_vec2(&self.spec.grow, [0.0, 0.0], &mut self.rng);
        let lifespan = sample_num(&self.spec.lifespan, 100.0, &mut self.rng);
        let fade = sample_num(&self.spec.fade, 0.0, &mut self.rng).max(0.0);
        let fadein = sample_num(&self.spec.fadein, 0.0, &mut self.rng).max(0.0);
        let friction = sample_num(&self.spec.friction, 0.0, &mut self.rng).clamp(0.0, 1.0);
        let rotation = sample_num(&self.spec.rotation, 0.0, &mut self.rng);
        let spin = sample_num(&self.spec.spin, 0.0, &mut self.rng);
        let color_change = sample_num(&self.spec.color_change, 0.0, &mut self.rng);
        let color = sample_color_state(&self.spec.color, &mut self.rng);
        let icon = self.spec.icon.pick(&mut self.rng);
        let state = self.spec.icon_state.pick(&mut self.rng);

        let mut p = LiveParticle {
            position: pos,
            prev_position: pos,
            velocity: vel,
            scale,
            prev_scale: scale,
            grow,
            age: 0.0,
            lifespan,
            fade,
            fadein,
            friction,
            rotation,
            prev_rotation: rotation,
            prev_alpha: 1.0,
            spin,
            color,
            prev_color: color,
            color_change,
            icon: if icon.is_empty() {
                FALLBACK_PARTICLE_DOT_KEY.into()
            } else {
                icon
            },
            state,
            just_spawned: true,
        };
        p.prev_alpha = p.alpha();
        p
    }

    /// Emit smoothly interpolated, projected quads for all live particles into `out` in
    /// Z-sorted order (far -> near) at sub-decisecond timestamp `now_ms`.
    ///
    /// Reuses `out`'s allocation and skips `sort_by` when all emitted particles lie on `z == 0.0`.
    pub fn emit_quads_into(
        &self,
        now_ms: f64,
        owner_transform: Option<Affine2D>,
        out: &mut Vec<EmittedParticleQuad>,
    ) {
        out.clear();
        if self.particles.is_empty() {
            return;
        }
        let frac = self.interpolation_frac(now_ms);
        if out.capacity() < self.particles.len() {
            out.reserve(self.particles.len() - out.len());
        }
        let spec_tr = self.spec.transform.as_deref();
        let mut has_nonzero_z = false;
        for p in &self.particles {
            let curr_alpha = p.alpha();
            let (interp_pos, interp_scale, interp_rot, alpha) = if p.just_spawned {
                (p.position, p.scale, p.rotation, curr_alpha)
            } else {
                (
                    [
                        p.prev_position[0] + (p.position[0] - p.prev_position[0]) * frac,
                        p.prev_position[1] + (p.position[1] - p.prev_position[1]) * frac,
                        p.prev_position[2] + (p.position[2] - p.prev_position[2]) * frac,
                    ],
                    [
                        p.prev_scale[0] + (p.scale[0] - p.prev_scale[0]) * frac,
                        p.prev_scale[1] + (p.scale[1] - p.prev_scale[1]) * frac,
                    ],
                    p.prev_rotation + (p.rotation - p.prev_rotation) * frac,
                    p.prev_alpha + (curr_alpha - p.prev_alpha) * frac,
                )
            };
            if alpha <= 0.001 {
                continue;
            }
            let Some((proj_pos, proj_axes)) = project_particle(interp_pos, spec_tr, owner_transform)
            else {
                continue;
            };
            if proj_pos[2] != 0.0 {
                has_nonzero_z = true;
            }
            let rad = interp_rot.to_radians();
            let (sin_r, cos_r) = rad.sin_cos();
            let local: Affine2D = [
                cos_r * interp_scale[0],
                sin_r * interp_scale[1],
                0.0,
                -sin_r * interp_scale[0],
                cos_r * interp_scale[1],
                0.0,
            ];
            let transform = compose_transform(local, proj_axes);
            let color_rgba = p.resolved_color_interpolated(&self.spec.gradient, frac);
            out.push(EmittedParticleQuad {
                icon: p.icon.clone(),
                state: p.state.clone(),
                rel_x: proj_pos[0],
                rel_y: proj_pos[1],
                transform,
                color_rgba,
                alpha,
                z_depth: proj_pos[2],
            });
        }
        if has_nonzero_z && out.len() > 1 {
            out.sort_by(|a, b| a.z_depth.total_cmp(&b.z_depth));
        }
    }

    /// Emit smoothly interpolated, projected quads for all live particles in Z-sorted order
    /// (far -> near) at sub-decisecond timestamp `now_ms`.
    pub fn emit_quads(
        &self,
        now_ms: f64,
        owner_transform: Option<Affine2D>,
    ) -> Vec<EmittedParticleQuad> {
        let mut out = Vec::with_capacity(self.particles.len());
        self.emit_quads_into(now_ms, owner_transform, &mut out);
        out
    }
}

/// Manages all active per-atom BYOND sprite particle emitters across frames.
#[derive(Default)]
pub struct SpriteParticleManager {
    emitters: HashMap<(u64, u64), SpriteParticleEmitter>,
    seen_this_frame: HashSet<(u64, u64)>,
}

impl SpriteParticleManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.emitters.clear();
        self.seen_this_frame.clear();
    }

    pub fn begin_frame(&mut self) {
        self.seen_this_frame.clear();
    }

    /// Touch & advance the emitter for `(atom_id, spec.id)` and return its live quads + clip surface size.
    pub fn step_and_emit(
        &mut self,
        atom_id: u64,
        spec_json: &Value,
        now_ms: f64,
        owner_transform: Option<Affine2D>,
    ) -> Option<([f32; 2], Vec<EmittedParticleQuad>)> {
        self.step_and_emit_with_camera(atom_id, spec_json, now_ms, owner_transform, None)
    }

    /// Touch & advance the emitter for `(atom_id, spec.id)`, optionally counter-shifting
    /// `PLANE_MASTER`-anchored particles by world camera motion (`Some((world_cam, cz))`).
    pub fn step_and_emit_with_camera(
        &mut self,
        atom_id: u64,
        spec_json: &Value,
        now_ms: f64,
        owner_transform: Option<Affine2D>,
        world_cam: Option<([f32; 2], Option<i32>)>,
    ) -> Option<([f32; 2], Vec<EmittedParticleQuad>)> {
        let id = spec_json.get("id").and_then(Value::as_u64).unwrap_or(0);
        let key = (atom_id, id);
        let emitter = match self.emitters.entry(key) {
            std::collections::hash_map::Entry::Occupied(e) => {
                let emitter = e.into_mut();
                if *emitter.source != *spec_json {
                    emitter.update_spec(ParticleSpecParsed::from_json(spec_json)?);
                    emitter.source = Arc::new(spec_json.clone());
                }
                emitter
            }
            std::collections::hash_map::Entry::Vacant(e) => {
                let seed = atom_id
                    .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                    .wrapping_add(id ^ 0x517C_C1B7_2722_0A95);
                let mut emitter = SpriteParticleEmitter::new(
                    ParticleSpecParsed::from_json(spec_json)?,
                    now_ms - 100.,
                    seed,
                );
                emitter.source = Arc::new(spec_json.clone());
                e.insert(emitter)
            }
        };
        let dims = [emitter.spec.width, emitter.spec.height];
        self.seen_this_frame.insert(key);
        emitter.sync_world_camera(world_cam, owner_transform);
        emitter.advance(now_ms);
        let quads = emitter.emit_quads(now_ms, owner_transform);
        Some((dims, quads))
    }

    /// Zero-clone hot path: compares `Arc<Value>` by pointer equality first (`Arc::ptr_eq`)
    /// and writes emitted quads into caller-provided scratch `out` without allocating per emitter.
    #[allow(clippy::too_many_arguments)]
    pub fn step_and_emit_arc_into(
        &mut self,
        atom_id: u64,
        spec_json: &Arc<Value>,
        now_ms: f64,
        owner_transform: Option<Affine2D>,
        world_cam: Option<([f32; 2], Option<i32>)>,
        out: &mut Vec<EmittedParticleQuad>,
    ) -> Option<[f32; 2]> {
        let id = spec_json.get("id").and_then(Value::as_u64).unwrap_or(0);
        let key = (atom_id, id);
        let emitter = match self.emitters.entry(key) {
            std::collections::hash_map::Entry::Occupied(e) => {
                let emitter = e.into_mut();
                if !Arc::ptr_eq(&emitter.source, spec_json) && *emitter.source != **spec_json {
                    emitter.update_spec(ParticleSpecParsed::from_json(spec_json)?);
                    emitter.source = Arc::clone(spec_json);
                }
                emitter
            }
            std::collections::hash_map::Entry::Vacant(e) => {
                let seed = atom_id
                    .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                    .wrapping_add(id ^ 0x517C_C1B7_2722_0A95);
                let mut emitter = SpriteParticleEmitter::new(
                    ParticleSpecParsed::from_json(spec_json)?,
                    now_ms - 100.,
                    seed,
                );
                emitter.source = Arc::clone(spec_json);
                e.insert(emitter)
            }
        };
        let dims = [emitter.spec.width, emitter.spec.height];
        self.seen_this_frame.insert(key);
        emitter.sync_world_camera(world_cam, owner_transform);
        emitter.advance(now_ms);
        emitter.emit_quads_into(now_ms, owner_transform, out);
        Some(dims)
    }

    pub fn end_frame_prune(&mut self) {
        let seen = &self.seen_this_frame;
        self.emitters.retain(|k, _| seen.contains(k));
    }

    pub fn has_live_particles(&self) -> bool {
        self.emitters.values().any(SpriteParticleEmitter::has_live_particles)
    }

    /// Returns `true` when any emitter currently has live particles OR is due to advance a 10 Hz
    /// tick at `now_ms` with a non-zero spawn rate. Dormant/between-tick empty emitters return
    /// `false` so idle frame skip can engage cleanly.
    pub fn needs_step_or_live(&self, now_ms: f64) -> bool {
        self.emitters.values().any(|e| {
            !e.particles.is_empty()
                || (e.effective_count() > 0
                    && e.effective_spawning() > 0.0
                    && ((now_ms - e.last_tick_ms) / 100.0).floor() as i64 > 0)
        })
    }

    /// Exact milliseconds until the next visual change across all active sprite particle emitters:
    /// - `Some(0.0)` when any emitter currently has live moving/fading particles or is already due
    ///   for its next 100 ms spawn tick.
    /// - `Some(delay_ms)` (> 0) when all live particles have expired but an emitter with non-zero
    ///   `count` and `spawning` is awaiting its next 100 ms spawn tick.
    /// - `None` when no emitters are active or spawning.
    pub fn next_change_delay_ms(&self, now_ms: f64) -> Option<f64> {
        let mut earliest: Option<f64> = None;
        for e in self.emitters.values() {
            if !e.particles.is_empty() {
                return Some(0.0);
            }
            if e.effective_count() > 0 && e.effective_spawning() > 0.0 {
                let rem = (e.last_tick_ms + 100.0 - now_ms).max(0.0);
                if rem <= 0.0 {
                    return Some(0.0);
                }
                earliest = Some(match earliest {
                    Some(cur) => cur.min(rem),
                    None => rem,
                });
            }
        }
        earliest
    }

    pub fn active_particle_count(&self) -> u32 {
        self.emitters
            .values()
            .map(|e| e.particles.len() as u32)
            .sum()
    }
}

/// Generate a crisp 16×16 soft radial dot RGBA8 texture for icon-less particles.
pub fn generate_fallback_particle_dot_rgba() -> (u32, u32, Vec<u8>) {
    const SIZE: u32 = 16;
    let mut rgba = vec![0u8; (SIZE * SIZE * 4) as usize];
    let center = (SIZE as f32 - 1.0) * 0.5;
    for y in 0..SIZE {
        for x in 0..SIZE {
            let dx = (x as f32 - center) / center;
            let dy = (y as f32 - center) / center;
            let r = (dx * dx + dy * dy).sqrt();
            let a = (1.0 - r).clamp(0.0, 1.0);
            let smooth = a * a * (3.0 - 2.0 * a);
            let idx = ((y * SIZE + x) * 4) as usize;
            rgba[idx] = 255;
            rgba[idx + 1] = 255;
            rgba[idx + 2] = 255;
            rgba[idx + 3] = (smooth * 255.0 + 0.5) as u8;
        }
    }
    (SIZE, SIZE, rgba)
}

/// True only when a 4×4/4×5 particle transform carries active 3D perspective divide terms.
#[inline]
pub fn is_perspective_matrix(matrix: Option<&[f32]>) -> bool {
    match matrix {
        Some(m) if m.len() == 16 || m.len() == 20 => m[3] != 0.0 || m[7] != 0.0 || m[11] != 0.0,
        _ => false,
    }
}

/// Project a particle center and local XY axes through BYOND 6/9/12/16/20-element particle
/// `transform` matrices + optional owner 2D affine transform (matches `client/src/particles.ts`).
pub fn project_particle(
    position: [f32; 3],
    matrix: Option<&[f32]>,
    owner_transform: Option<Affine2D>,
) -> Option<([f32; 3], Affine2D)> {
    let [x, y, z] = position;
    let (mut px, mut py, mut pz) = (x, y, z);
    let (mut a, mut b, mut d, mut e) = (1.0f32, 0.0f32, 0.0f32, 1.0f32);
    let has_perspective = is_perspective_matrix(matrix);

    if let Some(m) = matrix {
        match m.len() {
            6 => {
                px = m[0] * x + m[1] * y + m[2];
                py = m[3] * x + m[4] * y + m[5];
                a = m[0];
                b = m[1];
                d = m[3];
                e = m[4];
            }
            9 | 12 => {
                let tx = m.get(9).copied().unwrap_or(0.0);
                let ty = m.get(10).copied().unwrap_or(0.0);
                let tz = m.get(11).copied().unwrap_or(0.0);
                px = m[0] * x + m[3] * y + m[6] * z + tx;
                py = m[1] * x + m[4] * y + m[7] * z + ty;
                pz = m[2] * x + m[5] * y + m[8] * z + tz;
                a = m[0];
                b = m[3];
                d = m[1];
                e = m[4];
            }
            16 | 20 => {
                let o = if m.len() == 20 { 16 } else { 12 };
                let nx = m[0] * x + m[4] * y + m[8] * z + m[o];
                let ny = m[1] * x + m[5] * y + m[9] * z + m[o + 1];
                let nz = m[2] * x + m[6] * y + m[10] * z + m[o + 2];
                let w_off = if m.len() == 20 {
                    if m[19].abs() > 1e-6 { m[19] } else { 1.0 }
                } else {
                    m[15]
                };
                let w = m[3] * x + m[7] * y + m[11] * z + w_off;
                if w.abs() < 1e-9 {
                    return None;
                }
                px = nx / w;
                py = ny / w;
                pz = nz / w;
                let w2 = w * w;
                a = (m[0] * w - nx * m[3]) / w2;
                b = (m[4] * w - nx * m[7]) / w2;
                d = (m[1] * w - ny * m[3]) / w2;
                e = (m[5] * w - ny * m[7]) / w2;
            }
            _ => {}
        }
    }

    if !(px.is_finite()
        && py.is_finite()
        && pz.is_finite()
        && a.is_finite()
        && b.is_finite()
        && d.is_finite()
        && e.is_finite())
        || (has_perspective && !(-100.0..=100.0).contains(&pz))
    {
        return None;
    }

    if let Some([oa, ob, oc, od, oe, of]) = owner_transform {
        let tx = oa * px + ob * py + oc;
        let ty = od * px + oe * py + of;
        let na = oa * a + ob * d;
        let nb = oa * b + ob * e;
        let nd = od * a + oe * d;
        let ne = od * b + oe * e;
        if !(tx.is_finite()
            && ty.is_finite()
            && na.is_finite()
            && nb.is_finite()
            && nd.is_finite()
            && ne.is_finite())
        {
            return None;
        }
        return Some(([tx, ty, pz], [na, nb, 0.0, nd, ne, 0.0]));
    }

    Some(([px, py, pz], [a, b, 0.0, d, e, 0.0]))
}

// ── Generator Sampling & PRNG ────────────────────────────────────────────────

#[derive(Debug, Clone)]
struct XorShift64 {
    state: u64,
}

impl XorShift64 {
    fn new(seed: u64) -> Self {
        Self {
            state: if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed },
        }
    }

    #[inline]
    fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state = x;
        x
    }

    #[inline]
    fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) / ((1u32 << 24) as f32)
    }

    fn shaped(&mut self, rand_mode: u8) -> f32 {
        match rand_mode {
            1 => {
                // NORMAL_RAND: Irwin-Hall approximation in [0, 1]
                (self.next_f32() + self.next_f32() + self.next_f32()) / 3.0
            }
            2 => {
                // LINEAR_RAND: triangle distribution biased toward 1
                self.next_f32().max(self.next_f32())
            }
            3 => {
                // SQUARE_RAND: quadratic bias toward 1
                let u = self.next_f32();
                u.sqrt()
            }
            _ => self.next_f32(),
        }
    }
}

fn sample_num(val: &ParticleVal, fallback: f32, rng: &mut XorShift64) -> f32 {
    match val {
        ParticleVal::Num(n) if n.is_finite() => *n,
        ParticleVal::Generator { kind, a, b, rand } => {
            if kind == "num" || kind == "vector" {
                let va = sample_num(a, fallback, rng);
                let vb = sample_num(b, va, rng);
                va + (vb - va) * rng.shaped(*rand)
            } else {
                sample_num(a, fallback, rng)
            }
        }
        _ => fallback,
    }
}

fn sample_vec2(val: &ParticleVal, fallback: [f32; 2], rng: &mut XorShift64) -> [f32; 2] {
    let v3 = sample_vec3(val, [fallback[0], fallback[1], 0.0], rng);
    [v3[0], v3[1]]
}

fn sample_vec3(val: &ParticleVal, fallback: [f32; 3], rng: &mut XorShift64) -> [f32; 3] {
    match val {
        ParticleVal::Num(n) if n.is_finite() => [*n, *n, *n],
        ParticleVal::Vec(v) => [
            v.first().copied().unwrap_or(fallback[0]),
            v.get(1).copied().unwrap_or(fallback[1]),
            v.get(2).copied().unwrap_or(fallback[2]),
        ],
        ParticleVal::Generator { kind, a, b, rand } => match kind.as_str() {
            "vector" => {
                let va = sample_vec3(a, fallback, rng);
                let vb = sample_vec3(b, va, rng);
                let t = rng.shaped(*rand);
                [
                    va[0] + (vb[0] - va[0]) * t,
                    va[1] + (vb[1] - va[1]) * t,
                    va[2] + (vb[2] - va[2]) * t,
                ]
            }
            "box" => {
                let va = sample_vec3(a, fallback, rng);
                let vb = sample_vec3(b, va, rng);
                [
                    va[0] + (vb[0] - va[0]) * rng.shaped(*rand),
                    va[1] + (vb[1] - va[1]) * rng.shaped(*rand),
                    va[2] + (vb[2] - va[2]) * rng.shaped(*rand),
                ]
            }
            "circle" => {
                let r_min = sample_num(a, 0.0, rng).abs();
                let r_max = sample_num(b, r_min, rng).abs();
                let (lo, hi) = if r_min <= r_max {
                    (r_min, r_max)
                } else {
                    (r_max, r_min)
                };
                let r = lo + (hi - lo) * rng.shaped(*rand);
                let theta = rng.next_f32() * std::f32::consts::TAU;
                [r * theta.cos(), r * theta.sin(), 0.0]
            }
            "sphere" => {
                let r_min = sample_num(a, 0.0, rng).abs();
                let r_max = sample_num(b, r_min, rng).abs();
                let (lo, hi) = if r_min <= r_max {
                    (r_min, r_max)
                } else {
                    (r_max, r_min)
                };
                let r = lo + (hi - lo) * rng.shaped(*rand);
                let theta = rng.next_f32() * std::f32::consts::TAU;
                let z = rng.next_f32() * 2.0 - 1.0;
                let xy = (1.0 - z * z).max(0.0).sqrt();
                [r * xy * theta.cos(), r * xy * theta.sin(), r * z]
            }
            "square" => {
                let r_min = sample_num(a, 0.0, rng).abs();
                let r_max = sample_num(b, r_min, rng).abs();
                let (lo, hi) = if r_min <= r_max {
                    (r_min, r_max)
                } else {
                    (r_max, r_min)
                };
                let d = lo + (hi - lo) * rng.shaped(*rand);
                let t = rng.next_f32() * 2.0 - 1.0;
                match (rng.next_u64() & 3) as u8 {
                    0 => [d, t * d, 0.0],
                    1 => [-d, t * d, 0.0],
                    2 => [t * d, d, 0.0],
                    _ => [t * d, -d, 0.0],
                }
            }
            "cube" => {
                let r_min = sample_num(a, 0.0, rng).abs();
                let r_max = sample_num(b, r_min, rng).abs();
                let (lo, hi) = if r_min <= r_max {
                    (r_min, r_max)
                } else {
                    (r_max, r_min)
                };
                let d = lo + (hi - lo) * rng.shaped(*rand);
                let u = rng.next_f32() * 2.0 - 1.0;
                let v = rng.next_f32() * 2.0 - 1.0;
                match (rng.next_u64() % 6) as u8 {
                    0 => [d, u * d, v * d],
                    1 => [-d, u * d, v * d],
                    2 => [u * d, d, v * d],
                    3 => [u * d, -d, v * d],
                    4 => [u * d, v * d, d],
                    _ => [u * d, v * d, -d],
                }
            }
            _ => {
                let s = sample_num(val, fallback[0], rng);
                [s, s, s]
            }
        },
        _ => fallback,
    }
}

fn sample_color_state(val: &ParticleVal, rng: &mut XorShift64) -> ParticleColorState {
    match val {
        ParticleVal::Num(n) => ParticleColorState::GradPos(*n),
        ParticleVal::Str(s) => ParticleColorState::Hex(parse_hex_rgba(s).unwrap_or([1.0; 4])),
        ParticleVal::Generator { kind, a, b, rand } if kind == "color" => {
            let ca = match sample_color_state(a, rng) {
                ParticleColorState::Hex(c) => c,
                ParticleColorState::GradPos(_) => [1.0; 4],
            };
            let cb = match sample_color_state(b, rng) {
                ParticleColorState::Hex(c) => c,
                ParticleColorState::GradPos(_) => ca,
            };
            let t = rng.shaped(*rand);
            ParticleColorState::Hex([
                ca[0] + (cb[0] - ca[0]) * t,
                ca[1] + (cb[1] - ca[1]) * t,
                ca[2] + (cb[2] - ca[2]) * t,
                ca[3] + (cb[3] - ca[3]) * t,
            ])
        }
        ParticleVal::Generator { kind, .. } if kind == "num" => {
            ParticleColorState::GradPos(sample_num(val, 0.0, rng))
        }
        _ => ParticleColorState::Hex([1.0; 4]),
    }
}

fn parse_hex_rgba(s: &str) -> Option<[f32; 4]> {
    let raw = s.trim().strip_prefix('#').unwrap_or(s.trim());
    if !raw.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match raw.len() {
        3 => Some([
            (u8::from_str_radix(&raw[0..1], 16).ok()? * 17) as f32 / 255.0,
            (u8::from_str_radix(&raw[1..2], 16).ok()? * 17) as f32 / 255.0,
            (u8::from_str_radix(&raw[2..3], 16).ok()? * 17) as f32 / 255.0,
            1.0,
        ]),
        6 => Some([
            u8::from_str_radix(&raw[0..2], 16).ok()? as f32 / 255.0,
            u8::from_str_radix(&raw[2..4], 16).ok()? as f32 / 255.0,
            u8::from_str_radix(&raw[4..6], 16).ok()? as f32 / 255.0,
            1.0,
        ]),
        8 => Some([
            u8::from_str_radix(&raw[0..2], 16).ok()? as f32 / 255.0,
            u8::from_str_radix(&raw[2..4], 16).ok()? as f32 / 255.0,
            u8::from_str_radix(&raw[4..6], 16).ok()? as f32 / 255.0,
            u8::from_str_radix(&raw[6..8], 16).ok()? as f32 / 255.0,
        ]),
        _ => None,
    }
}

fn sample_gradient(gradient: &[GradientStopVal], pos: f32) -> [f32; 4] {
    if gradient.is_empty() {
        return [1.0; 4];
    }
    let mut stops: Vec<(Option<f32>, [f32; 4])> = Vec::new();
    let mut next_at: Option<f32> = None;
    let mut looping = false;
    let mut previous = gradient.iter().find_map(|g| match g {
        GradientStopVal::Color(s) => parse_hex_rgba(s),
        _ => None,
    });
    for g in gradient {
        match g {
            GradientStopVal::Pos(p) => {
                if let (Some(at), Some(prev)) = (next_at, previous) {
                    stops.push((Some(at), prev));
                }
                next_at = Some(*p);
            }
            GradientStopVal::Loop => looping = true,
            GradientStopVal::Color(s) => {
                let rgba = parse_hex_rgba(s).unwrap_or([1.0; 4]);
                stops.push((next_at.take(), rgba));
                previous = Some(rgba);
            }
        }
    }
    if stops.is_empty() {
        return [1.0; 4];
    }
    if stops.len() == 1 {
        return stops[0].1;
    }

    // Assign default positions for omitted stop anchors.
    let n = stops.len();
    let mut resolved: Vec<(f32, [f32; 4])> = Vec::with_capacity(n);
    for (i, (at, col)) in stops.into_iter().enumerate() {
        let p = at.unwrap_or(i as f32);
        resolved.push((p, col));
    }
    let min_p = resolved.first().map_or(0.0, |s| s.0);
    let max_p = resolved.last().map_or(1.0, |s| s.0);
    let q = if looping && max_p > min_p {
        min_p + (pos - min_p).rem_euclid(max_p - min_p)
    } else {
        pos
    };

    if q <= resolved[0].0 {
        return resolved[0].1;
    }
    for win in resolved.windows(2) {
        let (p0, c0) = win[0];
        let (p1, c1) = win[1];
        if q <= p1 {
            let span = (p1 - p0).max(1e-6);
            let t = ((q - p0) / span).clamp(0.0, 1.0);
            return [
                c0[0] + (c1[0] - c0[0]) * t,
                c0[1] + (c1[1] - c0[1]) * t,
                c0[2] + (c1[2] - c0[2]) * t,
                c0[3] + (c1[3] - c0[3]) * t,
            ];
        }
    }
    resolved.last().map_or([1.0; 4], |s| s.1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sprite_particle_emitter_spawns_weighted_icons_and_advances_generators() {
        let spec = json!({
            "id": 77,
            "width": 64,
            "height": 64,
            "count": 20,
            "spawning": 5,
            "lifespan": 10,
            "fade": 3,
            "fadein": 2,
            "icon": { "choices": [["icons/effects/smoke.dmi", 3], ["icons/effects/spark.dmi", 1]] },
            "icon_state": "puff",
            "velocity": { "gen": "circle", "a": 1, "b": 4 },
            "gravity": [0, 0.5, 0],
            "color": 0,
            "color_change": 0.25,
            "gradient": [0, "#ff0000", 1, "#0000ff"]
        });

        let mut mgr = SpriteParticleManager::new();
        mgr.begin_frame();
        let (dims, quads0) = mgr
            .step_and_emit(42, &spec, 1000.0, None)
            .expect("valid particle spec");
        assert_eq!(dims, [64.0, 64.0]);
        // At age=0 with fadein=2, particles are spawned and active (5), ramping in from alpha 0.
        assert_eq!(mgr.active_particle_count(), 5);
        assert!(quads0.is_empty(), "fadein=2 starts invisible at age 0");

        // Advance 3 deciseconds -> fadein ramps up, gradient shifts red -> purple.
        mgr.begin_frame();
        let (_, quads1) = mgr
            .step_and_emit(42, &spec, 1300.0, None)
            .expect("advanced particles");
        assert!(
            quads1.len() >= 10,
            "expected >=10 visible particles after fadein, got {}",
            quads1.len()
        );
        assert!(
            quads1
                .iter()
                .all(|q| q.icon.as_ref() == "icons/effects/smoke.dmi"
                    || q.icon.as_ref() == "icons/effects/spark.dmi")
        );
        assert!(quads1.iter().all(|q| q.state.as_ref() == "puff"));
    }

    #[test]
    fn perspective_3d_particle_projection_computes_finite_jacobian() {
        let mat4: [f32; 16] = [
            1.0, 0.0, 0.0, 0.0,
            0.0, 1.0, 0.0, 0.0,
            0.0, 0.0, 1.0, 0.01,
            0.0, 0.0, 0.0, 1.0,
        ];
        let (pos, axes) = project_particle([10.0, -5.0, 20.0], Some(&mat4), None)
            .expect("perspective projection succeeds");
        // w = 1 + 20 * 0.01 = 1.2
        assert!((pos[0] - 10.0 / 1.2).abs() < 1e-4);
        assert!((pos[1] + 5.0 / 1.2).abs() < 1e-4);
        assert!((axes[0] - 1.0 / 1.2).abs() < 1e-4);
    }

    #[test]
    fn sub_decisecond_interpolation_produces_strictly_intermediate_positions() {
        let spec = ParticleSpecParsed::from_json(&json!({
            "id": 101,
            "count": 10,
            "spawning": 1,
            "lifespan": 10,
            "fadein": 2,
            "position": [10, 20, 0],
            "velocity": [40, -20, 0],
            "scale": [1, 1],
            "grow": [0.4, -0.2],
            "rotation": 10,
            "spin": 20,
            "icon": "icons/effects/smoke.dmi",
            "icon_state": "ash"
        }))
        .expect("valid spec");

        let mut emitter = SpriteParticleEmitter::new(spec, 0.0, 123);
        // Tick 1 at t=100ms spawns 1 particle at (10, 20).
        assert!(emitter.advance(100.0));
        assert_eq!(emitter.particles.len(), 1);
        // Disable further spawns so we track the single particle cleanly.
        emitter.spec.spawning = 0.0;

        // Tick 2 at t=200ms steps particle from (10, 20) -> (50, 0), alpha 0 -> 0.5, rot 10 -> 30.
        assert!(emitter.advance(200.0));
        // Mid-tick advance must keep returning true while live particles exist so compositor redraws.
        assert!(emitter.advance(225.0));

        let q0 = emitter.emit_quads(200.0, None);
        let q25 = emitter.emit_quads(225.0, None);
        let q50 = emitter.emit_quads(250.0, None);
        let q75 = emitter.emit_quads(275.0, None);
        let q100 = emitter.emit_quads(300.0, None); // clamped frac=1.0 before next step

        // At t=200ms (frac=0), prev_alpha == 0.0 (fadein), so quad is culled until t > 200ms.
        assert!(q0.is_empty());
        assert_eq!(q25.len(), 1);
        assert_eq!(q50.len(), 1);
        assert_eq!(q75.len(), 1);
        assert_eq!(q100.len(), 1);

        // Positions must advance smoothly at 25%, 50%, 75%, 100% between (10, 20) and (50, 0).
        assert!((q25[0].rel_x - 20.0).abs() < 1e-4 && (q25[0].rel_y - 15.0).abs() < 1e-4);
        assert!((q50[0].rel_x - 30.0).abs() < 1e-4 && (q50[0].rel_y - 10.0).abs() < 1e-4);
        assert!((q75[0].rel_x - 40.0).abs() < 1e-4 && (q75[0].rel_y - 5.0).abs() < 1e-4);
        assert!((q100[0].rel_x - 50.0).abs() < 1e-4 && (q100[0].rel_y - 0.0).abs() < 1e-4);

        // Strictly intermediate and monotonic across sub-decisecond samples.
        assert!(10.0 < q25[0].rel_x && q25[0].rel_x < q50[0].rel_x && q50[0].rel_x < q75[0].rel_x && q75[0].rel_x < 50.0);
        // Alpha smoothly ramps 0 -> 0.5 across the decisecond.
        assert!((q25[0].alpha - 0.125).abs() < 1e-4);
        assert!((q50[0].alpha - 0.25).abs() < 1e-4);
        assert!((q75[0].alpha - 0.375).abs() < 1e-4);
    }

    #[test]
    fn newly_spawned_particles_hold_birth_position_without_origin_jump() {
        let spec = ParticleSpecParsed::from_json(&json!({
            "id": 102,
            "count": 10,
            "spawning": 1,
            "lifespan": 10,
            "position": [120, -64, 0],
            "velocity": [50, -40, 0],
            "icon": "icons/effects/smoke.dmi",
            "icon_state": "ash"
        }))
        .expect("valid spec");

        let mut emitter = SpriteParticleEmitter::new(spec, 0.0, 77);
        emitter.advance(100.0);
        assert_eq!(emitter.particles.len(), 1);
        assert!(emitter.particles[0].just_spawned);

        for t in [100.0, 125.0, 150.0, 175.0] {
            let quads = emitter.emit_quads(t, None);
            assert_eq!(quads.len(), 1);
            assert!(
                (quads[0].rel_x - 120.0).abs() < 1e-4 && (quads[0].rel_y + 64.0).abs() < 1e-4,
                "newly spawned particle jumped at t={t}: ({}, {})",
                quads[0].rel_x,
                quads[0].rel_y
            );
        }
    }

    #[test]
    fn clamped_max_live_scales_spawning_proportionally_without_stalling() {
        // Lavaland ash storm parameters: count=8000, spawning=324, bound1/2=[-1000,1000],
        // gravity=[16,-12,0.5], friction=0.3, box([-510,-256,0],[400,512,0]).
        let spec = ParticleSpecParsed::from_json(&json!({
            "id": 103,
            "width": 800,
            "height": 800,
            "count": 8000,
            "spawning": 324,
            "lifespan": 300,
            "position": { "gen": "box", "a": [-510, -256, 0], "b": [400, 512, 0] },
            "gravity": [16, -12, 0.5],
            "friction": 0.3,
            "grow": [-0.01, -0.01]
        }))
        .expect("valid ash storm spec");

        assert_eq!(spec.declared_count, 8000);
        assert_eq!(spec.count, DEFAULT_MAX_LIVE_PARTICLES);

        let mut emitter = SpriteParticleEmitter::new(spec, 0.0, 42);
        // Effective spawning is 324 * (2000 / 8000) = 81.0 particles/ds.
        assert!((emitter.effective_spawning() - 81.0).abs() < 1e-6);

        let mut min_new_per_tick = usize::MAX;
        for tick in 1..=60 {
            emitter.advance(tick as f64 * 100.0);
            let freshly_spawned = emitter.particles.iter().filter(|p| p.age == 0.0).count();
            min_new_per_tick = min_new_per_tick.min(freshly_spawned);
            assert!(
                emitter.particles.len() <= DEFAULT_MAX_LIVE_PARTICLES,
                "live particle count {} exceeded cap {}",
                emitter.particles.len(),
                DEFAULT_MAX_LIVE_PARTICLES
            );
        }
        assert!(
            min_new_per_tick >= 40,
            "expected continuous steady spawning across all 60 ticks without stalling at cap, min_new_per_tick={min_new_per_tick}"
        );
    }

    #[test]
    fn non_perspective_gravity_z_does_not_cull_particles_above_100() {
        let spec = ParticleSpecParsed::from_json(&json!({
            "id": 104,
            "count": 10,
            "spawning": 1,
            "lifespan": 300,
            "position": [0, 0, 0],
            "gravity": [0, 0, 0.5],
            "friction": 0.3,
            "icon": "icons/effects/smoke.dmi",
            "icon_state": "ash"
        }))
        .expect("valid spec");

        let mut emitter = SpriteParticleEmitter::new(spec, 0.0, 99);
        emitter.advance(100.0);
        emitter.spec.spawning = 0.0;
        // Advance 80 ticks (8s): terminal vz = 0.5/0.3 = 1.667/ds -> pz > 125 > 100.
        emitter.advance(8100.0);
        assert_eq!(emitter.particles.len(), 1);
        assert!(
            emitter.particles[0].position[2] > 100.0,
            "expected pz > 100, got {}",
            emitter.particles[0].position[2]
        );
        let quads = emitter.emit_quads(8150.0, None);
        assert_eq!(
            quads.len(),
            1,
            "non-perspective particle with gravity.z = 0.5 must NOT be culled at pz > 100"
        );
        assert!(quads[0].z_depth > 100.0);

        // Meanwhile, an active 3D perspective matrix STILL culls projected pz > 100 / < -100.
        let persp_far: [f32; 16] = [
            1.0, 0.0, 0.0, 0.0,
            0.0, 1.0, 0.0, 0.0,
            0.0, 0.0, 1.0, 0.001,
            0.0, 0.0, 0.0, 1.0,
        ];
        assert!(project_particle([0.0, 0.0, 200.0], Some(&persp_far), None).is_none());
        let persp_near: [f32; 16] = [
            1.0, 0.0, 0.0, 0.0,
            0.0, 1.0, 0.0, 0.0,
            0.0, 0.0, 1.0, 0.1,
            0.0, 0.0, 0.0, 1.0,
        ];
        assert!(project_particle([0.0, 0.0, -9.99], Some(&persp_near), None).is_none());
    }

    #[test]
    fn world_camera_lock_counter_shifts_wraps_smoothly_and_ignores_teleports() {
        let spec = ParticleSpecParsed::from_json(&json!({
            "id": 201,
            "width": 800,
            "height": 800,
            "count": 10,
            "spawning": 0,
            "lifespan": 300,
            "position": { "gen": "box", "a": [-510, -256, 0], "b": [400, 512, 0] },
            "bound1": [-1000, -1000, -1000],
            "bound2": [1000, 1000, 1000],
            "icon": "icons/effects/smoke.dmi",
            "icon_state": "chill_1"
        }))
        .expect("valid weather spec");

        let mut emitter = SpriteParticleEmitter::new(spec, 0.0, 7);
        // Seed two deterministic live particles: one mid-screen, one near left trailing edge.
        let mut p_mid = emitter.spawn_one();
        p_mid.position = [100.0, 50.0, 0.0];
        p_mid.prev_position = [104.0, 52.0, 0.0];
        p_mid.just_spawned = false;

        let mut p_edge = emitter.spawn_one();
        p_edge.position = [-500.0, 0.0, 0.0];
        p_edge.prev_position = [-496.0, 0.0, 0.0];
        p_edge.just_spawned = false;
        emitter.particles.push(p_mid);
        emitter.particles.push(p_edge);

        // First call establishes baseline camera without shifting.
        assert!(!emitter.sync_world_camera(Some(([320.0, 640.0], Some(2))), None));
        assert_eq!(emitter.particles[0].position[0], 100.0);

        // Camera moves +32px east and +16px north -> particles counter-shift (-32, -16).
        // Wrap box for ash_storm is [-510, 400] x [-400, 512] (span 910 x 912).
        // p_edge shifts from -500 to -532 (< -510) -> wraps by +910 to +378, and prev_position
        // shifts identically (-496 - 32 + 910 = +382) so midpoint interpolation has zero streak!
        assert!(emitter.sync_world_camera(Some(([352.0, 656.0], Some(2))), None));
        assert!((emitter.particles[0].position[0] - 68.0).abs() < 1e-4);
        assert!((emitter.particles[0].position[1] - 34.0).abs() < 1e-4);
        assert!((emitter.particles[0].prev_position[0] - 72.0).abs() < 1e-4);
        assert!((emitter.particles[1].position[0] - 378.0).abs() < 1e-4);
        assert!((emitter.particles[1].prev_position[0] - 382.0).abs() < 1e-4);
        let quads = emitter.emit_quads(50.0, None);
        assert_eq!(quads.len(), 2);
        let wrapped_quad = quads
            .iter()
            .find(|q| q.rel_x > 300.0)
            .expect("wrapped particle stays near right leading edge at frac=0.5");
        assert!((wrapped_quad.rel_x - 380.0).abs() < 1e-4);

        // Teleport (> 512px) or Z-level change must NOT counter-shift particles.
        let before_pos = emitter.particles[0].position;
        assert!(!emitter.sync_world_camera(Some(([1200.0, 656.0], Some(2))), None));
        assert_eq!(emitter.particles[0].position, before_pos);
        assert!(!emitter.sync_world_camera(Some(([1232.0, 656.0], Some(3))), None));
        assert_eq!(emitter.particles[0].position, before_pos);

        // Non-world-locked emitters (world_cam = None) are unaffected.
        assert!(!emitter.sync_world_camera(None, None));
        assert_eq!(emitter.particles[0].position, before_pos);
    }
}
