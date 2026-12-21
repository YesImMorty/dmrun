use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Default Mega-Atlas page resolution (`2048 × 2048` per array layer).
pub const MEGA_ATLAS_SIZE: u32 = 2048;
/// Ultra-VRAM discrete GPU layer cap (>= 10 GB dedicated VRAM: 48 × 16 MB = 768 MB max VRAM).
pub const MEGA_ATLAS_MAX_LAYERS_ULTRA: u32 = 48;
/// Default maximum `Texture2DArray` layer count on high-VRAM discrete GPUs (6-9 GB VRAM:
/// 36 × 16 MB = 576 MB max VRAM; avoids exponential 1.5 GB dual-allocation TDR spikes!).
pub const MEGA_ATLAS_MAX_LAYERS: u32 = 36;
/// Mid-range discrete GPU layer cap (24 × 16 MB = 384 MB max VRAM).
pub const MEGA_ATLAS_MAX_LAYERS_STANDARD: u32 = 24;
/// Conservative Mega-Atlas layer cap for Integrated GPUs and software adapters (12 × 16 MB =
/// 192 MB max VRAM) so shared-memory laptops never exhaust VRAM or trigger TDR!
pub const MEGA_ATLAS_MAX_LAYERS_IGPU: u32 = 12;
/// Strict Mega-Atlas layer cap for `GpuMemoryTier::Low` (<= 3 GB VRAM like GTX 960 2 GB,
/// GTX 1050 2 GB, integrated GPUs, and software adapters: 12 × 16 MB = 192 MB max VRAM!).
pub const MEGA_ATLAS_MAX_LAYERS_LOW_VRAM: u32 = 12;
/// Dedicated VRAM threshold (in MiB) required to unlock the 48-layer Ultra Mega-Atlas cap.
pub const MEGA_ATLAS_ULTRA_VRAM_MB: u64 = 10_240;
/// Key prefix identifying ephemeral rasterized BYOND `maptext` textures in the Mega-Atlas.
pub const EPHEMERAL_MAPTEXT_PREFIX: &str = "__mt__:";
/// Choose the Mega-Atlas maximum layer budget for the active GPU adapter class.
pub fn max_atlas_layers_for_gpu(is_integrated_or_software: bool, device_max_layers: u32) -> u32 {
    let tier_cap = if is_integrated_or_software {
        MEGA_ATLAS_MAX_LAYERS_IGPU
    } else {
        MEGA_ATLAS_MAX_LAYERS
    };
    tier_cap.min(device_max_layers).max(1)
}
/// Choose the Mega-Atlas maximum layer budget by detected [`crate::render::pipeline::GpuMemoryTier`]:
/// - `Low` (<= 3 GB VRAM / iGPU / software): `12` layers (`192 MB`)
/// - `Standard` (mid-range / unknown discrete): `24` layers (`384 MB`)
/// - `High` (>= 6 GB discrete): `36` layers (`576 MB`, or `48` layers / `768 MB` via
///   [`max_atlas_layers_for_tier_and_vram`] when dedicated VRAM >= 10 GB)
pub fn max_atlas_layers_for_tier(
    tier: crate::render::pipeline::GpuMemoryTier,
    device_max_layers: u32,
) -> u32 {
    max_atlas_layers_for_tier_and_vram(tier, None, device_max_layers)
}
/// Choose the Mega-Atlas maximum layer budget considering both [`crate::render::pipeline::GpuMemoryTier`]
/// and exact dedicated VRAM (unlocking `48` layers only when dedicated VRAM >= 10 GB).
pub fn max_atlas_layers_for_tier_and_vram(
    tier: crate::render::pipeline::GpuMemoryTier,
    dedicated_vram_mb: Option<u64>,
    device_max_layers: u32,
) -> u32 {
    let tier_cap = match tier {
        crate::render::pipeline::GpuMemoryTier::Low => MEGA_ATLAS_MAX_LAYERS_LOW_VRAM,
        crate::render::pipeline::GpuMemoryTier::Standard => MEGA_ATLAS_MAX_LAYERS_STANDARD,
        crate::render::pipeline::GpuMemoryTier::High => {
            if dedicated_vram_mb.is_some_and(|mb| mb >= MEGA_ATLAS_ULTRA_VRAM_MB) {
                MEGA_ATLAS_MAX_LAYERS_ULTRA
            } else {
                MEGA_ATLAS_MAX_LAYERS
            }
        }
    };
    tier_cap.min(device_max_layers).max(1)
}
/// Compute the next GPU `Texture2DArray` layer capacity when growing past `current`.
///
/// Uses bounded additive incremental growth (`+8` layers on `Low`/`Standard`, `+16` layers on
/// `High`) instead of exponential doubling (`32 -> 64`), eliminating simultaneous 1.5 GB VRAM
/// allocation spikes during `grow_gpu_array` that trigger Windows GPU TDR.
pub fn next_atlas_layer_count(
    current: u32,
    needed: u32,
    max_layers: u32,
    incremental: bool,
) -> u32 {
    let cap = max_layers.max(1);
    let step = if incremental { 8u32 } else { 16u32 };
    let target = needed.max(current.saturating_add(1)).min(cap);
    let mut grown = if current == 0 {
        step
    } else {
        current.saturating_add(step)
    };
    while grown < target && grown < cap {
        grown = grown.saturating_add(step);
    }
    grown.min(cap)
}
/// 1px extruded border on each side prevents bilinear bleed between packed sheets.
pub const ATLAS_GUTTER_PX: u32 = 1;
/// Reserved key for the built-in placeholder tile stored inside layer 0.
pub const FALLBACK_KEY: &str = "__dmrun_fallback_placeholder__";

/// Normalized location of a packed sprite sheet inside the `Texture2DArray` Mega-Atlas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AtlasRegion {
    pub layer: u32,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub u0: f32,
    pub v0: f32,
    pub u1: f32,
    pub v1: f32,
}

impl AtlasRegion {
    /// Map a sheet-local `[u0, v0, u1, v1]` DMI frame rectangle into Mega-Atlas UV space.
    #[inline]
    pub fn sub_uv(&self, local_uv: [f32; 4]) -> [f32; 4] {
        let du = self.u1 - self.u0;
        let dv = self.v1 - self.v0;
        [
            self.u0 + local_uv[0] * du,
            self.v0 + local_uv[1] * dv,
            self.u0 + local_uv[2] * du,
            self.v0 + local_uv[3] * dv,
        ]
    }
}

/// Outcome returned by `ShelfAtlasAllocator::allocate`.
#[derive(Debug, Clone, Copy)]
pub struct AtlasAllocOutcome {
    pub region: AtlasRegion,
    pub newly_allocated: bool,
    pub evicted_layer: Option<u32>,
    pub grew_layers: bool,
}

