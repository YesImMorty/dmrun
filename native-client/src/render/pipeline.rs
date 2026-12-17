use bytemuck::{Pod, Zeroable};

/// Coarse GPU VRAM / memory budget classification used to size Mega-Atlas layers,
/// offscreen plane targets, asset RAM caps, and `wgpu::MemoryHints`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuMemoryTier {
    /// <= 3 GB dedicated VRAM (e.g. GTX 960 2 GB, GTX 1050 2 GB, GTX 750 Ti, MX150/250),
    /// integrated GPUs, or software/CPU adapters.
    Low,
    /// Mid-range discrete GPUs (~4 GB dedicated VRAM or unknown discrete VRAM).
    Standard,
    /// High-VRAM discrete GPUs (>= 6 GB dedicated VRAM, e.g. RTX 4060/4070 8 GB+).
    High,
}

impl GpuMemoryTier {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Standard => "standard",
            Self::High => "high",
        }
    }
}

/// Reported GPU adapter & graphics API metadata surfaced to the top-bar telemetry pill.
#[derive(Debug, Clone)]
pub struct GpuBackendInfo {
    pub adapter_name: String,
    pub backend: String,
    pub device_type: String,
    pub driver: String,
    /// Exact dedicated video memory in MiB (queried via DXGI `GetDesc1` on Windows when available).
    pub dedicated_vram_mb: Option<u64>,
}

impl Default for GpuBackendInfo {
    fn default() -> Self {
        Self {
            adapter_name: "Headless / No GPU".to_string(),
            backend: "None".to_string(),
            device_type: "Other".to_string(),
            driver: String::new(),
            dedicated_vram_mb: None,
        }
    }
}

impl GpuBackendInfo {
    pub fn from_adapter_info(info: &wgpu::AdapterInfo) -> Self {
        let backend = match info.backend {
            wgpu::Backend::Vulkan => "Vulkan",
            wgpu::Backend::Dx12 => "DX12",
            wgpu::Backend::Metal => "Metal",
            wgpu::Backend::Gl => "OpenGL",
            wgpu::Backend::BrowserWebGpu => "WebGPU",
            wgpu::Backend::Empty => "None",
        };
        let device_type = match info.device_type {
            wgpu::DeviceType::DiscreteGpu => "DiscreteGpu",
            wgpu::DeviceType::IntegratedGpu => "IntegratedGpu",
            wgpu::DeviceType::VirtualGpu => "VirtualGpu",
            wgpu::DeviceType::Cpu => "Cpu",
            wgpu::DeviceType::Other => "Other",
        };
        let driver = if info.driver_info.is_empty() {
            info.driver.clone()
        } else if info.driver.is_empty() {
            info.driver_info.clone()
        } else if info.driver.contains(&info.driver_info) {
            info.driver.clone()
        } else {
            format!("{} ({})", info.driver, info.driver_info)
        };
        Self {
            adapter_name: info.name.clone(),
            backend: backend.to_string(),
            device_type: device_type.to_string(),
            driver,
            dedicated_vram_mb: None,
        }
    }

    pub fn is_software(&self) -> bool {
        let low = self.adapter_name.to_ascii_lowercase();
        self.device_type == "Cpu"
            || self.device_type == "Software CPU"
            || low.contains("microsoft basic")
            || low.contains("llvmpipe")
            || low.contains("lavapipe")
            || low.contains("swiftshader")
            || low.contains("warp")
    }

    pub fn is_discrete_gpu(&self) -> bool {
        self.device_type == "DiscreteGpu" && !self.is_software()
    }

    pub fn is_integrated_gpu(&self) -> bool {
        self.device_type == "IntegratedGpu" && !self.is_software()
    }

    /// Classify adapter VRAM tier:
    /// - `Low`: integrated GPU, software adapter, or dedicated VRAM `<= 3072 MiB` (catches GTX 960 2 GB,
    ///   GTX 1050 2 GB, GTX 750 Ti, MX150/250, GTX 1060 3 GB, and all iGPUs).
    /// - `High`: discrete GPU with dedicated VRAM `>= 6144 MiB` (6 GB+).
    /// - `Standard`: mid-range / unknown discrete GPUs (e.g. 4 GB or non-Windows without VRAM query).
    pub fn memory_tier(&self) -> GpuMemoryTier {
        if self.is_integrated_gpu()
            || self.is_software()
            || self.dedicated_vram_mb.is_some_and(|mb| mb <= 3072)
        {
            GpuMemoryTier::Low
        } else if self.dedicated_vram_mb.is_some_and(|mb| mb >= 6144) {
            GpuMemoryTier::High
        } else {
            GpuMemoryTier::Standard
        }
    }

    /// Returns `true` when the active GPU falls into [`GpuMemoryTier::Low`].
    #[inline]
    pub fn is_low_vram(&self) -> bool {
        self.memory_tier() == GpuMemoryTier::Low
    }
}

/// Query exact dedicated video memory in MiB via DXGI `IDXGIFactory1::EnumAdapters1` +
/// `IDXGIAdapter1::GetDesc1()` matching `(vendor_id, device_id)` on Windows.
#[cfg(target_os = "windows")]
fn query_dedicated_vram_mb(vendor_id: u32, device_id: u32) -> Option<u64> {
    if vendor_id == 0 && device_id == 0 {
        return None;
    }
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.ok()?;
    let mut idx = 0u32;
    loop {
        let adapter = match unsafe { factory.EnumAdapters1(idx) } {
            Ok(a) => a,
            Err(_) => break,
        };
        if let Ok(desc) = unsafe { adapter.GetDesc1() } {
            if desc.VendorId == vendor_id && desc.DeviceId == device_id {
                let bytes = desc.DedicatedVideoMemory as u64;
                if bytes > 0 {
                    return Some(bytes.div_ceil(1024 * 1024));
                }
                return Some(0);
            }
        }
        idx = idx.saturating_add(1);
    }
    None
}

