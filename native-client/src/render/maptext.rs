//! BYOND `maptext` HTML/CSS parser & RGBA8 software rasterizer backed by `egui::epaint::text::Fonts`.
//!
//! Rasterizes rich BYOND `maptext` (status display LEDs, runechat, screentips, HUD counters,
//! nameplates) with:
//! - Full HTML/CSS subset (`<span>`, `<div>`, `<p>`, `<center>`, `<font>`, `<b>`, `<i>`, `<u>`, `<s>`,
//!   `<br>`, `<small>`, `<big>`, `<h1>`-`<h3>`, entities, `align`, `valign`, `color`,
//!   `background-color`, `font` shorthand, `font-size`, `font-family` fallback chains,
//!   `font-weight`, `font-style`, `text-align`, `vertical-align`, `line-height`, `text-transform`,
//!   `-dm-text-outline`)
//! - Full `.dmf` skin stylesheet support (`#maptext`/map defaults + `.maptext`, `.center`,
//!   `.context`, `.subcontext`, `.small`, `.big`, etc. class rules)
//! - Custom BYOND `font_resource` & skin `.ttf`/`.otf`/`.ttc`/`.woff` registration with SFNT
//!   `name`-table family extraction (`register_font_resource`, `register_font_with_aliases`)
//! - Crisp pixel-font integer-scale rasterization (matching Web client `maptext.ts`) +
//!   automatic system CJK font discovery fallback
//! - LRU cache keyed by `(html, width, height, font_rev, scale)` uploading straight into
//!   `GpuMegaAtlas` so maptext participates in exact plane, layer, `KEEP_TOGETHER` group,
//!   transform, and filter order.

use egui::epaint::text::{FontData, FontDefinitions, FontFamily, FontId, Fonts, LayoutJob, TextFormat};
use egui::{Align, Color32, Stroke};
use flate2::read::ZlibDecoder;
use lru::LruCache;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::num::NonZeroUsize;
use std::sync::Arc;

