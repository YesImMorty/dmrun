//! Pixel data for icons: DMI loading and writing, and the `/icon` operations
//! BYOND offers (Blend, Scale, Crop, Shift, Turn, Flip, MapColors, ...).
//!
//! Coordinates follow BYOND: (1,1) is the bottom-left pixel. Buffers are
//! stored top row first, as in the PNG.

mod turn;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use dm::dmi::Metadata;
use std::path::Path;
use std::rc::{Rc, Weak};

use crate::fast::HashMap;

pub use lodepng::RGBA;

const CLEAR: RGBA = RGBA { r: 0, g: 0, b: 0, a: 0 };

type Pixels = Rc<Vec<RGBA>>;

type FrameDigest = [u8; 32];
type FrameSlot<T> = Option<(Weak<Vec<RGBA>>, T)>;

thread_local! {
    // Cache only shared immutable frames. Unique frames remain directly writable.
    static FRAME_DIGESTS: RefCell<Vec<FrameSlot<FrameDigest>>> =
        RefCell::new(vec![None; 4096]);
    static MASKS: RefCell<Vec<FrameSlot<bool>>> =
        RefCell::new(vec![None; 256]);
    static FRAME_ALPHA_MASKS: RefCell<Vec<FrameSlot<Rc<AlphaMask>>>> =
        RefCell::new(vec![None; 4096]);
}

/// Compact 1-bit alpha mask for a single sprite frame, indexed in 1-based
/// BYOND coordinates (`x = 1..=w`, `y = 1..=h` upward Y).
#[derive(Clone, Debug)]
pub struct AlphaMask {
    pub w: u16,
    pub h: u16,
    /// 1-based BYOND coordinates `[min_x, min_y, max_x, max_y]`, or `None` if 100% transparent.
    pub bbox: Option<[u16; 4]>,
    /// 1 bit per pixel (`p.a > 0`), indexed by `(byond_y - 1) * w + (byond_x - 1)`.
    pub bits: Vec<u64>,
}

impl AlphaMask {
    #[inline]
    pub fn get(&self, bx: u16, by: u16) -> bool {
        if bx == 0 || by == 0 || bx > self.w || by > self.h {
            return false;
        }
        self.get_unchecked_1based(bx, by)
    }

    #[inline]
    pub fn get_unchecked_1based(&self, bx: u16, by: u16) -> bool {
        let idx = (by as usize - 1) * self.w as usize + (bx as usize - 1);
        (self.bits[idx >> 6] & (1u64 << (idx & 63))) != 0
    }

    fn build(pixels: &[RGBA], w: u32, h: u32) -> Option<Self> {
        let w16 = u16::try_from(w).ok()?;
        let h16 = u16::try_from(h).ok()?;
        if w16 == 0 || h16 == 0 {
            return None;
        }
        let w_us = w16 as usize;
        let h_us = h16 as usize;
        let total = w_us.checked_mul(h_us)?;
        if pixels.len() < total {
            return None;
        }
        let mut bits = vec![0u64; total.div_ceil(64)];
        let mut min_x = u16::MAX;
        let mut min_y = u16::MAX;
        let mut max_x = 0u16;
        let mut max_y = 0u16;
        for top_y in 0..h_us {
            let byond_y = (h_us - top_y) as u16;
            let row_bit_base = (byond_y as usize - 1) * w_us;
            let row = &pixels[top_y * w_us..(top_y + 1) * w_us];
            for (x0, p) in row.iter().enumerate() {
                if p.a > 0 {
                    let bx = (x0 + 1) as u16;
                    let bit_idx = row_bit_base + x0;
                    bits[bit_idx >> 6] |= 1u64 << (bit_idx & 63);
                    if bx < min_x { min_x = bx; }
                    if bx > max_x { max_x = bx; }
                    if byond_y < min_y { min_y = byond_y; }
                    if byond_y > max_y { max_y = byond_y; }
                }
            }
        }
        let bbox = (min_x <= max_x).then_some([min_x, min_y, max_x, max_y]);
        Some(AlphaMask { w: w16, h: h16, bbox, bits })
    }
}

pub(crate) fn frame_alpha_mask(frame: &Pixels, w: u32, h: u32) -> Option<Rc<AlphaMask>> {
    let ptr = Rc::as_ptr(frame);
    FRAME_ALPHA_MASKS.with_borrow_mut(|slots| {
        let index = frame_slot(frame, slots.len());
        let slot = &mut slots[index];
        if let Some((id, mask)) = slot {
            if id.as_ptr() == ptr && u32::from(mask.w) == w && u32::from(mask.h) == h {
                return Some(mask.clone());
            }
        }
        let mask = Rc::new(AlphaMask::build(frame, w, h)?);
        *slot = Some((Rc::downgrade(frame), mask.clone()));
        Some(mask)
    })
}

fn frame_slot(frame: &Pixels, len: usize) -> usize {
    let addr = Rc::as_ptr(frame) as usize;
    ((addr >> 4) ^ (addr >> 16)) % len
}

fn writable_pixels(frame: &mut Pixels) -> &mut Vec<RGBA> {
    // A cached shared frame can become unique after other icons are dropped.
    // Evict our weak keys before mutation to keep its Rc allocation in place.
    if Rc::strong_count(frame) == 1 && Rc::weak_count(frame) != 0 {
        fn forget<T>(slots: &mut [FrameSlot<T>], frame: &Pixels) {
            let index = frame_slot(frame, slots.len());
            if slots[index].as_ref().is_some_and(|(key, _)| key.as_ptr() == Rc::as_ptr(frame)) {
                slots[index] = None;
            }
        }
        FRAME_DIGESTS.with_borrow_mut(|slots| forget(slots, frame));
        MASKS.with_borrow_mut(|slots| forget(slots, frame));
        FRAME_ALPHA_MASKS.with_borrow_mut(|slots| forget(slots, frame));
    }
    Rc::make_mut(frame)
}