#[cfg(target_os = "linux")]
fn query_dedicated_vram_mb(vendor: u32, device: u32) -> Option<u64> {
    if vendor == 0 || device == 0 {
        return None;
    }
    std::fs::read_dir("/sys/class/drm")
        .ok()?
        .flatten()
        .filter_map(|card| {
            let name = card.file_name();
            name.to_str()?.strip_prefix("card")?.parse::<u32>().ok()?;
            let path = card.path().join("device");
            let pci = |key: &str| {
                u32::from_str_radix(
                    std::fs::read_to_string(path.join(key))
                        .ok()?
                        .trim()
                        .trim_start_matches("0x"),
                    16,
                )
                .ok()
            };
            if pci("vendor") != Some(vendor) || pci("device") != Some(device) {
                return None;
            }
            let bytes = std::fs::read_to_string(path.join("mem_info_vram_total"))
                .ok()?
                .trim()
                .parse::<u64>()
                .ok()?;
            Some(bytes / (1024 * 1024))
        })
        .max()
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn query_dedicated_vram_mb(_vendor_id: u32, _device_id: u32) -> Option<u64> {
    None
}

/// Ordered GPU adapter selection tiers used to guarantee discrete GPUs, integrated GPUs
/// (Intel/AMD/Apple), OpenGL/GLES fallback, and software rendering all initialize cleanly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdapterSelectionTier {
    /// Tier 1: Primary API (`Vulkan | DX12 | Metal`) hardware, preferring `HighPerformance`.
    PrimaryHighPerformance,
    /// Tier 2: Primary API (`Vulkan | DX12 | Metal`) hardware with `LowPower` (integrated GPU).
    PrimaryLowPower,
    /// Tier 3: Primary API (`Vulkan | DX12 | Metal`) hardware with `PowerPreference::None`.
    PrimaryDefault,
    /// Tier 4: OpenGL / GLES hardware fallback (iGPUs with missing or broken Vulkan ICD).
    GlHardware,
    /// Tier 5: Software fallback (`force_fallback_adapter: true`, Lavapipe / llvmpipe / WARP).
    SoftwareFallback,
}

impl AdapterSelectionTier {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PrimaryHighPerformance => "tier1-primary-high-performance",
            Self::PrimaryLowPower => "tier2-primary-low-power",
            Self::PrimaryDefault => "tier3-primary-default",
            Self::GlHardware => "tier4-gl-hardware",
            Self::SoftwareFallback => "tier5-software-fallback",
        }
    }
}

/// Build the ordered multi-tier fallback sequence for the given configured `wgpu::Backends`.
pub fn adapter_fallback_tiers(configured: wgpu::Backends) -> Vec<AdapterSelectionTier> {
    adapter_fallback_tiers_for_preference(configured, "auto")
}

/// Build the ordered multi-tier fallback sequence honoring `gpu_preference`
/// (`"auto"` | `"low_power"` | `"high_performance"`).
pub fn adapter_fallback_tiers_for_preference(
    configured: wgpu::Backends,
    gpu_preference: &str,
) -> Vec<AdapterSelectionTier> {
    let prefer_low_power = gpu_preference.trim().eq_ignore_ascii_case("low_power");
    let mut tiers = Vec::with_capacity(5);
    if !(configured & wgpu::Backends::PRIMARY).is_empty() {
        if prefer_low_power {
            tiers.push(AdapterSelectionTier::PrimaryLowPower);
            tiers.push(AdapterSelectionTier::PrimaryHighPerformance);
        } else {
            tiers.push(AdapterSelectionTier::PrimaryHighPerformance);
            tiers.push(AdapterSelectionTier::PrimaryLowPower);
        }
        tiers.push(AdapterSelectionTier::PrimaryDefault);
    }
    if !(configured & wgpu::Backends::GL).is_empty() {
        tiers.push(AdapterSelectionTier::GlHardware);
    }
    if !configured.is_empty() {
        tiers.push(AdapterSelectionTier::SoftwareFallback);
    }
    tiers
}

/// Deterministic preference ordering among enumerated adapters:
/// hardware DiscreteGpu -> IntegratedGpu -> VirtualGpu -> Other -> Software/Cpu,
/// breaking ties by modern native graphics API (Vulkan -> DX12 -> Metal -> GL).
pub fn adapter_selection_rank(info: &wgpu::AdapterInfo) -> (u8, u8) {
    adapter_selection_rank_for_preference(info, "auto")
}

/// Preference-aware ranking among enumerated adapters:
/// - `"low_power"`: IntegratedGpu -> DiscreteGpu -> VirtualGpu -> Other -> Software/Cpu
///   (avoids cross-adapter DirectComposition copies & dGPU contention on hybrid laptops).
/// - `"auto"` / `"high_performance"`: DiscreteGpu -> IntegratedGpu -> VirtualGpu -> Other -> Software/Cpu.
pub fn adapter_selection_rank_for_preference(
    info: &wgpu::AdapterInfo,
    gpu_preference: &str,
) -> (u8, u8) {
    let parsed = GpuBackendInfo::from_adapter_info(info);
    let prefer_low_power = gpu_preference.trim().eq_ignore_ascii_case("low_power");
    let device_rank: u8 = if parsed.is_software() {
        4
    } else if prefer_low_power {
        match info.device_type {
            wgpu::DeviceType::IntegratedGpu => 0,
            wgpu::DeviceType::DiscreteGpu => 1,
            wgpu::DeviceType::VirtualGpu => 2,
            wgpu::DeviceType::Other => 3,
            wgpu::DeviceType::Cpu => 4,
        }
    } else {
        match info.device_type {
            wgpu::DeviceType::DiscreteGpu => 0,
            wgpu::DeviceType::IntegratedGpu => 1,
            wgpu::DeviceType::VirtualGpu => 2,
            wgpu::DeviceType::Other => 3,
            wgpu::DeviceType::Cpu => 4,
        }
    };
    let backend_rank: u8 = match info.backend {
        wgpu::Backend::Vulkan => 0,
        wgpu::Backend::Dx12 => 1,
        wgpu::Backend::Metal => 2,
        wgpu::Backend::Gl => 3,
        wgpu::Backend::BrowserWebGpu => 4,
        wgpu::Backend::Empty => 5,
    };
    (device_rank, backend_rank)
}

/// GPU-side uniform for the sprite vertex/fragment pass (explicit `logical_size` invariant + pixel-art AA flags!).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct ViewportUniformRaw {
    pub logical_size: [f32; 2],
    pub camera_offset: [f32; 2],
    /// `[pixel_art_aa_enabled (0.0 | 1.0), 0.0, 0.0, 0.0]`
    pub aa_params: [f32; 4],
}

/// Legacy per-sprite instanced vertex attributes (144 bytes, kept for compatibility).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct SpriteInstanceRaw {
    pub pos_size: [f32; 4],
    pub uv_rect: [f32; 4],
    pub affine_abcd: [f32; 4],
    pub affine_cf_alpha: [f32; 4],
    pub cm0: [f32; 4],
    pub cm1: [f32; 4],
    pub cm2: [f32; 4],
    pub cm3: [f32; 4],
    pub cm_offset: [f32; 4],
}

impl SpriteInstanceRaw {
    pub const ATTRS: [wgpu::VertexAttribute; 9] = wgpu::vertex_attr_array![
        0 => Float32x4,
        1 => Float32x4,
        2 => Float32x4,
        3 => Float32x4,
        4 => Float32x4,
        5 => Float32x4,
        6 => Float32x4,
        7 => Float32x4,
        8 => Float32x4,
    ];