const MAX_MAPTEXT_CACHE_ENTRIES: usize = 384;
/// Default byte ceiling for cached rasterized `maptext` RGBA buffers (32 MiB) so hundreds of large
/// screentips/runechat bubbles can never balloon process RAM.
pub const DEFAULT_MAPTEXT_CACHE_BYTES: usize = 32 * 1024 * 1024;
/// Tighter raster cache budget on `GpuMemoryTier::Low` devices (`16 MiB`).
pub const LOW_VRAM_MAPTEXT_CACHE_BYTES: usize = 16 * 1024 * 1024;
/// Default `egui::epaint::text::Fonts` glyph atlas side length (`4096`).
pub const DEFAULT_MAPTEXT_GLYPH_ATLAS_SIZE: usize = 4096;
/// Tighter glyph atlas side length on `GpuMemoryTier::Low` devices (`2048`).
pub const LOW_VRAM_MAPTEXT_GLYPH_ATLAS_SIZE: usize = 2048;
/// Tight-crop large maptext canvases (`> 128x128` pixels) down to their visible glyph+outline
/// bounding box so 480x480/608x480 HiDPI screentips consume ~20 KB instead of 8–15 MB in RAM & VRAM!
const MAPTEXT_CROP_PIXEL_THRESHOLD: usize = 128 * 128;
/// Fits comfortably inside a 2048x2048 Mega-Atlas page with 1px gutters so 480x480 / 608x480
/// screentips can rasterize up to 3x-4x without clipping or aspect distortion.
const MAX_MAPTEXT_DIM: u32 = 2040;
const MAX_FONT_FILE_BYTES: u64 = 36 * 1024 * 1024;
/// Upper bound for local OS Super-OTC CJK collections (e.g. `SourceHanSans.ttc` ~112 MiB) when
/// no smaller local CJK font is available. Network-supplied BYOND fonts still enforce
/// `MAX_FONT_FILE_BYTES`.
const MAX_SYSTEM_CJK_FONT_BYTES: u64 = 160 * 1024 * 1024;
const MAX_WOFF_EXPANDED_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaptextHAlign {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaptextVAlign {
    Bottom,
    Middle,
    Top,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaptextTransform {
    None,
    Uppercase,
    Lowercase,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MaptextStyle {
    pub color: [u8; 4],
    pub background: Option<[u8; 4]>,
    pub font_size: f32,
    /// Primary normalized font family name (synced with `font_families.first()`).
    pub font_family: Option<String>,
    /// Ordered CSS `font-family` fallback list (normalized lowercase names).
    pub font_families: Vec<String>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
    pub halign: MaptextHAlign,
    pub valign: MaptextVAlign,
    pub outline_px: u8,
    pub outline_color: [u8; 4],
    pub outline_square: bool,
    /// Absolute line-height in logical px (when specified in `px`/`pt`).
    pub line_height: Option<f32>,
    /// Relative line-height multiplier (when specified as unitless/`em`/`%`), evaluated against
    /// each run's active `font_size` so nested `<span class="big">` scales properly.
    pub line_height_mult: Option<f32>,
    pub text_transform: MaptextTransform,
}

impl Default for MaptextStyle {
    fn default() -> Self {
        Self {
            color: [255, 255, 255, 255],
            background: None,
            font_size: 10.0,
            font_family: None,
            font_families: Vec::new(),
            bold: false,
            italic: false,
            underline: false,
            strikethrough: false,
            halign: MaptextHAlign::Left,
            valign: MaptextVAlign::Bottom,
            outline_px: 0,
            outline_color: [0, 0, 0, 255],
            outline_square: false,
            line_height: None,
            line_height_mult: None,
            text_transform: MaptextTransform::None,
        }
    }
}

impl MaptextStyle {
    fn set_font_families(&mut self, families: Vec<String>) {
        if families.is_empty() {
            return;
        }
        self.font_family = families.first().cloned();
        self.font_families = families;
    }

    fn effective_font_families(&self) -> Vec<&str> {
        if !self.font_families.is_empty() {
            self.font_families.iter().map(String::as_str).collect()
        } else if let Some(fam) = self.font_family.as_deref() {
            vec![fam]
        } else {
            Vec::new()
        }
    }

    fn effective_line_height_scaled(&self, effective_font_size: f32, fallback_scale: f32) -> Option<f32> {
        self.line_height
            .map(|lh| (lh * fallback_scale).clamp(4.0, 128.0))
            .or_else(|| {
                self.line_height_mult
                    .map(|m| (effective_font_size * m).clamp(4.0, 128.0))
            })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MaptextRun {
    pub text: String,
    pub style: MaptextStyle,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedMaptext {
    pub runs: Vec<MaptextRun>,
    pub halign: MaptextHAlign,
    pub valign: MaptextVAlign,
    pub outline_px: u8,
    pub outline_color: [u8; 4],
    pub outline_square: bool,
}

#[derive(Debug, Clone)]
pub struct RasterizedMaptext {
    /// Deterministic Mega-Atlas cache key (`"__mt__:<hex>"`).
    pub atlas_key: String,
    /// Rasterized (possibly tightly cropped) texture dimensions in physical pixels (`1..=2040`).
    pub width: u32,
    pub height: u32,
    /// Logical draw size `(w, h)` of this cropped texture quad.
    pub logical_w: f32,
    pub logical_h: f32,
    /// Logical offset `(x, y)` from the original `MaptextOp` bottom-left corner (+Y up) to the
    /// cropped quad's bottom-left corner (`0.0, 0.0` when uncropped).
    pub logical_offset_x: f32,
    pub logical_offset_y: f32,
    /// Original uncropped `MaptextOp` logical bounds `(lw, lh)` (for affine transform pivoting).
    pub orig_logical_w: f32,
    pub orig_logical_h: f32,
    /// Straight-alpha RGBA8 pixels (top-down row order).
    pub rgba: Vec<u8>,
    /// True when rasterized with pixel-art fonts (compositor should use nearest filtering).
    pub pixelated: bool,
}

static COVERAGE: std::sync::LazyLock<[f32; 256]> =
    std::sync::LazyLock::new(|| std::array::from_fn(|i| (i as f32 / 255.).powf(0.85)));

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct CacheKey {
    html_hash: u64,
    html_len: usize,
    w_px: u32,
    h_px: u32,
    font_rev: u64,
    scale_milli: u16,
    pixel_scale: u8,
}

struct CachedEntry {
    html: String,
    raster: Arc<RasterizedMaptext>,
}

/// Stateful BYOND `maptext` font manager & rasterizer with LRU texture caching.
pub struct MaptextEngine {
    base_style: MaptextStyle,
    /// Skin `.dmf` CSS class rules (lowercase class name -> CSS declaration body).
    skin_classes: HashMap<String, String>,
    /// Deduplicated font binary storage keyed by content hash (shared `Arc<FontData>` avoids
    /// double-cloning multi-MB font blobs whenever `ensure_fonts` rebuilds `FontDefinitions`!).
    font_blobs: HashMap<u64, Arc<FontData>>,
    /// Normalized lowercase family name -> blob hash in `font_blobs`.
    custom_fonts: HashMap<String, u64>,
    /// Normalized lowercase family names treated as crisp pixel-art fonts.
    pixel_families: HashSet<String>,
    /// Dynamic composite fallback chains built for multi-family CSS lists.
    registered_chains: HashMap<String, Vec<String>>,
    cjk_fallback: Option<(String, Arc<FontData>)>,
    cjk_synced: bool,
    fonts: LruCache<u16, Fonts>,
    #[cfg(test)]
    parse_count: usize,
    font_rev: u64,
    glyph_atlas_size: usize,
    max_cache_bytes: usize,
    cache: LruCache<CacheKey, CachedEntry>,
    cache_bytes: usize,
}

impl Default for MaptextEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl MaptextEngine {
    pub fn new() -> Self {
        Self::with_memory_budget(
            DEFAULT_MAPTEXT_GLYPH_ATLAS_SIZE,
            DEFAULT_MAPTEXT_CACHE_BYTES,
        )
    }

    /// Construct a `MaptextEngine` with explicit glyph atlas side length (e.g. `2048` on
    /// `GpuMemoryTier::Low`) and raster RGBA cache byte cap (e.g. `16 MiB` on Low VRAM).
    pub fn with_memory_budget(glyph_atlas_size: usize, max_cache_bytes: usize) -> Self {
        // Kick off system CJK font discovery on a background worker thread so
        // `WgpuCompositor::new_for_gpu()` NEVER synchronously reads ~20 MiB `msyh.ttc`
        // from disk on the UI thread during window startup.
        start_system_cjk_probe_async();
        let (cjk_fallback, cjk_synced) = match SYSTEM_CJK_FONT.get() {
            Some(loaded) => (loaded.clone(), true),
            None => (None, false),
        };
        Self {
            base_style: MaptextStyle::default(),
            skin_classes: HashMap::new(),
            font_blobs: HashMap::new(),
            custom_fonts: HashMap::new(),
            pixel_families: HashSet::new(),
            registered_chains: HashMap::new(),
            cjk_fallback,
            cjk_synced,
            fonts: LruCache::new(NonZeroUsize::new(3).unwrap()),
            #[cfg(test)]
            parse_count: 0,
            font_rev: 1,
            glyph_atlas_size: glyph_atlas_size.clamp(512, 4096),
            max_cache_bytes: max_cache_bytes.max(1024 * 1024),
            cache: LruCache::new(NonZeroUsize::new(MAX_MAPTEXT_CACHE_ENTRIES).unwrap()),
            cache_bytes: 0,
        }
    }

    /// Non-blocking pickup of the background system CJK fallback font probe.
    /// Once the worker thread finishes, clears stale glyph/raster caches and bumps
    /// `font_rev` so any CJK maptext rendered before the font loaded re-rasterizes cleanly.
    fn sync_cjk_fallback(&mut self) {
        if self.cjk_synced {
            return;
        }
        let Some(loaded) = SYSTEM_CJK_FONT.get() else {
            return;
        };
        self.cjk_synced = true;
        if let Some(font) = loaded.clone() {
            self.cjk_fallback = Some(font);
            self.fonts.clear();
            self.cache.clear();
            self.cache_bytes = 0;
            self.font_rev = self.font_rev.wrapping_add(1);
        }
    }

    #[cfg(test)]
    pub(crate) fn wait_for_cjk_fallback_for_test(&mut self) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while SYSTEM_CJK_FONT.get().is_none() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        self.sync_cjk_fallback();
    }

    /// Configured glyph atlas texture dimension (`2048` on low-VRAM, `4096` default).
    #[inline]
    pub fn glyph_atlas_size(&self) -> usize {
        self.glyph_atlas_size
    }

    /// Configured rasterized maptext RAM cache ceiling in bytes.
    #[inline]
    pub fn max_cache_bytes(&self) -> usize {
        self.max_cache_bytes
    }

    /// Monotonic font/style revision (bumped when fonts, skin CSS, or async CJK fallback change).
    #[inline]
    pub fn revision(&self) -> u64 {
        if !self.cjk_synced && SYSTEM_CJK_FONT.get().is_some_and(Option::is_some) {
            self.font_rev.wrapping_add(1)
        } else {
            self.font_rev
        }
    }

    /// Synchronize any completed background system CJK font probe and return the active
    /// `font_rev` that subsequent `rasterize()` calls in this frame will use.
    #[inline]
    pub(crate) fn sync_cjk_fallback_and_revision(&mut self) -> u64 {
        self.sync_cjk_fallback();
        self.font_rev
    }

    /// Number of unique registered BYOND font blobs.
    pub fn custom_font_count(&self) -> usize {
        self.font_blobs.len()
    }

    /// Whether a given font family name (case-insensitive) is registered.
    pub fn has_font_family(&self, family: &str) -> bool {
        let norm = normalize_font_family(family);
        !norm.is_empty() && self.custom_fonts.contains_key(&norm)
    }

    /// Number of parsed `.dmf` skin CSS class rules (e.g. `.maptext`, `.context`, `.subcontext`).
    pub fn skin_class_count(&self) -> usize {
        self.skin_classes.len()
    }

    /// Whether a system CJK fallback font has finished loading from disk.
    pub fn has_cjk_fallback(&self) -> bool {
        self.cjk_fallback.is_some() || SYSTEM_CJK_FONT.get().is_some_and(Option::is_some)
    }

    /// Register custom BYOND `font_resource` / skin font bytes (TTF/OTF/TTC/WOFF) under `name`
    /// plus all internal SFNT `name`-table family aliases.
    /// Returns `true` if the bytes look like a valid font face and were installed.
    pub fn register_font_resource(&mut self, name: impl AsRef<str>, bytes: Vec<u8>) -> bool {
        self.register_font_with_aliases(name, &[], bytes)
    }

    /// Register custom BYOND font bytes with explicit `@font-face` / resource aliases in addition
    /// to the SFNT `name` table family aliases extracted from the font file itself.
    pub fn register_font_with_aliases(
        &mut self,
        name: impl AsRef<str>,
        aliases: &[String],
        bytes: Vec<u8>,
    ) -> bool {
        let sfnt_bytes = match normalize_font_bytes(bytes) {
            Some(b) => b,
            None => return false,
        };

        let raw_name = name.as_ref().trim();
        let mut family_candidates: Vec<String> = Vec::new();
        let push_candidate = |out: &mut Vec<String>, s: &str| {
            let norm = normalize_font_family(s);
            if !norm.is_empty() && !out.contains(&norm) {
                out.push(norm);
            }
        };

        // 1. Explicit `@font-face` aliases first.
        for alias in aliases {
            push_candidate(&mut family_candidates, alias);
        }
        // 2. Internal SFNT `name` table family names (NameID 1, 16, fallback 4).
        let sfnt_names = extract_sfnt_families(&sfnt_bytes);
        for fam in &sfnt_names {
            push_candidate(&mut family_candidates, fam);
        }
        // 3. Caller-supplied name & filename stem variants (e.g. `TinyUnicode.ttf` -> `tinyunicode`,
        //    `Grand9K_Pixel.ttf` -> `grand9k pixel`).
        if !raw_name.is_empty() {
            let basename = raw_name
                .replace('\\', "/")
                .rsplit('/')
                .next()
                .unwrap_or(raw_name)
                .to_string();
            let stem = strip_font_extension(&basename);
            push_candidate(&mut family_candidates, stem);
            let spaced = stem.replace('_', " ");
            push_candidate(&mut family_candidates, &spaced);
            push_candidate(&mut family_candidates, raw_name);
        }

        // 4. Short `Fusion Pixel Npx` aliases (matching `client/src/maptext.ts`).
        let extra_aliases: Vec<String> = family_candidates
            .iter()
            .filter_map(|cand| fusion_pixel_short_alias(cand))
            .collect();
        for alias in extra_aliases {
            push_candidate(&mut family_candidates, &alias);
        }

        if family_candidates.is_empty() {
            return false;
        }

        let is_pixel = is_pixel_font_resource(raw_name, &family_candidates);
        let blob_hash = hash_bytes64(&sfnt_bytes);

        let mut changed = false;
        if !self.font_blobs.contains_key(&blob_hash) {
            self.font_blobs
                .insert(blob_hash, Arc::new(FontData::from_owned(sfnt_bytes)));
            changed = true;
        }
        for fam in family_candidates {
            if self.custom_fonts.get(&fam).copied() != Some(blob_hash) {
                self.custom_fonts.insert(fam.clone(), blob_hash);
                changed = true;
            }
            if is_pixel {
                self.pixel_families.insert(fam);
            }
        }

        if changed {
            self.fonts.clear();
            self.registered_chains.clear();
            self.cache.clear();
            self.cache_bytes = 0;
            self.font_rev = self.font_rev.wrapping_add(1);
        }
        true
    }

    /// Apply default `.dmf` skin `map.style` (and optional `#maptext { ... }` / bare base rules).
    ///
    /// Parses ALL `.classname { ... }` rules (`.maptext`, `.center`, `.context`, `.subcontext`,
    /// `.small`, `.big`, etc.) so each HTML element resolves its true BYOND/TG CSS classes instead
    /// of leaking `.maptext` onto status displays or discarding `.context`/`.subcontext`!
    pub fn set_skin_maptext_style(&mut self, css: &str) {
        let mut base = MaptextStyle::default();
        let mut classes: HashMap<String, String> = HashMap::new();
        parse_skin_stylesheet(css, &mut base, &mut classes);

        if base != self.base_style || classes != self.skin_classes {
            self.base_style = base;
            self.skin_classes = classes;
            self.cache.clear();
            self.cache_bytes = 0;
            self.font_rev = self.font_rev.wrapping_add(1);
        }
    }

    /// Configure `.dmf` MAP control default `font-family` and `font-size` together with `map.style`.
    pub fn set_skin_map_defaults(
        &mut self,
        font_family: Option<&str>,
        font_size: Option<&str>,
        style_css: &str,
    ) {
        let mut combined = String::new();
        let mut defaults = String::new();
        if let Some(fam) = font_family.map(str::trim).filter(|s| !s.is_empty()) {
            if fam.contains(',') || fam.starts_with('"') || fam.starts_with('\'') {
                defaults.push_str(&format!("font-family:{fam};"));
            } else {
                defaults.push_str(&format!("font-family:\"{fam}\";"));
            }
        }
        if let Some(sz) = font_size.map(str::trim).filter(|s| !s.is_empty()) {
            let has_unit = sz.bytes().any(|b| b.is_ascii_alphabetic() || b == b'%');
            if has_unit {
                defaults.push_str(&format!("font-size:{sz};"));
            } else {
                defaults.push_str(&format!("font-size:{sz}pt;"));
            }
        }
        if !defaults.is_empty() {
            combined.push_str(&format!("#maptext{{{defaults}}}\n"));
        }
        combined.push_str(style_css);
        self.set_skin_maptext_style(&combined);
    }

    fn resolve_chain_for(&mut self, families: &[&str]) -> (FontFamily, bool, f32) {
        let mut matched_keys: Vec<String> = Vec::new();
        let mut wants_mono = false;
        let mut is_pixel = false;
        let mut primary_family: Option<String> = None;

        for raw in families {
            let norm = normalize_font_family(raw);
            if norm.is_empty() {
                continue;
            }
            if primary_family.is_none() {
                primary_family = Some(norm.clone());
            }
            if let Some(&blob_hash) = self.custom_fonts.get(&norm) {
                if self
                    .font_blobs
                    .get(&blob_hash)
                    .is_some_and(|b| is_parseable_sfnt(&b.font))
                {
                    let data_key = format!("__dm_{blob_hash:016x}");
                    if !matched_keys.contains(&data_key) {
                        matched_keys.push(data_key);
                    }
                    if self.pixel_families.contains(&norm) {
                        is_pixel = true;
                    }
                }
            } else if matches!(
                norm.as_str(),
                "monospace" | "courier" | "courier new" | "consolas" | "fixedsys"
            ) {
                wants_mono = true;
            }
        }

        if matched_keys.is_empty() {
            let fallback = if wants_mono {
                FontFamily::Monospace
            } else {
                FontFamily::Proportional
            };
            // `TinyUnicode` (used by TG/SPLURT 32x32 LED status displays at `12pt` / `16px`)
            // has ultra-compact glyph advances (~0.31 em) and short cap-height (~0.44 em) — roughly
            // 55% the width/height of standard proportional fallback fonts (Ubuntu-Light).
            // Compensate the fallback font size when `TinyUnicode` / `Small Fonts` is the primary
            // requested family and not yet loaded so `ETA` / `00:02` never wraps onto two lines or
            // spills out of 32x32 status displays.
            let fallback_scale = match primary_family.as_deref() {
                Some(p)
                    if p == "tinyunicode"
                        || p == "tiny unicode"
                        || p.starts_with("tinyunicode ")
                        || p == "small fonts" =>
                {
                    0.55
                }
                _ => 1.0,
            };
            return (fallback, false, fallback_scale);
        }

        let chain_name = format!(
            "__chain:{}{}",
            matched_keys.join("|"),
            if wants_mono { "|mono" } else { "" }
        );
        if !self.registered_chains.contains_key(&chain_name) {
            self.registered_chains
                .insert(chain_name.clone(), matched_keys);
            // Force `ensure_fonts` to rebuild definitions with this composite chain.
            self.fonts.clear();
        }
        (FontFamily::Name(Arc::from(chain_name.as_str())), is_pixel, 1.0)
    }

    fn ensure_fonts(&mut self, scale: f32) -> &Fonts {
        self.sync_cjk_fallback();
        let scale_clamped = scale.clamp(1.0, 4.0);
        let scale_milli = (scale_clamped * 1000.0).round() as u16;
        if !self.fonts.contains(&scale_milli) {
            let mut defs = FontDefinitions::default();

            let mut cjk_key: Option<String> = None;
            if let Some((name, font_data)) = &self.cjk_fallback {
                if is_parseable_sfnt_face(&font_data.font, font_data.index) {
                    let key = format!("__cjk_{name}");
                    defs.font_data.insert(key.clone(), Arc::clone(font_data));
                    if let Some(prop) = defs.families.get_mut(&FontFamily::Proportional) {
                        prop.push(key.clone());
                    }
                    if let Some(mono) = defs.families.get_mut(&FontFamily::Monospace) {
                        mono.push(key.clone());
                    }
                    cjk_key = Some(key);
                }
            }

            let base_prop = defs
                .families
                .get(&FontFamily::Proportional)
                .cloned()
                .unwrap_or_default();
            let base_mono = defs
                .families
                .get(&FontFamily::Monospace)
                .cloned()
                .unwrap_or_default();

            // Register each unique parseable font blob ONCE via shared `Arc<FontData>` (zero byte copies!).
            let mut valid_blobs: HashSet<u64> = HashSet::new();
            for (&blob_hash, font_data) in &self.font_blobs {
                if !is_parseable_sfnt(&font_data.font) {
                    continue;
                }
                let data_key = format!("__dm_{blob_hash:016x}");
                defs.font_data.insert(data_key, Arc::clone(font_data));
                valid_blobs.insert(blob_hash);
            }

            // Register single-family entries.
            for (family_norm, &blob_hash) in &self.custom_fonts {
                if !valid_blobs.contains(&blob_hash) {
                    continue;
                }
                let data_key = format!("__dm_{blob_hash:016x}");
                let mut chain = vec![data_key];
                if let Some(ck) = &cjk_key {
                    chain.push(ck.clone());
                }
                chain.extend(base_prop.iter().cloned());
                defs.families
                    .insert(FontFamily::Name(Arc::from(family_norm.as_str())), chain);
            }

            // Register composite CSS fallback chains (e.g. `['Fusion Pixel 8px Mono zh_hans', 'Grand9K Pixel']`).
            for (chain_name, keys) in &self.registered_chains {
                let mut chain: Vec<String> = keys
                    .iter()
                    .filter(|k| defs.font_data.contains_key(*k))
                    .cloned()
                    .collect();
                if chain.is_empty() {
                    continue;
                }
                if let Some(ck) = &cjk_key {
                    if !chain.contains(ck) {
                        chain.push(ck.clone());
                    }
                }
                let fallback_tail = if chain_name.ends_with("|mono") {
                    &base_mono
                } else {
                    &base_prop
                };
                for f in fallback_tail {
                    if !chain.contains(f) {
                        chain.push(f.clone());
                    }
                }
                defs.families
                    .insert(FontFamily::Name(Arc::from(chain_name.as_str())), chain);
            }

            self.fonts.put(
                scale_milli,
                Fonts::new(scale_clamped, self.glyph_atlas_size, defs),
            );
        }
        self.fonts.get(&scale_milli).expect("fonts initialized")
    }

    /// Rasterize a BYOND `maptext` HTML snippet into a cached straight-alpha RGBA8 bitmap.
    /// Returns `None` if the parsed text has no visible characters.
    pub fn rasterize(
        &mut self,
        html: &str,
        logical_w: f32,
        logical_h: f32,
        dpr: f32,
    ) -> Option<Arc<RasterizedMaptext>> {
        if html.trim().is_empty() {
            return None;
        }
        self.sync_cjk_fallback();
        let lw = logical_w.clamp(1.0, MAX_MAPTEXT_DIM as f32);
        let lh = logical_h.clamp(1.0, MAX_MAPTEXT_DIM as f32);
        let html_hash = hash_str64(html);

        // font_rev also advances on CSS or default style changes. Preserve fractional
        // layout sizes and the exact DPR rounding boundary for outline/pixel fonts.
        let key = CacheKey {
            html_hash,
            html_len: html.len(),
            w_px: lw.to_bits(),
            h_px: lh.to_bits(),
            font_rev: self.font_rev,
            scale_milli: (dpr.clamp(1., 4.) * 1000.).ceil() as u16,
            pixel_scale: dpr.round().clamp(1., 4.) as u8,
        };
        if let Some(hit) = self.cache.get(&key) {
            if hit.html == html {
                return Some(Arc::clone(&hit.raster));
            }
        }
        #[cfg(test)]
        {
            self.parse_count += 1;
        }
        let parsed = parse_maptext_html_with_classes(html, &self.base_style, &self.skin_classes);
        if parsed.runs.iter().all(|r| r.text.is_empty()) {
            return None;
        }

        // Resolve font chains, pixel-font status, and fallback metric scale for each run.
        let mut resolved_runs: Vec<(&MaptextRun, FontFamily, bool, f32)> =
            Vec::with_capacity(parsed.runs.len());
        let mut any_pixelated = false;
        for run in &parsed.runs {
            if run.text.is_empty() {
                continue;
            }
            let fam_refs = run.style.effective_font_families();
            let (family, is_pix, fallback_scale) = self.resolve_chain_for(&fam_refs);
            if is_pix {
                any_pixelated = true;
            }
            resolved_runs.push((run, family, is_pix, fallback_scale));
        }

        if resolved_runs.is_empty() {
            return None;
        }

        // Compute raster scale:
        // - Pixel fonts: snap to integer scale `1..=4` (identical to Web `maptextRasterScale(dpr, true)`).
        // - Outline fonts: `1.0` at `<=1.0` (exact 1:1 legacy contract), else ceil integer `2..=4`.
        // - Clamp scale uniformly so BOTH `lw * scale` and `lh * scale` fit `MAX_MAPTEXT_DIM`
        //   without distorting aspect ratio or clipping bottom-aligned screentips!
        let raw_scale = if any_pixelated {
            dpr.round().clamp(1.0, 4.0)
        } else if dpr <= 1.0 {
            1.0
        } else {
            dpr.ceil().clamp(1.0, 4.0)
        };
        let max_fit_scale = (MAX_MAPTEXT_DIM as f32 / lw)
            .min(MAX_MAPTEXT_DIM as f32 / lh)
            .max(1.0);
        let scale = if any_pixelated {
            raw_scale.min(max_fit_scale).floor().max(1.0)
        } else {
            raw_scale.min(max_fit_scale).max(1.0)
        };
        let w_px = (lw * scale).ceil().clamp(1.0, MAX_MAPTEXT_DIM as f32) as u32;
        let h_px = (lh * scale).ceil().clamp(1.0, MAX_MAPTEXT_DIM as f32) as u32;
        let scale_milli = (scale * 1000.0).round() as u16;

        let mut job = LayoutJob::default();
        job.wrap.max_width = lw;
        job.break_on_newline = true;
        job.halign = match parsed.halign {
            MaptextHAlign::Left => Align::LEFT,
            MaptextHAlign::Center => Align::Center,
            MaptextHAlign::Right => Align::RIGHT,
        };

        let mut run_meta: Vec<(&MaptextStyle, bool)> = Vec::with_capacity(resolved_runs.len());
        for (run, family, is_pix, fallback_scale) in &resolved_runs {
            let color = Color32::from_rgba_unmultiplied(
                run.style.color[0],
                run.style.color[1],
                run.style.color[2],
                run.style.color[3],
            );
            let bg = run
                .style
                .background
                .map(|c| Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]))
                .unwrap_or(Color32::TRANSPARENT);
            let min_size = if *fallback_scale < 1.0 && run.style.font_size >= 6.0 {
                6.0
            } else {
                4.0
            };
            let effective_font_size = (run.style.font_size * *fallback_scale).clamp(min_size, 96.0);
            let effective_lh = run
                .style
                .effective_line_height_scaled(effective_font_size, *fallback_scale);
            let fmt = TextFormat {
                font_id: FontId::new(effective_font_size, family.clone()),
                color,
                background: bg,
                italics: run.style.italic,
                underline: if run.style.underline {
                    Stroke::new(1.0_f32, color)
                } else {
                    Stroke::NONE
                },
                strikethrough: if run.style.strikethrough {
                    Stroke::new(1.0_f32, color)
                } else {
                    Stroke::NONE
                },
                line_height: effective_lh,
                ..Default::default()
            };
            let transformed = match run.style.text_transform {
                MaptextTransform::None => None,
                MaptextTransform::Uppercase => Some(run.text.to_uppercase()),
                MaptextTransform::Lowercase => Some(run.text.to_lowercase()),
            };
            job.append(transformed.as_deref().unwrap_or(&run.text), 0.0, fmt);
            run_meta.push((&run.style, *is_pix));
        }

        if job.sections.is_empty() {
            return None;
        }

        let scale_clamped = scale.clamp(1.0, 4.0);
        let glyph_atlas_size = self.glyph_atlas_size;
        let fonts = self.ensure_fonts(scale_clamped);
        // Reset epaint's glyph atlas cleanly once >80% full and flush stale galley cache entries
        // so long CJK/runechat sessions never overflow the glyph atlas or leak galley RAM.
        fonts.begin_pass(scale_clamped, glyph_atlas_size);
        let galley = fonts.layout_job(job);
        let font_img = fonts.image();
        let fw = font_img.width();
        let fh = font_img.height();

        let galley_h = galley.rect.height();
        let mut y_base_pt = match parsed.valign {
            MaptextVAlign::Top => 0.0,
            MaptextVAlign::Middle => ((lh - galley_h) * 0.5).max(0.0),
            MaptextVAlign::Bottom => (lh - galley_h).max(0.0),
        };
        let mut x_base_pt = match parsed.halign {
            MaptextHAlign::Left => 0.0,
            MaptextHAlign::Center => lw * 0.5,
            MaptextHAlign::Right => lw,
        };
        if any_pixelated {
            // Snap box anchor to whole logical pixels so every glyph on a pixel-font row
            // lands consistently on the pixel grid with zero subpixel baseline bounce.
            x_base_pt = x_base_pt.round();
            y_base_pt = y_base_pt.round();
        }
        let x_base_px = (x_base_pt * scale).round();
        let y_base_px = (y_base_pt * scale).round();
        let bold_step = (scale.round() as i32).max(1);
        let line_thick = (scale.round() as i32).max(1);

        // Bound the raster surface before allocating, including decorations and
        // fractional glyph bearings. Retain the original pivot for the final quad.
        let (box_w, box_h) = (w_px, h_px);
        let mut x0 = 0;
        let mut y0 = 0;
        let (mut w_px, mut h_px) = (box_w, box_h);
        if box_w as usize * box_h as usize > MAPTEXT_CROP_PIXEL_THRESHOLD {
            let mut lo = [box_w as i32, box_h as i32];
            let mut hi = [0; 2];
            for glyph in galley.rows.iter().flat_map(|r| &r.glyphs) {
                let x = x_base_px + glyph.pos.x * scale;
                let y = y_base_px + glyph.pos.y * scale;
                let uv = glyph.uv_rect;
                let gx = x + uv.offset.x * scale;
                let gy = y + uv.offset.y * scale;
                let height = f32::from(uv.max[1].saturating_sub(uv.min[1]));
                let width = f32::from(uv.max[0].saturating_sub(uv.min[0]));
                let top = y - glyph.font_ascent * scale;
                lo[0] = lo[0].min(x.min(gx).floor() as i32 - 10);
                lo[1] = lo[1].min(top.min(gy).floor() as i32 - 10);
                hi[0] = hi[0].max(
                    (x + glyph.advance_width * scale)
                        .max(gx + width + height * 0.22)
                        .ceil() as i32
                        + 10
                        + bold_step,
                );
                hi[1] = hi[1].max(
                    (top + glyph.line_height * scale)
                        .max(gy + height)
                        .max(y + scale)
                        .ceil() as i32
                        + 10
                        + line_thick,
                );
            }
            x0 = lo[0].clamp(0, box_w as i32 - 1) as u32;
            y0 = lo[1].clamp(0, box_h as i32 - 1) as u32;
            w_px = hi[0].clamp(x0 as i32 + 1, box_w as i32) as u32 - x0;
            h_px = hi[1].clamp(y0 as i32 + 1, box_h as i32) as u32 - y0;
        }
        let x_base_px = x_base_px - x0 as f32;
        let y_base_px = y_base_px - y0 as f32;
        let inv_x = lw / box_w as f32;
        let inv_y = lh / box_h as f32;
        let (orig_w, orig_h) = (lw, lh);
        let (lw, lh) = (w_px as f32 * inv_x, h_px as f32 * inv_y);
        let mut fg = vec![0u8; (w_px as usize) * (h_px as usize) * 4];
        let mut any_visible = false;
        let mut dirty_min_x = i32::MAX;
        let mut dirty_min_y = i32::MAX;
        let mut dirty_max_x = -1i32;
        let mut dirty_max_y = -1i32;

        let mark_dirty = |x: i32,
                          y: i32,
                          dminx: &mut i32,
                          dminy: &mut i32,
                          dmaxx: &mut i32,
                          dmaxy: &mut i32| {
            if x < *dminx {
                *dminx = x;
            }
            if x > *dmaxx {
                *dmaxx = x;
            }
            if y < *dminy {
                *dminy = y;
            }
            if y > *dmaxy {
                *dmaxy = y;
            }
        };

        for row in &galley.rows {
            for glyph in &row.glyphs {
                let (style, run_is_pixel) = run_meta
                    .get(glyph.section_index as usize)
                    .copied()
                    .unwrap_or((&self.base_style, false));

                // Optional background highlight box behind this glyph.
                if let Some(bg) = style.background.filter(|c| c[3] > 0) {
                    let gx0 = (x_base_px + glyph.pos.x * scale).floor() as i32;
                    let gy0 = (y_base_px + (glyph.pos.y - glyph.font_ascent) * scale).floor() as i32;
                    let gx1 = (x_base_px + (glyph.pos.x + glyph.advance_width) * scale).ceil() as i32;
                    let gy1 =
                        (y_base_px + (glyph.pos.y - glyph.font_ascent + glyph.line_height) * scale)
                            .ceil() as i32;
                    fill_rect_over(&mut fg, w_px, h_px, gx0, gy0, gx1, gy1, bg);
                    mark_dirty(
                        gx0.clamp(0, w_px as i32 - 1),
                        gy0.clamp(0, h_px as i32 - 1),
                        &mut dirty_min_x,
                        &mut dirty_min_y,
                        &mut dirty_max_x,
                        &mut dirty_max_y,
                    );
                    mark_dirty(
                        (gx1 - 1).clamp(0, w_px as i32 - 1),
                        (gy1 - 1).clamp(0, h_px as i32 - 1),
                        &mut dirty_min_x,
                        &mut dirty_min_y,
                        &mut dirty_max_x,
                        &mut dirty_max_y,
                    );
                    any_visible = true;
                }

                if glyph.uv_rect.is_nothing() {
                    continue;
                }

                let uv_min_x = usize::from(glyph.uv_rect.min[0]);
                let uv_min_y = usize::from(glyph.uv_rect.min[1]);
                let uv_max_x = usize::from(glyph.uv_rect.max[0]).min(fw);
                let uv_max_y = usize::from(glyph.uv_rect.max[1]).min(fh);
                let gw = uv_max_x.saturating_sub(uv_min_x);
                let gh = uv_max_y.saturating_sub(uv_min_y);
                if gw == 0 || gh == 0 {
                    continue;
                }

                let dst_x0 = (x_base_px + (glyph.pos.x + glyph.uv_rect.offset.x) * scale).round() as i32;
                let dst_y0 = (y_base_px + (glyph.pos.y + glyph.uv_rect.offset.y) * scale).round() as i32;

                let stamps = if style.bold { 2 } else { 1 };
                for stamp in 0..stamps {
                    let stamp_dx = stamp * bold_step;
                    for sy in 0..gh {
                        let py = dst_y0 + sy as i32;
                        if py < 0 || py >= h_px as i32 {
                            continue;
                        }
                        let italic_shift = if style.italic {
                            (((gh as f32 - sy as f32) * 0.22).round()) as i32
                        } else {
                            0
                        };
                        let src_row = (uv_min_y + sy) * fw;
                        for sx in 0..gw {
                            let cov = font_img.pixels[src_row + uv_min_x + sx];
                            if cov <= 1e-4 {
                                continue;
                            }
                            let shaped_cov = if run_is_pixel {
                                // Crisp 1-bit pixel-art alpha threshold eliminates ab_glyph AA haze
                                // on pixel fonts (TinyUnicode, Fusion Pixel, Grand9K, Pixellari).
                                if cov >= 0.45 { 1.0 } else { 0.0 }
                            } else {
                                // Mild sRGB-friendly contrast without the old `powf(0.55)` bloat.
                                COVERAGE[(cov * 255.).round().clamp(0., 255.) as usize]
                            };
                            if shaped_cov <= 0.0 {
                                continue;
                            }
                            let px = dst_x0 + sx as i32 + stamp_dx + italic_shift;
                            if px < 0 || px >= w_px as i32 {
                                continue;
                            }
                            let alpha_f = shaped_cov * (f32::from(style.color[3]) / 255.0);
                            let a = (alpha_f.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                            if a == 0 {
                                continue;
                            }
                            blend_pixel_over(
                                &mut fg,
                                w_px,
                                px as u32,
                                py as u32,
                                [style.color[0], style.color[1], style.color[2], a],
                            );
                            mark_dirty(
                                px,
                                py,
                                &mut dirty_min_x,
                                &mut dirty_min_y,
                                &mut dirty_max_x,
                                &mut dirty_max_y,
                            );
                            any_visible = true;
                        }
                    }
                }

                if style.underline {
                    let ux0 = (x_base_px + glyph.pos.x * scale).floor() as i32;
                    let ux1 = (x_base_px + (glyph.pos.x + glyph.advance_width) * scale).ceil() as i32;
                    let uy = (y_base_px + (glyph.pos.y + 1.0) * scale).round() as i32;
                    fill_rect_over(&mut fg, w_px, h_px, ux0, uy, ux1, uy + line_thick, style.color);
                    mark_dirty(
                        ux0.clamp(0, w_px as i32 - 1),
                        uy.clamp(0, h_px as i32 - 1),
                        &mut dirty_min_x,
                        &mut dirty_min_y,
                        &mut dirty_max_x,
                        &mut dirty_max_y,
                    );
                    mark_dirty(
                        (ux1 - 1).clamp(0, w_px as i32 - 1),
                        (uy + line_thick - 1).clamp(0, h_px as i32 - 1),
                        &mut dirty_min_x,
                        &mut dirty_min_y,
                        &mut dirty_max_x,
                        &mut dirty_max_y,
                    );
                }
                if style.strikethrough {
                    let sx0 = (x_base_px + glyph.pos.x * scale).floor() as i32;
                    let sx1 = (x_base_px + (glyph.pos.x + glyph.advance_width) * scale).ceil() as i32;
                    let sy = (y_base_px + (glyph.pos.y - glyph.font_ascent * 0.35) * scale).round() as i32;
                    fill_rect_over(&mut fg, w_px, h_px, sx0, sy, sx1, sy + line_thick, style.color);
                    mark_dirty(
                        sx0.clamp(0, w_px as i32 - 1),
                        sy.clamp(0, h_px as i32 - 1),
                        &mut dirty_min_x,
                        &mut dirty_min_y,
                        &mut dirty_max_x,
                        &mut dirty_max_y,
                    );
                    mark_dirty(
                        (sx1 - 1).clamp(0, w_px as i32 - 1),
                        (sy + line_thick - 1).clamp(0, h_px as i32 - 1),
                        &mut dirty_min_x,
                        &mut dirty_min_y,
                        &mut dirty_max_x,
                        &mut dirty_max_y,
                    );
                }
            }
        }

        if !any_visible {
            return None;
        }

        // Apply pixel-space BYOND `-dm-text-outline` dilation underneath foreground glyphs,
        // restricted to the tight dirty bounding box for >100x faster large-box screentips.
        let outline_r = ((f32::from(parsed.outline_px) * scale).round() as i32).clamp(0, 8);
        let full_rgba = if outline_r > 0 && parsed.outline_color[3] > 0 && dirty_max_x >= dirty_min_x {
            apply_text_outline_bbox(
                &fg,
                w_px,
                h_px,
                outline_r,
                parsed.outline_color,
                parsed.outline_square,
                [dirty_min_x, dirty_min_y, dirty_max_x, dirty_max_y],
            )
        } else {
            fg
        };

        // Tightly crop large maptext canvases (e.g. 480x480 / 608x480 HiDPI screentips) to their
        // visible glyph+outline bounding box so Mega-Atlas and RAM cache store ~20 KB instead of
        // 8–15 MB of empty transparent padding per tooltip!
        let full_pixels = (w_px as usize).saturating_mul(h_px as usize);
        let pad = outline_r.max(0) + 1;
        let (
            out_w,
            out_h,
            out_lw,
            out_lh,
            logical_offset_x,
            logical_offset_y,
            rgba,
        ) = if full_pixels > MAPTEXT_CROP_PIXEL_THRESHOLD && dirty_max_x >= dirty_min_x {
            let cx0 = (dirty_min_x - pad).clamp(0, w_px as i32 - 1) as u32;
            let cy0 = (dirty_min_y - pad).clamp(0, h_px as i32 - 1) as u32;
            let cx1 = ((dirty_max_x + pad + 1).clamp(1, w_px as i32) as u32).max(cx0 + 1);
            let cy1 = ((dirty_max_y + pad + 1).clamp(1, h_px as i32) as u32).max(cy0 + 1);
            let cw = cx1 - cx0;
            let ch = cy1 - cy0;
            let crop_pixels = (cw as usize).saturating_mul(ch as usize);
            if crop_pixels * 4 < full_pixels * 3 {
                let mut cropped = vec![0u8; crop_pixels * 4];
                let src_stride = (w_px as usize) * 4;
                let dst_stride = (cw as usize) * 4;
                for row in 0..ch as usize {
                    let s_off = (cy0 as usize + row) * src_stride + (cx0 as usize) * 4;
                    let d_off = row * dst_stride;
                    cropped[d_off..d_off + dst_stride]
                        .copy_from_slice(&full_rgba[s_off..s_off + dst_stride]);
                }
                let inv_sx = lw / (w_px as f32);
                let inv_sy = lh / (h_px as f32);
                let off_x = (cx0 as f32) * inv_sx;
                // Top-down cy1 maps to BYOND +Y-up offset `(h_px - cy1) * inv_sy` from box bottom.
                let off_y = ((h_px - cy1) as f32) * inv_sy;
                (
                    cw,
                    ch,
                    (cw as f32) * inv_sx,
                    (ch as f32) * inv_sy,
                    off_x,
                    off_y,
                    cropped,
                )
            } else {
                (w_px, h_px, lw, lh, 0.0, 0.0, full_rgba)
            }
        } else {
            (w_px, h_px, lw, lh, 0.0, 0.0, full_rgba)
        };

        let atlas_key = format!(
            "__mt__:{:016x}:{}:{}:{}:{}",
            html_hash, out_w, out_h, self.font_rev, scale_milli
        );
        let entry_bytes = rgba.len();
        let raster = Arc::new(RasterizedMaptext {
            atlas_key,
            width: out_w,
            height: out_h,
            logical_w: out_lw,
            logical_h: out_lh,
            logical_offset_x: logical_offset_x + x0 as f32 * inv_x,
            logical_offset_y: logical_offset_y + (box_h - y0 - h_px) as f32 * inv_y,
            orig_logical_w: orig_w,
            orig_logical_h: orig_h,
            rgba,
            pixelated: any_pixelated,
        });
        if let Some(prev) = self.cache.put(
            key,
            CachedEntry {
                html: html.to_string(),
                raster: Arc::clone(&raster),
            },
        ) {
            self.cache_bytes = self.cache_bytes.saturating_sub(prev.raster.rgba.len());
        }
        self.cache_bytes = self.cache_bytes.saturating_add(entry_bytes);
        while self.cache_bytes > self.max_cache_bytes && self.cache.len() > 1 {
            if let Some((_, evicted)) = self.cache.pop_lru() {
                self.cache_bytes = self.cache_bytes.saturating_sub(evicted.raster.rgba.len());
            } else {
                break;
            }
        }
        Some(raster)
    }
}

/// Parse BYOND `maptext` HTML/CSS into styled runs + block alignment/outline attributes.
pub fn parse_maptext_html(html: &str, base_style: &MaptextStyle) -> ParsedMaptext {
    static EMPTY: std::sync::OnceLock<HashMap<String, String>> = std::sync::OnceLock::new();
    let classes = EMPTY.get_or_init(HashMap::new);
    parse_maptext_html_with_classes(html, base_style, classes)
}

/// Parse BYOND `maptext` HTML/CSS using `.dmf` skin CSS class declarations.
pub fn parse_maptext_html_with_classes(
    html: &str,
    base_style: &MaptextStyle,
    skin_classes: &HashMap<String, String>,
) -> ParsedMaptext {
    let mut stack: Vec<(String, MaptextStyle)> = vec![(String::new(), base_style.clone())];
    let mut runs: Vec<MaptextRun> = Vec::new();
    let mut top_halign: Option<MaptextHAlign> = None;
    let mut top_valign: Option<MaptextVAlign> = None;
    let mut top_outline_px = base_style.outline_px;
    let mut top_outline_color = base_style.outline_color;
    let mut top_outline_square = base_style.outline_square;

    let bytes = html.as_bytes();
    let mut i = 0usize;
    let mut text_start = 0usize;

    let flush_text = |raw: &str, style: &MaptextStyle, runs: &mut Vec<MaptextRun>| {
        if raw.is_empty() {
            return;
        }
        let decoded = decode_html_entities(raw);
        if decoded.is_empty() {
            return;
        }
        if let Some(last) = runs.last_mut().filter(|r| &r.style == style) {
            last.text.push_str(&decoded);
        } else {
            runs.push(MaptextRun {
                text: decoded,
                style: style.clone(),
            });
        }
    };

    while i < bytes.len() {
        if bytes[i] == b'<' {
            let cur_style = &stack.last().expect("root style").1;
            flush_text(&html[text_start..i], cur_style, &mut runs);
            if let Some(rel_end) = find_tag_end(&html[i..]) {
                let tag_body = html[i + 1..i + rel_end].trim();
                i = i + rel_end + 1;
                text_start = i;

                if tag_body.is_empty() || tag_body.starts_with('!') || tag_body.starts_with('?') {
                    continue;
                }
                if let Some(closing) = tag_body.strip_prefix('/') {
                    let close_name = closing
                        .split_whitespace()
                        .next()
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    if matches!(close_name.as_str(), "div" | "p" | "center" | "h1" | "h2" | "h3") {
                        let cur_style = &stack.last().expect("root style").1;
                        if runs.last().is_some_and(|r| !r.text.ends_with('\n')) {
                            flush_text("\n", cur_style, &mut runs);
                        }
                    }
                    if stack.len() > 1 {
                        if let Some(pos) = stack
                            .iter()
                            .rposition(|(n, _)| !n.is_empty() && n == &close_name)
                        {
                            stack.truncate(pos);
                        }
                    }
                    continue;
                }

                let self_closing = tag_body.ends_with('/');
                let clean_body = tag_body.trim_end_matches('/').trim();
                let mut parts = clean_body.splitn(2, |c: char| c.is_ascii_whitespace());
                let tag_name = parts.next().unwrap_or("").to_ascii_lowercase();
                let attrs_raw = parts.next().unwrap_or("");

                if tag_name == "br" {
                    let cur_style = &stack.last().expect("root style").1;
                    flush_text("\n", cur_style, &mut runs);
                    continue;
                }
                if tag_name == "img" {
                    // Inline images do not alter maptext box alignment (matching Web `maptext.ts`).
                    continue;
                }

                let parsed_attrs = parse_html_attrs(attrs_raw);
                let mut next_style = stack.last().expect("root style").1.clone();
                let mut elem_halign: Option<MaptextHAlign> = None;
                let mut elem_valign: Option<MaptextVAlign> = None;
                let prev_out = (
                    next_style.outline_px,
                    next_style.outline_color,
                    next_style.outline_square,
                );

                // 1. Semantic tag defaults.
                match tag_name.as_str() {
                    "b" | "strong" => next_style.bold = true,
                    "i" | "em" => next_style.italic = true,
                    "u" => next_style.underline = true,
                    "s" | "strike" | "del" => next_style.strikethrough = true,
                    "small" => next_style.font_size = (next_style.font_size * 0.85).max(5.0),
                    "big" => next_style.font_size = (next_style.font_size * 1.2).min(72.0),
                    "h1" => {
                        next_style.bold = true;
                        next_style.font_size = (next_style.font_size * 1.4).min(72.0);
                    }
                    "h2" => {
                        next_style.bold = true;
                        next_style.font_size = (next_style.font_size * 1.2).min(72.0);
                    }
                    "h3" => {
                        next_style.bold = true;
                        next_style.font_size = (next_style.font_size * 1.1).min(72.0);
                    }
                    "center" => {
                        next_style.halign = MaptextHAlign::Center;
                        elem_halign = Some(MaptextHAlign::Center);
                    }
                    _ => {}
                }

                // 2. HTML presentation attributes (`<font color face size>`, `align`, `valign` on ANY tag).
                for (k, v) in &parsed_attrs {
                    match k.as_str() {
                        "color" if tag_name == "font" => {
                            if let Some(rgba) = parse_css_color(v) {
                                next_style.color = rgba;
                            }
                        }
                        "face" if tag_name == "font" => {
                            let fams = parse_css_font_family_list(v);
                            next_style.set_font_families(fams);
                        }
                        "size" if tag_name == "font" => {
                            if let Ok(sz) = v.trim().parse::<i32>() {
                                next_style.font_size = match sz {
                                    ..=1 => 7.0,
                                    2 => 9.0,
                                    3 => 11.0,
                                    4 => 13.0,
                                    5 => 16.0,
                                    6 => 20.0,
                                    _ => 24.0,
                                };
                            }
                        }
                        "align" => match v.trim().to_ascii_lowercase().as_str() {
                            "center" => {
                                next_style.halign = MaptextHAlign::Center;
                                elem_halign = Some(MaptextHAlign::Center);
                            }
                            "right" | "end" => {
                                next_style.halign = MaptextHAlign::Right;
                                elem_halign = Some(MaptextHAlign::Right);
                            }
                            "left" | "start" => {
                                next_style.halign = MaptextHAlign::Left;
                                elem_halign = Some(MaptextHAlign::Left);
                            }
                            _ => {}
                        },
                        "valign" => match v.trim().to_ascii_lowercase().as_str() {
                            "top" | "text-top" => {
                                next_style.valign = MaptextVAlign::Top;
                                elem_valign = Some(MaptextVAlign::Top);
                            }
                            "middle" | "center" => {
                                next_style.valign = MaptextVAlign::Middle;
                                elem_valign = Some(MaptextVAlign::Middle);
                            }
                            "bottom" | "text-bottom" => {
                                next_style.valign = MaptextVAlign::Bottom;
                                elem_valign = Some(MaptextVAlign::Bottom);
                            }
                            _ => {}
                        },
                        _ => {}
                    }
                }

                // 3. `class="..."` rules from `.dmf` skin stylesheet (with built-in fallbacks).
                for (k, v) in &parsed_attrs {
                    if k != "class" {
                        continue;
                    }
                    for cls in v.split_whitespace() {
                        let cls_low = cls.to_ascii_lowercase();
                        if let Some(css_body) = skin_classes.get(&cls_low) {
                            let flags = apply_css_declarations_tracked(&mut next_style, css_body);
                            if flags.set_halign {
                                elem_halign = Some(next_style.halign);
                            }
                            if flags.set_valign {
                                elem_valign = Some(next_style.valign);
                            }
                        } else {
                            // Built-in fallbacks when no skin stylesheet defines these classes.
                            match cls_low.as_str() {
                                "maptext" => {}
                                "center" => {
                                    next_style.halign = MaptextHAlign::Center;
                                    elem_halign = Some(MaptextHAlign::Center);
                                }
                                "bold" | "big" => next_style.bold = true,
                                "italic" | "italics" => next_style.italic = true,
                                "small" => {
                                    next_style.font_size = (next_style.font_size * 0.85).max(5.0);
                                }
                                _ => {}
                            }
                        }
                    }
                }

                // 4. Inline `style="..."` (highest CSS specificity).
                for (k, v) in &parsed_attrs {
                    if k != "style" {
                        continue;
                    }
                    let flags = apply_css_declarations_tracked(&mut next_style, v);
                    if flags.set_halign {
                        elem_halign = Some(next_style.halign);
                    }
                    if flags.set_valign {
                        elem_valign = Some(next_style.valign);
                    }
                }

                // BYOND applies the first explicitly declared alignment to the maptext box
                // (matching `client/src/maptext.ts::maptextAlignment`).
                if top_halign.is_none() {
                    if let Some(h) = elem_halign {
                        top_halign = Some(h);
                    }
                }
                if top_valign.is_none() {
                    if let Some(v) = elem_valign {
                        top_valign = Some(v);
                    }
                }
                if (
                    next_style.outline_px,
                    next_style.outline_color,
                    next_style.outline_square,
                ) != prev_out
                {
                    top_outline_px = next_style.outline_px;
                    top_outline_color = next_style.outline_color;
                    top_outline_square = next_style.outline_square;
                }

                if !self_closing {
                    stack.push((tag_name, next_style));
                }
            } else {
                break;
            }
        } else {
            i += 1;
        }
    }

    if text_start < html.len() {
        let cur_style = &stack.last().expect("root style").1;
        flush_text(&html[text_start..], cur_style, &mut runs);
    }

    // Trim trailing newline emitted by closing block tags so height aligns cleanly.
    while let Some(last) = runs.last_mut() {
        if last.text.ends_with('\n') {
            last.text.pop();
            if last.text.is_empty() {
                runs.pop();
            } else {
                break;
            }
        } else {
            break;
        }
    }

    ParsedMaptext {
        runs,
        halign: top_halign.unwrap_or(base_style.halign),
        valign: top_valign.unwrap_or(base_style.valign),
        outline_px: top_outline_px,
        outline_color: top_outline_color,
        outline_square: top_outline_square,
    }
}

/// Find the closing `>` of an HTML tag while respecting quoted attribute values.
fn find_tag_end(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut quote: u8 = 0;
    for (idx, &b) in bytes.iter().enumerate().skip(1) {
        if quote != 0 {
            if b == quote {
                quote = 0;
            }
        } else if b == b'"' || b == b'\'' {
            quote = b;
        } else if b == b'>' {
            return Some(idx);
        }
    }
    None
}

#[derive(Default, Clone, Copy)]
struct CssApplyFlags {
    set_halign: bool,
    set_valign: bool,
}

fn apply_css_declarations(style: &mut MaptextStyle, css: &str) {
    let _ = apply_css_declarations_tracked(style, css);
}

fn apply_css_declarations_tracked(style: &mut MaptextStyle, css: &str) -> CssApplyFlags {
    let mut flags = CssApplyFlags::default();
    for decl in split_css_declarations(css) {
        let Some((k_raw, v_raw)) = decl.split_once(':') else {
            continue;
        };
        let key = k_raw.trim().to_ascii_lowercase();
        let val = v_raw.trim();
        if val.is_empty() {
            continue;
        }
        apply_single_css_decl(style, &key, val, &mut flags);
    }
    flags
}

fn apply_single_css_decl(
    style: &mut MaptextStyle,
    key: &str,
    val: &str,
    flags: &mut CssApplyFlags,
) {
    match key {
        "color" => {
            if let Some(rgba) = parse_css_color(val) {
                style.color = rgba;
            }
        }
        "background" | "background-color" => {
            if val.eq_ignore_ascii_case("none") || val.eq_ignore_ascii_case("transparent") {
                style.background = None;
            } else if let Some(rgba) = parse_css_color(val) {
                style.background = Some(rgba);
            }
        }
        "font" => {
            parse_css_font_shorthand(val, style, flags);
        }
        "font-size" => {
            if let Some(px) = parse_css_font_size(val, style.font_size) {
                style.font_size = px.clamp(4.0, 96.0);
            }
        }
        "font-family" => {
            let (fams, trailing) = parse_css_font_family_with_glued_decl(val);
            style.set_font_families(fams);
            if let Some((tk, tv)) = trailing {
                apply_single_css_decl(style, &tk, &tv, flags);
            }
        }
        "font-weight" => {
            let low = val.to_ascii_lowercase();
            if low == "bold" || low == "bolder" {
                style.bold = true;
            } else if low == "normal" || low == "lighter" {
                style.bold = false;
            } else if let Ok(w) = low.parse::<u32>() {
                style.bold = w >= 600;
            }
        }
        "font-style" => {
            let low = val.to_ascii_lowercase();
            style.italic = low == "italic" || low == "oblique";
        }
        "text-decoration" => {
            let low = val.to_ascii_lowercase();
            style.underline = low.contains("underline");
            style.strikethrough = low.contains("line-through");
        }
        "text-transform" => match val.to_ascii_lowercase().as_str() {
            "uppercase" => style.text_transform = MaptextTransform::Uppercase,
            "lowercase" => style.text_transform = MaptextTransform::Lowercase,
            "none" => style.text_transform = MaptextTransform::None,
            _ => {}
        },
        "text-align" => match val.to_ascii_lowercase().as_str() {
            "center" => {
                style.halign = MaptextHAlign::Center;
                flags.set_halign = true;
            }
            "right" | "end" => {
                style.halign = MaptextHAlign::Right;
                flags.set_halign = true;
            }
            "left" | "start" => {
                style.halign = MaptextHAlign::Left;
                flags.set_halign = true;
            }
            _ => {}
        },
        "vertical-align" => match val.to_ascii_lowercase().as_str() {
            "top" | "text-top" => {
                style.valign = MaptextVAlign::Top;
                flags.set_valign = true;
            }
            "middle" | "center" => {
                style.valign = MaptextVAlign::Middle;
                flags.set_valign = true;
            }
            "bottom" | "text-bottom" | "baseline" => {
                style.valign = MaptextVAlign::Bottom;
                flags.set_valign = true;
            }
            _ => {}
        },
        "line-height" => {
            apply_css_line_height(val, style);
        }
        "-dm-text-outline" => {
            parse_dm_text_outline(val, style);
        }
        _ => {}
    }
}

/// Split CSS declarations on `;` while ignoring semicolons inside single/double quotes.
fn split_css_declarations(css: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let bytes = css.as_bytes();
    let mut start = 0usize;
    let mut quote: u8 = 0;
    for (i, &b) in bytes.iter().enumerate() {
        if quote != 0 {
            if b == quote {
                quote = 0;
            }
        } else if b == b'"' || b == b'\'' {
            quote = b;
        } else if b == b';' {
            out.push(&css[start..i]);
            start = i + 1;
        }
    }
    if start < css.len() {
        out.push(&css[start..]);
    }
    out
}

/// Parse CSS `font:` shorthand (`[style] [variant] [weight] size[/line-height] family-list`),
/// including TGstation's `status_display.dm` marquee missing-semicolon quirk
/// (`font:12pt 'TinyUnicode'text-align:right`).
fn parse_css_font_shorthand(val: &str, style: &mut MaptextStyle, flags: &mut CssApplyFlags) {
    let s = val.trim();
    if s.is_empty() {
        return;
    }

    let mut pos = 0usize;
    let bytes = s.as_bytes();
    let mut parsed_size = false;
    let mut bold: Option<bool> = None;
    let mut italic: Option<bool> = None;

    while pos < bytes.len() {
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= bytes.len() {
            break;
        }
        // Quoted font family starts the family tail immediately.
        if bytes[pos] == b'\'' || bytes[pos] == b'"' {
            break;
        }
        let tok_start = pos;
        while pos < bytes.len() && !bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        let tok = &s[tok_start..pos];
        let low = tok.to_ascii_lowercase();

        if low == "italic" || low == "oblique" {
            italic = Some(true);
            continue;
        }
        if low == "bold" || low == "bolder" {
            bold = Some(true);
            continue;
        }
        if low == "lighter" {
            bold = Some(false);
            continue;
        }
        if low == "normal" || low == "small-caps" {
            continue;
        }
        if matches!(
            low.as_str(),
            "100" | "200" | "300" | "400" | "500" | "600" | "700" | "800" | "900"
        ) {
            if let Ok(w) = low.parse::<u32>() {
                bold = Some(w >= 600);
                continue;
            }
        }

        // Check `font-size` or `font-size/line-height` token.
        let (size_part, lh_part) = match tok.split_once('/') {
            Some((a, b)) => (a, Some(b)),
            None => (tok, None),
        };
        if let Some(px) = parse_css_font_size(size_part, style.font_size) {
            style.font_size = px.clamp(4.0, 96.0);
            parsed_size = true;
            if let Some(lh_raw) = lh_part {
                apply_css_line_height(lh_raw, style);
            }
            break;
        }

        // Unknown non-size token before size -> rewind so it is treated as part of font-family.
        pos = tok_start;
        break;
    }

    if let Some(b) = bold {
        style.bold = b;
    } else if parsed_size {
        // CSS `font:` shorthand resets unspecified weight/style to normal.
        style.bold = false;
    }
    if let Some(it) = italic {
        style.italic = it;
    } else if parsed_size {
        style.italic = false;
    }

    let rest = s[pos..].trim();
    if !rest.is_empty() {
        let (fams, trailing) = parse_css_font_family_with_glued_decl(rest);
        style.set_font_families(fams);
        if let Some((tk, tv)) = trailing {
            apply_single_css_decl(style, &tk, &tv, flags);
        }
    }
}

/// Parse a comma-separated CSS `font-family` list while also gracefully recovering a glued
/// `property:value` that follows a closing quote without a semicolon (e.g. TG's
/// `font:12pt 'TinyUnicode'text-align:right`).
fn parse_css_font_family_with_glued_decl(raw: &str) -> (Vec<String>, Option<(String, String)>) {
    let mut families = Vec::new();
    let mut trailing_decl: Option<(String, String)> = None;
    let bytes = raw.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b',') {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        if bytes[i] == b'\'' || bytes[i] == b'"' {
            let q = bytes[i];
            i += 1;
            let start = i;
            while i < bytes.len() && bytes[i] != q {
                i += 1;
            }
            let fam = normalize_font_family(&raw[start..i]);
            if !fam.is_empty() {
                families.push(fam);
            }
            if i < bytes.len() {
                i += 1; // consume closing quote
            }
            // Check for a glued `prop:val` immediately after the closing quote (no comma/semicolon).
            let after = raw[i..].trim();
            if !after.is_empty() && !after.starts_with(',') {
                if let Some((pk, pv)) = after.split_once(':') {
                    let pk_trim = pk.trim().to_ascii_lowercase();
                    if !pk_trim.is_empty()
                        && pk_trim
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                    {
                        trailing_decl = Some((pk_trim, pv.trim().to_string()));
                        break;
                    }
                }
            }
        } else {
            let start = i;
            while i < bytes.len() && bytes[i] != b',' {
                i += 1;
            }
            let fam = normalize_font_family(&raw[start..i]);
            if !fam.is_empty() {
                families.push(fam);
            }
        }
    }

    (families, trailing_decl)
}

fn parse_css_font_family_list(raw: &str) -> Vec<String> {
    parse_css_font_family_with_glued_decl(raw).0
}

/// Parse a `.dmf` skin stylesheet into base `#maptext` defaults + `.class` rule map.
fn parse_skin_stylesheet(
    css: &str,
    base_style: &mut MaptextStyle,
    classes: &mut HashMap<String, String>,
) {
    let cleaned = strip_css_comments(css);
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return;
    }
    if !trimmed.contains('{') {
        apply_css_declarations(base_style, trimmed);
        return;
    }

    let bytes = trimmed.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let sel_start = i;
        while i < bytes.len() && bytes[i] != b'{' {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let selector_list = trimmed[sel_start..i].trim();
        i += 1; // skip '{'
        let body_start = i;
        let mut depth = 1usize;
        let mut quote: u8 = 0;
        while i < bytes.len() && depth > 0 {
            let b = bytes[i];
            if quote != 0 {
                if b == quote {
                    quote = 0;
                }
            } else if b == b'"' || b == b'\'' {
                quote = b;
            } else if b == b'{' {
                depth += 1;
            } else if b == b'}' {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            i += 1;
        }
        let body = trimmed[body_start..i].trim();
        if i < bytes.len() && bytes[i] == b'}' {
            i += 1;
        }
        if selector_list.is_empty() || selector_list.starts_with('@') || body.is_empty() {
            continue;
        }

        for raw_sel in selector_list.split(',') {
            let sel = raw_sel.trim();
            if sel.is_empty() {
                continue;
            }
            let sel_low = sel.to_ascii_lowercase();
            // Strip optional `#maptext` scoping prefix if passed scoped CSS.
            let unscoped = sel_low
                .strip_prefix("#maptext")
                .map(str::trim)
                .unwrap_or(sel_low.as_str());
            if unscoped.is_empty() || matches!(unscoped, "body" | "html" | "*" | ".mt") {
                apply_css_declarations(base_style, body);
                continue;
            }
            // Extract class name from `.foo` or `span.foo` / `div.foo`.
            if let Some((_, cls_tail)) = unscoped.rsplit_once('.') {
                let cls_name: String = cls_tail
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                    .collect();
                if !cls_name.is_empty() {
                    let entry = classes.entry(cls_name).or_default();
                    if !entry.is_empty() && !entry.ends_with(';') {
                        entry.push(';');
                    }
                    entry.push_str(body);
                }
            }
        }
    }
}

/// Extract `@font-face` `(family, relative_path)` declarations from a `.dmf` skin `map.style`.
/// Mirrors `client/src/maptext.ts::skinFontFaces`.
pub fn parse_skin_font_faces(css: &str) -> Vec<(String, String)> {
    let cleaned = strip_css_comments(css);
    let mut out = Vec::new();
    let low = cleaned.to_ascii_lowercase();
    let mut search = 0usize;

    while let Some(rel) = low[search..].find("@font-face") {
        let start = search + rel + "@font-face".len();
        let Some(open_rel) = cleaned[start..].find('{') else {
            break;
        };
        let body_start = start + open_rel + 1;
        let Some(close_rel) = cleaned[body_start..].find('}') else {
            break;
        };
        let body = &cleaned[body_start..body_start + close_rel];
        search = body_start + close_rel + 1;

        let mut family: Option<String> = None;
        let mut path: Option<String> = None;
        for decl in split_css_declarations(body) {
            let Some((k, v)) = decl.split_once(':') else {
                continue;
            };
            let kl = k.trim().to_ascii_lowercase();
            let vt = v.trim();
            if kl == "font-family" {
                let fams = parse_css_font_family_list(vt);
                if let Some(f) = fams.into_iter().next() {
                    family = Some(f);
                }
            } else if kl == "src" {
                if let Some(u) = extract_css_url(vt) {
                    path = Some(u);
                }
            }
        }
        if let (Some(fam), Some(raw_path)) = (family, path) {
            let p = raw_path.trim();
            if is_safe_relative_font_path(p) {
                let norm = p
                    .trim_start_matches('/')
                    .strip_prefix("rsc/")
                    .unwrap_or(p.trim_start_matches('/'))
                    .trim_start_matches("./")
                    .to_string();
                out.push((fam, norm));
            }
        }
    }
    out
}

fn extract_css_url(src_val: &str) -> Option<String> {
    let low = src_val.to_ascii_lowercase();
    let idx = low.find("url(")?;
    let rest = &src_val[idx + 4..];
    let end = rest.find(')')?;
    let inner = rest[..end].trim();
    let unquoted = inner
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .or_else(|| inner.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
        .unwrap_or(inner)
        .trim();
    (!unquoted.is_empty()).then(|| unquoted.to_string())
}

fn is_safe_relative_font_path(p: &str) -> bool {
    let low = p.to_ascii_lowercase();
    let has_ext = low.ends_with(".ttf")
        || low.ends_with(".otf")
        || low.ends_with(".woff")
        || low.ends_with(".woff2");
    if !has_ext {
        return false;
    }
    if p.starts_with("//") || p.contains(':') || p.contains('\\') || p.contains('?') || p.contains('#') {
        return false;
    }
    !p.split('/').any(|seg| seg == "..")
}

fn strip_css_comments(css: &str) -> String {
    if !css.contains("/*") {
        return css.to_string();
    }
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        if let Some(end) = after.find("*/") {
            rest = &after[end + 2..];
        } else {
            return out;
        }
    }
    out.push_str(rest);
    out
}

fn parse_dm_text_outline(val: &str, style: &mut MaptextStyle) {
    let trimmed = val.trim();
    if trimmed.eq_ignore_ascii_case("none") || trimmed == "0" || trimmed == "0px" {
        style.outline_px = 0;
        return;
    }
    let mut px: Option<u8> = None;
    let mut color: Option<[u8; 4]> = None;
    let mut square = false;
    for tok in trimmed.split_whitespace() {
        let low = tok.to_ascii_lowercase();
        if low == "square" {
            square = true;
            continue;
        }
        if let Some(num) = low
            .strip_suffix("px")
            .or_else(|| low.strip_suffix("pt"))
            .unwrap_or(&low)
            .parse::<f32>()
            .ok()
            .filter(|v| v.is_finite() && *v >= 0.0)
        {
            px = Some((num.round() as u32).min(6) as u8);
            continue;
        }
        if let Some(c) = parse_css_color(tok) {
            color = Some(c);
        }
    }
    if let Some(p) = px {
        style.outline_px = p;
    } else if color.is_some() {
        style.outline_px = 1;
    }
    if let Some(c) = color {
        style.outline_color = c;
    }
    style.outline_square = square;
}

fn parse_css_font_size(val: &str, parent_px: f32) -> Option<f32> {
    let low = val.trim().to_ascii_lowercase();
    if let Some(s) = low.strip_suffix("px") {
        return s.trim().parse::<f32>().ok().filter(|v| v.is_finite() && *v > 0.0);
    }
    if let Some(s) = low.strip_suffix("pt") {
        return s
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(|pt| pt * (4.0 / 3.0));
    }
    if let Some(s) = low.strip_suffix('%') {
        return s
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(|pct| parent_px * (pct / 100.0));
    }
    if let Some(s) = low.strip_suffix("rem") {
        return s
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(|rem| 10.0 * rem);
    }
    if let Some(s) = low.strip_suffix("em") {
        return s
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(|em| parent_px * em);
    }
    None
}

fn apply_css_line_height(val: &str, style: &mut MaptextStyle) {
    let low = val.trim().to_ascii_lowercase();
    if low == "normal" {
        style.line_height = None;
        style.line_height_mult = None;
        return;
    }
    if let Some(s) = low.strip_suffix("px") {
        if let Some(px) = s.trim().parse::<f32>().ok().filter(|v| v.is_finite() && *v > 0.0) {
            style.line_height = Some(px.clamp(4.0, 128.0));
            style.line_height_mult = None;
        }
        return;
    }
    if let Some(s) = low.strip_suffix("pt") {
        if let Some(pt) = s.trim().parse::<f32>().ok().filter(|v| v.is_finite() && *v > 0.0) {
            style.line_height = Some((pt * (4.0 / 3.0)).clamp(4.0, 128.0));
            style.line_height_mult = None;
        }
        return;
    }
    if let Some(s) = low.strip_suffix('%') {
        if let Some(pct) = s.trim().parse::<f32>().ok().filter(|v| v.is_finite() && *v > 0.0) {
            style.line_height = None;
            style.line_height_mult = Some((pct / 100.0).clamp(0.4, 8.0));
        }
        return;
    }
    if let Some(s) = low.strip_suffix("em") {
        if let Some(em) = s.trim().parse::<f32>().ok().filter(|v| v.is_finite() && *v > 0.0) {
            style.line_height = None;
            style.line_height_mult = Some(em.clamp(0.4, 8.0));
        }
        return;
    }
    if let Some(mult) = low.parse::<f32>().ok().filter(|v| v.is_finite() && *v > 0.0) {
        style.line_height = None;
        style.line_height_mult = Some(mult.clamp(0.4, 8.0));
    }
}

pub fn parse_css_color(val: &str) -> Option<[u8; 4]> {
    let trimmed = val.trim();
    if let Some(hex) = trimmed.strip_prefix('#') {
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        return match hex.len() {
            3 => {
                let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
                let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
                let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
                Some([r, g, b, 255])
            }
            4 => {
                let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
                let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
                let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
                let a = u8::from_str_radix(&hex[3..4], 16).ok()? * 17;
                Some([r, g, b, a])
            }
            6 => {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                Some([r, g, b, 255])
            }
            8 => {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
                Some([r, g, b, a])
            }
            _ => None,
        };
    }

    let low = trimmed.to_ascii_lowercase();
    if let Some(inner) = low
        .strip_prefix("rgba(")
        .or_else(|| low.strip_prefix("rgb("))
        .and_then(|s| s.strip_suffix(')'))
    {
        let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
        if parts.len() == 3 || parts.len() == 4 {
            let r = parts[0].parse::<f32>().ok()?.clamp(0.0, 255.0).round() as u8;
            let g = parts[1].parse::<f32>().ok()?.clamp(0.0, 255.0).round() as u8;
            let b = parts[2].parse::<f32>().ok()?.clamp(0.0, 255.0).round() as u8;
            let a = if parts.len() == 4 {
                let af = parts[3].parse::<f32>().ok()?;
                let scaled = if af <= 1.0 { af * 255.0 } else { af };
                scaled.clamp(0.0, 255.0).round() as u8
            } else {
                255
            };
            return Some([r, g, b, a]);
        }
    }

    match low.as_str() {
        "white" => Some([255, 255, 255, 255]),
        "black" => Some([0, 0, 0, 255]),
        "red" => Some([255, 0, 0, 255]),
        "green" => Some([0, 128, 0, 255]),
        "lime" => Some([0, 255, 0, 255]),
        "blue" => Some([0, 0, 255, 255]),
        "yellow" => Some([255, 255, 0, 255]),
        "cyan" | "aqua" => Some([0, 255, 255, 255]),
        "magenta" | "fuchsia" => Some([255, 0, 255, 255]),
        "orange" => Some([255, 165, 0, 255]),
        "purple" => Some([128, 0, 128, 255]),
        "pink" => Some([255, 192, 203, 255]),
        "gold" => Some([255, 215, 0, 255]),
        "silver" => Some([192, 192, 192, 255]),
        "gray" | "grey" => Some([128, 128, 128, 255]),
        "darkgray" | "darkgrey" => Some([169, 169, 169, 255]),
        "lightgray" | "lightgrey" => Some([211, 211, 211, 255]),
        "maroon" => Some([128, 0, 0, 255]),
        "navy" => Some([0, 0, 128, 255]),
        "teal" => Some([0, 128, 128, 255]),
        "olive" => Some([128, 128, 0, 255]),
        "brown" => Some([165, 42, 42, 255]),
        "transparent" => Some([0, 0, 0, 0]),
        _ => None,
    }
}

fn parse_html_attrs(attrs: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let bytes = attrs.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let key_start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' {
            i += 1;
        }
        if key_start == i {
            i += 1;
            continue;
        }
        let key = attrs[key_start..i].to_ascii_lowercase();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let val = if bytes[i] == b'"' || bytes[i] == b'\'' {
            let quote = bytes[i];
            i += 1;
            let start = i;
            while i < bytes.len() && bytes[i] != quote {
                i += 1;
            }
            let s = &attrs[start..i];
            if i < bytes.len() {
                i += 1;
            }
            decode_html_entities(s)
        } else {
            let start = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            decode_html_entities(&attrs[start..i])
        };
        out.push((key, val));
    }
    out
}

pub fn decode_html_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        if let Some(semi) = after.find(';') {
            let entity = &after[..semi];
            let replaced = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                s if s.starts_with("#x") || s.starts_with("#X") => {
                    u32::from_str_radix(&s[2..], 16).ok().and_then(char::from_u32)
                }
                s if s.starts_with('#') => s[1..].parse::<u32>().ok().and_then(char::from_u32),
                _ => None,
            };
            if let Some(ch) = replaced {
                out.push(ch);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

fn normalize_font_family(raw: &str) -> String {
    raw.trim()
        .trim_matches(|c| c == '"' || c == '\'')
        .trim()
        .to_ascii_lowercase()
}

fn strip_font_extension(name: &str) -> &str {
    let low = name.to_ascii_lowercase();
    for ext in [".woff2", ".woff", ".ttf", ".otf", ".ttc"] {
        if low.ends_with(ext) && name.len() > ext.len() {
            return &name[..name.len() - ext.len()];
        }
    }
    name
}

fn fusion_pixel_short_alias(norm: &str) -> Option<String> {
    let rest = norm.strip_prefix("fusion pixel ")?;
    let px_idx = rest.find("px ")?;
    let digits = &rest[..px_idx];
    if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
        return Some(format!("fusion pixel {digits}px"));
    }
    None
}

fn is_pixel_font_resource(raw_name: &str, families: &[String]) -> bool {
    let low_path = raw_name.to_ascii_lowercase();
    let is_icon = families
        .iter()
        .any(|f| f.starts_with("font awesome") || f.starts_with("fa-"))
        || low_path.contains("fa-regular")
        || low_path.contains("fa-solid")
        || low_path.contains("fa-brands")
        || low_path.contains("fa-v4");
    if is_icon {
        return false;
    }
    if low_path.ends_with(".ttf") || low_path.ends_with(".otf") {
        return true;
    }
    families.iter().any(|f| {
        f.contains("pixel")
            || f.contains("tinyunicode")
            || f.contains("spess font")
            || f.contains("pixellari")
            || f.contains("grand9k")
            || f.contains("vcr osd")
            || f.contains("fixedsys")
            || f.contains("small fonts")
            || f.contains("bitmap")
    })
}

fn is_supported_sfnt(bytes: &[u8]) -> bool {
    if bytes.len() < 12 {
        return false;
    }
    matches!(
        &bytes[..4],
        [0x00, 0x01, 0x00, 0x00] | b"OTTO" | b"true" | b"ttcf"
    )
}

/// Normalize SFNT or WOFF1 bytes into raw SFNT bytes accepted by `epaint`/`ab_glyph`.
fn normalize_font_bytes(bytes: Vec<u8>) -> Option<Vec<u8>> {
    if bytes.len() < 12 {
        return None;
    }
    if is_supported_sfnt(&bytes) {
        return Some(bytes);
    }
    if &bytes[..4] == b"wOFF" {
        return decode_woff_to_sfnt(&bytes);
    }
    None
}

/// Decompress a WOFF 1.0 (`wOFF`) font container into standard SFNT bytes.
pub fn decode_woff_to_sfnt(woff: &[u8]) -> Option<Vec<u8>> {
    if woff.len() < 44 || &woff[..4] != b"wOFF" {
        return None;
    }
    let flavor = &woff[4..8];
    let num_tables = u16::from_be_bytes([woff[12], woff[13]]) as usize;
    let total_sfnt_size = u32::from_be_bytes([woff[16], woff[17], woff[18], woff[19]]) as usize;
    if num_tables == 0 || num_tables > 512 || total_sfnt_size > MAX_WOFF_EXPANDED_BYTES {
        return None;
    }
    let dir_end = 44usize.checked_add(num_tables.checked_mul(20)?)?;
    if dir_end > woff.len() {
        return None;
    }

    let sfnt_header_len = 12 + num_tables * 16;
    let mut out = Vec::with_capacity(total_sfnt_size.max(sfnt_header_len));
    // SFNT offset table header.
    out.extend_from_slice(flavor);
    out.extend_from_slice(&(num_tables as u16).to_be_bytes());
    let mut search_range = 16u16;
    let mut entry_selector = 0u16;
    while (search_range as usize) * 2 <= num_tables * 16 {
        search_range *= 2;
        entry_selector += 1;
    }
    let range_shift = (num_tables as u16).saturating_mul(16).saturating_sub(search_range);
    out.extend_from_slice(&search_range.to_be_bytes());
    out.extend_from_slice(&entry_selector.to_be_bytes());
    out.extend_from_slice(&range_shift.to_be_bytes());
    // Reserve table directory records.
    out.resize(sfnt_header_len, 0);

    for i in 0..num_tables {
        let rec = 44 + i * 20;
        let tag = &woff[rec..rec + 4];
        let offset = u32::from_be_bytes([woff[rec + 4], woff[rec + 5], woff[rec + 6], woff[rec + 7]]) as usize;
        let comp_len = u32::from_be_bytes([woff[rec + 8], woff[rec + 9], woff[rec + 10], woff[rec + 11]]) as usize;
        let orig_len = u32::from_be_bytes([woff[rec + 12], woff[rec + 13], woff[rec + 14], woff[rec + 15]]) as usize;
        let checksum = &woff[rec + 16..rec + 20];

        if offset.checked_add(comp_len)? > woff.len() || orig_len > MAX_WOFF_EXPANDED_BYTES {
            return None;
        }
        let dst_offset = out.len();
        if comp_len == orig_len {
            out.extend_from_slice(&woff[offset..offset + comp_len]);
        } else if comp_len < orig_len {
            let dec = ZlibDecoder::new(&woff[offset..offset + comp_len]);
            let mut buf = Vec::with_capacity(orig_len);
            dec.take((orig_len as u64) + 1).read_to_end(&mut buf).ok()?;
            if buf.len() != orig_len {
                return None;
            }
            out.extend_from_slice(&buf);
        } else {
            return None;
        }
        while out.len() % 4 != 0 {
            out.push(0);
        }
        if out.len() > MAX_WOFF_EXPANDED_BYTES {
            return None;
        }

        let dst_rec = 12 + i * 16;
        out[dst_rec..dst_rec + 4].copy_from_slice(tag);
        out[dst_rec + 4..dst_rec + 8].copy_from_slice(checksum);
        out[dst_rec + 8..dst_rec + 12].copy_from_slice(&(dst_offset as u32).to_be_bytes());
        out[dst_rec + 12..dst_rec + 16].copy_from_slice(&(orig_len as u32).to_be_bytes());
    }
    Some(out)
}

/// Extract TrueType/OpenType family names (`name` table NameID 1, 16, fallback 4).
/// Mirrors `client/src/maptext.ts::sfntFamilies` / `fontNameTable`.
pub fn extract_sfnt_families(bytes: &[u8]) -> Vec<String> {
    let Some(sfnt_offset) = resolve_sfnt_offset(bytes) else {
        return Vec::new();
    };
    if sfnt_offset + 12 > bytes.len() {
        return Vec::new();
    }
    let num_tables = u16::from_be_bytes([bytes[sfnt_offset + 4], bytes[sfnt_offset + 5]]) as usize;
    let dir_end = match sfnt_offset
        .checked_add(12)
        .and_then(|v| v.checked_add(num_tables.checked_mul(16)?))
    {
        Some(end) if end <= bytes.len() => end,
        _ => return Vec::new(),
    };
    let _ = dir_end;

    for i in 0..num_tables {
        let rec = sfnt_offset + 12 + i * 16;
        if &bytes[rec..rec + 4] != b"name" {
            continue;
        }
        let at = u32::from_be_bytes([
            bytes[rec + 8],
            bytes[rec + 9],
            bytes[rec + 10],
            bytes[rec + 11],
        ]) as usize;
        let len = u32::from_be_bytes([
            bytes[rec + 12],
            bytes[rec + 13],
            bytes[rec + 14],
            bytes[rec + 15],
        ]) as usize;
        let Some(end) = at.checked_add(len) else {
            return Vec::new();
        };
        if end > bytes.len() || at + 6 > end {
            return Vec::new();
        }
        return parse_name_table(&bytes[at..end]);
    }
    Vec::new()
}

fn parse_name_table(table: &[u8]) -> Vec<String> {
    if table.len() < 6 {
        return Vec::new();
    }
    let count = u16::from_be_bytes([table[2], table[3]]) as usize;
    let strings_off = u16::from_be_bytes([table[4], table[5]]) as usize;
    if 6 + count * 12 > table.len() || strings_off > table.len() {
        return Vec::new();
    }

    let mut families: Vec<String> = Vec::new();
    let mut full_name: Option<String> = None;

    for j in 0..count {
        let r = 6 + j * 12;
        let platform = u16::from_be_bytes([table[r], table[r + 1]]);
        let name_id = u16::from_be_bytes([table[r + 6], table[r + 7]]);
        let length = u16::from_be_bytes([table[r + 8], table[r + 9]]) as usize;
        let offset = u16::from_be_bytes([table[r + 10], table[r + 11]]) as usize;

        if !matches!(name_id, 1 | 4 | 16) || !matches!(platform, 0 | 1 | 3) || length == 0 {
            continue;
        }
        let Some(s_start) = strings_off.checked_add(offset) else {
            continue;
        };
        let Some(s_end) = s_start.checked_add(length) else {
            continue;
        };
        if s_end > table.len() {
            continue;
        }
        let raw = &table[s_start..s_end];
        let decoded = if platform == 0 || platform == 3 {
            if length % 2 != 0 {
                continue;
            }
            let units: Vec<u16> = raw
                .chunks_exact(2)
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect();
            String::from_utf16_lossy(&units)
        } else {
            raw.iter().map(|&b| char::from(b)).collect()
        };
        let name = decoded.trim().to_string();
        if name.is_empty() {
            continue;
        }
        if name_id == 4 {
            if full_name.is_none() {
                full_name = Some(name);
            }
        } else if !families.contains(&name) {
            families.push(name);
        }
    }

    if !families.is_empty() {
        families
    } else if let Some(full) = full_name {
        vec![full]
    } else {
        Vec::new()
    }
}

fn resolve_sfnt_offset(bytes: &[u8]) -> Option<usize> {
    resolve_sfnt_offset_at(bytes, 0)
}

fn resolve_sfnt_offset_at(bytes: &[u8], face_index: u32) -> Option<usize> {
    if bytes.len() < 12 {
        return None;
    }
    if &bytes[..4] == b"ttcf" {
        if bytes.len() < 16 {
            return None;
        }
        let num_fonts = u32::from_be_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
        if num_fonts == 0 || face_index >= num_fonts {
            return None;
        }
        let off_pos = 12usize.checked_add((face_index as usize).checked_mul(4)?)?;
        if off_pos + 4 > bytes.len() {
            return None;
        }
        let off = u32::from_be_bytes([
            bytes[off_pos],
            bytes[off_pos + 1],
            bytes[off_pos + 2],
            bytes[off_pos + 3],
        ]) as usize;
        (off + 12 <= bytes.len()).then_some(off)
    } else if matches!(&bytes[..4], [0x00, 0x01, 0x00, 0x00] | b"OTTO" | b"true") {
        (face_index == 0).then_some(0)
    } else {
        None
    }
}

/// Validate that SFNT bytes contain the mandatory tables (`head`, `hhea`, `maxp`, `cmap` + outlines)
/// so `epaint::Fonts::new` can NEVER panic on corrupt or stub font payloads.
fn is_parseable_sfnt(bytes: &[u8]) -> bool {
    is_parseable_sfnt_face(bytes, 0)
}

fn is_parseable_sfnt_face(bytes: &[u8], face_index: u32) -> bool {
    let Some(off) = resolve_sfnt_offset_at(bytes, face_index) else {
        return false;
    };
    if off + 12 > bytes.len() {
        return false;
    }
    let num_tables = u16::from_be_bytes([bytes[off + 4], bytes[off + 5]]) as usize;
    if num_tables < 4 || num_tables > 512 {
        return false;
    }
    let Some(dir_end) = off
        .checked_add(12)
        .and_then(|v| v.checked_add(num_tables.checked_mul(16)?))
    else {
        return false;
    };
    if dir_end > bytes.len() {
        return false;
    }
    let mut has_head = false;
    let mut has_hhea = false;
    let mut has_maxp = false;
    let mut has_cmap = false;
    let mut has_hmtx = false;
    let mut has_outlines = false;
    for i in 0..num_tables {
        let rec = off + 12 + i * 16;
        let tag = &bytes[rec..rec + 4];
        let tbl_off = u32::from_be_bytes([
            bytes[rec + 8],
            bytes[rec + 9],
            bytes[rec + 10],
            bytes[rec + 11],
        ]) as usize;
        let tbl_len = u32::from_be_bytes([
            bytes[rec + 12],
            bytes[rec + 13],
            bytes[rec + 14],
            bytes[rec + 15],
        ]) as usize;
        if tbl_off.checked_add(tbl_len).is_none_or(|e| e > bytes.len()) {
            return false;
        }
        match tag {
            b"head" if tbl_len >= 54 => {
                let upem = u16::from_be_bytes([bytes[tbl_off + 18], bytes[tbl_off + 19]]);
                if (16..=16384).contains(&upem) {
                    has_head = true;
                }
            }
            b"hhea" if tbl_len >= 36 => has_hhea = true,
            b"maxp" if tbl_len >= 6 => has_maxp = true,
            b"cmap" if tbl_len >= 4 => has_cmap = true,
            b"hmtx" if tbl_len >= 4 => has_hmtx = true,
            b"glyf" | b"CFF " | b"CFF2" if tbl_len > 0 => has_outlines = true,
            _ => {}
        }
    }
    has_head && has_hhea && has_maxp && has_cmap && has_hmtx && has_outlines
}

fn read_be_u16(bytes: &[u8], off: usize) -> Option<u16> {
    let slice = bytes.get(off..off + 2)?;
    Some(u16::from_be_bytes([slice[0], slice[1]]))
}

fn read_be_u32(bytes: &[u8], off: usize) -> Option<u32> {
    let slice = bytes.get(off..off + 4)?;
    Some(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// Check whether an SFNT face's `cmap` table maps `ch` to a non-zero glyph ID (supporting
/// Format 4 BMP and Format 12 UCS-4 Unicode subtables). Prevents selecting Latin-only fallback
/// fonts (e.g. `DejaVuSans.ttf` returned by `fc-match :lang=zh-cn` on minimal Linux hosts)
/// as a CJK fallback font.
fn sfnt_face_has_glyph(bytes: &[u8], face_index: u32, ch: char) -> bool {
    let Some(off) = resolve_sfnt_offset_at(bytes, face_index) else {
        return false;
    };
    let Some(num_tables) = read_be_u16(bytes, off + 4).map(usize::from) else {
        return false;
    };
    if num_tables < 4 || num_tables > 512 {
        return false;
    }
    let mut cmap_slice: Option<&[u8]> = None;
    for i in 0..num_tables {
        let rec = off + 12 + i * 16;
        let Some(tag) = bytes.get(rec..rec + 4) else {
            return false;
        };
        if tag == b"cmap" {
            let Some(tbl_off) = read_be_u32(bytes, rec + 8).map(|v| v as usize) else {
                return false;
            };
            let Some(tbl_len) = read_be_u32(bytes, rec + 12).map(|v| v as usize) else {
                return false;
            };
            cmap_slice = tbl_off
                .checked_add(tbl_len)
                .and_then(|end| bytes.get(tbl_off..end));
            break;
        }
    }
    let Some(cmap) = cmap_slice else {
        return false;
    };
    let Some(num_subtables) = read_be_u16(cmap, 2).map(usize::from) else {
        return false;
    };
    let cp = ch as u32;
    for i in 0..num_subtables.min(64) {
        let rec = 4 + i * 8;
        let (Some(platform), Some(encoding), Some(sub_off)) = (
            read_be_u16(cmap, rec),
            read_be_u16(cmap, rec + 2),
            read_be_u32(cmap, rec + 4).map(|v| v as usize),
        ) else {
            continue;
        };
        let is_unicode = platform == 0 || (platform == 3 && matches!(encoding, 1 | 10));
        if !is_unicode {
            continue;
        }
        let Some(sub) = cmap.get(sub_off..) else {
            continue;
        };
        let Some(format) = read_be_u16(sub, 0) else {
            continue;
        };
        if format == 4 && cp <= 0xFFFF {
            let Some(seg_count_x2) = read_be_u16(sub, 6).map(usize::from) else {
                continue;
            };
            let seg_count = seg_count_x2 / 2;
            let end_base = 14usize;
            let start_base = end_base + seg_count_x2 + 2;
            let delta_base = start_base + seg_count_x2;
            let range_base = delta_base + seg_count_x2;
            if range_base + seg_count_x2 > sub.len() {
                continue;
            }
            let cp16 = cp as u16;
            for seg in 0..seg_count {
                let Some(end_c) = read_be_u16(sub, end_base + seg * 2) else {
                    break;
                };
                if cp16 > end_c {
                    continue;
                }
                let Some(start_c) = read_be_u16(sub, start_base + seg * 2) else {
                    break;
                };
                if cp16 < start_c {
                    break;
                }
                let Some(id_delta) = read_be_u16(sub, delta_base + seg * 2) else {
                    break;
                };
                let range_pos = range_base + seg * 2;
                let Some(id_range_off) = read_be_u16(sub, range_pos).map(usize::from) else {
                    break;
                };
                let gid = if id_range_off == 0 {
                    cp16.wrapping_add(id_delta)
                } else {
                    let glyph_pos = range_pos + id_range_off + usize::from(cp16 - start_c) * 2;
                    let raw = read_be_u16(sub, glyph_pos).unwrap_or(0);
                    if raw == 0 {
                        0
                    } else {
                        raw.wrapping_add(id_delta)
                    }
                };
                if gid != 0 {
                    return true;
                }
                break;
            }
        } else if format == 12 {
            let Some(num_groups) = read_be_u32(sub, 12).map(|v| v as usize) else {
                continue;
            };
            if 16usize
                .checked_add(num_groups.checked_mul(12).unwrap_or(usize::MAX))
                .is_none_or(|end| end > sub.len())
            {
                continue;
            }
            let mut lo = 0usize;
            let mut hi = num_groups;
            while lo < hi {
                let mid = lo + (hi - lo) / 2;
                let g = 16 + mid * 12;
                let (Some(start_c), Some(end_c), Some(start_gid)) = (
                    read_be_u32(sub, g),
                    read_be_u32(sub, g + 4),
                    read_be_u32(sub, g + 8),
                ) else {
                    break;
                };
                if cp < start_c {
                    hi = mid;
                } else if cp > end_c {
                    lo = mid + 1;
                } else {
                    let gid = start_gid.saturating_add(cp - start_c);
                    if gid != 0 {
                        return true;
                    }
                    break;
                }
            }
        }
    }
    false
}

fn sfnt_face_has_cjk_glyphs(bytes: &[u8], face_index: u32) -> bool {
    sfnt_face_has_glyph(bytes, face_index, '中') && sfnt_face_has_glyph(bytes, face_index, '分')
}

fn load_valid_cjk_font(
    path: &std::path::Path,
    face_index: u32,
    max_bytes: u64,
) -> Option<(String, Arc<FontData>)> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() == 0 || meta.len() > max_bytes {
        return None;
    }
    let data = crate::ui::theme::system_font_data(path, face_index)?;
    let bytes = &data.font;
    let resolved_idx = if is_parseable_sfnt_face(&bytes, face_index)
        && sfnt_face_has_cjk_glyphs(&bytes, face_index)
    {
        face_index
    } else if face_index != 0
        && is_parseable_sfnt_face(&bytes, 0)
        && sfnt_face_has_cjk_glyphs(&bytes, 0)
    {
        0
    } else {
        return None;
    };
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("cjk")
        .to_string();
    Some((
        name,
        if resolved_idx == face_index {
            data
        } else {
            crate::ui::theme::system_font_data(path, resolved_idx)?
        },
    ))
}

static SYSTEM_CJK_FONT: std::sync::OnceLock<Option<(String, Arc<FontData>)>> =
    std::sync::OnceLock::new();
static SYSTEM_CJK_PROBE_STARTED: std::sync::Once = std::sync::Once::new();

fn start_system_cjk_probe_async() {
    if SYSTEM_CJK_FONT.get().is_some() {
        return;
    }
    SYSTEM_CJK_PROBE_STARTED.call_once(|| {
        let spawned = std::thread::Builder::new()
            .name("dmrun-cjk-font-probe".to_string())
            .spawn(|| {
                let loaded = probe_system_cjk_ttf();
                let _ = SYSTEM_CJK_FONT.set(loaded);
            });
        if spawned.is_err() {
            let _ = SYSTEM_CJK_FONT.set(None);
        }
    });
}

fn probe_system_cjk_ttf() -> Option<(String, Arc<FontData>)> {
    // Prefer dynamic OS discovery (`fc-match` on Linux/NixOS, plus Windows/macOS system CJK faces
    // with exact `.ttc` face indices). Pass 1 prefers compact fonts (`<= MAX_FONT_FILE_BYTES`) so
    // we don't map a 112 MiB Super-OTC when a 17 MiB CJK font is installed; Pass 2 accepts local
    // Super-OTCs up to `MAX_SYSTEM_CJK_FONT_BYTES` so Chinese maptext never degrades to tofu boxes.
    let discovered = crate::ui::theme::discover_system_cjk_fonts();
    for (path, index) in &discovered {
        if let Some(loaded) = load_valid_cjk_font(path, *index, MAX_FONT_FILE_BYTES) {
            return Some(loaded);
        }
    }

    #[cfg(target_os = "windows")]
    const CANDIDATES: &[(&str, u32)] = &[
        ("C:\\Windows\\Fonts\\msyh.ttc", 0),
        ("C:\\Windows\\Fonts\\msyh.ttf", 0),
        ("C:\\Windows\\Fonts\\simhei.ttf", 0),
        ("C:\\Windows\\Fonts\\simsun.ttc", 0),
        ("C:\\Windows\\Fonts\\simkai.ttf", 0),
        ("C:\\Windows\\Fonts\\simfang.ttf", 0),
        ("C:\\Windows\\Fonts\\arialuni.ttf", 0),
    ];
    #[cfg(target_os = "macos")]
    const CANDIDATES: &[(&str, u32)] = &[
        ("/System/Library/Fonts/PingFang.ttc", 2),
        ("/System/Library/Fonts/STHeiti Medium.ttc", 0),
        ("/Library/Fonts/Arial Unicode.ttf", 0),
    ];
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    const CANDIDATES: &[(&str, u32)] = &[
        ("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc", 2),
        ("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.otf", 0),
        ("/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc", 2),
        ("/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.otf", 0),
        ("/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf", 0),
        ("/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc", 0),
        ("/usr/share/fonts/truetype/wqy/wqy-microhei.ttc", 0),
        ("/usr/share/fonts/truetype/arphic/uming.ttc", 0),
        ("/run/current-system/sw/share/X11/fonts/NotoSansCJKsc-Regular.otf", 0),
        ("/run/current-system/sw/share/X11/fonts/DroidSansFallbackFull.ttf", 0),
    ];

    for &(path, index) in CANDIDATES {
        if let Some(loaded) =
            load_valid_cjk_font(std::path::Path::new(path), index, MAX_FONT_FILE_BYTES)
        {
            return Some(loaded);
        }
    }

    for (path, index) in &discovered {
        if let Some(loaded) = load_valid_cjk_font(path, *index, MAX_SYSTEM_CJK_FONT_BYTES) {
            return Some(loaded);
        }
    }
    None
}

#[inline]
fn blend_pixel_over(buf: &mut [u8], w: u32, x: u32, y: u32, src: [u8; 4]) {
    let idx = ((y * w + x) * 4) as usize;
    let sa = f32::from(src[3]) / 255.0;
    let da = f32::from(buf[idx + 3]) / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 1e-6 {
        return;
    }
    let inv = 1.0 / out_a;
    for c in 0..3 {
        let sc = f32::from(src[c]) / 255.0;
        let dc = f32::from(buf[idx + c]) / 255.0;
        let p = sc * sa + dc * da * (1.0 - sa);
        buf[idx + c] = (p * inv * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
    }
    buf[idx + 3] = (out_a * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
}

fn fill_rect_over(
    buf: &mut [u8],
    w: u32,
    h: u32,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    color: [u8; 4],
) {
    let cx0 = x0.clamp(0, w as i32) as u32;
    let cy0 = y0.clamp(0, h as i32) as u32;
    let cx1 = x1.clamp(0, w as i32) as u32;
    let cy1 = y1.clamp(0, h as i32) as u32;
    for y in cy0..cy1 {
        for x in cx0..cx1 {
            blend_pixel_over(buf, w, x, y, color);
        }
    }
}

fn apply_text_outline_bbox(
    fg: &[u8],
    w: u32,
    h: u32,
    radius: i32,
    outline_color: [u8; 4],
    square: bool,
    dirty_bbox: [i32; 4],
) -> Vec<u8> {
    let wi = w as i32;
    let hi = h as i32;
    let r2 = radius * radius;
    let mut out = vec![0u8; fg.len()];
    let oa_scale = f32::from(outline_color[3]) / 255.0;

    let y_start = (dirty_bbox[1] - radius).clamp(0, hi);
    let y_end = (dirty_bbox[3] + radius + 1).clamp(0, hi);
    let x_start = (dirty_bbox[0] - radius).clamp(0, wi);
    let x_end = (dirty_bbox[2] + radius + 1).clamp(0, wi);

    for y in y_start..y_end {
        for x in x_start..x_end {
            let mut max_a = 0u8;
            for dy in -radius..=radius {
                let ny = y + dy;
                if ny < dirty_bbox[1] || ny > dirty_bbox[3] || ny < 0 || ny >= hi {
                    continue;
                }
                for dx in -radius..=radius {
                    if !square && dx * dx + dy * dy > r2 {
                        continue;
                    }
                    let nx = x + dx;
                    if nx < dirty_bbox[0] || nx > dirty_bbox[2] || nx < 0 || nx >= wi {
                        continue;
                    }
                    let a = fg[((ny as u32 * w + nx as u32) * 4 + 3) as usize];
                    if a > max_a {
                        max_a = a;
                        if max_a == 255 {
                            break;
                        }
                    }
                }
                if max_a == 255 {
                    break;
                }
            }

            let idx = ((y as u32 * w + x as u32) * 4) as usize;
            let fg_px = [fg[idx], fg[idx + 1], fg[idx + 2], fg[idx + 3]];
            if max_a > 0 {
                let oa = (f32::from(max_a) * oa_scale + 0.5).clamp(0.0, 255.0) as u8;
                out[idx] = outline_color[0];
                out[idx + 1] = outline_color[1];
                out[idx + 2] = outline_color[2];
                out[idx + 3] = oa;
            }
            if fg_px[3] > 0 {
                blend_pixel_over(&mut out, w, x as u32, y as u32, fg_px);
            }
        }
    }
    out
}

fn hash_str64(s: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut hasher);
    hasher.finish()
}

fn hash_bytes64(b: &[u8]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    b.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn parse_maptext_html_handles_styles_entities_and_outline() {
        let html = r#"<center><span style="color:#ff8800;font-size:12px;-dm-text-outline:1px #112233">Hello &amp; <b>World</b></span><br><font color="cyan">Line 2</font></center>"#;
        let parsed = parse_maptext_html(html, &MaptextStyle::default());
        assert_eq!(parsed.halign, MaptextHAlign::Center);
        assert_eq!(parsed.outline_px, 1);
        assert_eq!(parsed.outline_color, [0x11, 0x22, 0x33, 255]);
        let combined: String = parsed.runs.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(combined, "Hello & World\nLine 2");
        assert!(parsed.runs.iter().any(|r| r.text == "World" && r.style.bold));
        assert!(parsed.runs.iter().any(|r| r.text == "Line 2" && r.style.color == [0, 255, 255, 255]));
    }

    #[test]
    fn status_display_led_parses_valign_top_and_font_shorthand() {
        // Exact TGstation / SPLURT status_display.dm:376 centered LED markup.
        let centered = r#"<div style="color:#40628a;font:12pt 'TinyUnicode';text-align:center" valign="top">SHUTTLE</div>"#;
        let parsed = parse_maptext_html(centered, &MaptextStyle::default());
        assert_eq!(parsed.valign, MaptextVAlign::Top, "LED must align to TOP of box, not bottom");
        assert_eq!(parsed.halign, MaptextHAlign::Center);
        assert_eq!(parsed.runs.len(), 1);
        let st = &parsed.runs[0].style;
        assert_eq!(st.color, [0x40, 0x62, 0x8a, 255]);
        assert!((st.font_size - 16.0).abs() < 0.01, "12pt = 16px, got {}", st.font_size);
        assert_eq!(st.font_family.as_deref(), Some("tinyunicode"));

        // Exact TGstation marquee quirk (missing semicolon before text-align:right!).
        let marquee = r#"<div style="color:#40628a;font:12pt 'TinyUnicode'text-align:right" valign="top">RED ALERT</div>"#;
        let parsed_m = parse_maptext_html(marquee, &MaptextStyle::default());
        assert_eq!(parsed_m.valign, MaptextVAlign::Top);
        assert_eq!(parsed_m.halign, MaptextHAlign::Right);
        assert_eq!(parsed_m.runs[0].style.font_family.as_deref(), Some("tinyunicode"));
        assert!((parsed_m.runs[0].style.font_size - 16.0).abs() < 0.01);

        // Rasterized single-line LED text MUST sit in the TOP half of the 32px maptext box,
        // NEVER at the bottom (rows 20..31 which hang below the LED screen!).
        let short_led = r#"<div style="color:#40628a;font:12pt 'TinyUnicode';text-align:center" valign="top">OK</div>"#;
        let mut engine = MaptextEngine::new();
        let raster = engine
            .rasterize(short_led, 32.0, 32.0, 1.0)
            .expect("LED text should rasterize");
        let ys: Vec<u32> = (0..raster.height)
            .filter(|&y| {
                (0..raster.width)
                    .any(|x| raster.rgba[((y * raster.width + x) * 4 + 3) as usize] > 20)
            })
            .collect();
        assert!(!ys.is_empty(), "LED should have visible pixels");
        let min_y = *ys.first().unwrap();
        let max_y = *ys.last().unwrap();
        assert!(
            min_y < 10 && max_y < 18,
            "valign=top LED text must occupy upper half of 32px box, got rows {min_y}..={max_y}"
        );
    }

    #[test]
    fn skin_stylesheet_parses_all_classes_and_isolates_led_from_maptext_class() {
        let skin_css = r#"
            #maptext { font-family: "Fusion Pixel 12px Mono zh_hans"; font-size: 9pt; }
            img.icon { width: auto; height: auto }
            .center { text-align: center; font-family: 'Fusion Pixel 12px Mono zh_hans', 'Pixellari'; font-size: 9pt; -dm-text-outline: 1px black; line-height: 1.0; }
            .maptext { font-family: 'Fusion Pixel 8px Mono zh_hans', 'Grand9K Pixel'; font-size: 6pt; -dm-text-outline: 1px black; color: white; line-height: 1.0; }
            .context { font-family: 'Fusion Pixel 12px Mono zh_hans', 'Pixellari'; font-size: 9pt; -dm-text-outline: 1px black; }
            .subcontext { font-family: 'Fusion Pixel 8px Mono zh_hans', 'TinyUnicode'; font-size: 6pt; line-height: 1.0; }
        "#;
        let mut engine = MaptextEngine::new();
        engine.set_skin_maptext_style(skin_css);
        assert!(engine.skin_class_count() >= 4);

        // Runechat uses `.maptext` -> 6pt (8px), 1px black outline, Fusion Pixel 8px + Grand9K fallback chain.
        let runechat = parse_maptext_html_with_classes(
            "<span class='maptext'>Hello</span>",
            &engine.base_style,
            &engine.skin_classes,
        );
        assert_eq!(runechat.outline_px, 1);
        assert!((runechat.runs[0].style.font_size - 8.0).abs() < 0.01);
        assert_eq!(
            runechat.runs[0].style.font_families,
            vec!["fusion pixel 8px mono zh_hans", "grand9k pixel"]
        );

        // Screentip uses `.context` + nested `.subcontext`.
        let tip = parse_maptext_html_with_classes(
            "<span class='context' style='text-align: center; color: white'>Airlock<br><span class='subcontext'>LMB: Open</span></span>",
            &engine.base_style,
            &engine.skin_classes,
        );
        assert_eq!(tip.halign, MaptextHAlign::Center);
        assert_eq!(tip.valign, MaptextVAlign::Bottom);
        assert_eq!(tip.runs.len(), 2);
        assert!((tip.runs[0].style.font_size - 12.0).abs() < 0.01);
        assert_eq!(tip.runs[0].style.font_families[0], "fusion pixel 12px mono zh_hans");
        assert!((tip.runs[1].style.font_size - 8.0).abs() < 0.01);
        assert_eq!(tip.runs[1].style.font_families[0], "fusion pixel 8px mono zh_hans");

        // Status display LED does NOT have class='maptext', so it must NOT inherit `.maptext`'s outline!
        let led = parse_maptext_html_with_classes(
            r#"<div style="color:#40628a;font:12pt 'TinyUnicode';text-align:center" valign="top">ETA</div>"#,
            &engine.base_style,
            &engine.skin_classes,
        );
        assert_eq!(led.outline_px, 0);
        assert_eq!(led.valign, MaptextVAlign::Top);
        assert_eq!(led.runs[0].style.font_family.as_deref(), Some("tinyunicode"));
    }

    #[test]
    fn large_screentip_at_hidpi_never_clips_bottom_text() {
        let mut engine = MaptextEngine::new();
        let html = r#"<span style="text-align:center;color:white;font-size:12px;-dm-text-outline:1px black">Airlock</span>"#;
        for dpr in [1.0, 2.0, 3.0, 4.0] {
            let raster = engine
                .rasterize(html, 608.0, 480.0, dpr)
                .expect("large 608x480 screentip must rasterize at every HiDPI scale");
            assert!(raster.width <= MAX_MAPTEXT_DIM);
            assert!(raster.height <= MAX_MAPTEXT_DIM);
            // Tightly cropped screentip must stay near the bottom 15% of the 480px box
            // AND shrink VRAM/RAM footprint by >10x vs the uncropped 608x480 HiDPI canvas!
            assert!(
                raster.logical_offset_y < 480.0 * 0.15
                    && raster.logical_offset_y + raster.logical_h <= 480.0 * 0.25,
                "cropped screentip must sit near bottom of 608x480 box at dpr={dpr}: offset_y={}, logical_h={}",
                raster.logical_offset_y,
                raster.logical_h
            );
            assert!(
                raster.rgba.len() < 512 * 1024,
                "cropped 608x480 single-line screentip at dpr={dpr} must be <512 KB (got {} bytes)",
                raster.rgba.len()
            );
            let visible_pixels = raster
                .rgba
                .chunks_exact(4)
                .filter(|px| px[3] > 20)
                .count();
            assert!(
                visible_pixels > 10,
                "screentip text must be visible near bottom of 608x480 box at dpr={dpr}, got {visible_pixels}"
            );
        }
    }

    #[test]
    fn sfnt_name_table_and_woff_decoding_extract_real_families() {
        // Build a minimal SFNT containing a `name` table with NameID 1 = "TinyUnicode".
        let utf16: Vec<u8> = "TinyUnicode"
            .encode_utf16()
            .flat_map(|u| u.to_be_bytes())
            .collect();
        let mut name_tbl = Vec::new();
        name_tbl.extend_from_slice(&0u16.to_be_bytes()); // format
        name_tbl.extend_from_slice(&1u16.to_be_bytes()); // count
        name_tbl.extend_from_slice(&18u16.to_be_bytes()); // stringOffset (6 + 12)
        name_tbl.extend_from_slice(&3u16.to_be_bytes()); // platform = Windows
        name_tbl.extend_from_slice(&1u16.to_be_bytes()); // encoding = Unicode BMP
        name_tbl.extend_from_slice(&0x0409u16.to_be_bytes()); // lang
        name_tbl.extend_from_slice(&1u16.to_be_bytes()); // nameId = Family
        name_tbl.extend_from_slice(&(utf16.len() as u16).to_be_bytes());
        name_tbl.extend_from_slice(&0u16.to_be_bytes()); // offset
        name_tbl.extend_from_slice(&utf16);

        let mut sfnt = Vec::new();
        sfnt.extend_from_slice(&[0x00, 0x01, 0x00, 0x00]); // sfntVersion
        sfnt.extend_from_slice(&1u16.to_be_bytes()); // numTables
        sfnt.extend_from_slice(&[0; 6]);
        sfnt.extend_from_slice(b"name");
        sfnt.extend_from_slice(&0u32.to_be_bytes()); // checksum
        sfnt.extend_from_slice(&28u32.to_be_bytes()); // offset = 12 + 16
        sfnt.extend_from_slice(&(name_tbl.len() as u32).to_be_bytes());
        sfnt.extend_from_slice(&name_tbl);

        assert_eq!(extract_sfnt_families(&sfnt), vec!["TinyUnicode"]);

        // Wrap uncompressed table in WOFF1 container and verify round-trip decode.
        let mut woff = Vec::new();
        woff.extend_from_slice(b"wOFF");
        woff.extend_from_slice(&[0x00, 0x01, 0x00, 0x00]); // flavor
        let total_len = (44 + 20 + name_tbl.len()) as u32;
        woff.extend_from_slice(&total_len.to_be_bytes());
        woff.extend_from_slice(&1u16.to_be_bytes()); // numTables
        woff.extend_from_slice(&0u16.to_be_bytes()); // reserved
        woff.extend_from_slice(&(sfnt.len() as u32).to_be_bytes());
        woff.extend_from_slice(&[0; 24]); // version/meta/priv
        woff.extend_from_slice(b"name");
        woff.extend_from_slice(&64u32.to_be_bytes()); // offset
        woff.extend_from_slice(&(name_tbl.len() as u32).to_be_bytes()); // compLen
        woff.extend_from_slice(&(name_tbl.len() as u32).to_be_bytes()); // origLen
        woff.extend_from_slice(&0u32.to_be_bytes()); // checksum
        woff.extend_from_slice(&name_tbl);

        let decoded = decode_woff_to_sfnt(&woff).expect("valid wOFF1 must decode");
        assert_eq!(extract_sfnt_families(&decoded), vec!["TinyUnicode"]);
    }

    #[test]
    fn parse_skin_font_faces_extracts_safe_relative_rules() {
        let css = r#"
            /* @font-face { font-family: "Ignored"; src: url("no.ttf"); } */
            @font-face { font-family: "Fusion Pixel 12px"; src: url("fonts/pixel.ttf") format("truetype"); }
            @font-face { font-family: Other; src: url(/rsc/fonts/other.otf); }
            @font-face { font-family: External; src: url(https://example.org/bad.ttf); }
        "#;
        let faces = parse_skin_font_faces(css);
        assert_eq!(
            faces,
            vec![
                ("fusion pixel 12px".to_string(), "fonts/pixel.ttf".to_string()),
                ("other".to_string(), "fonts/other.otf".to_string()),
            ]
        );
    }

    #[test]
    fn real_game_fonts_render_crisp_led_and_cjk_when_present() {
        let Ok(game_dir) = std::env::var("DMRUN_TEST_GAME_DIR") else {
            return;
        };
        let root = Path::new(&game_dir);
        let tiny_path = root.join("interface/fonts/TinyUnicode.ttf");
        let fusion_path = root.join("modular_zh/modules/i18n/fonts/fusion_pixel_12px_zh_hans.ttf");
        if !tiny_path.exists() || !fusion_path.exists() {
            return;
        }
        let mut engine = MaptextEngine::new();
        let tiny_bytes = std::fs::read(&tiny_path).unwrap();
        let fusion_bytes = std::fs::read(&fusion_path).unwrap();

        // Register using only file path (matching skin["fonts"]), relying on SFNT name table!
        assert!(engine.register_font_resource("interface/fonts/TinyUnicode.ttf", tiny_bytes));
        assert!(engine.register_font_resource(
            "modular_zh/modules/i18n/fonts/fusion_pixel_12px_zh_hans.ttf",
            fusion_bytes
        ));
        assert!(engine.has_font_family("TinyUnicode"));
        assert!(engine.has_font_family("Fusion Pixel 12px Mono zh_hans"));
        assert!(engine.has_font_family("Fusion Pixel 12px"));

        // Fractional DPI (1.5) must snap to integer 2x for pixel fonts with crisp binary glyph alpha.
        let led_html = r#"<div style="color:#40628a;font:12pt 'TinyUnicode';text-align:center" valign="top">SHUTL</div>"#;
        let led = engine
            .rasterize(led_html, 32.0, 32.0, 1.5)
            .expect("real TinyUnicode LED should rasterize");
        assert!(led.pixelated);
        assert_eq!(led.width, 64);
        assert_eq!(led.height, 64);
        // Every non-zero alpha pixel in an un-outlined pixel font must be fully crisp (255), zero blur!
        let semi_transparent = led
            .rgba
            .chunks_exact(4)
            .filter(|p| p[3] > 0 && p[3] < 255)
            .count();
        assert_eq!(
            semi_transparent, 0,
            "pixel font LED should have zero blurry semi-transparent pixels"
        );
        // Verify exact LED placement inside status_display.dmi `outline` window (BYOND y-up 8..=23):
        // Line 1 (maptext_y = -4 -> box top = 28) & Line 2 (maptext_y = -11 -> box top = 21).
        let ys_1x = {
            let r1 = engine.rasterize(led_html, 32.0, 32.0, 1.0).unwrap();
            let ys: Vec<u32> = (0..r1.height)
                .filter(|&y| {
                    (0..r1.width).any(|x| r1.rgba[((y * r1.width + x) * 4 + 3) as usize] > 0)
                })
                .collect();
            (*ys.first().unwrap(), *ys.last().unwrap())
        };
        // Top-down row `r` inside box maps to BYOND y-up = (maptext_y + 32 - 1) - r.
        // Line 1 (maptext_y = -4): top_y = 27 - ys_1x.0, bot_y = 27 - ys_1x.1
        // Line 2 (maptext_y = -11): top_y = 20 - ys_1x.0, bot_y = 20 - ys_1x.1
        let line1_top = 27i32 - ys_1x.0 as i32;
        let line1_bot = 27i32 - ys_1x.1 as i32;
        let line2_top = 20i32 - ys_1x.0 as i32;
        let line2_bot = 20i32 - ys_1x.1 as i32;
        assert!(
            line1_top <= 24 && line1_bot >= 16 && line2_top <= 17 && line2_bot >= 9,
            "Both LED lines must sit inside status_display outline [8..=23]: line1={line1_bot}..={line1_top}, line2={line2_bot}..={line2_top} (raster rows {}..={})",
            ys_1x.0, ys_1x.1
        );

        // Verify `00:02` single-line and `ETA<br>00:02` two-line status displays with real
        // `TinyUnicode.ttf` stay compact inside 32x32 without wrapping or overflowing.
        let timer_html = r#"<div style="color:#00ff00;font:12pt 'TinyUnicode';text-align:center" valign="top">00:02</div>"#;
        let timer_r = engine.rasterize(timer_html, 32.0, 32.0, 1.0).unwrap();
        let timer_bands = count_vertical_ink_bands(&timer_r);
        assert_eq!(
            timer_bands.len(),
            1,
            "Real TinyUnicode '00:02' must stay on 1 line inside 32x32, got {timer_bands:?}"
        );
        let eta_two_html = r#"<div style="color:#00ff00;font:12pt 'TinyUnicode';text-align:center" valign="top">ETA<br>00:02</div>"#;
        let eta_two_r = engine.rasterize(eta_two_html, 32.0, 32.0, 1.0).unwrap();
        let eta_two_bands = count_vertical_ink_bands(&eta_two_r);
        assert_eq!(
            eta_two_bands.len(),
            2,
            "Real TinyUnicode 'ETA<br>00:02' must produce 2 clean rows inside 32x32, got {eta_two_bands:?}"
        );
        assert!(eta_two_bands[0].1 < eta_two_bands[1].0 && eta_two_bands[1].1 < 30);

        // Real Chinese pixel font screentip must render cleanly in Fusion Pixel 12px.
        engine.set_skin_maptext_style(
            ".context { font-family: 'Fusion Pixel 12px Mono zh_hans', 'Pixellari'; font-size: 9pt; -dm-text-outline: 1px black; }",
        );
        let cjk = engine
            .rasterize("<span class='context' style='text-align:center'>气闸门</span>", 120.0, 32.0, 2.0)
            .expect("Fusion Pixel CJK screentip should rasterize");
        assert!(cjk.pixelated);
        assert_eq!(cjk.width, 240);
        assert_eq!(cjk.height, 64);
    }

    #[test]
    fn lru_skips_parse_and_keeps_multiple_atlases() {
        let mut e = MaptextEngine::new();
        let first = e.rasterize("abc", 100., 32., 1.).unwrap();
        e.rasterize("abc", 100., 32., 2.).unwrap();
        assert_eq!(e.fonts.len(), 2);
        assert!(Arc::ptr_eq(
            &first,
            &e.rasterize("abc", 100., 32., 1.).unwrap()
        ));
        assert_eq!(e.parse_count, 2);
        e.rasterize("xyz", 100., 32., 1.).unwrap();
        assert_eq!(e.fonts.len(), 2);
    }
    #[test]
    fn rasterize_produces_visible_outlined_pixels_and_hits_cache() {
        let mut engine = MaptextEngine::new();
        let html = r#"<span style="color:#ffffff;font-size:11px;-dm-text-outline:1px #000000">SS13</span>"#;
        let first = engine
            .rasterize(html, 64.0, 24.0, 1.0)
            .expect("non-empty maptext should rasterize");
        assert_eq!(first.width, 64);
        assert_eq!(first.height, 24);
        assert_eq!(first.rgba.len(), 64 * 24 * 4);
        let opaque_pixels = first.rgba.chunks_exact(4).filter(|p| p[3] > 20).count();
        assert!(opaque_pixels > 10, "expected rendered glyph + outline pixels, got {opaque_pixels}");
        // Outline pixels (dark black alpha > 0) should be present around white glyphs.
        let outline_pixels = first
            .rgba
            .chunks_exact(4)
            .filter(|p| p[3] > 20 && p[0] < 32 && p[1] < 32 && p[2] < 32)
            .count();
        assert!(outline_pixels > 4, "expected outline pixels around glyphs");

        let second = engine
            .rasterize(html, 64.0, 24.0, 1.0)
            .expect("cached maptext");
        assert!(Arc::ptr_eq(&first, &second), "second call should hit LRU cache");
    }

    #[test]
    fn register_font_resource_validates_sfnt_and_bumps_revision() {
        let mut engine = MaptextEngine::new();
        let r0 = engine.revision();
        assert!(!engine.register_font_resource("bad", vec![1, 2, 3, 4]));
        assert_eq!(engine.revision(), r0);
        let mut fake_otf = b"OTTO".to_vec();
        fake_otf.resize(32, 0);
        assert!(engine.register_font_resource("Small Fonts", fake_otf));
        assert_eq!(engine.custom_font_count(), 1);
        assert!(engine.revision() > r0);
        // Stub non-parseable font must NOT panic when rasterize() builds FontDefinitions!
        assert!(engine.rasterize("<span>Safe</span>", 48.0, 16.0, 1.0).is_some());
    }

    #[test]
    fn system_cjk_fallback_renders_distinct_chinese_glyphs_without_tofu() {
        // Verify that egui's bundled Latin-only Hack font is rejected by `sfnt_face_has_cjk_glyphs`
        // (matching `DejaVuSans.ttf` on minimal Linux CI containers without CJK fonts).
        let defs = FontDefinitions::default();
        if let Some(hack) = defs.font_data.get("Hack") {
            assert!(
                !sfnt_face_has_cjk_glyphs(&hack.font, hack.index),
                "Latin-only font must not pass CJK glyph coverage check"
            );
        }

        let has_real_cjk = crate::ui::theme::discover_system_cjk_fonts()
            .into_iter()
            .any(|(path, idx)| load_valid_cjk_font(&path, idx, MAX_SYSTEM_CJK_FONT_BYTES).is_some());
        let mut engine = MaptextEngine::new();
        if !has_real_cjk {
            // Headless minimal CI containers without CJK fonts installed.
            return;
        }
        engine.wait_for_cjk_fallback_for_test();
        assert!(
            engine.cjk_fallback.is_some(),
            "MaptextEngine must load a real CJK font when one is installed on the host"
        );
        let a = engine
            .rasterize(r#"<span style="color:#ffffff;font-size:14px">分</span>"#, 32.0, 24.0, 1.0)
            .expect("CJK glyph 分 should rasterize");
        let b = engine
            .rasterize(r#"<span style="color:#ffffff;font-size:14px">秒</span>"#, 32.0, 24.0, 1.0)
            .expect("CJK glyph 秒 should rasterize");
        // Missing glyphs all render the exact same tofu `.notdef` box; real CJK glyphs must differ!
        assert_ne!(
            a.rgba, b.rgba,
            "Distinct CJK characters (分 vs 秒) must rasterize to distinct bitmaps, not identical tofu boxes"
        );
    }

    fn count_vertical_ink_bands(raster: &RasterizedMaptext) -> Vec<(u32, u32)> {
        let mut bands = Vec::new();
        let mut cur_start: Option<u32> = None;
        for y in 0..raster.height {
            let row_has_ink = (0..raster.width)
                .any(|x| raster.rgba[((y * raster.width + x) * 4 + 3) as usize] > 20);
            match (cur_start, row_has_ink) {
                (None, true) => cur_start = Some(y),
                (Some(s), false) => {
                    bands.push((s, y - 1));
                    cur_start = None;
                }
                _ => {}
            }
        }
        if let Some(s) = cur_start {
            bands.push((s, raster.height - 1));
        }
        bands
    }

    #[test]
    fn status_display_32x32_eta_countdown_fits_without_wrapping_or_overflow() {
        let mut engine = MaptextEngine::new();

        // 1. Single-line TG/SPLURT status display countdown (`00:02`, `00:56`) in a 32x32 box:
        //    must NEVER wrap `00:02` into two rows (`00:` + `02`), and must stay in the upper
        //    half so `LINE1_Y = -4` (`ETA`) and `LINE2_Y = -11` (`00:02`) never overlap or spill
        //    below the black display box!
        for timer in ["00:02", "00:05", "00:56", "ETA", "IGN"] {
            let html = format!(
                r#"<div style="color:#00ff00;font:12pt 'TinyUnicode';text-align:center" valign="top">{timer}</div>"#
            );
            let raster = engine
                .rasterize(&html, 32.0, 32.0, 1.0)
                .expect("status display line should rasterize");
            let bands = count_vertical_ink_bands(&raster);
            assert_eq!(
                bands.len(),
                1,
                "32x32 status display line '{timer}' must stay on 1 line (not wrap!), got bands {bands:?}"
            );
            let (min_y, max_y) = bands[0];
            assert!(
                max_y <= 14 && (max_y - min_y) <= 10,
                "32x32 status display line '{timer}' must stay compact in upper half, got rows {min_y}..={max_y}"
            );
        }

        // 2. Two-line 32x32 status display (`ETA<br>00:02`) must produce exactly 2 non-overlapping
        //    rows fitting cleanly inside the 32x32 box without wrapping `00:02` or overflowing downward.
        let two_line = r#"<div style="color:#00ff00;font:12pt 'TinyUnicode';text-align:center" valign="top">ETA<br>00:02</div>"#;
        let raster_two = engine
            .rasterize(two_line, 32.0, 32.0, 1.0)
            .expect("two-line status display should rasterize");
        let two_bands = count_vertical_ink_bands(&raster_two);
        assert_eq!(
            two_bands.len(),
            2,
            "ETA<br>00:02 in 32x32 box must produce exactly 2 lines (no wrap of 00:02), got bands {two_bands:?}"
        );
        assert!(
            two_bands[0].1 < two_bands[1].0,
            "Line 1 and Line 2 must not overlap vertically: {two_bands:?}"
        );
        assert!(
            two_bands[1].1 < 30,
            "Two-line 32x32 status display must not overflow downward: {two_bands:?}"
        );
    }
}