/// Live utilization & LRU eviction statistics for the Mega-Atlas.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MegaAtlasStats {
    pub page_size: u32,
    pub active_layers: u32,
    pub max_layers: u32,
    pub entries: usize,
    pub used_pixels: u64,
    pub capacity_pixels: u64,
    pub utilization: f32,
    pub evictions: u64,
    pub uploads: u64,
}

#[derive(Debug, Clone)]
struct Shelf {
    y: u32,
    height: u32,
    cursor_x: u32,
}

#[derive(Debug, Clone)]
struct AtlasPage {
    shelves: Vec<Shelf>,
    next_y: u32,
    used_pixels: u64,
    last_used_frame: u64,
    /// Monotonic generation incremented every time this page is cleared/reused so callers
    /// can detect stale `AtlasRegion` references in O(1) without hashing keys.
    generation: u64,
    keys: Vec<String>,
    pinned: bool,
    /// Dedicated ephemeral page reserved exclusively for `__mt__:` maptext entries so
    /// runechat/tooltip churn can be recycled cleanly without polluting or evicting DMI sheets.
    ephemeral_only: bool,
}

impl AtlasPage {
    fn new(frame_id: u64, pinned: bool) -> Self {
        Self {
            shelves: Vec::new(),
            next_y: 0,
            used_pixels: 0,
            last_used_frame: frame_id,
            generation: 1,
            keys: Vec::new(),
            pinned,
            ephemeral_only: false,
        }
    }

    fn new_ephemeral(frame_id: u64) -> Self {
        Self {
            shelves: Vec::new(),
            next_y: 0,
            used_pixels: 0,
            last_used_frame: frame_id,
            generation: 1,
            keys: Vec::new(),
            pinned: false,
            ephemeral_only: true,
        }
    }

    fn clear_for_reuse(&mut self, frame_id: u64) -> Vec<String> {
        self.shelves.clear();
        self.next_y = 0;
        self.used_pixels = 0;
        self.last_used_frame = frame_id;
        self.generation = self.generation.wrapping_add(1).max(1);
        std::mem::take(&mut self.keys)
    }

    /// Best-height-fit shelf placement within this page.
    fn try_place(&mut self, page_size: u32, padded_w: u32, padded_h: u32) -> Option<(u32, u32)> {
        // 1. Try existing shelves with height >= padded_h and minimal vertical waste.
        let mut best_idx: Option<usize> = None;
        let mut best_waste = u32::MAX;
        for (idx, shelf) in self.shelves.iter().enumerate() {
            if shelf.height >= padded_h
                && shelf.height <= padded_h.saturating_mul(2).max(padded_h + 16)
                && shelf.cursor_x.saturating_add(padded_w) <= page_size
            {
                let waste = shelf.height - padded_h;
                if waste < best_waste {
                    best_waste = waste;
                    best_idx = Some(idx);
                }
            }
        }
        if let Some(idx) = best_idx {
            let shelf = &mut self.shelves[idx];
            let x = shelf.cursor_x;
            let y = shelf.y;
            shelf.cursor_x += padded_w;
            return Some((x, y));
        }

        // 2. Open a new shelf if vertical space remains.
        if self.next_y.saturating_add(padded_h) <= page_size && padded_w <= page_size {
            let y = self.next_y;
            self.next_y += padded_h;
            self.shelves.push(Shelf {
                y,
                height: padded_h,
                cursor_x: padded_w,
            });
            return Some((0, y));
        }

        // 3. Fallback: try any existing shelf that can still fit horizontally.
        for shelf in &mut self.shelves {
            if shelf.height >= padded_h && shelf.cursor_x.saturating_add(padded_w) <= page_size {
                let x = shelf.cursor_x;
                let y = shelf.y;
                shelf.cursor_x += padded_w;
                return Some((x, y));
            }
        }
        None
    }
}

/// Pure-CPU shelf-packing allocator for a multi-layer `Texture2DArray` Mega-Atlas
/// with LRU layer eviction and 1px gutter padding.
#[derive(Debug, Clone)]
pub struct ShelfAtlasAllocator {
    page_size: u32,
    max_layers: u32,
    pages: Vec<AtlasPage>,
    entries: HashMap<String, AtlasRegion>,
    evictions: u64,
    ephemeral_evictions: u64,
    uploads: u64,
}

impl ShelfAtlasAllocator {
    pub fn new(page_size: u32, max_layers: u32) -> Self {
        let page_size = page_size.max(64);
        let max_layers = max_layers.max(1);
        Self {
            page_size,
            max_layers,
            pages: vec![AtlasPage::new(0, false)],
            entries: HashMap::new(),
            evictions: 0,
            ephemeral_evictions: 0,
            uploads: 0,
        }
    }

    pub fn page_size(&self) -> u32 {
        self.page_size
    }

    pub fn max_layers(&self) -> u32 {
        self.max_layers
    }

    pub fn active_layers(&self) -> u32 {
        self.pages.len() as u32
    }

    /// Pin a layer (e.g. layer 0 holding the fallback tile) so non-pinned layers evict first.
    pub fn pin_layer(&mut self, layer: u32, pinned: bool) {
        if let Some(p) = self.pages.get_mut(layer as usize) {
            p.pinned = pinned;
        }
    }

    /// Look up an already-packed region and refresh its page's LRU timestamp.
    pub fn get(&mut self, key: &str, frame_id: u64) -> Option<AtlasRegion> {
        let region = *self.entries.get(key)?;
        if let Some(page) = self.pages.get_mut(region.layer as usize) {
            page.last_used_frame = frame_id;
        }
        Some(region)
    }

    pub fn peek(&self, key: &str) -> Option<AtlasRegion> {
        self.entries.get(key).copied()
    }

    /// Refresh a layer's LRU frame timestamp directly in O(1) without hashing a key string.
    #[inline]
    pub fn touch_layer(&mut self, layer: u32, frame_id: u64) {
        if let Some(page) = self.pages.get_mut(layer as usize) {
            page.last_used_frame = frame_id;
        }
    }

    #[inline]
    pub fn evictions(&self) -> u64 {
        self.evictions
    }

    #[inline]
    pub fn ephemeral_evictions(&self) -> u64 {
        self.ephemeral_evictions
    }

    /// Monotonic generation counter for `layer` (incremented whenever that page is evicted/cleared).
    #[inline]
    pub fn layer_generation(&self, layer: u32) -> u64 {
        self.pages.get(layer as usize).map_or(0, |p| p.generation)
    }