    pub fn desc() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Self>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &Self::ATTRS,
        }
    }
}

/// Compact 80-byte GPU storage-buffer sprite instance for 1-Draw-Call Mega-Atlas batching!
///
/// Layout (5 × 16 bytes = 80 bytes, 16-byte aligned for WGSL storage arrays):
/// - `pos_size`: `[x + c, y + f, w, h]` in logical pixels (`+Y` up; affine translation folded in)
/// - `uv_rect`: `[u0, v0, u1, v1]` inside the Mega-Atlas `Texture2DArray` layer
/// - `affine_abcd`: `[a, b, d, e]` 2×2 affine linear transform around sprite center
/// - `clip_rect`: `[min_x, min_y, max_x, max_y]` in logical pixels (unclipped when `max_x <= min_x`)
/// - `tint_rgba`: packed RGBA8 unorm tint (`unpack4x8unorm` in WGSL)
/// - `atlas_layer`: `Texture2DArray` layer index (`0..15`)
/// - `cm_index`: `0` = fast RGBA tint only; `1..=N` = 1-based index into `ColorMatrixGpu` table
/// - `alpha_bits`: exact `f32::to_bits(alpha)` (`bitcast<f32>` in WGSL)
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct SpriteInstanceCompact {
    pub pos_size: [f32; 4],
    pub uv_rect: [f32; 4],
    pub affine_abcd: [f32; 4],
    pub clip_rect: [f32; 4],
    pub tint_rgba: u32,
    pub atlas_layer: u32,
    pub cm_index: u32,
    pub alpha_bits: u32,
}

const _: () = assert!(std::mem::size_of::<SpriteInstanceCompact>() == 80);

/// Packed 4×5 BYOND color matrix stored in a dedicated GPU storage table indexed by
/// `SpriteInstanceCompact::cm_index` (only allocated for sprites that actually use a color matrix!).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct ColorMatrixGpu {
    pub cm0: [f32; 4],
    pub cm1: [f32; 4],
    pub cm2: [f32; 4],
    pub cm3: [f32; 4],
    pub cm_offset: [f32; 4],
}

impl ColorMatrixGpu {
    pub fn from_byond_matrix(cm: &[f32; 20]) -> Self {
        Self {
            cm0: [cm[0], cm[1], cm[2], cm[3]],
            cm1: [cm[4], cm[5], cm[6], cm[7]],
            cm2: [cm[8], cm[9], cm[10], cm[11]],
            cm3: [cm[12], cm[13], cm[14], cm[15]],
            cm_offset: [cm[16], cm[17], cm[18], cm[19]],
        }
    }

    pub fn identity() -> Self {
        Self {
            cm0: [1.0, 0.0, 0.0, 0.0],
            cm1: [0.0, 1.0, 0.0, 0.0],
            cm2: [0.0, 0.0, 1.0, 0.0],
            cm3: [0.0, 0.0, 0.0, 1.0],
            cm_offset: [0.0; 4],
        }
    }
}