fn frame_digest(frame: &Pixels) -> FrameDigest {
    use sha2::{Digest, Sha256};
    if Rc::strong_count(frame) == 1 {
        return Sha256::digest(lodepng::bytemuck::cast_slice::<RGBA, u8>(frame.as_slice())).into();
    }
    let ptr = Rc::as_ptr(frame);
    FRAME_DIGESTS.with_borrow_mut(|slots| {
        let index = frame_slot(frame, slots.len());
        let slot = &mut slots[index];
        if let Some((id, digest)) = slot {
            if id.as_ptr() == ptr { return *digest; }
        }
        let digest = Sha256::digest(lodepng::bytemuck::cast_slice::<RGBA, u8>(frame.as_slice())).into();
        *slot = Some((Rc::downgrade(frame), digest));
        digest
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum PixelOp {
    Blend(Blend, u32, i32, i32),
    Tint(Blend, [u8; 4]),
    Scale(u32, u32),
    Flip(i32),
    Turn(u32),
}

type PixelKey = (usize, usize, u32, PixelOp);

#[derive(Default)]
struct PixelCache {
    entries: HashMap<PixelKey, Pixels>,
    // Keep the operands alive for as long as their pointer identities are keys.
    order: std::collections::VecDeque<(PixelKey, Pixels, Option<Pixels>, usize)>,
    bytes: usize,
}

thread_local! {
    static PIXEL_CACHE: RefCell<PixelCache> = RefCell::default();
}

fn transform_frame(image: &mut Pixels, width: u32, op: PixelOp, second: Option<&Pixels>, apply: impl FnOnce(&mut Pixels)) {
    const LIMIT: usize = 16 * 1024 * 1024;
    if Rc::strong_count(image) == 1 {
        apply(image);
        return;
    }
    let key = (Rc::as_ptr(image) as usize, second.map_or(0, |p| Rc::as_ptr(p) as usize), width, op);
    if let Some(hit) = PIXEL_CACHE.with_borrow(|cache| cache.entries.get(&key).cloned()) {
        *image = hit;
        return;
    }
    let input = image.clone();
    apply(image);
    let bytes = (input.len() + second.map_or(0, |p| p.len()) + image.len()) * size_of::<RGBA>();
    if bytes > LIMIT { return; }
    PIXEL_CACHE.with_borrow_mut(|cache| {
        while cache.bytes + bytes > LIMIT || cache.entries.len() >= 2048 {
            let (key, _, _, cost) = cache.order.pop_front().unwrap();
            cache.entries.remove(&key);
            cache.bytes -= cost;
        }
        cache.bytes += bytes;
        cache.order.push_back((key, input, second.cloned(), bytes));
        cache.entries.insert(key, image.clone());
    });
}

/// One icon_state: `dirs * frames` images of `w * h` pixels, frame-major (as in a DMI).
#[derive(Clone)]
pub struct Sprite {
    pub w: u32,
    pub h: u32,
    pub dirs: usize,
    pub frames: usize,
    pub delays: Vec<f32>,
    pub movement: bool,
    pub loop_count: u32,
    pub rewind: bool,
    // Selections and icon copies share each frame until a pixel is changed.
    pub images: Vec<Pixels>,
}

impl Sprite {
    pub fn empty(w: u32, h: u32) -> Sprite {
        Sprite {
            w,
            h,
            dirs: 1,
            frames: 1,
            movement: false,
            loop_count: 0,
            rewind: false,
            delays: Vec::new(),
            images: vec![Rc::new(vec![CLEAR; (w * h) as usize])],
        }
    }

    /// The image for (dir index, frame), falling back like BYOND does when one
    /// side of a blend has fewer dirs or frames.
    pub fn at(&self, dir: usize, frame: usize) -> &Pixels {
        let d = if dir < self.dirs { dir } else { 0 };
        let f = frame % self.frames.max(1);
        &self.images[f * self.dirs + d]
    }

    /// `self.Blend(other, mode, x, y)`: `other` placed with its bottom-left
    /// pixel at (x, y) of self.
    pub fn blend(&self, other: &Sprite, mode: Blend, x: i32, y: i32) -> Sprite {
        let dirs = self.dirs.max(other.dirs);
        let frames = self.frames.max(other.frames);
        let delays = (0..frames)
            .map(|f| self.delays.get(f % self.frames).copied().unwrap_or(1.0))
            .collect();
        let mut images = Vec::with_capacity(dirs * frames);
        for f in 0..frames {
            for d in 0..dirs {
                let a = self.at(d, f);
                let b = other.at(d, f);
                let mut out = a.clone();
                blend_image(&mut out, self.w, b, other.w, mode, x, y);
                images.push(out);
            }
        }
        Sprite {
            w: self.w,
            h: self.h,
            dirs,
            frames,
            delays,
            images,
            movement: self.movement,
            loop_count: self.loop_count,
            rewind: if self.frames == 1 && other.frames > 1 {
                other.rewind
            } else {
                self.rewind
            },
        }
    }

    pub(crate) fn set_intensity(&mut self, [r, g, b]: [f32; 3]) {
        if r < 0.0 {
            return;
        }
        let factors = [r, if g < 0.0 { r } else { g }, if b < 0.0 { r } else { b }];
        for image in &mut self.images {
            // The 516.1689 Linux rasterizer multiplies complete 16-pixel
            // batches in single precision, then handles its last 1..16 pixels
            // with extended precision. Half-integer products distinguish them.
            let batch_end = image.len().saturating_sub(1) / 16 * 16;
            for (i, p) in writable_pixels(image).iter_mut().enumerate() {
                let [r, g, b] = std::array::from_fn(|c| {
                    let v = [p.r, p.g, p.b][c];
                    let product = if i < batch_end {
                        f64::from(f32::from(v) * factors[c])
                    } else {
                        f64::from(v) * f64::from(factors[c])
                    };
                    let rounded = (product + 0.5).trunc();
                    if rounded > f64::from(i32::MAX) {
                        0
                    } else {
                        rounded as u8
                    }
                });
                *p = RGBA::new(r, g, b, p.a);
            }
        }
    }

    pub fn map_pixels(&mut self, f: impl Fn(RGBA) -> RGBA) {
        for img in &mut self.images {
            for p in writable_pixels(img) {
                *p = f(*p);
            }
        }
    }

    /// Rebuild every image as a `w * h` image whose pixel (x, y) (0-based,
    /// top-left) comes from `src(old_image, x, y)`.
    fn remap(&mut self, w: u32, h: u32, op: Option<PixelOp>, src: impl Fn(&[RGBA], u32, u32) -> RGBA) {
        let remap_frame = |img: &mut Pixels| {
            let old = &**img;
            let mut out = Vec::with_capacity((w * h) as usize);
            for y in 0..h {
                for x in 0..w {
                    out.push(src(old, x, y));
                }
            }
            *img = Rc::new(out);
        };
        for img in &mut self.images {
            if let Some(op) = op {
                transform_frame(img, self.w, op, None, remap_frame);
            } else {
                remap_frame(img);
            }
        }
        self.w = w;
        self.h = h;
    }

    /// Scale(w, h): nearest pixel when growing, the average of the covered
    /// pixels when shrinking (each axis on its own, like BYOND).
    pub fn scale(&mut self, w: u32, h: u32) {
        let (ow, oh) = (self.w, self.h);
        if (w, h) == (ow, oh) || w == 0 || h == 0 {
            return;
        }
        for img in &mut self.images {
            transform_frame(img, ow, PixelOp::Scale(w, h), None, |img| {
                *img = Rc::new(resample(img, ow, oh, w, h));
            });
        }
        self.w = w;
        self.h = h;
    }

    /// Crop(x1, y1, x2, y2) in BYOND coordinates; may grow the icon.
    pub fn crop(&mut self, x1: i32, y1: i32, x2: i32, y2: i32) {
        let (x1, x2) = (x1.min(x2), x1.max(x2));
        let (y1, y2) = (y1.min(y2), y1.max(y2));
        let (ow, oh) = (self.w as i32, self.h as i32);
        let (w, h) = ((x2 - x1 + 1).max(1) as u32, (y2 - y1 + 1).max(1) as u32);
        self.remap(w, h, None, |img, x, y| {
            // New (x, y) top-left -> BYOND coords in the old icon.
            let bx = x1 + x as i32;
            let by = y2 - y as i32;
            if bx < 1 || bx > ow || by < 1 || by > oh {
                CLEAR
            } else {
                img[((oh - by) * ow + bx - 1) as usize]
            }
        });
    }

    /// Shift(dir, offset, wrap).
    pub fn shift(&mut self, dir: i32, offset: i32, wrap: bool) {
        if !matches!(dir, 1 | 2 | 4 | 5 | 6 | 8 | 9 | 10) {
            return;
        }
        let (w, h) = (i64::from(self.w), i64::from(self.h));
        let offset = i64::from(offset);
        let (mut dx, mut dy) = (0i64, 0i64);
        if dir & 1 != 0 {
            dy -= offset; // north: up = smaller row index
        }
        if dir & 2 != 0 {
            dy += offset;
        }
        if dir & 4 != 0 {
            dx += offset;
        }
        if dir & 8 != 0 {
            dx -= offset;
        }
        self.remap(self.w, self.h, None, |img, x, y| {
            let (mut sx, mut sy) = (i64::from(x) - dx, i64::from(y) - dy);
            if wrap {
                sx = sx.rem_euclid(w);
                sy = sy.rem_euclid(h);
            }
            if sx < 0 || sx >= w || sy < 0 || sy >= h {
                CLEAR
            } else {
                img[(sy * w + sx) as usize]
            }
        });
    }

    /// Turn(angle): clockwise, about the center, same size.
    pub fn turn(&mut self, angle: f32) {
        if !angle.is_finite() || self.w != self.h {
            return;
        }
        let side = self.w;
        let key = Some(PixelOp::Turn(angle.to_bits()));
        // Stock's exact right-angle path first converts to a signed integer.
        let integer = angle.fract() == 0.0
            && f64::from(angle) >= f64::from(i32::MIN)
            && f64::from(angle) <= f64::from(i32::MAX);
        let degrees = (angle as i32).rem_euclid(360);
        if integer && degrees % 90 == 0 {
            if degrees == 0 {
                return;
            }
            self.remap(side, side, key, |src, x, y| {
                let (sx, sy) = match degrees {
                    90 => (y, side - 1 - x),
                    180 => (side - 1 - x, side - 1 - y),
                    _ => (side - 1 - y, x),
                };
                src[(sy * side + sx) as usize]
            });
            return;
        }
        if let Some(map) = turn::coordinates(side, angle) {
            self.remap(side, side, key, |src, x, y| {
                let index = map[(y * side + x) as usize];
                if index == u16::MAX { CLEAR } else { src[index as usize] }
            });
            return;
        }
        let map = rotation_map(side, angle);
        self.remap(side, side, key, |src, x, y| {
            let index = map[(y * side + x) as usize];
            if index == u32::MAX {
                CLEAR
            } else {
                src[index as usize]
            }
        });
    }

    pub fn flip(&mut self, dir: i32) {
        let (w, h) = (self.w, self.h);
        // Opposite directions reflect across the same axis. A rectangular
        // cell supports horizontal and vertical reflection only.
        let axis = match dir {
            4 | 8 => 4,
            1 | 2 => 1,
            5 | 10 if w == h => 5,
            6 | 9 if w == h => 6,
            _ => return,
        };
        self.remap(w, h, Some(PixelOp::Flip(axis)), |img, x, y| {
            let (sx, sy) = match axis {
                4 => (w - 1 - x, y),
                1 => (x, h - 1 - y),
                5 => (y, x),
                _ => (w - 1 - y, h - 1 - x),
            };
            img[(sy * w + sx) as usize]
        });
    }
}

/// Forward-map each source pixel onto up to four destination pixels. Stock
/// snaps positions within 0.1 of a grid line and keeps the largest separable
/// coverage, with later source pixels winning ties. The precision boundaries
/// matter at symmetric angles and the input angle stays signed.
fn rotation_map(side: u32, angle: f32) -> Vec<u32> {
    let mut indices = vec![u32::MAX; side as usize * side as usize];
    let mut weights = vec![0.0f32; indices.len()];
    let (sin, cos) = (angle * f32::from_bits(0x3c8efa2e)).sin_cos();
    let center = (f64::from(side) - 1.0) * 0.5;
    for y in 0..side {
        let dy = y as f32 - center as f32;
        for x in 0..side {
            let dx = f64::from(x) - center;
            let tx = center + dx * f64::from(cos) - f64::from(dy * sin);
            let ty = (center + dx * f64::from(sin) + f64::from(dy * cos)) as f32;
            let left = (tx + 0.1).floor() as i32;
            let right = (tx - 0.1).ceil() as i32;
            let top = (f64::from(ty) + 0.1).floor() as i32;
            let bottom = (f64::from(ty) - 0.1).ceil() as i32;
            let left_weight = 1.0 + f64::from(left) - f64::from(tx as f32);
            let right_weight = (1.0 - (f64::from(right) - f64::from(tx as f32))) as f32;
            let top_weight = (1.0 + f64::from(top) - f64::from(ty)) as f32;
            let bottom_weight = (1.0 - (f64::from(bottom) - f64::from(ty))) as f32;
            for (px, py, weight) in [
                (left, top, left_weight * f64::from(top_weight)),
                (
                    left,
                    bottom,
                    f64::from(left_weight as f32) * f64::from(bottom_weight),
                ),
                (right, top, f64::from(right_weight) * f64::from(top_weight)),
                (
                    right,
                    bottom,
                    f64::from(right_weight) * f64::from(bottom_weight),
                ),
            ] {
                if (0..side as i32).contains(&px) && (0..side as i32).contains(&py) {
                    let index = py as usize * side as usize + px as usize;
                    if weight >= f64::from(weights[index]) {
                        weights[index] = weight as f32;
                        indices[index] = y * side + x;
                    }
                }
            }
        }
    }
    indices
}

/// Source pixels (index, weight) along one axis for destination pixel `i`:
/// the nearest one when growing, the covered span when shrinking.
fn taps(i: u32, len: u32, n: u32) -> Vec<(u32, f64)> {
    if n >= len {
        return vec![(i * len / n, 1.0)];
    }
    let (a, b) = (i as f64 * len as f64 / n as f64, (i + 1) as f64 * len as f64 / n as f64);
    let mut out = Vec::new();
    let mut k = a.floor() as u32;
    while (k as f64) < b && k < len {
        let cover = b.min(k as f64 + 1.0) - a.max(k as f64);
        if cover > 0.0 {
            out.push((k, cover));
        }
        k += 1;
    }
    out
}

/// Scale a `w * h` image to `nw * nh`, averaging what each pixel covers once.
fn resample(img: &[RGBA], w: u32, h: u32, nw: u32, nh: u32) -> Vec<RGBA> {
    if nw >= w && nh >= h {
        let width = nw as usize;
        let xs: Vec<usize> = (0..nw).map(|x| (u64::from(x) * u64::from(w) / u64::from(nw)) as usize).collect();
        let mut out = Vec::with_capacity(width * nh as usize);
        let mut previous = None;
        for y in 0..nh {
            let sy = (u64::from(y) * u64::from(h) / u64::from(nh)) as usize;
            if previous == Some(sy) {
                out.extend_from_within(out.len() - width..);
            } else {
                let row = &img[sy * w as usize..(sy + 1) * w as usize];
                out.extend(xs.iter().map(|&x| row[x]));
                previous = Some(sy);
            }
        }
        return out;
    }
    let xt: Vec<Vec<(u32, f64)>> = (0..nw).map(|x| taps(x, w, nw)).collect();
    let mut out = Vec::with_capacity((nw * nh) as usize);
    for y in 0..nh {
        let yt = taps(y, h, nh);
        for xs in &xt {
            let mut acc = [0.0f64; 4];
            let mut wsum = 0.0;
            let mut color_weight = 0.0;
            for &(sy, wy) in &yt {
                for &(sx, wx) in xs {
                    let q = img[(sy * w + sx) as usize];
                    let wt = wx * wy;
                    // BYOND includes any nonzero alpha at full coverage when
                    // averaging RGB, and averages alpha over the entire cell.
                    if q.a != 0 {
                        acc[0] += q.r as f64 * wt;
                        acc[1] += q.g as f64 * wt;
                        acc[2] += q.b as f64 * wt;
                        color_weight += wt;
                    }
                    acc[3] += q.a as f64 * wt;
                    wsum += wt;
                }
            }
            let mean = |sum: f64, weight: f64| (sum / weight + 1e-9).floor().clamp(0.0, 255.0) as u8;
            out.push(if color_weight > 0.0 {
                RGBA::new(mean(acc[0], color_weight), mean(acc[1], color_weight),
                    mean(acc[2], color_weight), mean(acc[3], wsum))
            } else {
                CLEAR
            });
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Blend {
    Add,
    Subtract,
    Multiply,
    Overlay,
    Underlay,
    Or,
}

impl Blend {
    /// ICON_ADD = 0, ICON_SUBTRACT = 1, ICON_MULTIPLY = 2, ICON_OVERLAY = 3,
    /// ICON_AND = 4 (uses additive RGB), ICON_OR = 5, ICON_UNDERLAY = 6.
    pub fn from_num(n: f32) -> Blend {
        match n as i32 {
            0 => Blend::Add,
            1 => Blend::Subtract,
            2 => Blend::Multiply,
            4 => Blend::Add,
            3 => Blend::Overlay,
            5 => Blend::Or,
            6 => Blend::Underlay,
            _ => Blend::Add,
        }
    }

    #[cfg(test)]
    pub fn from_name(s: &str) -> Option<Blend> {
        Some(match s.to_ascii_lowercase().as_str() {
            "add" => Blend::Add,
            "subtract" => Blend::Subtract,
            "multiply" => Blend::Multiply,
            "overlay" => Blend::Overlay,
            "underlay" => Blend::Underlay,
            "or" => Blend::Or,
            _ => return None,
        })
    }
}

fn mul8(x: u8, y: u8) -> u8 {
    ((x as u32 * y as u32 + 127) / 255) as u8
}

fn union_alpha(a: u8, b: u8) -> u8 {
    (u16::from(a) + u16::from(b) - u16::from(mul8(a, b))) as u8
}

fn over(top: RGBA, bottom: RGBA) -> RGBA {
    if top.a == 0 {
        return bottom;
    }
    if bottom.a == 0 {
        return top;
    }
    let mix = |t, b| mul8(t, top.a).saturating_add(mul8(b, 255 - top.a));
    RGBA::new(
        mix(top.r, bottom.r),
        mix(top.g, bottom.g),
        mix(top.b, bottom.b),
        union_alpha(top.a, bottom.a),
    )
}

/// Loaded frames are immutable until detached by Rc::make_mut. Remember the
/// mask classification without keeping its pixels alive.
fn white_mask(frame: &Pixels) -> bool {
    if Rc::strong_count(frame) == 1 {
        return frame.iter().all(|p| *p == RGBA::new(255, 255, 255, 255));
    }
    let ptr = Rc::as_ptr(frame);
    MASKS.with_borrow_mut(|slots| {
        let index = frame_slot(frame, slots.len());
        if let Some((key, white)) = &slots[index] {
            if key.as_ptr() == ptr { return *white; }
        }
        let white = frame.iter().all(|p| *p == RGBA::new(255, 255, 255, 255));
        slots[index] = Some((Rc::downgrade(frame), white));
        white
    })
}

fn blend_image(dst: &mut Pixels, width: u32, src: &Pixels, sw: u32, mode: Blend, x: i32, y: i32) {
    if mode == Blend::Multiply && (x, y) == (1, 1) && width == sw && dst.len() == src.len() && white_mask(src) {
        return;
    }
    transform_frame(dst, width, PixelOp::Blend(mode, sw, x, y), Some(src), |dst| {
        blend_frame(writable_pixels(dst).as_mut_slice(), width, src, sw, mode, x, y);
    });
}

/// Only the overlapping rectangle participates in an offset blend.
fn blend_frame(dst: &mut [RGBA], width: u32, src: &[RGBA], src_width: u32, mode: Blend, x: i32, y: i32) {
    if dst.is_empty() { return; }
    let (w, sw) = (i64::from(width), i64::from(src_width.max(1)));
    let left = i64::from(x) - 1;
    let top = dst.len() as i64 / w - src.len() as i64 / sw - (i64::from(y) - 1);
    let start = left.clamp(0, w) as usize;
    let end = (left + sw).clamp(0, w) as usize;
    if start == end { return; }
    let bottom = (top + src.len() as i64 / sw).min(dst.len() as i64 / w);
    for row in top.max(0)..bottom {
        let offset = ((row - top) * sw + start as i64 - left) as usize;
        let base = (row * w) as usize;
        let pairs = dst[base + start..base + end].iter_mut().zip(&src[offset..offset + end - start]);
        match mode {
            Blend::Overlay => { for (p, q) in pairs { *p = over(*q, *p); } }
            _ => { for (p, q) in pairs { *p = blend_px(*p, *q, mode); } }
        }
    }
}

/// BYOND's icon-on-icon Blend for one pixel (`a` is the icon being changed).
pub fn blend_px(a: RGBA, b: RGBA, mode: Blend) -> RGBA {
    match mode {
        Blend::Overlay => over(b, a),
        Blend::Underlay => over(a, b),
        Blend::Add | Blend::Subtract | Blend::Multiply if a.a == 0 => a,
        Blend::Add | Blend::Subtract | Blend::Multiply if b.a == 0 => b,
        Blend::Add => RGBA::new(a.r.saturating_add(b.r), a.g.saturating_add(b.g), a.b.saturating_add(b.b), mul8(a.a, b.a)),
        Blend::Subtract => RGBA::new(a.r.saturating_sub(b.r), a.g.saturating_sub(b.g), a.b.saturating_sub(b.b), mul8(a.a, b.a)),
        Blend::Multiply => RGBA::new(mul8(a.r, b.r), mul8(a.g, b.g), mul8(a.b, b.b), mul8(a.a, b.a)),
        // Add where both are drawn, otherwise whichever is.
        Blend::Or if a.a == 0 => b,
        Blend::Or if b.a == 0 => a,
        Blend::Or => blend_color(a, b, mode),
    }
}

pub fn blend_color(pixel: RGBA, color: RGBA, mode: Blend) -> RGBA {
    let alpha = mul8(pixel.a, color.a);
    match mode {
        Blend::Add => RGBA::new(
            pixel.r.saturating_add(color.r),
            pixel.g.saturating_add(color.g),
            pixel.b.saturating_add(color.b),
            alpha,
        ),
        Blend::Subtract => RGBA::new(
            pixel.r.saturating_sub(color.r),
            pixel.g.saturating_sub(color.g),
            pixel.b.saturating_sub(color.b),
            alpha,
        ),
        Blend::Multiply => RGBA::new(
            mul8(pixel.r, color.r),
            mul8(pixel.g, color.g),
            mul8(pixel.b, color.b),
            alpha,
        ),
        Blend::Or => RGBA::new(
            pixel.r.saturating_add(color.r),
            pixel.g.saturating_add(color.g),
            pixel.b.saturating_add(color.b),
            union_alpha(pixel.a, color.a),
        ),
        Blend::Overlay => over(color, pixel),
        Blend::Underlay => over(pixel, color),
    }
}

/// "#rgb", "#rgba", "#rrggbb" or "#rrggbbaa", or BYOND named colors.
pub fn parse_color(s: &str) -> Option<RGBA> {
    let s = s.trim();
    if let Some(h) = s.strip_prefix('#') {
        if !h.is_ascii() {
            return None;
        }
        let n = |i: usize, len: usize| u8::from_str_radix(&h[i..i + len], 16).ok();
        return Some(match h.len() {
            3 => RGBA::new(n(0, 1)? * 17, n(1, 1)? * 17, n(2, 1)? * 17, 255),
            4 => RGBA::new(n(0, 1)? * 17, n(1, 1)? * 17, n(2, 1)? * 17, n(3, 1)? * 17),
            6 => RGBA::new(n(0, 2)?, n(2, 2)?, n(4, 2)?, 255),
            8 => RGBA::new(n(0, 2)?, n(2, 2)?, n(4, 2)?, n(6, 2)?),
            _ => return None,
        });
    }
    match s.to_ascii_lowercase().as_str() {
        "black" => Some(RGBA::new(0, 0, 0, 255)),
        "silver" => Some(RGBA::new(192, 192, 192, 255)),
        "gray" | "grey" => Some(RGBA::new(128, 128, 128, 255)),
        "white" => Some(RGBA::new(255, 255, 255, 255)),
        "maroon" => Some(RGBA::new(128, 0, 0, 255)),
        "red" => Some(RGBA::new(255, 0, 0, 255)),
        "purple" => Some(RGBA::new(128, 0, 128, 255)),
        "fuchsia" | "magenta" => Some(RGBA::new(255, 0, 255, 255)),
        "green" => Some(RGBA::new(0, 192, 0, 255)),
        "lime" => Some(RGBA::new(0, 255, 0, 255)),
        "olive" | "gold" => Some(RGBA::new(128, 128, 0, 255)),
        "yellow" => Some(RGBA::new(255, 255, 0, 255)),
        "navy" => Some(RGBA::new(0, 0, 128, 255)),
        "blue" => Some(RGBA::new(0, 0, 255, 255)),
        "teal" => Some(RGBA::new(0, 128, 128, 255)),
        "aqua" | "cyan" => Some(RGBA::new(0, 255, 255, 255)),
        "none" | "transparent" => Some(CLEAR),
        _ => None,
    }
}

pub fn color_text(p: RGBA) -> String {
    if p.a == 255 {
        format!("#{:02x}{:02x}{:02x}", p.r, p.g, p.b)
    } else {
        format!("#{:02x}{:02x}{:02x}{:02x}", p.r, p.g, p.b, p.a)
    }
}

pub(crate) fn swap_color(p: RGBA, from: RGBA, to: RGBA, match_alpha: bool) -> RGBA {
    if (from.a == 0 && p.a == 0)
        || (p.r == from.r
            && p.g == from.g
            && p.b == from.b
            && if match_alpha { p.a == from.a } else { p.a != 0 })
    {
        if to.a == 0 {
            CLEAR
        } else if match_alpha || p.a == 0 {
            to
        } else {
            RGBA::new(to.r, to.g, to.b, p.a)
        }
    } else {
        p
    }
}

/// A color matrix as 5 rows of 4 (r, g, b, a inputs, then constants).
pub type ColorMatrix = [[f32; 4]; 5];

pub fn apply_matrix(p: RGBA, m: &ColorMatrix) -> RGBA {
    let v = [p.r, p.g, p.b, p.a];
    let ch = |c: usize| {
        let mut x = f64::from(m[4][c]) * 255.0;
        for i in 0..4 {
            x += f64::from(v[i]) * f64::from(m[i][c]);
        }
        x.round() as u8
    };
    RGBA::new(ch(0), ch(1), ch(2), ch(3))
}

/// An icon: named states of one size.
#[derive(Clone)]
pub struct Icon {
    pub w: u32,
    pub h: u32,
    pub states: Vec<(String, Sprite)>,
}

impl Icon {
    /// Identify the input to DMI encoding, including metadata and frame order.
    /// Separate variable-length fields so distinct layouts cannot concatenate
    /// to the same byte stream.
    fn render_key(&self) -> [u8; 32] {
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new();
        hash.update(self.w.to_le_bytes());
        hash.update(self.h.to_le_bytes());
        for (name, s) in &self.states {
            hash.update(name.len().to_le_bytes());
            hash.update(name.as_bytes());
            hash.update(s.w.to_le_bytes());
            hash.update(s.h.to_le_bytes());
            hash.update(s.dirs.to_le_bytes());
            hash.update(s.frames.to_le_bytes());
            hash.update([s.movement as u8, s.rewind as u8]);
            hash.update(s.loop_count.to_le_bytes());
            hash.update(s.delays.len().to_le_bytes());
            for delay in &s.delays { hash.update(delay.to_le_bytes()); }
            hash.update(s.images.len().to_le_bytes());
            for frame in &s.images {
                hash.update(frame.len().to_le_bytes());
                hash.update(frame_digest(frame));
            }
        }
        hash.finalize().into()
    }

    /// A generated slot remembers the delay even when a one-frame DMI export omits it.
    pub(crate) fn single_frame_delays(&self) -> impl Iterator<Item = (usize, f32)> + '_ {
        self.states
            .iter()
            .enumerate()
            .filter_map(|(i, (_, state))| {
                let delay = *state.delays.first()?;
                (state.frames == 1 && delay != 1.0).then_some((i, delay))
            })
    }

    fn names(&self) -> impl Iterator<Item = &String> {
        let mut seen = std::collections::HashSet::new();
        self.states
            .iter()
            .map(|(name, _)| name)
            .filter(move |name| seen.insert(*name))
    }

    pub fn state(&self, name: &str) -> Option<&Sprite> {
        self.states.iter().find(|(n, _)| n == name).map(|(_, s)| s)
    }

    pub(crate) fn select(
        &self,
        name: Option<&str>,
        dir: Option<usize>,
        frame: Option<usize>,
        moving: Option<bool>,
    ) -> Icon {
        // A missing name leaves the source intact. An unavailable frame or
        // facing removes that state. At most one state per (name, movement)
        // participates when the source repeats a name.
        if name.is_some_and(|n| self.state(n).is_none()) {
            return self.clone();
        }
        let mut states = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for (state, sprite) in &self.states {
            if name.is_some_and(|n| n != state)
                || moving.is_some_and(|m| m != sprite.movement)
                || !seen.insert((state, sprite.movement))
                || dir.is_some_and(|d| d >= sprite.dirs)
                || frame.is_some_and(|f| f >= sprite.frames)
            {
                continue;
            }
            let mut selected = sprite.clone();
            if moving.is_some() {
                selected.movement = false;
            }
            if frame.is_some() || dir.is_some() {
                selected.frames = frame.map_or(sprite.frames, |_| 1);
                selected.dirs = dir.map_or(sprite.dirs, |_| 1);
                selected.images = (0..selected.frames)
                    .flat_map(|f| {
                        (0..selected.dirs)
                            .map(move |d| sprite.at(dir.unwrap_or(d), frame.unwrap_or(f)).clone())
                    })
                    .collect();
                if let Some(f) = frame {
                    selected.delays = sprite.delays.get(f).copied().into_iter().collect();
                }
            }
            states.push((
                if name.is_some() {
                    String::new()
                } else {
                    state.clone()
                },
                selected,
            ));
        }
        Icon {
            w: self.w,
            h: self.h,
            states,
        }
    }

    /// Insert uses the first source state, including when the argument is a
    /// whole DMI. The selectors address destination cells. Their corresponding
    /// source facing and frame are used when available.
    pub(crate) fn insert(
        &mut self,
        other: &Icon,
        name: &str,
        dir: Option<usize>,
        frame: Option<usize>,
        moving: bool,
        delay: f32,
    ) {
        let Some((_, src)) = other.states.first() else {
            return;
        };
        if (self.w, self.h) != (other.w, other.h) {
            self.for_each(|s| s.scale(other.w, other.h));
            (self.w, self.h) = (other.w, other.h);
        }
        let pos = self
            .states
            .iter()
            .position(|(n, s)| n == name && s.movement == moving)
            .unwrap_or_else(|| {
                let mut sprite = Sprite::empty(self.w, self.h);
                sprite.movement = moving;
                sprite.loop_count = src.loop_count;
                sprite.rewind = src.rewind;
                self.states.push((name.into(), sprite));
                self.states.len() - 1
            });
        let dst = &mut self.states[pos].1;
        let old_frames = dst.frames;
        if frame.is_some_and(|f| f >= dst.frames + 16) {
            return;
        }
        let dirs = dst.dirs.max(match dir {
            None => src.dirs,
            Some(0) => 1,
            Some(1..=3) => 4,
            Some(_) => 8,
        });
        let frames = dst.frames.max(frame.map_or(src.frames, |f| f + 1));
        if (dirs, frames) != (dst.dirs, dst.frames) {
            let empty = Rc::new(vec![CLEAR; self.w as usize * self.h as usize]);
            let mut images = vec![empty; dirs * frames];
            for (f, row) in dst.images.chunks_exact(dst.dirs).enumerate() {
                images[f * dirs..f * dirs + dst.dirs].clone_from_slice(row);
            }
            dst.images = images;
            dst.dirs = dirs;
            dst.frames = frames;
        }
        if dst.delays.is_empty() {
            dst.delays.push(1.0);
        }
        let period = dst.delays.len();
        for f in period..frames {
            dst.delays.push(dst.delays[f % period]);
        }
        if delay != 0.0 || frame.is_some() {
            dst.rewind = delay < 0.0;
        }
        for f in 0..frames {
            if frame.is_some_and(|i| i != f)
                || (frame.is_none() && src.frames > 1 && f >= src.frames)
            {
                continue;
            }
            let sf = if f < src.frames { f } else { 0 };
            for d in 0..dirs {
                if dir.is_none_or(|i| i == d) && (dir.is_some() || src.dirs == 1 || d < src.dirs) {
                    dst.images[f * dirs + d] = src.at(d, sf).clone();
                }
            }
            if dir.is_none_or(|d| d == 0) {
                if delay != 0.0 {
                    dst.delays[f] = delay.abs();
                } else if frame.is_none() {
                    dst.delays[f] = src.delays.get(sf).copied().unwrap_or(1.0);
                } else if old_frames > 1 {
                    let neighbor = if f == 0 {
                        1
                    } else {
                        (f - 1).min(old_frames - 1)
                    };
                    dst.delays[f] = dst.delays[neighbor];
                }
            }
        }
    }

    pub(crate) fn blend_source<'a>(
        other: &'a Icon,
        name: &str,
        moving: bool,
    ) -> Option<&'a Sprite> {
        let mut fallback = other.states.first().map(|(_, s)| s);
        for (n, s) in &other.states {
            if s.movement == moving {
                if n == name {
                    return Some(s);
                }
                if n.is_empty() {
                    fallback = Some(s);
                }
            }
        }
        // A trailing state of the opposite movement kind is the stock
        // fallback when there was no exact match.
        other
            .states
            .last()
            .filter(|(_, s)| s.movement != moving)
            .map(|(_, s)| s)
            .or(fallback)
    }

    pub(crate) fn blend_icon(&mut self, other: &Icon, mode: Blend, x: i32, y: i32) {
        for (name, s) in &mut self.states {
            if let Some(b) = Self::blend_source(other, name, s.movement) {
                if s.dirs >= b.dirs && s.frames >= b.frames {
                    for (i, image) in s.images.iter_mut().enumerate() {
                        let src = b.at(i % s.dirs, i / s.dirs);
                        blend_image(image, s.w, src, b.w, mode, x, y);
                    }
                } else {
                    *s = s.blend(b, mode, x, y);
                }
            }
        }
    }

    pub fn for_each(&mut self, mut f: impl FnMut(&mut Sprite)) {
        for (_, s) in &mut self.states {
            f(s);
        }
    }

    pub fn sync_size(&mut self) {
        if let Some((_, s)) = self.states.first() {
            self.w = s.w;
            self.h = s.h;
        }
    }
}

const RENDER_CACHE_SIZE: usize = 4096;

const DISK_STAT_TTL: std::time::Duration = std::time::Duration::from_secs(2);

// A file's metadata survives pixel eviction. Disk files and each VM's immutable
// resources have separate metadata identities but share the same pixel budget.
pub(crate) struct LoadedFile {
    meta: Metadata,
    stamp: Option<(std::time::SystemTime, u64)>,
    checked_at: Cell<Option<std::time::Instant>>,
    slot: Cell<Option<u64>>,
    generated: Option<GeneratedSource>,
}

// Export omits latent delays and the empty icon's dimensions. Retain the
// encoded resource and those fields when the live resource needs them.
struct GeneratedSource {
    png: Vec<u8>,
    size: (u32, u32),
    delays: Vec<Vec<f32>>,
}

struct DecodedFile {
    icon: Rc<Icon>,
    selections: RefCell<HashMap<String, Rc<Icon>>>,
    state_index: std::cell::OnceCell<HashMap<String, usize>>,
}

impl DecodedFile {
    fn state(&self, name: &str) -> Option<&Sprite> {
        if self.icon.states.len() <= 8 {
            return self.icon.state(name);
        }
        let index = self.state_index.get_or_init(|| {
            let mut map = HashMap::with_capacity_and_hasher(self.icon.states.len(), Default::default());
            for (i, (state_name, _)) in self.icon.states.iter().enumerate() {
                map.entry(state_name.clone()).or_insert(i);
            }
            map
        });
        index.get(name).map(|&i| &self.icon.states[i].1)
    }
}

struct FilePixels {
    entries: BTreeMap<u64, (Rc<DecodedFile>, usize)>,
    clock: u64,
    bytes: usize,
    limit: usize,
}

impl FilePixels {
    fn new(limit: usize) -> Self {
        Self { entries: BTreeMap::new(), clock: 0, bytes: 0, limit }
    }

    fn touch(&mut self, slot: &Cell<Option<u64>>) -> Option<Rc<DecodedFile>> {
        if slot.get() == Some(self.clock) {
            return self.entries.get(&self.clock).map(|(decoded, _)| decoded.clone());
        }
        let entry = self.entries.remove(&slot.take()?)?;
        let hit = entry.0.clone();
        self.clock += 1;
        slot.set(Some(self.clock));
        self.entries.insert(self.clock, entry);
        Some(hit)
    }

    fn remember(&mut self, slot: &Cell<Option<u64>>, file: Rc<DecodedFile>, cost: usize) {
        if self.limit == 0 || cost > self.limit { return; }
        while self.bytes > self.limit - cost || self.entries.len() >= 4096 {
            let (_, (_, bytes)) = self.entries.pop_first().unwrap();
            self.bytes -= bytes;
        }
        self.clock += 1;
        self.bytes += cost;
        slot.set(Some(self.clock));
        self.entries.insert(self.clock, (file, cost));
    }
}

thread_local! {
    static RENDERS: RefCell<Vec<Option<([u8; 32], String)>>> = RefCell::new(vec![None; RENDER_CACHE_SIZE]);
    static FILES: RefCell<HashMap<String, LoadedFile>> = RefCell::default();
    static DECODED: RefCell<FilePixels> = RefCell::new(FilePixels::new(
        crate::settings::env_var("DMRUN_DMI_CACHE_MB").ok().and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(32).saturating_mul(1024 * 1024)
    ));
}

impl Drop for LoadedFile {
    fn drop(&mut self) {
        if let Some(slot) = self.slot.take() {
            let _ = DECODED.try_with(|cache| {
                let mut cache = cache.borrow_mut();
                if let Some((_, cost)) = cache.entries.remove(&slot) { cache.bytes -= cost; }
            });
        }
    }
}

static ICON_CACHE_EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[inline]
pub(crate) fn icon_cache_epoch() -> u64 {
    ICON_CACHE_EPOCH.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn invalidate(path: &str) {
    ICON_CACHE_EPOCH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let target = Path::new(path);
    FILES.with_borrow_mut(|files| {
        files.remove(path);
        if path.contains('\\') {
            files.remove(&path.replace('\\', "/"));
        }
        files.retain(|name, _| Path::new(name) != target);
    });
}

/// Evict both the layout and its decoded pixel slot. DM resource literals may
/// retain interior dots and repeated separators in their original spelling.
pub(crate) fn invalidate_media(changed: &std::collections::BTreeSet<String>) {
    ICON_CACHE_EPOCH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let paths: std::collections::HashSet<&Path> = changed.iter().map(Path::new).collect();
    FILES.with_borrow_mut(|files| files.retain(|name,_| !paths.contains(Path::new(name))));
}

fn read_layout(bytes: &[u8]) -> std::io::Result<Metadata> {
    let mut meta = Metadata::inspect_layout(bytes)?;
    meta.state_names.clear();
    Ok(meta)
}

fn resolve_icon_disk_path(name: &str) -> std::io::Result<std::path::PathBuf> {
    if crate::standby::overlay_active() {
        match crate::standby::overlay_read_path(Path::new(name)) {
            crate::standby::OverlayRead::Deleted => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "deleted in standby overlay",
                ));
            }
            crate::standby::OverlayRead::Overlay(staged) => return Ok(staged),
            crate::standby::OverlayRead::Real => {}
        }
    }
    Ok(dm::fix_case(Path::new(name)).into_owned())
}

fn with_file<T>(
    files: &RefCell<HashMap<String, LoadedFile>>, name: &str, disk: bool,
    read: impl Fn() -> std::io::Result<Vec<u8>>,
    use_file: impl FnOnce(&LoadedFile, &dyn Fn() -> std::io::Result<Vec<u8>>, Option<&[u8]>) -> std::io::Result<T>,
) -> std::io::Result<T> {
    with_file_inner(files, name, disk, false, read, use_file)
}

fn with_file_fast<T>(
    files: &RefCell<HashMap<String, LoadedFile>>, name: &str, disk: bool,
    read: impl Fn() -> std::io::Result<Vec<u8>>,
    use_file: impl FnOnce(&LoadedFile, &dyn Fn() -> std::io::Result<Vec<u8>>, Option<&[u8]>) -> std::io::Result<T>,
) -> std::io::Result<T> {
    with_file_inner(files, name, disk, true, read, use_file)
}

fn with_file_inner<T>(
    files: &RefCell<HashMap<String, LoadedFile>>, name: &str, disk: bool, fast_ttl: bool,
    read: impl Fn() -> std::io::Result<Vec<u8>>,
    use_file: impl FnOnce(&LoadedFile, &dyn Fn() -> std::io::Result<Vec<u8>>, Option<&[u8]>) -> std::io::Result<T>,
) -> std::io::Result<T> {
    if fast_ttl {
        if !disk {
            let files_ref = files.borrow();
            if let Some(file) = files_ref.get(name) {
                return use_file(file, &read, None);
            }
        } else if !crate::standby::overlay_active() {
            let files_ref = files.borrow();
            if let Some(file) = files_ref.get(name) {
                if file.checked_at.get().is_some_and(|t| t.elapsed() < DISK_STAT_TTL) {
                    return use_file(file, &read, None);
                }
            }
        }
    }
    let stamp = if disk {
        let resolved = resolve_icon_disk_path(name)?;
        let stat = std::fs::metadata(resolved)?;
        Some((stat.modified()?, stat.len()))
    } else { None };
    let now = disk.then(std::time::Instant::now);
    let files_ref = files.borrow();
    if let Some(file) = files_ref.get(name).filter(|f| f.stamp == stamp) {
        if now.is_some() {
            file.checked_at.set(now);
        }
        return use_file(file, &read, None);
    }
    drop(files_ref);
    let bytes = read()?;
    let meta = read_layout(&bytes)?;
    let file = LoadedFile { meta, stamp, checked_at: Cell::new(now), slot: Cell::default(), generated: None };
    let mut files = files.borrow_mut();
    let file = files.entry(name.to_owned()).insert_entry(file);
    use_file(file.get(), &read, Some(&bytes))
}

impl LoadedFile {
    fn decoded(&self, read: &dyn Fn() -> std::io::Result<Vec<u8>>, bytes: Option<&[u8]>) -> std::io::Result<Rc<DecodedFile>> {
        if let Some(hit) = DECODED.with_borrow_mut(|cache| cache.touch(&self.slot)) { return Ok(hit); }
        let owned;
        let bytes = if let Some(g) = &self.generated { &g.png } else if let Some(bytes) = bytes { bytes } else {
            owned = read()?;
            &owned
        };
        let (bitmap, meta) = Metadata::from_bytes(bytes)?;
        let mut icon = decode_layout(bitmap, &meta);
        if let Some(g) = &self.generated {
            (icon.w, icon.h) = g.size;
            icon.states.truncate(g.delays.len());
            for ((_, sprite), delays) in icon.states.iter_mut().zip(&g.delays) { sprite.delays.clone_from(delays); }
        }
        let mut seen = crate::fast::HashSet::default();
        let cost = icon.states.iter().flat_map(|(_, s)| &s.images)
            .filter(|p| seen.insert(Rc::as_ptr(p)))
            .map(|p| p.capacity() * size_of::<RGBA>()).sum();
        let decoded = Rc::new(DecodedFile {
            icon: Rc::new(icon),
            selections: RefCell::default(),
            state_index: std::cell::OnceCell::new(),
        });
        DECODED.with_borrow_mut(|cache| cache.remember(&self.slot, decoded.clone(), cost));
        Ok(decoded)
    }

    fn size(&self) -> (u32, u32) {
        self.generated.as_ref().map_or((self.meta.width, self.meta.height), |g| g.size)
    }

    fn names(&self, name: Option<&str>, dir: Option<usize>, frame: Option<usize>) -> Vec<String> {
        if self.generated.as_ref().is_some_and(|g| g.delays.is_empty()) { return Vec::new(); }
        if self.meta.states.is_empty() {
            return if name.is_some_and(|n| !n.is_empty()) || (dir.unwrap_or(0) == 0 && frame.unwrap_or(0) == 0) {
                vec![String::new()]
            } else { Vec::new() };
        }
        let selectors = name.is_none_or(|n| self.meta.states.iter().any(|s| s.name == n));
        let mut seen = crate::fast::HashSet::default();
        let mut variants = crate::fast::HashSet::default();
        let mut names = Vec::new();
        for state in &self.meta.states {
            let n = state.name.clone();
            if selectors && (name.is_some_and(|wanted| wanted != n) || !variants.insert((n.clone(), state.movement))
                || dir.is_some_and(|d| d >= state.dirs.count()) || frame.is_some_and(|f| f >= state.frames.count())) { continue; }
            let selected = if selectors && name.is_some() { String::new() } else { n };
            if seen.insert(selected.clone()) { names.push(selected); }
        }
        names
    }
}

#[cfg(test)]
pub fn load(path: &str) -> Result<Rc<Icon>, String> {
    FILES.with(|files| with_file(files, path, true, || dm::dmi::read_png(dm::fix_case(Path::new(path)).as_ref()),
        |file, read, bytes| Ok(file.decoded(read, bytes)?.icon.clone()))).map_err(|e| e.to_string())
}

/// Names as written in the file, which is what rust_g returns.
pub(crate) fn disk_state_names(path: &str) -> Vec<String> {
    FILES.with(|files| with_file(files, path, true, || dm::dmi::read_png(resolve_icon_disk_path(path)?.as_ref()),
        |file, _, _| Ok(file.meta.states.iter().map(|s| dm::dmi::escape_name(&s.name)).collect()))).unwrap_or_default()
}

pub(crate) fn decode_icon(bitmap: lodepng::Bitmap<RGBA>, meta: dm::dmi::Metadata) -> Icon {
    decode_layout(bitmap, &meta)
}

fn decode_layout(bitmap: lodepng::Bitmap<RGBA>, meta: &Metadata) -> Icon {
    if meta.states.is_empty() {
        let (w, h) = (bitmap.width as u32, bitmap.height as u32);
        let sp = Sprite {
            w,
            h,
            dirs: 1,
            frames: 1,
            movement: false,
            loop_count: 0,
            rewind: false,
            delays: Vec::new(),
            images: vec![Rc::new(bitmap.buffer)],
        };
        Icon {
            w,
            h,
            states: vec![(String::new(), sp)],
        }
    } else {
        let (w, h) = (meta.width, meta.height);
        let cols = (bitmap.width as u32 / w.max(1)).max(1);
        let mut states = Vec::with_capacity(meta.states.len());
        // A DMI often repeats the same pixels under several states and dirs.
        // Share those input frames so later transforms can reuse their results.
        let mut decoded: HashMap<u64, Pixels> = HashMap::default();
        for st in &meta.states {
            let dirs = st.dirs.count();
            let frames = st.frames.count();
            let mut images = Vec::with_capacity(dirs * frames);
            for i in 0..dirs * frames {
                let idx = (st.offset + i) as u32;
                let (x0, y0) = ((idx % cols) * w, (idx / cols) * h);
                let mut img = Vec::with_capacity((w * h) as usize);
                for y in 0..h {
                    let row = (y0 + y) as usize;
                    let count = if row < bitmap.height {
                        bitmap.width.saturating_sub(x0 as usize).min(w as usize)
                    } else { 0 };
                    if count > 0 {
                        let start = row * bitmap.width + x0 as usize;
                        img.extend_from_slice(&bitmap.buffer[start..start + count]);
                    }
                    img.resize(img.len() + w as usize - count, CLEAR);
                }
                use std::hash::BuildHasher;
                let hash = decoded.hasher().hash_one(lodepng::bytemuck::cast_slice::<RGBA, u8>(&img));
                let frame = match decoded.get(&hash) {
                    Some(hit) if hit.as_slice() == img.as_slice() => hit.clone(),
                    _ => {
                        let frame = Rc::new(img);
                        decoded.insert(hash, frame.clone());
                        frame
                    }
                };
                images.push(frame);
            }
            let delays = if frames > 1 || st.frames.delay(0) != 1.0 {
                (0..frames).map(|i| st.frames.delay(i)).collect()
            } else {
                Vec::new()
            };
            states.push((
                st.name.clone(),
                Sprite {
                    w,
                    h,
                    dirs,
                    frames,
                    delays,
                    images,
                    movement: st.movement,
                    rewind: st.rewind,
                    loop_count: st.loop_,
                },
            ));
        }
        Icon { w, h, states }
    }
}

/// Encode states as a DMI (PNG sprite sheet + "Description" metadata).
pub fn encode_dmi(icon: &Icon) -> Result<Vec<u8>, String> {
    let (w, h) = match icon.states.first() {
        Some((_, s)) if icon.w == 0 => (s.w, s.h),
        _ => (icon.w.max(1), icon.h.max(1)),
    };
    let total: usize = icon.states.iter().map(|(_, s)| s.images.len()).sum::<usize>().max(1);
    let cols = (total as f64).sqrt().ceil() as usize;
    let rows = total.div_ceil(cols);
    let (sw, sh) = (cols * w as usize, rows * h as usize);
    let mut sheet = vec![CLEAR; sw * sh];
    let mut meta = format!("# BEGIN DMI\nversion = 4.0\n\twidth = {w}\n\theight = {h}\n");
    let mut idx = 0;
    for (name, s) in &icon.states {
        meta += &format!(
            "state = \"{}\"\n\tdirs = {}\n\tframes = {}\n",
            dm::dmi::escape_name(name),
            s.dirs,
            s.frames
        );
        if s.frames > 1 {
            let d: Vec<String> = (0..s.frames).map(|i| crate::text::fmt_num(s.delays.get(i).copied().unwrap_or(1.0))).collect();
            meta += &format!("\tdelay = {}\n", d.join(","));
        }
        if s.loop_count != 0 {
            meta += &format!("\tloop = {}\n", s.loop_count);
        }
        if s.rewind {
            meta += "\trewind = 1\n";
        }
        if s.movement {
            meta += "\tmovement = 1\n";
        }
        for img in &s.images {
            let (x0, y0) = ((idx % cols) * w as usize, (idx / cols) * h as usize);
            for y in 0..(h.min(s.h)) as usize {
                let width = w.min(s.w) as usize;
                let dst = (y0 + y) * sw + x0;
                let src = y * s.w as usize;
                sheet[dst..dst + width].copy_from_slice(&img[src..src + width]);
            }
            idx += 1;
        }
    }
    meta += "# END DMI\n";
    let mut enc = lodepng::Encoder::new();
    enc.set_auto_convert(false);
    // Generated sheets are encoded on the tick thread. Avoid trying five
    // filters per scanline and an expensive compression search on each change.
    enc.set_filter_strategy(lodepng::FilterStrategy::ZERO, false);
    enc.settings_mut().set_level(1);
    // DreamSeeker needs the state table before IDAT to split the sheet into
    // directions and frames. lodepng's add_text emits it after the image.
    use std::io::Write;
    let mut description = flate2::write::ZlibEncoder::new(
        b"Description\0\0".to_vec(),
        flate2::Compression::fast(),
    );
    description.write_all(meta.as_bytes()).map_err(|e| e.to_string())?;
    let chunk = description.finish().map_err(|e| e.to_string())?;
    enc.info_png_mut().create_chunk(lodepng::ChunkPosition::IHDR, b"zTXt", &chunk)
        .map_err(|e| e.to_string())?;
    enc.encode(&sheet, sw, sh).map_err(|e| e.to_string())
}

#[cfg(test)]
pub fn write_dmi(path: &Path, icon: &Icon) -> Result<(), String> {
    let png = encode_dmi(icon)?;
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    std::fs::write(path, png).map_err(|e| format!("{}: {e}", path.display()))?;
    invalidate(&path.to_string_lossy());
    Ok(())
}

/// The recipe stores the zero-based frame in a signed byte. All negative
/// byte values select every frame, including when a large DM argument wraps.
pub(crate) fn wire_frame(byte: u8) -> Option<usize> {
    (byte as i8 >= 0).then_some(byte as usize)
}

fn icon_frame(number: f32) -> Option<usize> {
    (number >= 1.0)
        .then(|| (number as i32 - 1) as u8)
        .and_then(wire_frame)
}

/// DMI dir index (S N E W SE SW NE NW) of a BYOND dir.
pub fn dir_index(dir: i32) -> usize {
    match dir {
        1 => 1,
        4 => 2,
        8 => 3,
        6 => 4,
        10 => 5,
        5 => 6,
        9 => 7,
        _ => 0,
    }
}

// ---------------------------------------------------------------------------
// `/icon` objects

use crate::interp::{err, stack_frame, RtResult, Vm};
use crate::value::{ObjId, ResourceFile, Value};

fn render_slot(key: &FrameDigest) -> usize {
    usize::from(u16::from_le_bytes([key[0], key[1]])) % RENDER_CACHE_SIZE
}

fn cached_render(slot: usize, key: &FrameDigest, root: &Path) -> Option<String> {
    RENDERS.with_borrow(|renders| {
        renders[slot].as_ref().and_then(|(k, path)| {
            (k == key && root.join(path).is_file()).then(|| path.clone())
        })
    })
}

/// Where generated icons go (relative to the game directory), named by content.
pub const GENERATED_DIR: &str = "data/dmrun-rsc";
pub(crate) const INLINE_ICON_HEAD: &str = r#"<img class="icon dmrun-inline-icon" src="/rsc/"#;
pub(crate) const INLINE_ICON_TAIL: &str = r#"" alt="">"#;

pub(crate) fn generated_resource_name(path: &str) -> Option<&str> {
    path.strip_prefix(GENERATED_DIR)?.strip_prefix('/')
}

/// The digest always covers the file. Icons that only differ in a delay the export omits also need the render key.
pub(crate) fn rendered_path(png: &[u8], private_delay_key: Option<&[u8; 32]>) -> String {
    let digest = crate::natives::hash("md5", png).unwrap_or_default();
    match private_delay_key {
        Some(key) => {
            let delays = crate::natives::hash("md5", key).unwrap_or_default();
            format!("{GENERATED_DIR}/{digest}-delay-{delays}.dmi")
        }
        None => format!("{GENERATED_DIR}/icon-{digest}.dmi"),
    }
}

/// An `/icon` datum's pixels: still just "that file (state, dir, frame)"
/// until an operation needs pixels.
#[derive(Clone)]
pub enum IconSrc {
    Lazy { file: ResourceFile, state: Option<String>, dir: Option<usize>, frame: Option<usize> },
    Data(Rc<Icon>),
}

#[derive(Clone)]
pub struct IconObj {
    pub src: IconSrc,
    /// The resource this was last rendered to (cleared by any change).
    pub rendered: Option<Value>,
    // A blank-origin datum reports zero size until its contents are serialized.
    unresolved_size: bool,
}

impl IconObj {
    /// The same resource render_icon_resource can return without rendering.
    /// A mutation clears rendered before the edited pixels can be observed.
    pub(crate) fn ready_resource(&self) -> Option<&ResourceFile> {
        match (&self.rendered, &self.src) {
            (Some(Value::Resource(file)), _) | (None, IconSrc::Lazy { file, state: None, dir: None, frame: None }) => Some(file),
            _ => None,
        }
    }
}

fn a(args: &[Value], i: usize) -> Value {
    args.get(i).cloned().unwrap_or(Value::Null)
}

fn n(args: &[Value], i: usize, d: f32) -> f32 {
    match args.get(i) {
        Some(Value::Num(x)) => *x,
        _ => d,
    }
}

impl Vm {
    pub fn type_path_of(&self, v: &Value) -> Option<&'static str> {
        let o = self.obj(v.as_ref()?)?;
        Some(self.type_path(o.ty))
    }

    pub fn is_icon_obj(&self, v: &Value) -> Option<ObjId> {
        let id = v.as_ref()?;
        let o = self.obj(id)?;
        (self.type_path(o.ty) == "/icon").then_some(id)
    }

    /// The pixel source a value denotes: an /icon, a file, or an atom/image's icon.
    fn icon_src_of(&mut self, v: &Value) -> Option<IconSrc> {
        match v {
            Value::Icon(id) => self.ext.icons.get(id).map(|i| i.src.clone()),
            Value::Resource(r) => Some(IconSrc::Lazy { file: r.normalized(), state: None, dir: None, frame: None }),
            Value::Text(t) => {
                let f = t.flat().replace('\\', "/");
                (f.ends_with(".dmi") || f.ends_with(".png")).then_some(IconSrc::Lazy { file: f.into(), state: None, dir: None, frame: None })
            }
            Value::Ref(id) => {
                if self.is_icon_obj(v).is_some() {
                    return self.ext.icons.get(id).map(|i| i.src.clone());
                }
                let icon = self.obj(*id)?.vars.get_sym(crate::interp::sym::ICON).cloned()?;
                if matches!(icon, Value::Ref(_)) && self.is_icon_obj(&icon).is_none() {
                    return None;
                }
                self.icon_src_of(&icon)
            }
            _ => None,
        }
    }

    /// Resolve the appearance and freeze one frame at interpolation time.
    pub(crate) fn inline_icon_frame(&mut self, value: &Value) -> Option<String> {
        let (state, dir) = self.inline_icon_appearance(value)?;
        let src = self.icon_src_of(value)?;
        let icon = self.materialize(&src);
        let sprite = icon.state(&state).or_else(|| icon.state(""))
            .or_else(|| icon.states.first().map(|(_, sprite)| sprite))?;
        let frame = sprite.at(dir_index(dir), 0);
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new();
        hash.update(b"inline PNG");
        hash.update(sprite.w.to_le_bytes());
        hash.update(sprite.h.to_le_bytes());
        hash.update(frame_digest(frame));
        let key: FrameDigest = hash.finalize().into();
        let slot = render_slot(&key);
        if let Some(path) = cached_render(slot, &key, &self.rsc_root) {
            return Some(path);
        }
        let png = lodepng::encode32(frame.as_slice(), sprite.w as usize, sprite.h as usize).ok()?;
        let digest = crate::natives::hash("md5", &png)?;
        let path = format!("{GENERATED_DIR}/icon-{digest}.png");
        let destination = self.rsc_root.join(&path);
        if !destination.is_file() {
            use std::io::Write;
            let dir = destination.parent()?;
            std::fs::create_dir_all(dir).ok()?;
            let mut file = tempfile::NamedTempFile::new_in(dir).ok()?;
            file.write_all(&png).ok()?;
            if let Err(error) = file.persist_noclobber(&destination) {
                if error.error.kind() != std::io::ErrorKind::AlreadyExists { return None; }
            }
        }
        RENDERS.with_borrow_mut(|renders| renders[slot] = Some((key, path.clone())));
        Some(path)
    }

    pub(crate) fn inline_icon_appearance(&self, value: &Value) -> Option<(String, i32)> {
        use crate::interp::{sym, tflags};
        match value {
            Value::Icon(_) | Value::Resource(_) => Some((String::new(), 2)),
            Value::Ref(_) if self.is_icon_obj(value).is_some() => Some((String::new(), 2)),
            Value::Ref(id) => {
                let object = self.obj(*id)?;
                if !object.kind.is_atom() && !self.has_type_flag(object.ty, tflags::IMAGE) {
                    return None;
                }
                let state = match object.vars.get_sym(sym::ICON_STATE) {
                    Some(Value::Text(text)) => text.as_str().to_owned(),
                    _ => String::new(),
                };
                let dir = object.vars.get_sym(sym::DIR).and_then(Value::as_num).unwrap_or(2.0) as i32;
                Some((state, dir))
            }
            _ => None,
        }
    }

    /// `icon(file_or_icon, icon_state, dir, frame, moving)` into the new /icon `id`.
    pub fn icon_init(&mut self, id: ObjId, args: &[Value]) -> RtResult<()> {
        // A blank `new /icon` is 0x0, and stays so in Width()/Height() (BYOND).
        let input = args.first().and_then(|v| self.icon_src_of(v));
        let unresolved_size = input.is_none()
            || args
                .first()
                .and_then(|v| match v {
                    Value::Icon(id) | Value::Ref(id) => self.ext.icons.get(id),
                    _ => None,
                })
                .is_some_and(|i| i.unresolved_size);
        let mut src = input.unwrap_or_else(|| {
            let (w, h) = self.world_icon_size();
            IconSrc::Data(Rc::new(Icon {
                w: w.into(),
                h: h.into(),
                states: Vec::new(),
            }))
        });
        let state = match a(args, 1) {
            Value::Text(t) => Some(t.flat().to_string()),
            _ => None,
        };
        let dir = match a(args, 2) {
            Value::Num(d) if d > 0.0 => Some(dir_index(d as i32)),
            _ => None,
        };
        let frame = match a(args, 3) {
            Value::Num(f) => icon_frame(f),
            _ => None,
        };
        let moving = args
            .get(4)
            .filter(|v| !matches!(v, Value::Null))
            .map(Value::truthy);
        if state.is_some() || dir.is_some() || frame.is_some() || moving.is_some() {
            src = match src {
                IconSrc::Lazy {
                    file,
                    state: None,
                    dir: None,
                    frame: None,
                } if moving.is_none() => IconSrc::Lazy {
                    file,
                    state,
                    dir,
                    frame,
                },
                other => {
                    let icon = self.materialize(&other);
                    IconSrc::Data(Rc::new(icon.select(state.as_deref(), dir, frame, moving)))
                }
            };
        }
        // Keep the plain vars too: older code reads the file and state from them.
        let (file, st) = match &src {
            IconSrc::Lazy { file, state, .. } => (Value::Resource(file.clone()), state.clone()),
            IconSrc::Data(_) => (Value::Null, None),
        };
        if let Some(o) = self.obj_mut(id) {
            o.vars.insert_sym(crate::interp::sym::ICON, file);
            o.vars.insert_sym(crate::interp::sym::ICON_STATE, st.map(|s| Value::str(&s)).unwrap_or(Value::Null));
        }
        self.remove_icon_obj(id);
        if let IconSrc::Lazy { file: ResourceFile::Filesystem(file), .. } = &src {
            self.ext.icon_file_refs.entry(file.to_string()).or_default().insert(id);
        }
        self.ext.icons.insert(
            id,
            IconObj {
                src,
                rendered: None,
                unresolved_size,
            },
        );
        Ok(())
    }

    fn materialize(&self, src: &IconSrc) -> Rc<Icon> {
        match src {
            IconSrc::Data(i) => i.clone(),
            IconSrc::Lazy { file, state, dir, frame } => self.with_icon_file(file, |entry, read, bytes| {
                let decoded = entry.decoded(read, bytes)?;
                let icon = &decoded.icon;
                if dir.is_none() && frame.is_none() {
                    let Some(name) = state.as_deref() else { return Ok(icon.clone()) };
                    let mut selections = decoded.selections.borrow_mut();
                    if let Some(hit) = selections.get(name) { return Ok(hit.clone()); }
                    if icon.state(name).is_none() { return Ok(icon.clone()); }
                    let selection = Rc::new(icon.select(Some(name), None, None, None));
                    selections.insert(name.to_owned(), selection.clone());
                    return Ok(selection);
                }
                Ok(Rc::new(icon.select(state.as_deref(), *dir, *frame, None)))
            }).unwrap_or_else(|_| Rc::new(Icon { w: 32, h: 32, states: Vec::new() })),
        }
    }

    /// Return cached `(width, height)` for an `icon` var value without decoding pixel data.
    pub(crate) fn icon_val_size_fast(&self, icon_val: &Value) -> Option<(u32, u32)> {
        match icon_val {
            Value::Null => None,
            Value::Resource(file) => self.icon_file_size_fast(file),
            Value::Icon(id) => self.icon_obj_size_fast(*id),
            Value::Ref(id) => {
                if self.ext.icons.contains_key(id) {
                    return self.icon_obj_size_fast(*id);
                }
                let inner = self.obj(*id)?.vars.get_sym(crate::interp::sym::ICON)?;
                match inner {
                    Value::Resource(file) => self.icon_file_size_fast(file),
                    Value::Icon(inner_id) => self.icon_obj_size_fast(*inner_id),
                    _ => None,
                }
            }
            Value::Text(t) => {
                let s = t.as_str();
                if !s.ends_with(".dmi") && !s.ends_with(".png") {
                    return None;
                }
                let rf = if s.contains('\\') {
                    ResourceFile::Filesystem(s.replace('\\', "/").into())
                } else {
                    ResourceFile::Filesystem(s.into())
                };
                self.icon_file_size_fast(&rf)
            }
            _ => None,
        }
    }

    fn icon_obj_size_fast(&self, id: ObjId) -> Option<(u32, u32)> {
        let icon = self.ext.icons.get(&id)?;
        if icon.unresolved_size {
            return None;
        }
        match &icon.src {
            IconSrc::Data(data) => Some((data.w, data.h)),
            IconSrc::Lazy { file, .. } => self.icon_file_size_fast(file),
        }
    }

    pub(crate) fn icon_file_size_fast(&self, file: &ResourceFile) -> Option<(u32, u32)> {
        let overlay = crate::standby::overlay_active();
        if !overlay {
            let epoch = icon_cache_epoch();
            if self.ext.icon_size_cache_epoch.get() != epoch {
                self.ext.icon_size_cache.borrow_mut().clear();
                self.ext.icon_size_cache_epoch.set(epoch);
            }
            if let Some(&cached) = self.ext.icon_size_cache.borrow().get(file) {
                return cached;
            }
        }
        let size = self.probe_icon_file_size(file);
        if !overlay {
            self.ext.icon_size_cache.borrow_mut().insert(file.clone(), size);
        }
        size
    }

    fn probe_icon_file_size(&self, file: &ResourceFile) -> Option<(u32, u32)> {
        let normalized_owned;
        let normalized = if file.contains('\\') {
            normalized_owned = file.normalized();
            &normalized_owned
        } else {
            file
        };
        let load_size = |rf: &ResourceFile| -> std::io::Result<(u32, u32)> {
            match rf {
                ResourceFile::Cached(_) => with_file_fast(
                    &self.ext.cached_icon_files,
                    rf,
                    false,
                    || self.read_resource_limited(rf, dm::dmi::MAX_PNG_BYTES),
                    |entry, _, _| Ok(entry.size()),
                ),
                ResourceFile::Filesystem(_) => FILES.with(|files| {
                    with_file_fast(
                        files,
                        rf,
                        true,
                        || dm::dmi::read_png(resolve_icon_disk_path(rf.as_ref())?.as_ref()),
                        |entry, _, _| Ok(entry.size()),
                    )
                }),
            }
        };
        if let Ok(size) = load_size(normalized) {
            return Some(size);
        }
        let skip_disk = matches!(normalized, ResourceFile::Cached(_)) && self.compiled_resources.is_some();
        if !skip_disk && !self.rsc_root.as_os_str().is_empty() {
            let rel = Path::new(normalized.as_ref());
            if !rel.is_absolute() {
                let rooted = ResourceFile::Filesystem(
                    self.rsc_root.join(rel).to_string_lossy().into_owned().into(),
                );
                if let Ok(size) = load_size(&rooted) {
                    return Some(size);
                }
            }
        }
        None
    }

    pub(crate) fn can_decode_icon_file(&self, file: &ResourceFile) -> bool {
        self.decoded_icon_file_fast(file).is_some()
    }

    fn decoded_icon_file_fast(&self, file: &ResourceFile) -> Option<Rc<DecodedFile>> {
        let normalized_owned;
        let normalized = if file.contains('\\') {
            normalized_owned = file.normalized();
            &normalized_owned
        } else {
            file
        };
        let load = |rf: &ResourceFile| -> std::io::Result<Rc<DecodedFile>> {
            match rf {
                ResourceFile::Cached(_) => with_file_fast(
                    &self.ext.cached_icon_files,
                    rf,
                    false,
                    || self.read_resource_limited(rf, dm::dmi::MAX_PNG_BYTES),
                    |entry, read, bytes| entry.decoded(read, bytes),
                ),
                ResourceFile::Filesystem(_) => FILES.with(|files| {
                    with_file_fast(
                        files,
                        rf,
                        true,
                        || dm::dmi::read_png(resolve_icon_disk_path(rf.as_ref())?.as_ref()),
                        |entry, read, bytes| entry.decoded(read, bytes),
                    )
                }),
            }
        };
        if let Ok(decoded) = load(normalized) {
            return Some(decoded);
        }
        let skip_disk = matches!(normalized, ResourceFile::Cached(_)) && self.compiled_resources.is_some();
        if !skip_disk && !self.rsc_root.as_os_str().is_empty() {
            let rel = Path::new(normalized.as_ref());
            if !rel.is_absolute() {
                let rooted = ResourceFile::Filesystem(
                    self.rsc_root.join(rel).to_string_lossy().into_owned().into(),
                );
                if let Ok(decoded) = load(&rooted) {
                    return Some(decoded);
                }
            }
        }
        None
    }

    fn sprite_alpha_mask(sp: &Sprite, dir: i32, frame: usize) -> Option<Rc<AlphaMask>> {
        if sp.dirs == 0 || sp.frames == 0 || sp.images.is_empty() {
            return None;
        }
        let d_idx = dir_index(dir);
        let d = if d_idx < sp.dirs { d_idx } else { 0 };
        let f = frame.saturating_sub(1);
        if f >= sp.frames {
            return None;
        }
        frame_alpha_mask(&sp.images[f * sp.dirs + d], sp.w, sp.h)
    }

    fn lazy_alpha_mask(
        &self,
        file: &ResourceFile,
        lazy: (Option<&str>, Option<usize>, Option<usize>),
        state: &str,
        dir: i32,
        frame: usize,
    ) -> Option<Rc<AlphaMask>> {
        let (lazy_state, lazy_dir, lazy_frame) = lazy;
        let decoded = self.decoded_icon_file_fast(file)?;
        if lazy_state.is_none() && lazy_dir.is_none() && lazy_frame.is_none() {
            let sp = decoded.state(state)?;
            return Self::sprite_alpha_mask(sp, dir, frame);
        }
        // Preserve exact `Icon::select` semantics for lazy `/icon` selections.
        let sp = match lazy_state {
            Some(ls) => match decoded.state(ls) {
                Some(sp) => {
                    if !state.is_empty() {
                        return None;
                    }
                    sp
                }
                None => {
                    // Missing state selector leaves the source icon intact.
                    return Self::sprite_alpha_mask(decoded.state(state)?, dir, frame);
                }
            },
            None => decoded.state(state)?,
        };
        if sp.dirs == 0 || sp.frames == 0 || sp.images.is_empty() {
            return None;
        }
        let d = match lazy_dir {
            Some(ld) => {
                if ld >= sp.dirs { return None; }
                ld
            }
            None => {
                let d_idx = dir_index(dir);
                if d_idx < sp.dirs { d_idx } else { 0 }
            }
        };
        let f = match lazy_frame {
            Some(lf) => {
                if lf >= sp.frames || frame.saturating_sub(1) > 0 {
                    return None;
                }
                lf
            }
            None => {
                let f = frame.saturating_sub(1);
                if f >= sp.frames { return None; }
                f
            }
        };
        frame_alpha_mask(&sp.images[f * sp.dirs + d], sp.w, sp.h)
    }

    /// Resolve a cached 1-bit `AlphaMask` for `(icon_val, state, dir, frame)` (1-based `frame`),
    /// falling back to `dir = 0` (SOUTH) when `dir_index(dir) >= sp.dirs`, with zero disk
    /// syscalls on repeated queries of cached files.
    pub(crate) fn alpha_mask_for(
        &self,
        icon_val: &Value,
        state: &str,
        dir: i32,
        frame: usize,
    ) -> Option<Rc<AlphaMask>> {
        match icon_val {
            Value::Resource(file) => self.lazy_alpha_mask(file, (None, None, None), state, dir, frame),
            Value::Icon(id) => match &self.ext.icons.get(id)?.src {
                IconSrc::Data(icon) => Self::sprite_alpha_mask(icon.state(state)?, dir, frame),
                IconSrc::Lazy { file, state: ls, dir: ld, frame: lf } => {
                    self.lazy_alpha_mask(file, (ls.as_deref(), *ld, *lf), state, dir, frame)
                }
            },
            Value::Text(t) => {
                let s = t.as_str();
                if !s.ends_with(".dmi") && !s.ends_with(".png") {
                    return None;
                }
                let normalized = if s.contains('\\') {
                    ResourceFile::Filesystem(s.replace('\\', "/").into())
                } else {
                    ResourceFile::Filesystem(s.into())
                };
                self.lazy_alpha_mask(&normalized, (None, None, None), state, dir, frame)
            }
            Value::Ref(id) => {
                if self.is_icon_obj(icon_val).is_some() {
                    return match &self.ext.icons.get(id)?.src {
                        IconSrc::Data(icon) => Self::sprite_alpha_mask(icon.state(state)?, dir, frame),
                        IconSrc::Lazy { file, state: ls, dir: ld, frame: lf } => {
                            self.lazy_alpha_mask(file, (ls.as_deref(), *ld, *lf), state, dir, frame)
                        }
                    };
                }
                let icon = self.obj(*id)?.vars.get_sym(crate::interp::sym::ICON)?;
                if matches!(icon, Value::Ref(_)) && self.is_icon_obj(icon).is_none() {
                    return None;
                }
                self.alpha_mask_for(icon, state, dir, frame)
            }
            _ => None,
        }
    }

    fn with_icon_file<T>(&self, file: &ResourceFile, run: impl FnOnce(
        &LoadedFile, &dyn Fn() -> std::io::Result<Vec<u8>>, Option<&[u8]>
    ) -> std::io::Result<T>) -> std::io::Result<T> {
        match file {
            ResourceFile::Cached(_) => with_file(&self.ext.cached_icon_files, file, false, || self.read_resource_limited(file, dm::dmi::MAX_PNG_BYTES), run),
            ResourceFile::Filesystem(rel) => {
                let disk_path = self.resolve_prompt_fs_path(rel.as_ref());
                let disk_key = disk_path.to_string_lossy();
                FILES.with(|files| with_file(files, disk_key.as_ref(), true,
                    || dm::dmi::read_png(resolve_icon_disk_path(disk_key.as_ref())?.as_ref()), run))
            }
        }
    }

    fn source_names(&self, src: &IconSrc) -> Vec<String> {
        match src {
            IconSrc::Data(i) => i.names().cloned().collect(),
            IconSrc::Lazy { file, state, dir, frame } => self.with_icon_file(file,
                |entry, _, _| Ok(entry.names(state.as_deref(), *dir, *frame))).unwrap_or_default(),
        }
    }

    /// Whether `file` is a readable DMI whose state table contains `state`.
    /// Returns `None` when the file is unavailable or has no DMI state metadata
    /// (such as a plain PNG or a synthetic test resource path).
    pub(crate) fn dmi_has_state(&self, file: &ResourceFile, state: &str) -> Option<bool> {
        let check = |entry: &LoadedFile| -> std::io::Result<Option<bool>> {
            if entry.generated.as_ref().is_some_and(|g| g.delays.is_empty()) {
                return Ok(Some(false));
            }
            if entry.meta.states.is_empty() {
                return Ok(None);
            }
            let found = entry.meta.states.iter().any(|s| s.name == state);
            Ok(Some(found))
        };
        let normalized = file.normalized();
        if let Ok(result) = self.with_icon_file(&normalized, |entry, _, _| check(entry)) {
            return result;
        }
        let rel = Path::new(normalized.as_ref());
        if !rel.is_absolute() && !self.rsc_root.as_os_str().is_empty() {
            let rooted = ResourceFile::Filesystem(self.rsc_root.join(rel).to_string_lossy().into_owned().into());
            if let Ok(result) = self.with_icon_file(&rooted, |entry, _, _| check(entry)) {
                return result;
            }
        }
        None
    }

    /// Snapshot lazy icon objects before their backing file is overwritten or deleted.
    pub fn snapshot_file_icons(&mut self, file: &str) {
        let ids = self.ext.icon_file_refs.remove(file).unwrap_or_default();
        for id in ids {
            let src = match self.ext.icons.get(&id) {
                Some(IconObj { src: src @ IconSrc::Lazy { file: path, .. }, .. }) if path.as_ref() == file => src.clone(),
                _ => continue,
            };
            let icon = self.materialize(&src);
            if let Some(object) = self.ext.icons.get_mut(&id) {
                object.src = IconSrc::Data(icon);
                object.rendered = None;
            }
        }
    }

    /// Remove an icon object and prune its reverse file-ref entry so deleted
    /// lazy icons cannot leak ObjIds into `vm.ext.icon_file_refs`.
    pub(crate) fn remove_icon_obj(&mut self, id: ObjId) {
        if let Some(icon_obj) = self.ext.icons.remove(&id) {
            if let IconSrc::Lazy { file: ResourceFile::Filesystem(file), .. } = icon_obj.src {
                self.prune_icon_file_ref(file.as_ref(), id);
            }
        }
    }

    fn prune_icon_file_ref(&mut self, file: &str, id: ObjId) {
        if let Some(ids) = self.ext.icon_file_refs.get_mut(file) {
            ids.remove(&id);
            if ids.is_empty() {
                self.ext.icon_file_refs.remove(file);
            }
        }
    }

    /// The icon's pixels, loaded if needed; marks it changed.
    fn icon_mut(&mut self, id: ObjId) -> &mut Icon {
        if !self.ext.icons.contains_key(&id) {
            self.ext.icons.insert(
                id,
                IconObj {
                    src: IconSrc::Data(Rc::new(Icon {
                        w: 32,
                        h: 32,
                        states: Vec::new(),
                    })),
                    rendered: None,
                    unresolved_size: false,
                },
            );
        }
        if let Some(IconObj { src: src @ IconSrc::Lazy { .. }, .. }) = self.ext.icons.get(&id) {
            let lazy_file = match src {
                IconSrc::Lazy { file: ResourceFile::Filesystem(file), .. } => Some(file.clone()),
                _ => None,
            };
            let icon = self.materialize(src);
            self.ext.icons.get_mut(&id).unwrap().src = IconSrc::Data(icon);
            if let Some(file) = lazy_file {
                self.prune_icon_file_ref(file.as_ref(), id);
            }
        }
        let o = self.ext.icons.get_mut(&id).unwrap();
        o.rendered = None;
        match &mut o.src {
            IconSrc::Data(i) => Rc::make_mut(i),
            IconSrc::Lazy { .. } => unreachable!(),
        }
    }

    fn icon_ref(&self, id: ObjId) -> Rc<Icon> {
        match self.ext.icons.get(&id) {
            Some(o) => self.materialize(&o.src),
            None => Rc::new(Icon { w: 32, h: 32, states: Vec::new() }),
        }
    }

    /// A file resource showing this /icon: the original file when untouched,
    /// otherwise a generated DMI named by its content.
    pub fn icon_resource(&mut self, id: ObjId) -> Value {
        let file = self.render_icon_resource(id);
        if let Some(icon) = self.ext.icons.get_mut(&id) {
            icon.unresolved_size = false;
        }
        file
    }

    fn render_icon_resource(&mut self, id: ObjId) -> Value {
        let Some(o) = self.ext.icons.get(&id) else {
            return self.obj(id).and_then(|o| o.vars.get_sym(crate::interp::sym::ICON)).cloned().unwrap_or(Value::Null);
        };
        if let Some(r) = &o.rendered {
            return r.clone();
        }
        if let Some(file) = o.ready_resource() { return Value::Resource(file.clone()); }
        let icon = self.materialize(&o.src);
        let key = icon.render_key();
        let has_private_delay = icon.single_frame_delays().next().is_some();
        let slot = render_slot(&key);
        let cached = cached_render(slot, &key, Path::new(""));
        let (path, encoded) = if let Some(path) = cached {
            (path, None)
        } else {
            let Ok(png) = encode_dmi(&icon) else {
                self.ext.icons.get_mut(&id).unwrap().rendered = Some(Value::Null);
                return Value::Null;
            };
            let path = rendered_path(&png, has_private_delay.then_some(&key));
            if !Path::new(&path).exists() {
                if self.standby_mode && crate::standby::overlay_active() {
                    if let Some(staged) = crate::standby::overlay_write_path(Path::new(&path)) {
                        let _ = std::fs::write(&staged, &png);
                    }
                } else {
                    let _ = std::fs::create_dir_all(GENERATED_DIR);
                    let _ = std::fs::write(&path, &png);
                }
            }
            RENDERS.with_borrow_mut(|renders| renders[slot] = Some((key, path.clone())));
            (path, Some(png))
        };
        if has_private_delay || icon.states.is_empty() {
            // An object icon is a live generated resource. Loading an explicitly
            // exported copy from the filesystem still reads just its DMI fields.
            let mut files = self.ext.cached_icon_files.borrow_mut();
            if let std::collections::hash_map::Entry::Vacant(slot) = files.entry(path.clone()) {
                if let Some(png) = encoded.or_else(|| encode_dmi(&icon).ok()) {
                    if let Ok(meta) = read_layout(&png) {
                        slot.insert(LoadedFile { meta, stamp: None, checked_at: Cell::new(None), slot: Cell::default(), generated: Some(GeneratedSource {
                            png, size: (icon.w, icon.h), delays: icon.states.iter().map(|(_, s)| s.delays.clone()).collect(),
                        }) });
                    }
                }
            }
        }
        let r = Value::cached_resource(path);
        let object = self.ext.icons.get_mut(&id).unwrap();
        object.rendered = Some(r.clone());
        r
    }

    /// What an `icon` var stores for this value: /icon objects become files,
    /// as BYOND turns them into cache resources on assignment.
    pub fn icon_var_value(&mut self, v: Value) -> Value {
        if let Value::Resource(path) = &v {
            return Value::Resource(path.normalized());
        }
        if let Value::Icon(id) = v {
            return self.render_icon_resource(id);
        }
        match self.is_icon_obj(&v) {
            Some(id) => self.render_icon_resource(id),
            None => v,
        }
    }

    /// Icon arithmetic creates a new image; a resource operand yields a
    /// primitive icon value, while an /icon operand yields an /icon datum.
    pub fn icon_arithmetic(&mut self, left: &Value, right: &Value, op: dm::ast::BinaryOp) -> Option<RtResult<Value>> {
        if !matches!(left, Value::Resource(_) | Value::Icon(_)) && self.is_icon_obj(left).is_none() {
            return None;
        }
        Some((|| {
            let ty = self.find_type("/icon").ok_or_else(|| crate::interp::RtError { msg: "no builtin type /icon".into(), ..Default::default() })?;
            let id = self.instantiate(ty)?;
            self.icon_init(id, &[left.clone()])?;
            self.icon_arithmetic_in_place(id, right, op)?;
            if matches!(left, Value::Ref(_)) {
                Ok(Value::Ref(id))
            } else {
                // Primitive Value::Icon values from resource arithmetic are not `/icon` datums.
                self.objs.unmark_datum(id);
                Ok(Value::Icon(id))
            }
        })())
    }

    pub fn icon_arithmetic_in_place(&mut self, id: ObjId, right: &Value, op: dm::ast::BinaryOp) -> RtResult<()> {
        let multiply = op == dm::ast::BinaryOp::Mul;
        if let Value::Num(factor) = right {
            if multiply {
                self.icon_mut(id)
                    .for_each(|s| s.set_intensity([*factor; 3]));
                return Ok(());
            }
        }
        let valid = match right {
            Value::Text(t) => parse_color(&t.flat()).is_some(),
            Value::Resource(_) | Value::Icon(_) => true,
            _ => self.is_icon_obj(right).is_some(),
        };
        if !valid { return crate::interp::err("invalid icon arithmetic operand"); }
        self.icon_method(id, "Blend", &[right.clone(), Value::Num(if multiply { 2.0 } else { 0.0 })])?;
        Ok(())
    }

    pub fn icon_state_names(&mut self, v: &Value) -> Option<Vec<String>> {
        let src = self.icon_src_of(v)?;
        Some(self.source_names(&src))
    }

    /// Methods of /icon.
    pub fn icon_method(&mut self, id: ObjId, name: &str, args: &[Value]) -> RtResult<Value> {
        Ok(match name {
            "New" => {
                self.icon_init(id, args)?;
                Value::Null
            }
            "IconStates" => {
                let names = self.ext.icons.get(&id).map(|i| self.source_names(&i.src)).unwrap_or_default();
                Value::list(names.iter().map(|n| Value::str(n)).collect())
            }
            "Width" | "Height" if self.ext.icons.get(&id).is_some_and(|i| i.unresolved_size) => {
                Value::Num(0.0)
            }
            "Width" | "Height" => {
                let size = match self.ext.icons.get(&id).map(|obj| &obj.src) {
                    Some(IconSrc::Data(icon)) => (icon.w, icon.h),
                    Some(IconSrc::Lazy { file, .. }) => self.with_icon_file(file, |entry, _, _| Ok(entry.size())).unwrap_or((32, 32)),
                    None => (32, 32),
                };
                Value::Num(if name == "Width" { size.0 } else { size.1 } as f32)
            }
            "Blend" => {
                let other = a(args, 0);
                let mode = Blend::from_num(n(args, 1, 0.0));
                let (x, y) = (n(args, 2, 1.0) as i32, n(args, 3, 1.0) as i32);
                if let Value::Text(t) = &other {
                    if let Some(c) = parse_color(&t.flat()) {
                        let op = PixelOp::Tint(mode, [c.r, c.g, c.b, c.a]);
                        self.icon_mut(id).for_each(|s| {
                            for frame in &mut s.images {
                                transform_frame(frame, s.w, op, None, |frame| {
                                    for pixel in writable_pixels(frame) {
                                        *pixel = blend_color(*pixel, c, mode);
                                    }
                                });
                            }
                        });
                        return Ok(Value::Null);
                    }
                }
                let Some(src) = self.icon_src_of(&other) else { return Ok(Value::Null) };
                let o = self.materialize(&src);
                let me = self.icon_mut(id);
                me.blend_icon(&o, mode, x, y);
                Value::Null
            }
            "Scale" => {
                let raw_w = n(args, 0, 0.0) as i32;
                let raw_h = n(args, 1, 0.0) as i32;
                if !(1..=MAX_SIDE).contains(&raw_w) || !(1..=MAX_SIDE).contains(&raw_h) {
                    return self.bad_icon_operation(id, name);
                }
                let (w, h) = (raw_w as u32, raw_h as u32);
                let me = self.icon_mut(id);
                me.for_each(|s| s.scale(w, h));
                me.w = w;
                me.h = h;
                Value::Null
            }
            "Crop" => {
                let ((x, w), (y, h)) = (crop_side(n(args, 0, 0.0), n(args, 2, 0.0)), crop_side(n(args, 1, 0.0), n(args, 3, 0.0)));
                if w > MAX_SIDE || h > MAX_SIDE {
                    return self.bad_icon_operation(id, name);
                }
                let me = self.icon_mut(id);
                me.for_each(|s| s.crop(x, y, x + w - 1, y + h - 1));
                (me.w, me.h) = (w as u32, h as u32);
                Value::Null
            }
            "Shift" => {
                let (dir, off, wrap) = (n(args, 0, 2.0) as i32, n(args, 1, 0.0) as i32, a(args, 2).truthy());
                self.icon_mut(id).for_each(|s| s.shift(dir, off, wrap));
                Value::Null
            }
            "Turn" => {
                let angle = n(args, 0, 0.0);
                self.icon_mut(id).for_each(|s| s.turn(angle));
                Value::Null
            }
            "Flip" => {
                let dir = n(args, 0, 4.0) as i32;
                self.icon_mut(id).for_each(|s| s.flip(dir));
                Value::Null
            }
            "ChangeOpacity" => {
                let f = n(args, 0, 1.0);
                self.icon_mut(id).for_each(|s| {
                    s.map_pixels(|p| {
                        RGBA::new(p.r, p.g, p.b, (f64::from(p.a) * f64::from(f)).round() as u8)
                    })
                });
                Value::Null
            }
            "SetIntensity" => {
                let r = n(args, 0, 0.0);
                let (g, b) = (n(args, 1, r), n(args, 2, r));
                self.icon_mut(id).for_each(|s| s.set_intensity([r, g, b]));
                Value::Null
            }
            "SwapColor" => {
                let from = if matches!(a(args, 0), Value::Null) {
                    Some(CLEAR)
                } else {
                    parse_color(&self.flat(&a(args, 0)))
                };
                let to = match a(args, 1) {
                    Value::Null => Some(CLEAR),
                    v => parse_color(&self.flat(&v)),
                };
                let from_alpha = matches!(a(args, 0), Value::Null)
                    || matches!(&a(args, 0), Value::Text(t) if matches!(t.flat().len(), 5 | 9));
                if let (Some(f), Some(t)) = (from, to) {
                    self.icon_mut(id)
                        .for_each(|s| s.map_pixels(|p| swap_color(p, f, t, from_alpha)));
                }
                Value::Null
            }
            "MapColors" => {
                let m = self.color_matrix_args(args);
                self.icon_mut(id).for_each(|s| s.map_pixels(|p| apply_matrix(p, &m)));
                Value::Null
            }
            "DrawBox" => {
                let c = match a(args, 0) {
                    Value::Null => CLEAR,
                    v => parse_color(&self.flat(&v)).unwrap_or(CLEAR),
                };
                let (x1, y1) = (n(args, 1, 0.0) as i32, n(args, 2, 0.0) as i32);
                let (x2, y2) = (n(args, 3, x1 as f32) as i32, n(args, 4, y1 as f32) as i32);
                let (lx, hx, ly, hy) = (x1.min(x2), x1.max(x2), y1.min(y2), y1.max(y2));
                self.icon_mut(id).for_each(|s| {
                    let (w, h) = (s.w as i32, s.h as i32);
                    for img in &mut s.images {
                        let img = writable_pixels(img);
                        for by in ly.max(1)..=hy.min(h) {
                            for bx in lx.max(1)..=hx.min(w) {
                                img[((h - by) * w + bx - 1) as usize] = c;
                            }
                        }
                    }
                });
                Value::Null
            }
            "GetPixel" => {
                let (x, y) = (n(args, 0, 1.0) as i32, n(args, 1, 1.0) as i32);
                let state = match a(args, 2) {
                    Value::Text(t) => Some(t.flat().to_string()),
                    _ => None,
                };
                let facing = n(args, 3, 2.0) as i32;
                if facing > 0 && !matches!(facing, 1 | 2 | 4 | 5 | 6 | 8 | 9 | 10) {
                    return Ok(Value::Null);
                }
                let dir = dir_index(facing);
                let frame = (n(args, 4, 1.0).max(1.0) as usize) - 1;
                let icon = self.icon_ref(id);
                let sp = match &state {
                    Some(s) => icon.state(s),
                    None => icon.state("").or(icon.states.first().map(|(_, s)| s)),
                };
                match sp {
                    Some(sp) if dir < sp.dirs && frame < sp.frames && x >= 1 && y >= 1 && x <= sp.w as i32 && y <= sp.h as i32 => {
                        let p = sp.images[frame * sp.dirs + dir][((sp.h as i32 - y) * sp.w as i32 + x - 1) as usize];
                        if p.a == 0 {
                            Value::Null
                        } else {
                            Value::str(&color_text(p))
                        }
                    }
                    _ => Value::Null,
                }
            }
            "Insert" => {
                let Some(src) = self.icon_src_of(&a(args, 0)) else { return Ok(Value::Null) };
                let new = self.materialize(&src);
                let name = match a(args, 1) {
                    Value::Text(t) => t.flat().to_string(),
                    _ => String::new(),
                };
                let dir = n(args, 2, 0.0) as i32;
                let frame = icon_frame(n(args, 3, 0.0));
                let has_states = {
                    let me = self.icon_mut(id);
                    me.insert(
                        &new,
                        &name,
                        (dir > 0).then(|| dir_index(dir)),
                        frame,
                        a(args, 4).truthy(),
                        n(args, 5, 0.0),
                    );
                    !me.states.is_empty()
                };
                if has_states {
                    if let Some(icon) = self.ext.icons.get_mut(&id) {
                        icon.unresolved_size = false;
                    }
                }
                Value::Null
            }
            other => return err(format!("undefined proc or verb /icon/{other}().\n")),
        })
    }

    /// BYOND reports this inside the icon proc, so its caller goes on.
    fn bad_icon_operation(&mut self, id: ObjId, name: &str) -> RtResult<Value> {
        let Some(ty) = self.obj(id).map(|o| o.ty) else { return Ok(Value::Null) };
        let src = Value::Ref(id);
        let mut e = err::<Value>("bad icon operation").unwrap_err();
        let callers = self
            .call_stack
            .iter()
            .rev()
            .take(39)
            .map(|(t, n)| stack_frame(self.type_path(*t), &self.proc_shown_name(*t, n)));
        e.trace = std::iter::once(stack_frame(self.type_path(ty), name)).chain(callers).collect();
        e.origin = self.error_origin(ty, name, &src, &Value::Null);
        e.origin[0] = format!("proc name: {name} (/icon/proc/{name})");
        if self.in_try() {
            return Err(e);
        }
        self.runtime_error(&e, ty, name, &src, &Value::Null);
        Ok(Value::Null)
    }

    /// MapColors() arguments as a 5x4 matrix (rows: r, g, b, a inputs, constant).
    fn color_matrix_args(&self, args: &[Value]) -> ColorMatrix {
        let mut m: ColorMatrix = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0], [0.0; 4]];
        let nums: Vec<f32> = args.iter().filter_map(|v| if let Value::Num(x) = v { Some(*x) } else { None }).collect();
        if nums.len() == args.len() && !args.is_empty() {
            match nums.len() {
                9 | 12 => {
                    for r in 0..3 {
                        for c in 0..3 {
                            m[r][c] = nums[r * 3 + c];
                        }
                    }
                    if nums.len() == 12 {
                        m[4] = [nums[9], nums[10], nums[11], 0.0];
                    }
                }
                16 | 20 => {
                    for r in 0..4 {
                        for c in 0..4 {
                            m[r][c] = nums[r * 4 + c];
                        }
                    }
                    if nums.len() == 20 {
                        m[4] = [nums[16], nums[17], nums[18], nums[19]];
                    }
                }
                _ => {}
            }
            return m;
        }
        // Color strings: rows r, g, b (+ a) (+ constant).
        let cols: Vec<(RGBA, bool)> = args
            .iter()
            .map(|v| {
                let t = self.flat(v).to_string();
                (parse_color(&t).unwrap_or(CLEAR), t.len() == 9 || t.len() == 5)
            })
            .collect();
        let row = |c: RGBA, alpha: bool| [c.r as f32 / 255.0, c.g as f32 / 255.0, c.b as f32 / 255.0, if alpha { c.a as f32 / 255.0 } else { 0.0 }];
        let has_alpha = cols.iter().any(|(_, a)| *a);
        if has_alpha && cols.len() >= 4 {
            for r in 0..4 {
                m[r] = row(cols[r].0, true);
            }
            if let Some((c, _)) = cols.get(4) {
                m[4] = row(*c, true);
            }
        } else if cols.len() >= 3 {
            for r in 0..3 {
                m[r] = row(cols[r].0, false);
            }
            if let Some((c, _)) = cols.get(3) {
                m[4] = row(*c, false);
            }
        }
        m
    }
}