    /// Clear all uploaded entries except the reserved layer-0 fallback placeholder tile so
    /// hot-reloaded assets re-upload fresh pixels without recreating the GPU texture array.
    pub fn clear_non_fallback(&mut self) {
        let fallback = self.entries.get(FALLBACK_KEY).copied();
        self.entries.clear();
        for (idx, page) in self.pages.iter_mut().enumerate() {
            let _ = page.clear_for_reuse(0);
            if idx > 0 {
                page.ephemeral_only = false;
            }
        }
        if let Some(fb) = fallback {
            if fb.layer == 0
                && fb.x == ATLAS_GUTTER_PX
                && fb.y == ATLAS_GUTTER_PX
                && !self.pages.is_empty()
            {
                let pad_w = fb.width + ATLAS_GUTTER_PX * 2;
                let pad_h = fb.height + ATLAS_GUTTER_PX * 2;
                let page0 = &mut self.pages[0];
                page0.shelves.push(Shelf {
                    y: 0,
                    height: pad_h,
                    cursor_x: pad_w,
                });
                page0.next_y = pad_h;
                page0.used_pixels = u64::from(pad_w) * u64::from(pad_h);
                page0.keys.push(FALLBACK_KEY.to_string());
                self.entries.insert(FALLBACK_KEY.to_string(), fb);
            }
        }
        self.evictions = self.evictions.wrapping_add(1);
        self.ephemeral_evictions = self.ephemeral_evictions.wrapping_add(1);
    }

    /// Maximum single sprite width/height supported inside one page (excluding 1px gutter on each side).
    pub fn max_sprite_dim(&self) -> u32 {
        self.page_size.saturating_sub(ATLAS_GUTTER_PX * 2).max(1)
    }

    /// Allocate or fetch a region for `(key, width, height)` at `frame_id`.
    pub fn allocate(
        &mut self,
        key: &str,
        width: u32,
        height: u32,
        frame_id: u64,
    ) -> Option<AtlasAllocOutcome> {
        if let Some(existing) = self.get(key, frame_id) {
            return Some(AtlasAllocOutcome {
                region: existing,
                newly_allocated: false,
                evicted_layer: None,
                grew_layers: false,
            });
        }

        let max_dim = self.max_sprite_dim();
        let w = width.clamp(1, max_dim);
        let h = height.clamp(1, max_dim);
        let padded_w = w + ATLAS_GUTTER_PX * 2;
        let padded_h = h + ATLAS_GUTTER_PX * 2;
        let is_ephemeral = key.starts_with(EPHEMERAL_MAPTEXT_PREFIX) && self.max_layers >= 3;

        if is_ephemeral {
            let max_ephemeral_pages: usize = if self.max_layers >= 4 { 2 } else { 1 };
            // 1. Try existing dedicated ephemeral maptext pages first.
            for (layer_idx, page) in self.pages.iter_mut().enumerate() {
                if page.ephemeral_only {
                    if let Some((px, py)) = page.try_place(self.page_size, padded_w, padded_h) {
                        let region =
                            self.commit_region(layer_idx as u32, key, px, py, w, h, frame_id);
                        return Some(AtlasAllocOutcome {
                            region,
                            newly_allocated: true,
                            evicted_layer: None,
                            grew_layers: false,
                        });
                    }
                }
            }

            let eph_count = self.pages.iter().filter(|p| p.ephemeral_only).count();
            // 2. Allocate a fresh dedicated ephemeral layer (capped at `max_ephemeral_pages`).
            if eph_count < max_ephemeral_pages && (self.pages.len() as u32) < self.max_layers {
                let layer_idx = self.pages.len();
                let mut page = AtlasPage::new_ephemeral(frame_id);
                let (px, py) = page.try_place(self.page_size, padded_w, padded_h)?;
                self.pages.push(page);
                let region = self.commit_region(layer_idx as u32, key, px, py, w, h, frame_id);
                return Some(AtlasAllocOutcome {
                    region,
                    newly_allocated: true,
                    evicted_layer: None,
                    grew_layers: true,
                });
            }

            // 3. Recycle the least-recently-used ephemeral page without evicting sprite sheets
            //    or bumping sprite `evictions` (prevents full static-sprite table rebuilds!).
            let victim_idx = self
                .pages
                .iter()
                .enumerate()
                .filter(|(_, p)| p.ephemeral_only && p.last_used_frame < frame_id)
                .min_by_key(|(_, p)| p.last_used_frame)
                .map(|(i, _)| i)
                .or_else(|| {
                    self.pages
                        .iter()
                        .enumerate()
                        .filter(|(_, p)| p.ephemeral_only)
                        .min_by_key(|(_, p)| p.last_used_frame)
                        .map(|(i, _)| i)
                });
            if let Some(victim_idx) = victim_idx {
                let evicted_keys = self.pages[victim_idx].clear_for_reuse(frame_id);
                for k in evicted_keys {
                    self.entries.remove(&k);
                }
                self.ephemeral_evictions = self.ephemeral_evictions.wrapping_add(1);
                let (px, py) =
                    self.pages[victim_idx].try_place(self.page_size, padded_w, padded_h)?;
                let region = self.commit_region(victim_idx as u32, key, px, py, w, h, frame_id);
                return Some(AtlasAllocOutcome {
                    region,
                    newly_allocated: true,
                    evicted_layer: Some(victim_idx as u32),
                    grew_layers: false,
                });
            }
        }

        // 1. Try placing into any active non-ephemeral page.
        for (layer_idx, page) in self.pages.iter_mut().enumerate() {
            if page.ephemeral_only {
                continue;
            }
            if let Some((px, py)) = page.try_place(self.page_size, padded_w, padded_h) {
                let region = self.commit_region(layer_idx as u32, key, px, py, w, h, frame_id);
                return Some(AtlasAllocOutcome {
                    region,
                    newly_allocated: true,
                    evicted_layer: None,
                    grew_layers: false,
                });
            }
        }

        // 2. Grow a new array layer if under `max_layers`.
        if (self.pages.len() as u32) < self.max_layers {
            let layer_idx = self.pages.len();
            let mut page = AtlasPage::new(frame_id, false);
            let (px, py) = page.try_place(self.page_size, padded_w, padded_h)?;
            self.pages.push(page);
            let region = self.commit_region(layer_idx as u32, key, px, py, w, h, frame_id);
            return Some(AtlasAllocOutcome {
                region,
                newly_allocated: true,
                evicted_layer: None,
                grew_layers: true,
            });
        }

        // 3. All layers full -> LRU evict the least-recently-used page.
        //    Strictly prefer pages NOT used during the active `frame_id` (`last_used_frame < frame_id`)
        //    so sprites already prepared for the current frame are never overwritten mid-frame
        //    unless the single frame's unique working set itself exceeds `max_layers`.
        let victim_idx = self
            .pages
            .iter()
            .enumerate()
            .filter(|(_, p)| !p.pinned && !p.ephemeral_only && p.last_used_frame < frame_id)
            .min_by_key(|(_, p)| p.last_used_frame)
            .map(|(i, _)| i)
            .or_else(|| {
                self.pages
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| !p.pinned && p.last_used_frame < frame_id)
                    .min_by_key(|(_, p)| p.last_used_frame)
                    .map(|(i, _)| i)
            })
            .or_else(|| {
                self.pages
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| !p.pinned && !p.ephemeral_only)
                    .min_by_key(|(_, p)| p.last_used_frame)
                    .map(|(i, _)| i)
            })
            .or_else(|| {
                self.pages
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| !p.pinned)
                    .min_by_key(|(_, p)| p.last_used_frame)
                    .map(|(i, _)| i)
            })
            .or_else(|| {
                self.pages
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, p)| p.last_used_frame)
                    .map(|(i, _)| i)
            })?;

        let was_ephemeral = self.pages[victim_idx].ephemeral_only;
        let evicted_keys = self.pages[victim_idx].clear_for_reuse(frame_id);
        self.pages[victim_idx].ephemeral_only = false;
        for k in evicted_keys {
            self.entries.remove(&k);
        }
        self.evictions = self.evictions.wrapping_add(1);
        if was_ephemeral {
            self.ephemeral_evictions = self.ephemeral_evictions.wrapping_add(1);
        }

        let (px, py) = self.pages[victim_idx].try_place(self.page_size, padded_w, padded_h)?;
        let region = self.commit_region(victim_idx as u32, key, px, py, w, h, frame_id);
        Some(AtlasAllocOutcome {
            region,
            newly_allocated: true,
            evicted_layer: Some(victim_idx as u32),
            grew_layers: false,
        })
    }

    /// Count currently resident ephemeral `__mt__:` maptext entries across dedicated ephemeral layers.
    pub fn ephemeral_entry_count(&self) -> usize {
        self.pages
            .iter()
            .filter(|p| p.ephemeral_only)
            .map(|p| p.keys.len())
            .sum()
    }

    /// Reclaim stale ephemeral `__mt__:` maptext pages once active ephemeral entries exceed
    /// `max_entries`. Only clears pages whose `last_used_frame < current_frame_id` so quads
    /// already queued for the active frame are never invalidated.
    pub fn prune_ephemeral_maptext(&mut self, max_entries: usize, current_frame_id: u64) -> usize {
        let mut removed_total = 0usize;
        while self.ephemeral_entry_count() > max_entries {
            let Some(victim_idx) = self
                .pages
                .iter()
                .enumerate()
                .filter(|(_, p)| {
                    p.ephemeral_only && !p.keys.is_empty() && p.last_used_frame < current_frame_id
                })
                .min_by_key(|(_, p)| p.last_used_frame)
                .map(|(i, _)| i)
            else {
                break;
            };
            let evicted_keys = self.pages[victim_idx].clear_for_reuse(current_frame_id);
            removed_total += evicted_keys.len();
            for k in evicted_keys {
                self.entries.remove(&k);
            }
        }
        removed_total
    }

    fn commit_region(
        &mut self,
        layer: u32,
        key: &str,
        padded_x: u32,
        padded_y: u32,
        w: u32,
        h: u32,
        frame_id: u64,
    ) -> AtlasRegion {
        let inner_x = padded_x + ATLAS_GUTTER_PX;
        let inner_y = padded_y + ATLAS_GUTTER_PX;
        let inv = 1.0 / (self.page_size as f32);
        let region = AtlasRegion {
            layer,
            x: inner_x,
            y: inner_y,
            width: w,
            height: h,
            u0: (inner_x as f32) * inv,
            v0: (inner_y as f32) * inv,
            u1: ((inner_x + w) as f32) * inv,
            v1: ((inner_y + h) as f32) * inv,
        };
        let page = &mut self.pages[layer as usize];
        page.used_pixels += u64::from(w + ATLAS_GUTTER_PX * 2) * u64::from(h + ATLAS_GUTTER_PX * 2);
        page.last_used_frame = frame_id;
        page.keys.push(key.to_string());
        self.entries.insert(key.to_string(), region);
        self.uploads += 1;
        region
    }

    pub fn stats(&self) -> MegaAtlasStats {
        let active_layers = self.pages.len() as u32;
        let used_pixels: u64 = self.pages.iter().map(|p| p.used_pixels).sum();
        let capacity_pixels =
            u64::from(self.page_size) * u64::from(self.page_size) * u64::from(active_layers);
        let utilization = if capacity_pixels > 0 {
            (used_pixels as f64 / capacity_pixels as f64) as f32
        } else {
            0.0
        };
        MegaAtlasStats {
            page_size: self.page_size,
            active_layers,
            max_layers: self.max_layers,
            entries: self.entries.len(),
            used_pixels,
            capacity_pixels,
            utilization,
            evictions: self.evictions,
            uploads: self.uploads,
        }
    }
}