/// Pack RGBA float channels `[0.0..=1.0]` into little-endian RGBA8 matching WGSL `unpack4x8unorm`.
#[inline]
pub fn pack_rgba8_unorm(r: f32, g: f32, b: f32, a: f32) -> u32 {
    let rb = (r.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    let gb = (g.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    let bb = (b.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    let ab = (a.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    (rb & 0xFF) | ((gb & 0xFF) << 8) | ((bb & 0xFF) << 16) | ((ab & 0xFF) << 24)
}

/// Packed 4×5 BYOND color matrix + color space (`0=RGB, 1=HSV, 2=HSL, 3=HCY`) for plane and
/// `KEEP_TOGETHER` group color filter passes (96 bytes, 16-byte aligned).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct ColorFilterUniformRaw {
    pub cm0: [f32; 4],
    pub cm1: [f32; 4],
    pub cm2: [f32; 4],
    pub cm3: [f32; 4],
    pub cm_offset: [f32; 4],
    /// `[space (0=RGB, 1=HSV, 2=HSL, 3=HCY), 0.0, 0.0, 0.0]`
    pub params: [f32; 4],
}

const _: () = assert!(std::mem::size_of::<ColorFilterUniformRaw>() == 96);

impl ColorFilterUniformRaw {
    pub fn from_byond_matrix(cm: &[f32; 20], space: u32) -> Self {
        let m = ColorMatrixGpu::from_byond_matrix(cm);
        Self {
            cm0: m.cm0,
            cm1: m.cm1,
            cm2: m.cm2,
            cm3: m.cm3,
            cm_offset: m.cm_offset,
            params: [space as f32, 0.0, 0.0, 0.0],
        }
    }

    pub fn from_gpu_matrix(m: ColorMatrixGpu, space: u32) -> Self {
        Self {
            cm0: m.cm0,
            cm1: m.cm1,
            cm2: m.cm2,
            cm3: m.cm3,
            cm_offset: m.cm_offset,
            params: [space as f32, 0.0, 0.0, 0.0],
        }
    }
}

/// GPU-side uniform for fullscreen composite, alpha-mask, rays, and DDA Fog-of-War passes.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct PostUniformRaw {
    pub logical_size: [f32; 2],
    pub offset_xy: [f32; 2],
    pub p0: [f32; 4],
    pub p1: [f32; 4],
    pub color: [f32; 4],
}

/// Native `wgpu` runtime context auto-selecting Vulkan / DX12 / Metal / OpenGL with
/// resilient multi-tier fallback across discrete GPUs, integrated GPUs, OpenGL, and software.
pub struct GpuContext {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub info: GpuBackendInfo,
    pub supports_view_formats: bool,
}

impl GpuContext {
    /// Effective backend mask honoring `WGPU_BACKEND` env override.
    pub fn configured_backends() -> wgpu::Backends {
        wgpu::Backends::from_env().unwrap_or(
            wgpu::Backends::VULKAN
                | wgpu::Backends::DX12
                | wgpu::Backends::METAL
                | wgpu::Backends::GL,
        )
    }

    /// Merge discrete GPU Vulkan ICD manifest(s) ahead of an iGPU-only `VK_DRIVER_FILES` /
    /// `VK_ICD_FILENAMES` list while preserving all existing entries as fallback.
    ///
    /// Returns `Some(updated_list)` only when an explicit ICD list was present, did not already
    /// reference a discrete ICD, `gpu_preference` is not `"low_power"`, `keep_env` is `false`,
    /// and at least one candidate discrete ICD path exists.
    pub fn merge_linux_discrete_vulkan_icd(
        current: Option<&str>,
        existing_discrete_icds: &[&str],
        gpu_preference: &str,
        keep_env: bool,
    ) -> Option<String> {
        if keep_env || gpu_preference.trim().eq_ignore_ascii_case("low_power") {
            return None;
        }
        let raw = current?.trim();
        if raw.is_empty() {
            return None;
        }
        let entries: Vec<&str> = raw.split(':').map(str::trim).filter(|s| !s.is_empty()).collect();
        if entries.is_empty() {
            return None;
        }
        let has_discrete_icd = entries.iter().any(|entry| {
            let lower = entry.to_ascii_lowercase();
            lower.contains("nvidia_icd") || lower.contains("amd_icd")
        });
        if has_discrete_icd {
            return None;
        }
        let mut prefix: Vec<&str> = Vec::new();
        for cand in existing_discrete_icds {
            let c = cand.trim();
            if !c.is_empty() && !entries.contains(&c) && !prefix.contains(&c) {
                prefix.push(c);
            }
        }
        if prefix.is_empty() {
            return None;
        }
        prefix.extend(entries);
        Some(prefix.join(":"))
    }

    /// On Linux hybrid-GPU desktops (e.g. NixOS Wayland PRIME offload where the session exports
    /// `VK_DRIVER_FILES=.../intel_icd.x86_64.json` to keep desktop apps on the iGPU), prepend
    /// the host's discrete NVIDIA Vulkan ICD before `wgpu::Instance::new()` loads `libvulkan`
    /// while leaving `__EGL_VENDOR_LIBRARY_FILENAMES` untouched for GTK3/WebKitGTK stability.
    ///
    /// Set `DMRUN_KEEP_VK_DRIVER_FILES=1` or choose `gpu_preference = "low_power"` to opt out.
    #[cfg(target_os = "linux")]
    pub fn ensure_linux_discrete_vulkan_icd(gpu_preference: &str) {
        let keep_env = std::env::var("DMRUN_KEEP_VK_DRIVER_FILES")
            .ok()
            .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"));
        if keep_env || gpu_preference.trim().eq_ignore_ascii_case("low_power") {
            return;
        }
        for key in ["VK_DRIVER_FILES", "VK_ICD_FILENAMES"] {
            let Ok(current) = std::env::var(key) else {
                continue;
            };
            if current.trim().is_empty() {
                continue;
            }
            let mut candidate_paths: Vec<String> = Vec::new();
            for entry in current.split(':').map(str::trim).filter(|s| !s.is_empty()) {
                if let Some(parent) = std::path::Path::new(entry).parent() {
                    for name in ["nvidia_icd.json", "nvidia_icd.x86_64.json"] {
                        let p = parent.join(name);
                        if p.is_file() {
                            candidate_paths.push(p.to_string_lossy().into_owned());
                        }
                    }
                }
            }
            for std_path in [
                "/run/opengl-driver/share/vulkan/icd.d/nvidia_icd.json",
                "/run/opengl-driver/share/vulkan/icd.d/nvidia_icd.x86_64.json",
                "/usr/share/vulkan/icd.d/nvidia_icd.json",
                "/usr/share/vulkan/icd.d/nvidia_icd.x86_64.json",
                "/etc/vulkan/icd.d/nvidia_icd.json",
            ] {
                if std::path::Path::new(std_path).is_file() {
                    candidate_paths.push(std_path.to_string());
                }
            }
            let cand_refs: Vec<&str> = candidate_paths.iter().map(String::as_str).collect();
            if let Some(updated) = Self::merge_linux_discrete_vulkan_icd(
                Some(&current),
                &cand_refs,
                gpu_preference,
                keep_env,
            ) {
                tracing::info!(
                    "Hybrid-GPU Linux detected: prepending discrete Vulkan ICD to {key} so wgpu can select dGPU ({updated})"
                );
                // SAFETY: Called at startup before spawning worker threads (and before libvulkan loads).
                unsafe {
                    std::env::set_var(key, &updated);
                }
            }
        }
    }

    #[cfg(not(target_os = "linux"))]
    pub fn ensure_linux_discrete_vulkan_icd(_gpu_preference: &str) {}

    /// Create a `wgpu::Instance` restricted to the specified backend mask.
    pub fn create_instance_for_backends(backends: wgpu::Backends) -> wgpu::Instance {
        wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends,
            ..Default::default()
        })
    }

    /// Create a cross-platform `wgpu::Instance` targeting Vulkan, DX12, Metal, and OpenGL
    /// (honoring `WGPU_BACKEND` env override when explicitly requested for A/B backend testing).
    pub fn create_instance() -> wgpu::Instance {
        Self::create_instance_for_backends(Self::configured_backends())
    }

    fn try_request_device(
        adapter: &wgpu::Adapter,
        memory_tier: GpuMemoryTier,
    ) -> Result<(wgpu::Device, wgpu::Queue), String> {
        let adapter_limits = adapter.limits();
        let memory_hints = if memory_tier == GpuMemoryTier::Low {
            wgpu::MemoryHints::MemoryUsage
        } else {
            wgpu::MemoryHints::Performance
        };
        let candidates = [
            (
                "DMRun Native GPU Device",
                wgpu::Limits::default().using_resolution(adapter_limits.clone()),
            ),
            (
                "DMRun Native GPU Device (Downlevel)",
                wgpu::Limits::downlevel_defaults().using_resolution(adapter_limits.clone()),
            ),
            (
                "DMRun Native GPU Device (Downlevel WebGL2)",
                wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter_limits.clone()),
            ),
            (
                "DMRun Native GPU Device (Adapter Limits)",
                adapter_limits,
            ),
        ];

        let mut last_err = None;
        for (label, required_limits) in candidates {
            match pollster::block_on(adapter.request_device(
                &wgpu::DeviceDescriptor {
                    label: Some(label),
                    required_features: wgpu::Features::empty(),
                    required_limits,
                    memory_hints: memory_hints.clone(),
                },
                None,
            )) {
                Ok(pair) => return Ok(pair),
                Err(e) => {
                    tracing::debug!("request_device('{label}') failed: {e}");
                    last_err = Some(e);
                }
            }
        }
        Err(format!(
            "Failed to create wgpu device: {}",
            last_err
                .map(|e| e.to_string())
                .unwrap_or_else(|| "unknown error".to_string())
        ))
    }

    fn build_from_adapter(
        instance: wgpu::Instance,
        adapter: wgpu::Adapter,
        tier: AdapterSelectionTier,
    ) -> Result<Self, String> {
        let adapter_info = adapter.get_info();
        let mut info = GpuBackendInfo::from_adapter_info(&adapter_info);
        info.dedicated_vram_mb = query_dedicated_vram_mb(adapter_info.vendor, adapter_info.device);
        let mem_tier = info.memory_tier();
        let (device, queue) = Self::try_request_device(&adapter, mem_tier)?;
        let supports_view_formats = adapter
            .get_downlevel_capabilities()
            .flags
            .contains(wgpu::DownlevelFlags::VIEW_FORMATS);

        if info.is_software() {
            tracing::warn!(
                "Selected software fallback GPU adapter [{}]: '{}' (device_type={}, backend={:?}, vram_mb={:?}, tier={}, driver='{}', view_formats={})",
                tier.as_str(),
                info.adapter_name,
                info.device_type,
                adapter_info.backend,
                info.dedicated_vram_mb,
                mem_tier.as_str(),
                info.driver,
                supports_view_formats,
            );
        } else {
            tracing::info!(
                "Selected GPU adapter [{}]: '{}' (device_type={}, backend={:?}, vram_mb={:?}, tier={}, driver='{}', view_formats={})",
                tier.as_str(),
                info.adapter_name,
                info.device_type,
                adapter_info.backend,
                info.dedicated_vram_mb,
                mem_tier.as_str(),
                info.driver,
                supports_view_formats,
            );
        }

        Ok(Self {
            instance,
            adapter,
            device,
            queue,
            info,
            supports_view_formats,
        })
    }

    fn try_select_adapter_on_instance(
        instance: &wgpu::Instance,
        allowed_backends: wgpu::Backends,
        compatible_surface: Option<&wgpu::Surface<'_>>,
        allow_software: bool,
        gpu_preference: &str,
    ) -> Option<(wgpu::Adapter, AdapterSelectionTier)> {
        let surface_ok = |a: &wgpu::Adapter| {
            compatible_surface.is_none_or(|s| a.is_surface_supported(s))
        };
        let prefer_low_power = gpu_preference.trim().eq_ignore_ascii_case("low_power");

        if allow_software {
            let mut enumerated: Vec<wgpu::Adapter> = instance
                .enumerate_adapters(allowed_backends)
                .into_iter()
                .filter(|a| surface_ok(a))
                .collect();
            enumerated
                .sort_by_key(|a| adapter_selection_rank_for_preference(&a.get_info(), gpu_preference));
            if let Some(a) = enumerated.into_iter().next() {
                return Some((a, AdapterSelectionTier::SoftwareFallback));
            }
            if let Some(a) = pollster::block_on(instance.request_adapter(
                &wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::None,
                    compatible_surface,
                    force_fallback_adapter: true,
                },
            )) {
                return Some((a, AdapterSelectionTier::SoftwareFallback));
            }
            return None;
        }

        for tier in adapter_fallback_tiers_for_preference(allowed_backends, gpu_preference) {
            match tier {
                AdapterSelectionTier::PrimaryHighPerformance => {
                    let primary = allowed_backends & wgpu::Backends::PRIMARY;
                    let mut enumerated: Vec<wgpu::Adapter> = instance
                        .enumerate_adapters(primary)
                        .into_iter()
                        .filter(|a| {
                            surface_ok(a)
                                && !GpuBackendInfo::from_adapter_info(&a.get_info()).is_software()
                        })
                        .collect();
                    enumerated.sort_by_key(|a| {
                        adapter_selection_rank_for_preference(&a.get_info(), gpu_preference)
                    });
                    if let Some(a) = enumerated.into_iter().next() {
                        return Some((a, tier));
                    }
                    if let Some(a) = pollster::block_on(instance.request_adapter(
                        &wgpu::RequestAdapterOptions {
                            power_preference: wgpu::PowerPreference::HighPerformance,
                            compatible_surface,
                            force_fallback_adapter: false,
                        },
                    )) {
                        if a.get_info().backend != wgpu::Backend::Gl
                            && !GpuBackendInfo::from_adapter_info(&a.get_info()).is_software()
                        {
                            return Some((a, tier));
                        }
                    }
                }
                AdapterSelectionTier::PrimaryLowPower => {
                    if prefer_low_power {
                        let primary = allowed_backends & wgpu::Backends::PRIMARY;
                        let mut enumerated: Vec<wgpu::Adapter> = instance
                            .enumerate_adapters(primary)
                            .into_iter()
                            .filter(|a| {
                                surface_ok(a)
                                    && !GpuBackendInfo::from_adapter_info(&a.get_info())
                                        .is_software()
                            })
                            .collect();
                        enumerated.sort_by_key(|a| {
                            adapter_selection_rank_for_preference(&a.get_info(), gpu_preference)
                        });
                        if let Some(a) = enumerated.into_iter().next() {
                            return Some((a, tier));
                        }
                    }
                    if let Some(a) = pollster::block_on(instance.request_adapter(
                        &wgpu::RequestAdapterOptions {
                            power_preference: wgpu::PowerPreference::LowPower,
                            compatible_surface,
                            force_fallback_adapter: false,
                        },
                    )) {
                        if a.get_info().backend != wgpu::Backend::Gl
                            && !GpuBackendInfo::from_adapter_info(&a.get_info()).is_software()
                        {
                            return Some((a, tier));
                        }
                    }
                }
                AdapterSelectionTier::PrimaryDefault => {
                    if let Some(a) = pollster::block_on(instance.request_adapter(
                        &wgpu::RequestAdapterOptions {
                            power_preference: wgpu::PowerPreference::None,
                            compatible_surface,
                            force_fallback_adapter: false,
                        },
                    )) {
                        if a.get_info().backend != wgpu::Backend::Gl
                            && !GpuBackendInfo::from_adapter_info(&a.get_info()).is_software()
                        {
                            return Some((a, tier));
                        }
                    }
                }
                AdapterSelectionTier::GlHardware => {
                    let gl = allowed_backends & wgpu::Backends::GL;
                    let mut enumerated: Vec<wgpu::Adapter> = instance
                        .enumerate_adapters(gl)
                        .into_iter()
                        .filter(|a| {
                            surface_ok(a)
                                && !GpuBackendInfo::from_adapter_info(&a.get_info()).is_software()
                        })
                        .collect();
                    enumerated.sort_by_key(|a| {
                        adapter_selection_rank_for_preference(&a.get_info(), gpu_preference)
                    });
                    if let Some(a) = enumerated.into_iter().next() {
                        return Some((a, tier));
                    }
                    let gl_prefs = if prefer_low_power {
                        [
                            wgpu::PowerPreference::LowPower,
                            wgpu::PowerPreference::HighPerformance,
                            wgpu::PowerPreference::None,
                        ]
                    } else {
                        [
                            wgpu::PowerPreference::HighPerformance,
                            wgpu::PowerPreference::LowPower,
                            wgpu::PowerPreference::None,
                        ]
                    };
                    for pref in gl_prefs {
                        if let Some(a) = pollster::block_on(instance.request_adapter(
                            &wgpu::RequestAdapterOptions {
                                power_preference: pref,
                                compatible_surface,
                                force_fallback_adapter: false,
                            },
                        )) {
                            if !GpuBackendInfo::from_adapter_info(&a.get_info()).is_software() {
                                return Some((a, tier));
                            }
                        }
                    }
                }
                AdapterSelectionTier::SoftwareFallback => {}
            }
        }
        None
    }

    /// Initialize `wgpu` from an existing `Instance` and optional compatible `Surface`.
    /// Runs resilient 5-tier fallback:
    /// 1. `Backends::PRIMARY` hardware (`HighPerformance`, preferring Discrete -> Integrated)
    /// 2. `Backends::PRIMARY` hardware (`LowPower` — integrated GPU)
    /// 3. `Backends::PRIMARY` hardware (`None`)
    /// 4. `Backends::GL` hardware (OpenGL / GLES fallback)
    /// 5. Software fallback (`force_fallback_adapter: true`, Lavapipe / llvmpipe / WARP)
    ///
    /// Never panics when no adapter exists (e.g., headless CI or test environments).
    pub fn initialize_from_instance(
        instance: wgpu::Instance,
        compatible_surface: Option<&wgpu::Surface<'_>>,
    ) -> Result<Self, String> {
        Self::initialize_from_instance_with_preference(instance, compatible_surface, "auto")
    }

    /// Initialize `wgpu` from an existing `Instance` honoring user `gpu_preference`
    /// (`"auto"` | `"low_power"` | `"high_performance"`).
    pub fn initialize_from_instance_with_preference(
        instance: wgpu::Instance,
        compatible_surface: Option<&wgpu::Surface<'_>>,
        gpu_preference: &str,
    ) -> Result<Self, String> {
        let backends = Self::configured_backends();
        let (adapter, tier) = Self::try_select_adapter_on_instance(
            &instance,
            backends,
            compatible_surface,
            false,
            gpu_preference,
        )
        .or_else(|| {
            Self::try_select_adapter_on_instance(
                &instance,
                backends,
                compatible_surface,
                true,
                gpu_preference,
            )
        })
        .ok_or_else(|| {
            "No compatible GPU adapter found across Vulkan/DX12/Metal, OpenGL, or software fallback"
                .to_string()
        })?;

        Self::build_from_adapter(instance, adapter, tier)
    }

    /// Initialize a windowed `GpuContext` + `wgpu::Surface<'static>` with full backend isolation:
    /// tries `Backends::PRIMARY` first (Tiers 1-3), then a dedicated `Backends::GL` instance
    /// (Tier 4) if Vulkan/DX12/Metal fails or is unavailable, and finally software fallback
    /// (Tier 5) on PRIMARY then GL so broken Vulkan ICDs still fall back cleanly to OpenGL/iGPU.
    pub fn initialize_for_window<W>(window: W) -> Result<(Self, wgpu::Surface<'static>), String>
    where
        W: Into<wgpu::SurfaceTarget<'static>> + Clone,
    {
        Self::initialize_for_window_with_preference(window, "auto")
    }

    /// Initialize a windowed `GpuContext` + `wgpu::Surface<'static>` honoring user `gpu_preference`
    /// (`"auto"` | `"low_power"` | `"high_performance"`).
    pub fn initialize_for_window_with_preference<W>(
        window: W,
        gpu_preference: &str,
    ) -> Result<(Self, wgpu::Surface<'static>), String>
    where
        W: Into<wgpu::SurfaceTarget<'static>> + Clone,
    {
        Self::ensure_linux_discrete_vulkan_icd(gpu_preference);
        let configured = Self::configured_backends();
        let primary = configured & wgpu::Backends::PRIMARY;
        let gl = configured & wgpu::Backends::GL;
        let mut errors: Vec<String> = Vec::new();

        // Phase 1: Hardware adapters on PRIMARY (Vulkan / DX12 / Metal) -> GL (OpenGL / GLES)
        for (phase_label, mask) in [("primary-hw", primary), ("gl-hw", gl)] {
            if mask.is_empty() {
                continue;
            }
            let instance = Self::create_instance_for_backends(mask);
            let surface = match instance.create_surface(window.clone()) {
                Ok(s) => s,
                Err(e) => {
                    tracing::debug!("Surface creation skipped for {phase_label}: {e}");
                    errors.push(format!("{phase_label} surface: {e}"));
                    continue;
                }
            };
            if let Some((adapter, tier)) = Self::try_select_adapter_on_instance(
                &instance,
                mask,
                Some(&surface),
                false,
                gpu_preference,
            ) {
                match Self::build_from_adapter(instance, adapter, tier) {
                    Ok(ctx) => return Ok((ctx, surface)),
                    Err(e) => {
                        tracing::warn!("Device creation failed on {phase_label}: {e}");
                        errors.push(format!("{phase_label} device: {e}"));
                    }
                }
            }
        }

        // Phase 2: Software fallback (Lavapipe / WARP on PRIMARY, then llvmpipe on GL)
        for (phase_label, mask) in [("primary-sw", primary), ("gl-sw", gl)] {
            if mask.is_empty() {
                continue;
            }
            let instance = Self::create_instance_for_backends(mask);
            let surface = match instance.create_surface(window.clone()) {
                Ok(s) => s,
                Err(e) => {
                    errors.push(format!("{phase_label} surface: {e}"));
                    continue;
                }
            };
            if let Some((adapter, tier)) = Self::try_select_adapter_on_instance(
                &instance,
                mask,
                Some(&surface),
                true,
                gpu_preference,
            ) {
                match Self::build_from_adapter(instance, adapter, tier) {
                    Ok(ctx) => return Ok((ctx, surface)),
                    Err(e) => {
                        tracing::warn!("Software fallback device creation failed on {phase_label}: {e}");
                        errors.push(format!("{phase_label} device: {e}"));
                    }
                }
            }
        }

        let detail = if errors.is_empty() {
            String::new()
        } else {
            format!(" ({})", errors.join("; "))
        };
        Err(format!(
            "No compatible GPU adapter found across Vulkan/DX12/Metal, OpenGL, or software fallback{detail}"
        ))
    }

    /// Initialize a `GpuContext` + `wgpu::Surface<'static>` against an explicit raw native
    /// surface target (`wgpu::SurfaceTargetUnsafe`) restricted strictly to `backends`.
    ///
    /// On Linux Wayland subsurfaces, callers MUST pass `wgpu::Backends::VULKAN` only (never
    /// `wgpu::Backends::GL`, because `wgpu-hal`'s EGL backend opens a separate `wl_display`).
    ///
    /// # Safety
    ///
    /// The native display and window/surface handles inside `surface_target` must be valid and
    /// must remain alive until after the returned `wgpu::Surface<'static>` is dropped.
    pub unsafe fn initialize_for_raw_surface_with_preference(
        backends: wgpu::Backends,
        surface_target: wgpu::SurfaceTargetUnsafe,
        gpu_preference: &str,
    ) -> Result<(Self, wgpu::Surface<'static>), String> {
        Self::ensure_linux_discrete_vulkan_icd(gpu_preference);
        let effective = Self::configured_backends() & backends;
        if effective.is_empty() {
            return Err(format!(
                "Requested backends ({backends:?}) are excluded by configured WGPU_BACKEND ({:?})",
                Self::configured_backends()
            ));
        }

        let instance = Self::create_instance_for_backends(effective);
        // SAFETY: Caller upholds raw handle validity and lifetime requirements for the surface.
        let surface = unsafe { instance.create_surface_unsafe(surface_target) }
            .map_err(|e| format!("Raw surface creation failed ({effective:?}): {e}"))?;

        let (adapter, tier) = Self::try_select_adapter_on_instance(
            &instance,
            effective,
            Some(&surface),
            false,
            gpu_preference,
        )
        .or_else(|| {
            Self::try_select_adapter_on_instance(
                &instance,
                effective,
                Some(&surface),
                true,
                gpu_preference,
            )
        })
        .ok_or_else(|| {
            format!("No compatible GPU adapter found for raw surface on backends {effective:?}")
        })?;

        let ctx = Self::build_from_adapter(instance, adapter, tier)?;
        Ok((ctx, surface))
    }

    /// Convenience headless initializer (`compatible_surface = None`) with full multi-tier
    /// fallback: PRIMARY hardware (Discrete -> Integrated) -> GL hardware -> software fallback.
    pub fn initialize_headless() -> Result<Self, String> {
        Self::initialize_headless_with_preference("auto")
    }

    /// Headless initializer honoring `gpu_preference` (`"auto"`, `"discrete"`, `"integrated"`).
    pub fn initialize_headless_with_preference(gpu_preference: &str) -> Result<Self, String> {
        Self::ensure_linux_discrete_vulkan_icd(gpu_preference);
        let configured = Self::configured_backends();
        let primary = configured & wgpu::Backends::PRIMARY;
        let gl = configured & wgpu::Backends::GL;
        let mut errors: Vec<String> = Vec::new();

        // Phase 1: Hardware adapters on PRIMARY (Vulkan / DX12 / Metal) -> GL (OpenGL / GLES)
        for (phase_label, mask) in [("primary-hw", primary), ("gl-hw", gl)] {
            if mask.is_empty() {
                continue;
            }
            let instance = Self::create_instance_for_backends(mask);
            if let Some((adapter, tier)) =
                Self::try_select_adapter_on_instance(&instance, mask, None, false, gpu_preference)
            {
                match Self::build_from_adapter(instance, adapter, tier) {
                    Ok(ctx) => return Ok(ctx),
                    Err(e) => {
                        tracing::warn!("Headless device creation failed on {phase_label}: {e}");
                        errors.push(format!("{phase_label} device: {e}"));
                    }
                }
            }
        }

        // Phase 2: Software fallback (Lavapipe / WARP on PRIMARY, then llvmpipe on GL)
        for (phase_label, mask) in [("primary-sw", primary), ("gl-sw", gl)] {
            if mask.is_empty() {
                continue;
            }
            let instance = Self::create_instance_for_backends(mask);
            if let Some((adapter, tier)) =
                Self::try_select_adapter_on_instance(&instance, mask, None, true, gpu_preference)
            {
                match Self::build_from_adapter(instance, adapter, tier) {
                    Ok(ctx) => return Ok(ctx),
                    Err(e) => {
                        tracing::warn!(
                            "Headless software fallback device creation failed on {phase_label}: {e}"
                        );
                        errors.push(format!("{phase_label} device: {e}"));
                    }
                }
            }
        }

        let detail = if errors.is_empty() {
            String::new()
        } else {
            format!(" ({})", errors.join("; "))
        };
        Err(format!(
            "No compatible GPU adapter found across Vulkan/DX12/Metal, OpenGL, or software fallback{detail}"
        ))
    }

    /// Verify that the selected adapter is a hardware `DiscreteGpu` (used by `--require-discrete-gpu`).
    pub fn require_discrete_gpu(&self) -> Result<(), String> {
        if self.info.is_discrete_gpu() {
            Ok(())
        } else {
            Err(format!(
                "Discrete GPU required (--require-discrete-gpu), but selected adapter is '{}' \
                 (backend={}, device_type={}, is_software_adapter={}). \
                 Ensure Vulkan ICD points to a hardware GPU (e.g. nvidia_icd.json) rather than llvmpipe/Lavapipe.",
                self.info.adapter_name,
                self.info.backend,
                self.info.device_type,
                self.info.is_software()
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_adapter(
        name: &str,
        device_type: wgpu::DeviceType,
        backend: wgpu::Backend,
    ) -> wgpu::AdapterInfo {
        wgpu::AdapterInfo {
            name: name.to_string(),
            vendor: 0,
            device: 0,
            device_type,
            driver: "test-driver".to_string(),
            driver_info: "1.0".to_string(),
            backend,
        }
    }

    #[test]
    fn fallback_tiers_cover_primary_igpu_gl_and_software() {
        let all = adapter_fallback_tiers(wgpu::Backends::PRIMARY | wgpu::Backends::GL);
        assert_eq!(
            all,
            vec![
                AdapterSelectionTier::PrimaryHighPerformance,
                AdapterSelectionTier::PrimaryLowPower,
                AdapterSelectionTier::PrimaryDefault,
                AdapterSelectionTier::GlHardware,
                AdapterSelectionTier::SoftwareFallback,
            ]
        );

        let vk_only = adapter_fallback_tiers(wgpu::Backends::VULKAN);
        assert_eq!(
            vk_only,
            vec![
                AdapterSelectionTier::PrimaryHighPerformance,
                AdapterSelectionTier::PrimaryLowPower,
                AdapterSelectionTier::PrimaryDefault,
                AdapterSelectionTier::SoftwareFallback,
            ]
        );

        let gl_only = adapter_fallback_tiers(wgpu::Backends::GL);
        assert_eq!(
            gl_only,
            vec![
                AdapterSelectionTier::GlHardware,
                AdapterSelectionTier::SoftwareFallback,
            ]
        );
    }

    #[test]
    fn adapter_ranking_prefers_discrete_then_integrated_then_gl_then_software() {
        let dgpu_vk = fake_adapter("RTX 4070", wgpu::DeviceType::DiscreteGpu, wgpu::Backend::Vulkan);
        let igpu_vk = fake_adapter(
            "Intel(R) UHD Graphics (ADL-S GT1)",
            wgpu::DeviceType::IntegratedGpu,
            wgpu::Backend::Vulkan,
        );
        let igpu_gl = fake_adapter(
            "Mesa Intel(R) UHD Graphics (ADL-S GT1)",
            wgpu::DeviceType::IntegratedGpu,
            wgpu::Backend::Gl,
        );
        let lavapipe = fake_adapter(
            "llvmpipe (LLVM 19.1.0)",
            wgpu::DeviceType::Cpu,
            wgpu::Backend::Vulkan,
        );

        assert!(adapter_selection_rank(&dgpu_vk) < adapter_selection_rank(&igpu_vk));
        assert!(adapter_selection_rank(&igpu_vk) < adapter_selection_rank(&igpu_gl));
        assert!(adapter_selection_rank(&igpu_gl) < adapter_selection_rank(&lavapipe));

        let igpu_info = GpuBackendInfo::from_adapter_info(&igpu_vk);
        assert!(igpu_info.is_integrated_gpu());
        assert!(!igpu_info.is_discrete_gpu());
        assert!(!igpu_info.is_software());

        let sw_info = GpuBackendInfo::from_adapter_info(&lavapipe);
        assert!(sw_info.is_software());
        assert!(!sw_info.is_integrated_gpu());
    }

    #[test]
    fn gpu_memory_tier_classifies_low_vram_discrete_igpu_and_high_vram() {
        let gtx960_2gb = GpuBackendInfo {
            adapter_name: "NVIDIA GeForce GTX 960".into(),
            backend: "Dx12".into(),
            device_type: "DiscreteGpu".into(),
            driver: "NVIDIA".into(),
            dedicated_vram_mb: Some(2048),
        };
        assert_eq!(gtx960_2gb.memory_tier(), GpuMemoryTier::Low);
        assert!(gtx960_2gb.is_low_vram());

        let gtx1060_3gb = GpuBackendInfo {
            dedicated_vram_mb: Some(3072),
            ..gtx960_2gb.clone()
        };
        assert_eq!(gtx1060_3gb.memory_tier(), GpuMemoryTier::Low);

        let gtx1650_4gb = GpuBackendInfo {
            dedicated_vram_mb: Some(4096),
            ..gtx960_2gb.clone()
        };
        assert_eq!(gtx1650_4gb.memory_tier(), GpuMemoryTier::Standard);
        assert!(!gtx1650_4gb.is_low_vram());

        let rtx4060_8gb = GpuBackendInfo {
            adapter_name: "NVIDIA GeForce RTX 4060 Laptop GPU".into(),
            dedicated_vram_mb: Some(8192),
            ..gtx960_2gb.clone()
        };
        assert_eq!(rtx4060_8gb.memory_tier(), GpuMemoryTier::High);
        assert!(!rtx4060_8gb.is_low_vram());

        let igpu = GpuBackendInfo {
            adapter_name: "AMD Radeon 610M".into(),
            backend: "Dx12".into(),
            device_type: "IntegratedGpu".into(),
            driver: "AMD".into(),
            dedicated_vram_mb: Some(512),
        };
        assert_eq!(igpu.memory_tier(), GpuMemoryTier::Low);
        assert!(igpu.is_low_vram());

        let sw = GpuBackendInfo {
            adapter_name: "Microsoft Basic Render Driver".into(),
            backend: "Dx12".into(),
            device_type: "Cpu".into(),
            driver: "Microsoft".into(),
            dedicated_vram_mb: None,
        };
        assert_eq!(sw.memory_tier(), GpuMemoryTier::Low);
    }

    #[test]
    fn gpu_preference_low_power_ranks_integrated_above_discrete() {
        let dgpu = fake_adapter("RTX 4060", wgpu::DeviceType::DiscreteGpu, wgpu::Backend::Dx12);
        let igpu = fake_adapter("Radeon 610M", wgpu::DeviceType::IntegratedGpu, wgpu::Backend::Dx12);

        assert!(
            adapter_selection_rank_for_preference(&dgpu, "auto")
                < adapter_selection_rank_for_preference(&igpu, "auto")
        );
        assert!(
            adapter_selection_rank_for_preference(&dgpu, "high_performance")
                < adapter_selection_rank_for_preference(&igpu, "high_performance")
        );
        assert!(
            adapter_selection_rank_for_preference(&igpu, "low_power")
                < adapter_selection_rank_for_preference(&dgpu, "low_power")
        );
        let low_tiers = adapter_fallback_tiers_for_preference(wgpu::Backends::DX12, "low_power");
        assert_eq!(low_tiers[0], AdapterSelectionTier::PrimaryLowPower);
    }

    #[test]
    fn linux_discrete_vulkan_icd_prepends_nvidia_while_preserving_intel_fallback() {
        let intel = "/run/opengl-driver/share/vulkan/icd.d/intel_icd.x86_64.json";
        let nvidia = "/run/opengl-driver/share/vulkan/icd.d/nvidia_icd.json";

        // Default auto / high_performance prepends NVIDIA ahead of Intel fallback.
        assert_eq!(
            GpuContext::merge_linux_discrete_vulkan_icd(Some(intel), &[nvidia], "auto", false),
            Some(format!("{nvidia}:{intel}"))
        );
        assert_eq!(
            GpuContext::merge_linux_discrete_vulkan_icd(
                Some(intel),
                &[nvidia, nvidia],
                "high_performance",
                false
            ),
            Some(format!("{nvidia}:{intel}"))
        );

        // Explicit low_power, DMRUN_KEEP_VK_DRIVER_FILES=1, unset env, or already-present NVIDIA all no-op.
        assert_eq!(
            GpuContext::merge_linux_discrete_vulkan_icd(Some(intel), &[nvidia], "low_power", false),
            None
        );
        assert_eq!(
            GpuContext::merge_linux_discrete_vulkan_icd(Some(intel), &[nvidia], "auto", true),
            None
        );
        assert_eq!(
            GpuContext::merge_linux_discrete_vulkan_icd(None, &[nvidia], "auto", false),
            None
        );
        assert_eq!(
            GpuContext::merge_linux_discrete_vulkan_icd(
                Some(&format!("{nvidia}:{intel}")),
                &[nvidia],
                "auto",
                false
            ),
            None
        );
    }
}