/// The longest side `Scale` and `Crop` can make.
const MAX_SIDE: i32 = 4096;

/// Where a cropped side starts and how long it is. BYOND keeps 16 bits of a start that is out of range.
fn crop_side(from: f32, to: f32) -> (i32, i32) {
    let whole = |n: f32| if (-2147483648.0..2147483648.0).contains(&n) { n as i32 } else { i32::MIN };
    let (from, to) = (whole(from), whole(to));
    let (low, high) = (from.min(to), from.max(to));
    let len = high.wrapping_sub(low).wrapping_add(1);
    if len > 0 { (low, len) } else { (i32::from(low as i16), (len & 0xFFFF).max(1)) }
}

#[cfg(test)]
mod pixel_tests {
    use super::*;


    #[test]
    fn inline_icons_snapshot_selected_frames_in_both_vm_modes() {
        for bytecode in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let dme = root.path().join("icons.dme");
            std::fs::write(root.path().join("facings.dmi"),
                include_bytes!("../../tests/diff/icons/facings_square.dmi")).unwrap();
            std::fs::write(&dme, r#"
/var/global/datum_html
/var/global/atom_html
/var/global/image_html
/var/global/file_html
/var/global/scaled_html
/obj/test_icon
    icon = 'facings.dmi'
    icon_state = "facings"
    dir = NORTH
/proc/scale_icon(icon/source)
    source.Scale(1, 1)
    return "Say"
/world/New()
    var/icon/I = icon('facings.dmi', "facings", NORTH, 1)
    var/obj/test_icon/O = new
    var/image/P = image('facings.dmi', icon_state = "facings", dir = NORTH)
    datum_html = "\icon[I][scale_icon(I)]"
    atom_html = "\icon[O]Say"
    image_html = "\icon[P]Say"
    file_html = "\icon['facings.dmi']Say"
    scaled_html = "\icon[I]Say"
"#).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, root.path().into(), Default::default());
            vm.vm_enabled = bytecode;
            vm.resource_ref_string(&"facings.dmi".into());
            vm.boot(&[]).unwrap();
            let mut read = |name: &str| {
                let sym = vm.syms.get(name).unwrap();
                let value = vm.get_global_sym(sym).unwrap().unwrap();
                vm.flat(&value)
            };
            let html = read("datum_html");
            let path = |html: &str| {
                let path = html.split_once("src=\"/rsc/").unwrap().1.split_once('"').unwrap().0;
                let hash = path.strip_prefix("data/dmrun-rsc/icon-").unwrap().strip_suffix(".png").unwrap();
                assert_eq!(hash.len(), 32);
                assert!(hash.bytes().all(|byte| byte.is_ascii_hexdigit()));
                root.path().join(path)
            };
            assert!(html.starts_with(r#"<img class="icon dmrun-inline-icon" "#), "{html}");
            assert!(html.ends_with(r#" alt="">Say"#));
            assert_eq!(html, read("atom_html"));
            assert_eq!(html, read("image_html"));
            let north = lodepng::decode32_file(path(&html)).unwrap();
            let south = lodepng::decode32_file(path(&read("file_html"))).unwrap();
            let scaled = lodepng::decode32_file(path(&read("scaled_html"))).unwrap();
            assert_eq!((north.width, north.height), (south.width, south.height));
            assert_ne!(north.buffer, south.buffer);
            assert_eq!((scaled.width, scaled.height), (1, 1));
            assert_eq!(std::fs::read_dir(root.path().join(GENERATED_DIR)).unwrap().count(), 3);
        }
    }

    #[test]
    fn icon_loader_rejects_bad_atlas_dimensions_and_truncated_chunks() {
        let pixel = RGBA::new(0, 0, 0, 255);
        let png = lodepng::encode32(&[pixel], 1, 1).unwrap();
        for bytes in [&png[..8], &png[..32], &png[..png.len() - 1]] {
            assert!(read_layout(bytes).is_err());
        }
        let mut encoder = lodepng::Encoder::new();
        encoder.info_png_mut().add_text("Description",
            "# BEGIN DMI\nversion = 4.0\nwidth = 1\nheight = 1\nstate = \"\"\nframes = 2\n# END DMI\n").unwrap();
        let wrong = encoder.encode(&[pixel], 1, 1).unwrap();
        assert!(read_layout(&wrong).is_err());
    }

    #[test]
    fn file_pixels_evict_by_bytes_and_refresh_on_hits() {
        let root = tempfile::tempdir().unwrap();
        let files = RefCell::default();
        let limits = DECODED.with_borrow_mut(|cache| std::mem::replace(cache, FilePixels::new(32)));
        for name in ["a", "b", "c"] {
            crate::gags::write_test_icon(&root.path().join(name));
        }
        let fetch = |name: &str| {
            let path = root.path().join(name);
            with_file(&files, name, false, || std::fs::read(&path),
                |entry, read, bytes| entry.decoded(read, bytes)).unwrap()
        };
        let a = fetch("a");
        let b = Rc::downgrade(&fetch("b"));
        assert!(Rc::ptr_eq(&a, &fetch("a")));
        let _ = fetch("c");
        assert!(b.upgrade().is_none());
        assert_eq!(DECODED.with_borrow(|cache| cache.bytes), 32);
        let names = with_file(&files, "b", false, || panic!("metadata hit read the file"),
            |entry, _, _| Ok(entry.names(None, None, None))).unwrap();
        assert_eq!(names, ["white"]);
        DECODED.with_borrow_mut(|cache| cache.limit = 0);
        let oversized = Rc::downgrade(&fetch("b"));
        assert!(oversized.upgrade().is_none());
        drop(files);
        DECODED.with_borrow_mut(|cache| *cache = limits);
    }

    #[test]
    fn fractional_turn_rasterizer_also_matches_every_integer_oracle_map() {
        for side in [2, 4, 8, 16, 32, 64] {
            for angle in -359..=359 {
                if angle % 90 == 0 {
                    continue;
                }
                let expected = turn::coordinates(side, angle as f32).unwrap();
                for (i, (index, &reference)) in rotation_map(side, angle as f32)
                    .into_iter()
                    .zip(expected)
                    .enumerate()
                {
                    assert_eq!(
                        index as u16, reference,
                        "{side}px at {angle} degrees, pixel {i}"
                    );
                }
            }
        }
    }

    #[test]
    fn frame_digest_follows_a_write_to_a_unique_frame() {
        let mut frame = Rc::new(vec![CLEAR]);
        let before = frame_digest(&frame);
        assert_eq!(Rc::weak_count(&frame), 0);
        let shared = frame.clone();
        assert_eq!(frame_digest(&shared), before);
        assert!(!white_mask(&shared));
        drop(shared);
        let ptr = Rc::as_ptr(&frame);
        writable_pixels(&mut frame)[0].a = 255;
        assert_eq!(ptr, Rc::as_ptr(&frame));
        assert_eq!(Rc::weak_count(&frame), 0);
        assert_ne!(frame_digest(&frame), before);
    }

    #[test]
    fn frame_alpha_mask_caches_and_evicts_on_writable_pixels() {
        let mut frame = Rc::new(vec![CLEAR; 4]);
        let m1 = frame_alpha_mask(&frame, 2, 2).unwrap();
        assert_eq!(m1.bbox, None);
        let m2 = frame_alpha_mask(&frame, 2, 2).unwrap();
        assert!(Rc::ptr_eq(&m1, &m2));
        let ptr = Rc::as_ptr(&frame);
        // Set top-right pixel (top_y=0, x0=1 => BYOND (2, 2)) opaque.
        writable_pixels(&mut frame)[1] = RGBA::new(255, 0, 0, 255);
        assert_eq!(ptr, Rc::as_ptr(&frame));
        assert_eq!(Rc::weak_count(&frame), 0);
        let m3 = frame_alpha_mask(&frame, 2, 2).unwrap();
        assert!(!Rc::ptr_eq(&m1, &m3));
        assert_eq!(m3.bbox, Some([2, 2, 2, 2]));
        assert!(m3.get(2, 2));
        assert!(!m3.get(1, 1));
    }

    #[test]
    fn white_multiply_mask_preserves_the_frame_only_when_it_covers_it() {
        let white = RGBA::new(255, 255, 255, 255);
        let mut mask = Rc::new(vec![white; 2]);
        let input = Rc::new(vec![RGBA::new(99, 77, 55, 255); 2]);
        let mut result = input.clone();
        blend_image(&mut result, 2, &mask, 2, Blend::Multiply, 1, 1);
        assert!(Rc::ptr_eq(&result, &input));
        blend_image(&mut result, 2, &mask, 2, Blend::Multiply, 2, 1);
        assert_eq!(&result[..], &input[..]);
        Rc::make_mut(&mut mask)[0] = CLEAR;
        result = input.clone();
        blend_image(&mut result, 2, &mask, 2, Blend::Multiply, 1, 1);
        assert_eq!(&result[..], &[CLEAR, input[1]]);
    }

    #[test]
    fn generated_sheet_advertises_its_states_before_the_image() {
        let icon = Icon { w: 2, h: 2, states: vec![("walk".into(), Sprite::empty(2, 2))] };
        let png = encode_dmi(&icon).unwrap();
        let mut chunks = &png[8..];
        let mut found_description = false;
        loop {
            let size = u32::from_be_bytes(chunks[..4].try_into().unwrap()) as usize;
            match &chunks[4..8] {
                b"zTXt" if chunks[8..8 + size].starts_with(b"Description\0\0") => found_description = true,
                b"IDAT" => break,
                _ => (),
            }
            chunks = &chunks[12 + size..];
        }
        assert!(found_description);
    }

    #[test]
    fn render_keys_include_state_metadata_and_pixels() {
        let mut sprite = Sprite::empty(2, 2);
        sprite.frames = 2;
        sprite.images.push(sprite.images[0].clone());
        sprite.delays = vec![1.0, 2.0];
        let icon = Icon { w: 2, h: 2, states: vec![("walk".into(), sprite)] };
        let key = icon.render_key();
        let mut changed = icon.clone();
        assert_eq!(changed.render_key(), key);
        changed.states[0].1.delays.swap(0, 1);
        assert_ne!(changed.render_key(), key);
        let mut changed = icon.clone();
        changed.states[0].0 = "run".into();
        assert_ne!(changed.render_key(), key);
        let mut changed = icon.clone();
        Rc::make_mut(&mut changed.states[0].1.images[1])[0].r = 1;
        assert_ne!(changed.render_key(), key);
    }

    #[test]
    fn transformed_frames_share_results_until_edited() {
        let mut source = Sprite::empty(2, 2);
        let pixels = Rc::make_mut(&mut source.images[0]);
        pixels[0] = RGBA::new(255, 0, 0, 255);
        let mut first = source.clone();
        let mut second = source.clone();
        first.flip(4);
        second.flip(4);
        assert!(Rc::ptr_eq(&first.images[0], &second.images[0]));
        first.map_pixels(|_| CLEAR);
        assert_eq!(second.images[0][1].r, 255);
        assert_eq!(source.images[0][0].r, 255);
        source.map_pixels(|_| CLEAR);
        source.flip(4);
        assert_eq!(source.images[0][1], CLEAR);
    }

    #[test]
    fn clipped_frames_only_blend_the_overlap() {
        let original: Vec<_> = (0..15).map(|i| RGBA::new(19, i * 12, 34, [0, 127, 255][i as usize % 3])).collect();
        let src: Vec<_> = (0..6).map(|i| RGBA::new(i * 30, 50, 200, [255, 0, 192][i as usize % 3])).collect();
        for mode in [Blend::Add, Blend::Subtract, Blend::Multiply, Blend::Underlay, Blend::Overlay, Blend::Or] {
            for x in -3..=7 {
                for y in -2..=5 {
                    let mut actual = original.clone();
                    blend_frame(&mut actual, 5, &src, 3, mode, x, y);
                    for row in 0..3 {
                        for col in 0..5 {
                            let sx = col + 1 - x;
                            let sy = y - 2 + row;
                            let i = (row * 5 + col) as usize;
                            let expected = if (0..3).contains(&sx) && (0..2).contains(&sy) {
                                blend_px(original[i], src[(sy * 3 + sx) as usize], mode)
                            } else {
                                original[i]
                            };
                            assert_eq!(actual[i], expected, "{mode:?} at {x},{y} pixel {col},{row}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn lighting_color_matrix_alpha_and_icon_insert_width_for_camera_photos() {
        for bytecode in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let dme = root.path().join("camera_matrix.dme");
            std::fs::write(
                root.path().join("facings.dmi"),
                include_bytes!("../../tests/diff/icons/facings_square.dmi"),
            )
            .unwrap();
            std::fs::write(
                &dme,
                r##"
/var/global/lo_alpha
/var/global/written_alpha
/var/global/empty_w
/var/global/inserted_w
/var/global/inserted_h
/obj/lo
/world/New()
    var/obj/lo/L = new()
    // TG lighting_object 5x4 color matrix: aa = 0, ca = 1 -> opaque alpha 255
    L.color = list(1, 0.95, 0.92, 0,  1, 0.95, 0.92, 0,  1, 0.95, 0.92, 0,  1, 0.95, 0.92, 0,  0, 0, 0, 1)
    lo_alpha = L.alpha
    L.alpha = 128
    written_alpha = L.alpha
    var/icon/src_icon = icon('facings.dmi', "facings", SOUTH, 1)
    var/icon/cleaned = new /icon()
    empty_w = cleaned.Width()
    cleaned.Insert(src_icon, "", SOUTH, 1, 0)
    inserted_w = cleaned.Width()
    inserted_h = cleaned.Height()
"##,
            )
            .unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, root.path().into(), Default::default());
            vm.vm_enabled = bytecode;
            vm.resource_ref_string(&"facings.dmi".into());
            vm.boot(&[]).unwrap();
            let mut num = |name: &str| {
                let sym = vm.syms.get(name).unwrap();
                vm.get_global_sym(sym).unwrap().unwrap().as_num().unwrap()
            };
            assert_eq!(num("lo_alpha"), 255.0, "bytecode={bytecode}");
            assert_eq!(num("written_alpha"), 128.0, "bytecode={bytecode}");
            assert_eq!(num("empty_w"), 0.0, "bytecode={bytecode}");
            assert_eq!(num("inserted_w"), 3.0, "bytecode={bytecode}");
            assert_eq!(num("inserted_h"), 3.0, "bytecode={bytecode}");
        }
    }

    #[test]
    fn icon_delete_prunes_file_refs_and_reset_round_clears_caches() {
        let root = tempfile::tempdir().unwrap();
        let dmi = root.path().join("facings.dmi");
        std::fs::write(&dmi, include_bytes!("../../tests/diff/icons/facings_square.dmi")).unwrap();
        let dme = root.path().join("icon_refs.dme");
        std::fs::write(
            &dme,
            format!(
                "/var/global/icon/held\n/world/New()\n    held = new /icon(file(\"{}\"))\n    held.Width()\n",
                dmi.to_string_lossy().replace('\\', "/")
            ),
        )
        .unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, root.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let sym = vm.syms.get("held").unwrap();
        let id = match vm.get_global_sym(sym).unwrap().unwrap() {
            Value::Icon(id) | Value::Ref(id) => id,
            other => panic!("expected /icon ref, got {other:?}"),
        };
        assert!(
            vm.ext.icon_file_refs.values().any(|ids| ids.contains(&id)),
            "lazy /icon should be indexed in icon_file_refs"
        );
        // Exercise render/digest caches too.
        let _ = vm.icon_resource(id);
        let _ = frame_digest(&Rc::new(vec![RGBA::new(1, 2, 3, 255); 4]));
        vm.delete(id).unwrap();
        assert!(
            vm.ext.icon_file_refs.values().all(|ids| !ids.contains(&id)),
            "deleting lazy icon must prune its ObjId from icon_file_refs"
        );
        reset_round();
        assert!(FILES.with_borrow(|f| f.is_empty()));
        assert_eq!(DECODED.with_borrow(|d| d.entries.len()), 0);
        assert_eq!(DECODED.with_borrow(|d| d.bytes), 0);
        assert!(RENDERS.with_borrow(|r| r.iter().all(Option::is_none)));
        assert!(FRAME_DIGESTS.with_borrow(|d| d.iter().all(Option::is_none)));
    }

    #[test]
    fn icon_color_setintensity_shift_and_swapcolor_parity() {
        assert_eq!(parse_color("green"), Some(RGBA::new(0, 192, 0, 255)));
        assert_eq!(parse_color("lime"), Some(RGBA::new(0, 255, 0, 255)));
        assert_eq!(parse_color("transparent"), Some(CLEAR));
        assert_eq!(swap_color(RGBA::new(10, 20, 30, 255), RGBA::new(10, 20, 30, 255), RGBA::new(99, 88, 77, 0), false), CLEAR);
        assert_eq!(swap_color(CLEAR, CLEAR, RGBA::new(255, 0, 0, 255), false), RGBA::new(255, 0, 0, 255));

        let mut sp = Sprite {
            w: 4,
            h: 4,
            dirs: 1,
            frames: 1,
            delays: vec![],
            loop_count: 0,
            rewind: false,
            movement: false,
            images: vec![Rc::new(vec![CLEAR; 16])],
        };
        Rc::make_mut(&mut sp.images[0])[5] = RGBA::new(255, 0, 0, 255);
        // Invalid composite dir UP|NORTH (17) must be a no-op.
        sp.shift(17, 1, false);
        assert_eq!(sp.images[0][5], RGBA::new(255, 0, 0, 255));
        // Valid NORTH (1) shifts up.
        sp.shift(1, 1, false);
        assert_eq!(sp.images[0][5], CLEAR);
        // i32::MIN offset (from -1.#INF) must not overflow in debug builds.
        for dir in [1, 2, 4, 8] {
            sp.shift(dir, i32::MIN, false);
            sp.shift(dir, i32::MIN, true);
        }
        assert_eq!((sp.w, sp.h), (4, 4));
    }

    #[test]
    fn icon_bad_operation_uses_shown_proc_name_and_unified_missing_proc_error() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("icon_err.dme");
        std::fs::write(
            &dme,
            r#"
/proc/do_bad_scale()
	var/icon/I = new
	I.Scale(5000, 2)

/world/New()
	..()
	do_bad_scale()
	var/icon/I = new
	try
		call(I, "nosuch")()
	catch(var/exception/e)
		world.log << "MISSING:[e.name]"
	del(world)
"#,
        )
        .unwrap();
        for vm_enabled in [true, false] {
            let res = crate::run_headless_case(
                &dme,
                &crate::HeadlessConfig {
                    vm_enabled,
                    gc_verify: true,
                    max_ticks: 10,
                    trusted: true,
                    lenient: false,
                    ..crate::HeadlessConfig::default()
                },
            )
            .unwrap();
            assert_eq!(res.exit_code, 0);
            assert!(
                res.world_log.iter().any(|l| l == "do bad scale()"),
                "expected shown proc name in bad_icon_operation trace (vm={vm_enabled}): {:?}",
                res.world_log
            );
            assert!(
                res.world_log.windows(2).any(|w| w == ["MISSING:undefined proc or verb /icon/nosuch().", ""]),
                "expected unified /icon missing proc error (vm={vm_enabled}): {:?}",
                res.world_log
            );
        }
    }

}

pub(crate) fn reset_round() {
    // Clear FILES before DECODED because `LoadedFile::drop` borrows `DECODED`.
    FILES.with_borrow_mut(|files| {
        files.clear();
        files.shrink_to_fit();
    });
    DECODED.with_borrow_mut(|cache| {
        cache.entries.clear();
        cache.bytes = 0;
        cache.clock = 0;
    });
    RENDERS.with_borrow_mut(|slots| slots.fill(None));
    FRAME_DIGESTS.with_borrow_mut(|slots| slots.fill(None));
    MASKS.with_borrow_mut(|slots| slots.fill(None));
    FRAME_ALPHA_MASKS.with_borrow_mut(|slots| slots.fill(None));
    PIXEL_CACHE.with_borrow_mut(|x| *x = Default::default());
}