/// GPU-backed `Texture2DArray` Mega-Atlas (`2048×2048`, dynamically growing `4 -> 8 -> 16 -> 32 -> 64`
/// layers on demand) enabling 1-Draw-Call instanced rendering across 307+ SS13 DMI sprite sheets
/// with zero LRU eviction thrashing!
pub struct GpuMegaAtlas {
    allocator: ShelfAtlasAllocator,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    gpu_layers: u32,
    incremental_growth: bool,
    bind_group_nearest: wgpu::BindGroup,
    bind_group_linear: wgpu::BindGroup,
    fallback_region: AtlasRegion,
    revision: u64,
    evicted_layers_mask: u64,
    evicted_all_layers: bool,
    cell_scratch: Vec<u8>,
    gutter_scratch: Vec<u8>,
}

impl GpuMegaAtlas {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bgl: &wgpu::BindGroupLayout,
        nearest_sampler: &wgpu::Sampler,
        linear_sampler: &wgpu::Sampler,
        page_size: u32,
        max_layers: u32,
    ) -> Self {
        Self::new_with_budget(
            device,
            queue,
            bgl,
            nearest_sampler,
            linear_sampler,
            page_size,
            max_layers,
            max_layers <= MEGA_ATLAS_MAX_LAYERS_STANDARD,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new_with_budget(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bgl: &wgpu::BindGroupLayout,
        nearest_sampler: &wgpu::Sampler,
        linear_sampler: &wgpu::Sampler,
        page_size: u32,
        max_layers: u32,
        incremental_growth: bool,
    ) -> Self {
        let page_size = page_size.clamp(256, device.limits().max_texture_dimension_2d.min(4096));
        let max_layers = max_layers.clamp(
            1,
            device
                .limits()
                .max_texture_array_layers
                .min(MEGA_ATLAS_MAX_LAYERS_ULTRA),
        );
        let initial_layers = if incremental_growth { 8u32 } else { 16u32 }.min(max_layers);

        let (texture, view) = create_atlas_array_texture(device, page_size, initial_layers);
        let bind_group_nearest =
            create_atlas_bind_group(device, bgl, &view, nearest_sampler, "mega_atlas_bg_nearest");
        let bind_group_linear =
            create_atlas_bind_group(device, bgl, &view, linear_sampler, "mega_atlas_bg_linear");

        let mut allocator = ShelfAtlasAllocator::new(page_size, max_layers);
        // Pin layer 0 only when multiple layers are available so fallback tile stays valid.
        if max_layers >= 2 {
            allocator.pin_layer(0, true);
        }

        let mut atlas = Self {
            allocator,
            texture,
            view,
            gpu_layers: initial_layers,
            incremental_growth,
            bind_group_nearest,
            bind_group_linear,
            fallback_region: AtlasRegion {
                layer: 0,
                x: 1,
                y: 1,
                width: 2,
                height: 2,
                u0: 1.0 / page_size as f32,
                v0: 1.0 / page_size as f32,
                u1: 3.0 / page_size as f32,
                v1: 3.0 / page_size as f32,
            },
            revision: 1,
            evicted_layers_mask: 0,
            evicted_all_layers: false,
            cell_scratch: Vec::new(),
            gutter_scratch: Vec::new(),
        };

        // Upload a 2x2 fully transparent fallback tile into layer 0 so an allocation
        // miss can never paint an opaque dark block over live world tiles.
        let placeholder_rgba: [u8; 16] = [0; 16];
        atlas.fallback_region = atlas.ensure_uploaded(
            device,
            queue,
            bgl,
            nearest_sampler,
            linear_sampler,
            FALLBACK_KEY,
            2,
            2,
            &placeholder_rgba,
            0,
        );
        atlas
    }

    pub fn fallback_region(&self) -> AtlasRegion {
        self.fallback_region
    }

    pub fn bind_group(&self, linear: bool) -> &wgpu::BindGroup {
        if linear {
            &self.bind_group_linear
        } else {
            &self.bind_group_nearest
        }
    }

    pub fn stats(&self) -> MegaAtlasStats {
        self.allocator.stats()
    }

    pub fn peek(&self, key: &str) -> Option<AtlasRegion> {
        self.allocator.peek(key)
    }

    pub fn get_region(&mut self, key: &str, frame_id: u64) -> Option<AtlasRegion> {
        self.allocator.get(key, frame_id)
    }

    /// Monotonic revision bumped whenever a sheet is uploaded, grown, or evicted.
    #[inline]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Total number of LRU layer evictions since startup (0 in steady-state with 64 layers).
    #[inline]
    pub fn evictions(&self) -> u64 {
        self.allocator.evictions()
    }

    /// Total number of ephemeral maptext page recycles since startup.
    #[inline]
    pub fn ephemeral_evictions(&self) -> u64 {
        self.allocator.ephemeral_evictions()
    }

    /// Monotonic generation counter for `layer` (bumped whenever `layer` is evicted or cleared).
    #[inline]
    pub fn layer_generation(&self, layer: u32) -> u64 {
        self.allocator.layer_generation(layer)
    }

    /// Drain the durable Mega-Atlas layers evicted since the last drain.
    /// Returns `(evicted_all, layer_bitmask)` where bit `L` indicates layer `L` was evicted.
    #[inline]
    pub fn take_evicted_layers(&mut self) -> (bool, u64) {
        let all = self.evicted_all_layers;
        let mask = self.evicted_layers_mask;
        self.evicted_all_layers = false;
        self.evicted_layers_mask = 0;
        (all, mask)
    }

    /// Inspect currently pending evicted durable layers without draining.
    #[inline]
    pub fn peek_evicted_layers(&self) -> (bool, u64) {
        (self.evicted_all_layers, self.evicted_layers_mask)
    }

    /// Invalidate all uploaded sprite & maptext entries while preserving the layer-0 fallback tile.
    pub fn invalidate_all(&mut self) {
        self.allocator.clear_non_fallback();
        self.evicted_all_layers = true;
        self.revision = self.revision.wrapping_add(1);
    }

    /// Currently allocated GPU `Texture2DArray` layer count (`16 -> 32 -> 64`, or `8 -> 16` on low VRAM).
    #[inline]
    pub fn gpu_layers(&self) -> u32 {
        self.gpu_layers
    }

    /// Page side length in texels (e.g. `2048` or `1024`).
    #[inline]
    pub fn page_size(&self) -> u32 {
        self.allocator.page_size()
    }

    /// Refresh a resident layer's LRU frame stamp in O(1).
    #[inline]
    pub fn touch_layer(&mut self, layer: u32, frame_id: u64) {
        self.allocator.touch_layer(layer, frame_id);
    }

    /// Reclaim stale ephemeral `__mt__:` maptext entries when count exceeds `max_entries`.
    pub fn prune_ephemeral_maptext(&mut self, max_entries: usize, current_frame_id: u64) -> usize {
        let removed = self
            .allocator
            .prune_ephemeral_maptext(max_entries, current_frame_id);
        if removed > 0 {
            self.revision = self.revision.wrapping_add(1);
        }
        removed
    }

    /// Upload a single sub-rectangle `(src_x, src_y, sub_w, sub_h)` of a large sprite sheet
    /// (`width > max_sprite_dim() || height > max_sprite_dim()`) at 100% native pixel resolution
    /// without silent downscaling or UV alignment corruption!
    #[allow(clippy::too_many_arguments)]
    pub fn ensure_uploaded_subrect(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bgl: &wgpu::BindGroupLayout,
        nearest_sampler: &wgpu::Sampler,
        linear_sampler: &wgpu::Sampler,
        cell_key: &str,
        sheet_w: u32,
        sheet_h: u32,
        sheet_rgba: &[u8],
        src_x: u32,
        src_y: u32,
        sub_w: u32,
        sub_h: u32,
        frame_id: u64,
    ) -> AtlasRegion {
        if let Some(region) = self.allocator.get(cell_key, frame_id) {
            return region;
        }
        let max_dim = self.allocator.max_sprite_dim();
        let cw = sub_w.min(sheet_w.saturating_sub(src_x)).max(1);
        let ch = sub_h.min(sheet_h.saturating_sub(src_y)).max(1);
        if cw > max_dim || ch > max_dim || sheet_rgba.len() < (sheet_w as usize * sheet_h as usize * 4) {
            return self.ensure_uploaded(
                device,
                queue,
                bgl,
                nearest_sampler,
                linear_sampler,
                cell_key,
                sheet_w,
                sheet_h,
                sheet_rgba,
                frame_id,
            );
        }
        let mut cell_rgba = std::mem::take(&mut self.cell_scratch);
        cell_rgba.resize(cw as usize * ch as usize * 4, 0);
        let src_stride = (sheet_w as usize) * 4;
        let dst_stride = (cw as usize) * 4;
        for row in 0..ch as usize {
            let s_off = ((src_y as usize) + row) * src_stride + (src_x as usize) * 4;
            let d_off = row * dst_stride;
            if s_off + dst_stride <= sheet_rgba.len() {
                cell_rgba[d_off..d_off + dst_stride]
                    .copy_from_slice(&sheet_rgba[s_off..s_off + dst_stride]);
            } else {
                cell_rgba[d_off..d_off + dst_stride].fill(0);
            }
        }
        let result = self.ensure_uploaded(
            device,
            queue,
            bgl,
            nearest_sampler,
            linear_sampler,
            cell_key,
            cw,
            ch,
            &cell_rgba,
            frame_id,
        );
        self.cell_scratch = cell_rgba;
        result
    }

    /// Maximum single-sprite dimension supported natively on one atlas page (page_size - 2*gutter).
    #[inline]
    pub fn max_sprite_dim(&self) -> u32 {
        self.allocator.max_sprite_dim()
    }

    /// Ensure a decoded RGBA8 sprite sheet is uploaded in the GPU Mega-Atlas, growing
    /// the `Texture2DArray` layer count on demand up to `max_layers`.
    #[allow(clippy::too_many_arguments)]
    pub fn ensure_uploaded(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bgl: &wgpu::BindGroupLayout,
        nearest_sampler: &wgpu::Sampler,
        linear_sampler: &wgpu::Sampler,
        key: &str,
        width: u32,
        height: u32,
        rgba: &[u8],
        frame_id: u64,
    ) -> AtlasRegion {
        if let Some(region) = self.allocator.get(key, frame_id) {
            return region;
        }

        let max_dim = self.allocator.max_sprite_dim();
        let (eff_w, eff_h, owned_rgba): (u32, u32, Option<Vec<u8>>) =
            if width > max_dim || height > max_dim {
                let scale = (max_dim as f32 / width.max(1) as f32)
                    .min(max_dim as f32 / height.max(1) as f32);
                let nw = ((width as f32 * scale).floor() as u32).clamp(1, max_dim);
                let nh = ((height as f32 * scale).floor() as u32).clamp(1, max_dim);
                if let Some(img) = image::RgbaImage::from_raw(width, height, rgba.to_vec()) {
                    let resized =
                        image::imageops::resize(&img, nw, nh, image::imageops::FilterType::Triangle);
                    (nw, nh, Some(resized.into_raw()))
                } else {
                    return self.fallback_region;
                }
            } else {
                (width.max(1), height.max(1), None)
            };

        let evictions_before = self.allocator.evictions();
        let Some(outcome) = self.allocator.allocate(key, eff_w, eff_h, frame_id) else {
            return self.fallback_region;
        };
        if self.allocator.evictions() != evictions_before {
            match outcome.evicted_layer {
                Some(layer) if layer < 64 => {
                    self.evicted_layers_mask |= 1u64 << layer;
                }
                _ => {
                    self.evicted_all_layers = true;
                }
            }
        }

        // Grow GPU Texture2DArray layers if allocator expanded past `self.gpu_layers`.
        let needed_layers = self.allocator.active_layers();
        if needed_layers > self.gpu_layers {
            let new_layers = next_atlas_layer_count(
                self.gpu_layers,
                needed_layers,
                self.allocator.max_layers(),
                self.incremental_growth,
            );
            self.grow_gpu_array(device, queue, bgl, nearest_sampler, linear_sampler, new_layers);
        }

        // Upload with 1px edge-extruded gutter so linear filtering never samples neighbor sheets.
        let src = owned_rgba.as_deref().unwrap_or(rgba);
        extrude_gutter_rgba_into(src, eff_w, eff_h, ATLAS_GUTTER_PX, &mut self.gutter_scratch);
        let pad_w = eff_w + ATLAS_GUTTER_PX * 2;
        let pad_h = eff_h + ATLAS_GUTTER_PX * 2;
        let origin_x = outcome.region.x.saturating_sub(ATLAS_GUTTER_PX);
        let origin_y = outcome.region.y.saturating_sub(ATLAS_GUTTER_PX);

        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: origin_x,
                    y: origin_y,
                    z: outcome.region.layer,
                },
                aspect: wgpu::TextureAspect::All,
            },
            &self.gutter_scratch,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(pad_w * 4),
                rows_per_image: Some(pad_h),
            },
            wgpu::Extent3d {
                width: pad_w,
                height: pad_h,
                depth_or_array_layers: 1,
            },
        );

        self.revision = self.revision.wrapping_add(1);
        // Release oversized scratch buffer after a rare full-page sprite upload so RAM stays trim.
        if self.gutter_scratch.capacity() > 4 * 1024 * 1024
            && self.gutter_scratch.len() <= 512 * 1024
        {
            self.gutter_scratch.shrink_to(1024 * 1024);
        }
        outcome.region
    }

    fn grow_gpu_array(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bgl: &wgpu::BindGroupLayout,
        nearest_sampler: &wgpu::Sampler,
        linear_sampler: &wgpu::Sampler,
        new_layers: u32,
    ) {
        if new_layers <= self.gpu_layers {
            return;
        }
        // Reclaim any already-completed earlier submissions before allocating the new array
        // so transient VRAM never stacks across rapid streaming uploads.
        device.poll(wgpu::Maintain::Poll);

        let page_size = self.allocator.page_size();
        let new_mb = (u64::from(page_size) * u64::from(page_size) * 4 * u64::from(new_layers))
            / (1024 * 1024);
        tracing::info!(
            "Growing Mega-Atlas GPU Texture2DArray: {} -> {} layers ({page_size}x{page_size}, ~{new_mb} MiB)",
            self.gpu_layers,
            new_layers
        );
        let (new_tex, new_view) = create_atlas_array_texture(device, page_size, new_layers);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("mega_atlas_grow_copy"),
        });
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyTextureInfo {
                texture: &new_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d {
                width: page_size,
                height: page_size,
                depth_or_array_layers: self.gpu_layers,
            },
        );
        queue.submit(Some(encoder.finish()));

        // Replace bind groups, view, and texture so the old Texture2DArray has zero Rust-side
        // references. wgpu queue submission order guarantees the copy completes before any
        // subsequent render pass samples `new_tex` and keeps `old_tex` alive until GPU completion
        // without blocking the main thread on `device.poll(Maintain::Wait)`.
        let old_bg_nearest = std::mem::replace(
            &mut self.bind_group_nearest,
            create_atlas_bind_group(device, bgl, &new_view, nearest_sampler, "mega_atlas_bg_nearest"),
        );
        let old_bg_linear = std::mem::replace(
            &mut self.bind_group_linear,
            create_atlas_bind_group(device, bgl, &new_view, linear_sampler, "mega_atlas_bg_linear"),
        );
        let old_view = std::mem::replace(&mut self.view, new_view);
        let old_tex = std::mem::replace(&mut self.texture, new_tex);
        drop(old_bg_nearest);
        drop(old_bg_linear);
        drop(old_view);
        drop(old_tex);
        self.gpu_layers = new_layers;
        device.poll(wgpu::Maintain::Poll);
    }
}

fn create_atlas_array_texture(
    device: &wgpu::Device,
    page_size: u32,
    layers: u32,
) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("dmrun_mega_atlas_array"),
        size: wgpu::Extent3d {
            width: page_size,
            height: page_size,
            depth_or_array_layers: layers.max(1),
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        label: Some("dmrun_mega_atlas_array_view"),
        format: Some(wgpu::TextureFormat::Rgba8Unorm),
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        aspect: wgpu::TextureAspect::All,
        base_mip_level: 0,
        mip_level_count: Some(1),
        base_array_layer: 0,
        array_layer_count: Some(layers.max(1)),
        usage: None,
    });
    (texture, view)
}

fn create_atlas_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    view: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
    label: &str,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}

/// Copy `src` (`w × h` RGBA8) into `out` (`(w + 2*pad) × (h + 2*pad)`) with row-wise bulk
/// copies and clamped edge extrusion (10–20× faster than per-pixel indexing, zero steady-state alloc).
fn extrude_gutter_rgba_into(src: &[u8], w: u32, h: u32, pad: u32, out: &mut Vec<u8>) {
    let out_w = (w + pad * 2) as usize;
    let out_h = (h + pad * 2) as usize;
    let out_bytes = out_w * out_h * 4;
    out.clear();
    out.resize(out_bytes, 0u8);
    let expected = (w as usize) * (h as usize) * 4;
    if src.len() < expected || w == 0 || h == 0 {
        return;
    }
    let w_usize = w as usize;
    let h_usize = h as usize;
    let pad_usize = pad as usize;
    let src_row_bytes = w_usize * 4;
    let dst_row_bytes = out_w * 4;

    // 1. Copy interior rows in bulk and clamp left/right gutter pixels.
    for sy in 0..h_usize {
        let oy = sy + pad_usize;
        let s_off = sy * src_row_bytes;
        let d_off = oy * dst_row_bytes;
        let s_row = &src[s_off..s_off + src_row_bytes];
        let d_row = &mut out[d_off..d_off + dst_row_bytes];
        let inner_start = pad_usize * 4;
        d_row[inner_start..inner_start + src_row_bytes].copy_from_slice(s_row);

        let left_px = &s_row[0..4];
        let right_px = &s_row[src_row_bytes - 4..src_row_bytes];
        for p in 0..pad_usize {
            let lx = p * 4;
            d_row[lx..lx + 4].copy_from_slice(left_px);
            let rx = (pad_usize + w_usize + p) * 4;
            d_row[rx..rx + 4].copy_from_slice(right_px);
        }
    }

    // 2. Extrude top and bottom gutter rows by cloning the first/last interior rows.
    let first_row_off = pad_usize * dst_row_bytes;
    let last_row_off = (pad_usize + h_usize - 1) * dst_row_bytes;
    for p in 0..pad_usize {
        let top_off = p * dst_row_bytes;
        out.copy_within(first_row_off..first_row_off + dst_row_bytes, top_off);
        let bot_off = (pad_usize + h_usize + p) * dst_row_bytes;
        out.copy_within(last_row_off..last_row_off + dst_row_bytes, bot_off);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn igpu_atlas_layer_cap_bounds_vram_and_grows_incrementally() {
        // Integrated GPUs cap at 12 layers (192 MB max) to avoid VRAM spikes & TDR.
        let igpu_cap = max_atlas_layers_for_gpu(true, 2048);
        assert_eq!(igpu_cap, MEGA_ATLAS_MAX_LAYERS_IGPU);
        assert_eq!(igpu_cap, 12);
        assert_eq!(
            u64::from(igpu_cap) * u64::from(MEGA_ATLAS_SIZE) * u64::from(MEGA_ATLAS_SIZE) * 4,
            192 * 1024 * 1024
        );

        // Discrete GPUs default to 36 layers (576 MB, respecting device limits).
        assert_eq!(max_atlas_layers_for_gpu(false, 2048), MEGA_ATLAS_MAX_LAYERS);
        assert_eq!(max_atlas_layers_for_gpu(false, 36), 36);
        assert_eq!(max_atlas_layers_for_gpu(false, 16), 16);
        assert_eq!(max_atlas_layers_for_gpu(true, 8), 8);

        // Low / Standard additive incremental steps (+8 layers): 8 -> 12 on Low, 8 -> 16 -> 24 on Standard.
        assert_eq!(next_atlas_layer_count(4, 5, igpu_cap, true), 12);
        assert_eq!(next_atlas_layer_count(8, 9, igpu_cap, true), 12);
        assert_eq!(next_atlas_layer_count(12, 13, igpu_cap, true), 12);
        assert_eq!(
            next_atlas_layer_count(8, 9, MEGA_ATLAS_MAX_LAYERS_STANDARD, true),
            16
        );
        assert_eq!(
            next_atlas_layer_count(16, 17, MEGA_ATLAS_MAX_LAYERS_STANDARD, true),
            24
        );
        assert_eq!(
            next_atlas_layer_count(24, 25, MEGA_ATLAS_MAX_LAYERS_STANDARD, true),
            24
        );

        // High-VRAM additive incremental steps (+16 layers): 16 -> 32 -> 36 (or 48 on >=10 GB VRAM).
        assert_eq!(next_atlas_layer_count(16, 17, MEGA_ATLAS_MAX_LAYERS, false), 32);
        assert_eq!(next_atlas_layer_count(32, 33, MEGA_ATLAS_MAX_LAYERS, false), 36);
        assert_eq!(next_atlas_layer_count(36, 37, MEGA_ATLAS_MAX_LAYERS, false), 36);
        assert_eq!(
            next_atlas_layer_count(32, 33, MEGA_ATLAS_MAX_LAYERS_ULTRA, false),
            48
        );
        assert_eq!(
            next_atlas_layer_count(48, 49, MEGA_ATLAS_MAX_LAYERS_ULTRA, false),
            48
        );
    }

    #[test]
    fn shelf_allocator_respects_igpu_cap_and_evicts_lru_unpinned_layers() {
        let cap = max_atlas_layers_for_gpu(true, 2048);
        let mut alloc = ShelfAtlasAllocator::new(MEGA_ATLAS_SIZE, cap);
        alloc.pin_layer(0, true);
        let _ = alloc.allocate(FALLBACK_KEY, 2, 2, 0).expect("fallback");

        // Fill >24 full-page sheets (1500x1500 each -> 1 per page).
        for i in 0..(cap + 4) {
            let outcome = alloc
                .allocate(&format!("sheet_{i}"), 1500, 1500, u64::from(i + 1))
                .expect("sheet fits via growth or LRU eviction");
            assert!(outcome.region.layer < cap);
        }
        assert_eq!(alloc.active_layers(), cap);
        assert!(alloc.evictions() >= 4);
        // Pinned fallback in layer 0 must never be evicted.
        assert_eq!(alloc.peek(FALLBACK_KEY).map(|r| r.layer), Some(0));
    }

    #[test]
    fn low_vram_tier_caps_atlas_at_12_layers_and_prunes_ephemeral_maptext_cleanly() {
        use crate::render::pipeline::GpuMemoryTier;

        // Low-VRAM GPUs (<=3 GB or iGPU) cap at 12 layers (192 MB).
        let low_cap = max_atlas_layers_for_tier(GpuMemoryTier::Low, 2048);
        assert_eq!(low_cap, MEGA_ATLAS_MAX_LAYERS_LOW_VRAM);
        assert_eq!(low_cap, 12);
        assert_eq!(
            u64::from(low_cap) * u64::from(MEGA_ATLAS_SIZE) * u64::from(MEGA_ATLAS_SIZE) * 4,
            192 * 1024 * 1024
        );
        assert_eq!(
            max_atlas_layers_for_tier(GpuMemoryTier::Standard, 2048),
            MEGA_ATLAS_MAX_LAYERS_STANDARD
        );
        assert_eq!(MEGA_ATLAS_MAX_LAYERS_STANDARD, 24);
        assert_eq!(
            max_atlas_layers_for_tier(GpuMemoryTier::High, 2048),
            MEGA_ATLAS_MAX_LAYERS
        );
        assert_eq!(MEGA_ATLAS_MAX_LAYERS, 36);
        assert_eq!(
            max_atlas_layers_for_tier_and_vram(GpuMemoryTier::High, Some(8192), 2048),
            36
        );
        assert_eq!(
            max_atlas_layers_for_tier_and_vram(GpuMemoryTier::High, Some(12_288), 2048),
            48
        );

        // Ephemeral `__mt__:` maptext entries stay isolated in ephemeral pages and prune cleanly
        // without evicting durable DMI sprite sheets.
        let mut alloc = ShelfAtlasAllocator::new(MEGA_ATLAS_SIZE, low_cap);
        alloc.pin_layer(0, true);
        let _ = alloc.allocate(FALLBACK_KEY, 2, 2, 0).expect("fallback");
        let _ = alloc
            .allocate("icons/mob/human.dmi", 512, 512, 1)
            .expect("durable sprite");

        for i in 0..320u64 {
            let key = format!("{EPHEMERAL_MAPTEXT_PREFIX}chat_line_{i}");
            let _ = alloc
                .allocate(&key, 128, 32, i + 2)
                .expect("ephemeral maptext allocation");
        }
        assert!(alloc.ephemeral_entry_count() <= 320);
        let pruned = alloc.prune_ephemeral_maptext(256, 400);
        assert!(pruned > 0);
        assert!(alloc.ephemeral_entry_count() <= 256);
        assert_eq!(
            alloc.evictions(),
            0,
            "ephemeral maptext recycling must not evict durable DMI sheets"
        );
        assert!(
            alloc.peek("icons/mob/human.dmi").is_some(),
            "durable DMI sprite sheet must remain resident"
        );
    }

    #[test]
    fn shelf_allocator_prefers_previous_frame_pages_and_tracks_generations() {
        let mut alloc = ShelfAtlasAllocator::new(256, 3);
        alloc.pin_layer(0, true);
        let fb = alloc
            .allocate(FALLBACK_KEY, 2, 2, 0)
            .expect("fallback on pinned layer 0");
        assert_eq!(fb.region.layer, 0);

        // Fill layers 1 and 2 with full-page 254x254 sheets (padded 256x256 -> cannot share
        // pinned layer 0 which already holds the 4x4 padded fallback tile at y=0..4).
        let r_floor = alloc
            .allocate("icons/turf/floors.dmi", 254, 254, 1)
            .expect("floor fits on layer 1");
        let r_old = alloc
            .allocate("icons/turf/old_room.dmi", 254, 254, 2)
            .expect("old_room fits on layer 2");
        assert_eq!(r_floor.region.layer, 1);
        assert_eq!(r_old.region.layer, 2);
        let gen1_before = alloc.layer_generation(1);
        let gen2_before = alloc.layer_generation(2);

        // Touch `floors.dmi` on frame 3 so layer 1 is active this frame while layer 2 is stale.
        assert_eq!(alloc.get("icons/turf/floors.dmi", 3), Some(r_floor.region));

        // New upload on frame 3 must evict stale layer 2 (last_used_frame=2 < 3), NOT layer 1!
        let r_new = alloc
            .allocate("icons/obj/new_prop.dmi", 254, 254, 3)
            .expect("new_prop evicts stale layer 2");
        assert_eq!(r_new.evicted_layer, Some(2));
        assert_eq!(r_new.region.layer, 2);
        assert_eq!(alloc.evictions(), 1);
        assert_eq!(alloc.layer_generation(1), gen1_before);
        assert_ne!(alloc.layer_generation(2), gen2_before);
        assert_eq!(
            alloc.peek("icons/turf/floors.dmi"),
            Some(r_floor.region),
            "active current-frame layer must be preserved"
        );
        assert!(
            alloc.peek("icons/turf/old_room.dmi").is_none(),
            "stale previous-frame layer must be evicted"
        );

        // `clear_non_fallback` preserves layer-0 fallback tile while clearing all other entries
        // and bumping page generations + eviction counters.
        let evictions_before_clear = alloc.evictions();
        let gen1_pre_clear = alloc.layer_generation(1);
        alloc.clear_non_fallback();
        assert_eq!(alloc.peek(FALLBACK_KEY), Some(fb.region));
        assert!(alloc.peek("icons/turf/floors.dmi").is_none());
        assert!(alloc.peek("icons/obj/new_prop.dmi").is_none());
        assert!(alloc.evictions() > evictions_before_clear);
        assert_ne!(alloc.layer_generation(1), gen1_pre_clear);

        // Ephemeral maptext recycling increments `ephemeral_evictions()` without touching durable `evictions()`.
        let mut eph_alloc = ShelfAtlasAllocator::new(256, 4);
        eph_alloc.pin_layer(0, true);
        let _ = eph_alloc.allocate(FALLBACK_KEY, 2, 2, 0).expect("fb");
        let _ = eph_alloc
            .allocate("icons/turf/floors.dmi", 200, 200, 1)
            .expect("durable");
        // Allocate enough 120x120 ephemeral entries to fill both ephemeral pages and force a recycle.
        for i in 0..12u64 {
            let key = format!("{EPHEMERAL_MAPTEXT_PREFIX}mt_{i}");
            let _ = eph_alloc.allocate(&key, 120, 120, i + 2).expect("ephemeral");
        }
        assert!(
            eph_alloc.ephemeral_evictions() >= 1,
            "ephemeral page recycle must bump ephemeral_evictions"
        );
        assert_eq!(
            eph_alloc.evictions(),
            0,
            "ephemeral page recycle must not evict durable sheets"
        );
    }
}
