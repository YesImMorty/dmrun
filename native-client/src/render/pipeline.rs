use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, OnceLock, Weak,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::time::{Duration, Instant};

use bytemuck::{Pod, Zeroable};

/// Maximum on-disk size (64 MiB) accepted when loading or persisting a `wgpu::PipelineCache`.
pub const MAX_PIPELINE_CACHE_BYTES: usize = 64 * 1024 * 1024;
#[cfg(any(target_os = "linux", test))]
const MIN_TRUSTED_PCI_REBAR_VRAM_MB: u64 = 1024;
static PIPELINE_CACHE_SAVE_SEQ: AtomicU64 = AtomicU64::new(1);

fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    let digest = ring::digest::digest(&ring::digest::SHA256, data);
    let mut out = [0u8; 32];
    out.copy_from_slice(digest.as_ref());
    out
}

/// Deterministic SHA-256 hex key identifying a `wgpu::PipelineCache` blob for the exact
/// client build version, GPU backend/vendor/device/driver, and WGSL shader source.
pub fn pipeline_cache_key_hex(
    adapter_info: &wgpu::AdapterInfo,
    shader_source: &[u8],
) -> String {
    let mut ctx = ring::digest::Context::new(&ring::digest::SHA256);
    ctx.update(b"dmrun-pipeline-cache-v1\0");
    ctx.update(env!("CARGO_PKG_VERSION").as_bytes());
    ctx.update(b"\0");
    ctx.update(format!("{:?}", adapter_info.backend).as_bytes());
    ctx.update(b"\0");
    ctx.update(&adapter_info.vendor.to_le_bytes());
    ctx.update(&adapter_info.device.to_le_bytes());
    ctx.update(adapter_info.driver.as_bytes());
    ctx.update(b"\0");
    ctx.update(adapter_info.driver_info.as_bytes());
    ctx.update(b"\0");
    ctx.update(shader_source);
    let digest = ctx.finish();
    let mut hex = String::with_capacity(64);
    for byte in digest.as_ref() {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

/// Build the on-disk `wgpu::PipelineCache` file path under `cache_root`.
pub fn pipeline_cache_file_path(
    cache_root: &Path,
    adapter_info: &wgpu::AdapterInfo,
    shader_source: &[u8],
) -> PathBuf {
    cache_root
        .join("dmrun-client")
        .join("pipeline-cache")
        .join(format!(
            "{}.bin",
            pipeline_cache_key_hex(adapter_info, shader_source)
        ))
}

/// Resolve the default platform cache path (`<cache_dir>/dmrun-client/pipeline-cache/<key>.bin`),
/// honoring `DMRUN_DISK_CACHE=0|false|off` opt-out.
pub fn default_pipeline_cache_path(adapter_info: &wgpu::AdapterInfo) -> Option<PathBuf> {
    if let Ok(val) = std::env::var("DMRUN_DISK_CACHE") {
        let trimmed = val.trim();
        if trimmed == "0"
            || trimmed.eq_ignore_ascii_case("false")
            || trimmed.eq_ignore_ascii_case("off")
        {
            return None;
        }
    }
    let root = dirs::cache_dir()?;
    Some(pipeline_cache_file_path(
        &root,
        adapter_info,
        crate::render::SHADERS_WGSL.as_bytes(),
    ))
}

/// Load a persisted pipeline cache blob if it exists, is non-empty, and fits within
/// [`MAX_PIPELINE_CACHE_BYTES`].
pub fn load_pipeline_cache_bytes(path: &Path) -> Option<Vec<u8>> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() == 0 {
        return None;
    }
    if meta.len() > MAX_PIPELINE_CACHE_BYTES as u64 {
        tracing::warn!(
            "[pipeline-cache] ignoring oversized cache file {} ({} bytes > {} cap)",
            path.display(),
            meta.len(),
            MAX_PIPELINE_CACHE_BYTES
        );
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes.is_empty() || bytes.len() > MAX_PIPELINE_CACHE_BYTES {
        return None;
    }
    Some(bytes)
}

/// Atomically persist pipeline cache bytes via a sibling temp file + rename so concurrent
/// launches or abrupt exits never leave a truncated cache file on disk.
pub fn write_pipeline_cache_atomic(path: &Path, data: &[u8]) -> Result<(), String> {
    if data.is_empty() || data.len() > MAX_PIPELINE_CACHE_BYTES {
        return Ok(());
    }
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent).map_err(|e| {
        format!(
            "Failed to create pipeline cache dir {}: {e}",
            parent.display()
        )
    })?;
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("pipeline-cache.bin");
    let seq = PIPELINE_CACHE_SAVE_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(".{file_name}.tmp.{}.{seq}", std::process::id()));
    std::fs::write(&tmp, data)
        .map_err(|e| format!("Failed writing temp pipeline cache {}: {e}", tmp.display()))?;
    if let Err(err) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(path);
        if let Err(err2) = std::fs::rename(&tmp, path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!(
                "Failed replacing pipeline cache {} ({err}; retry: {err2})",
                path.display()
            ));
        }
    }
    Ok(())
}

/// Disk-persisted `wgpu::PipelineCache` wrapper with zero-overhead background atomic saves.
pub struct DiskPipelineCache {
    cache: wgpu::PipelineCache,
    path: Option<PathBuf>,
    loaded_hit: bool,
    loaded_bytes: usize,
    last_saved_hash: parking_lot::Mutex<Option<[u8; 32]>>,
    save_in_flight: Arc<AtomicBool>,
}

impl DiskPipelineCache {
    /// Open or create a `wgpu::PipelineCache` for `device` when `wgpu::Features::PIPELINE_CACHE`
    /// is enabled, loading any existing on-disk blob with `fallback: true`.
    pub fn open_for_device(
        device: &wgpu::Device,
        adapter_info: &wgpu::AdapterInfo,
        path: Option<PathBuf>,
    ) -> Option<Self> {
        if !device.features().contains(wgpu::Features::PIPELINE_CACHE) {
            tracing::info!(
                "[pipeline-cache] unsupported on backend={:?} adapter='{}' (wgpu::Features::PIPELINE_CACHE unavailable)",
                adapter_info.backend,
                adapter_info.name,
            );
            return None;
        }
        let initial_data = path.as_deref().and_then(load_pipeline_cache_bytes);
        let loaded_hit = initial_data.is_some();
        let loaded_bytes = initial_data.as_ref().map_or(0, Vec::len);
        let initial_hash = initial_data.as_deref().map(sha256_bytes);
        // SAFETY: `fallback: true` guarantees `wgpu` cleanly discards corrupt or driver-mismatched
        // cache data and falls back to an empty cache without panicking.
        let cache = unsafe {
            device.create_pipeline_cache(&wgpu::PipelineCacheDescriptor {
                label: Some("dmrun_disk_pipeline_cache"),
                data: initial_data.as_deref(),
                fallback: true,
            })
        };
        if loaded_hit {
            tracing::info!(
                "[pipeline-cache] hit: loaded {} bytes from {} (backend={:?}, adapter='{}')",
                loaded_bytes,
                path.as_ref()
                    .map_or_else(|| "<none>".to_string(), |p| p.display().to_string()),
                adapter_info.backend,
                adapter_info.name,
            );
        } else {
            tracing::info!(
                "[pipeline-cache] miss: starting fresh cache at {} (backend={:?}, adapter='{}')",
                path.as_ref()
                    .map_or_else(|| "<disabled>".to_string(), |p| p.display().to_string()),
                adapter_info.backend,
                adapter_info.name,
            );
        }
        Some(Self {
            cache,
            path,
            loaded_hit,
            loaded_bytes,
            last_saved_hash: parking_lot::Mutex::new(initial_hash),
            save_in_flight: Arc::new(AtomicBool::new(false)),
        })
    }

    #[inline]
    pub fn wgpu_cache(&self) -> &wgpu::PipelineCache {
        &self.cache
    }

    #[inline]
    pub fn was_hit(&self) -> bool {
        self.loaded_hit
    }

    #[inline]
    pub fn loaded_bytes(&self) -> usize {
        self.loaded_bytes
    }

    #[inline]
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Snapshot `wgpu::PipelineCache::get_data()` and, if non-empty and changed since load/save,
    /// atomically persist it on a background thread so saving adds 0 ms to startup.
    pub fn persist_async(&self) {
        let Some(path) = self.path.as_ref() else {
            return;
        };
        let Some(data) = self.cache.get_data() else {
            return;
        };
        if data.is_empty() || data.len() > MAX_PIPELINE_CACHE_BYTES {
            return;
        }
        let digest = sha256_bytes(&data);
        {
            let mut last = self.last_saved_hash.lock();
            if *last == Some(digest) {
                return;
            }
            if self
                .save_in_flight
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
            {
                return;
            }
            *last = Some(digest);
        }
        let target_path = path.clone();
        let in_flight = Arc::clone(&self.save_in_flight);
        let spawn_res = std::thread::Builder::new()
            .name("dmrun-pipeline-cache-save".into())
            .spawn(move || {
                let res = write_pipeline_cache_atomic(&target_path, &data);
                in_flight.store(false, Ordering::Release);
                match res {
                    Ok(()) => {
                        tracing::info!(
                            "[pipeline-cache] saved {} bytes to {}",
                            data.len(),
                            target_path.display()
                        );
                    }
                    Err(err) => {
                        tracing::warn!(
                            "[pipeline-cache] failed to persist {}: {err}",
                            target_path.display()
                        );
                    }
                }
            });
        if spawn_res.is_err() {
            self.save_in_flight.store(false, Ordering::Release);
        }
    }

    /// Synchronously persist changed pipeline cache bytes to disk (returns `Ok(true)` if written).
    #[cfg(test)]
    pub fn persist_sync(&self) -> Result<bool, String> {
        let Some(path) = self.path.as_ref() else {
            return Ok(false);
        };
        let Some(data) = self.cache.get_data() else {
            return Ok(false);
        };
        if data.is_empty() || data.len() > MAX_PIPELINE_CACHE_BYTES {
            return Ok(false);
        }
        let digest = sha256_bytes(&data);
        {
            let last = self.last_saved_hash.lock();
            if *last == Some(digest) {
                return Ok(false);
            }
        }
        write_pipeline_cache_atomic(path, &data)?;
        *self.last_saved_hash.lock() = Some(digest);
        Ok(true)
    }
}

fn pipeline_cache_registry() -> &'static parking_lot::Mutex<HashMap<wgpu::Device, Weak<DiskPipelineCache>>> {
    static REGISTRY: OnceLock<parking_lot::Mutex<HashMap<wgpu::Device, Weak<DiskPipelineCache>>>> =
        OnceLock::new();
    REGISTRY.get_or_init(|| parking_lot::Mutex::new(HashMap::new()))
}

struct PipelineCacheRegistration {
    device: wgpu::Device,
    cache: Arc<DiskPipelineCache>,
}

impl PipelineCacheRegistration {
    fn register(device: wgpu::Device, cache: Arc<DiskPipelineCache>) -> Self {
        let mut map = pipeline_cache_registry().lock();
        map.retain(|_, v| v.strong_count() > 0);
        map.insert(device.clone(), Arc::downgrade(&cache));
        Self { device, cache }
    }
}

impl Drop for PipelineCacheRegistration {
    fn drop(&mut self) {
        let mut map = pipeline_cache_registry().lock();
        let target_ptr = Arc::as_ptr(&self.cache);
        if let Some(weak) = map.get(&self.device) {
            if weak.strong_count() == 0 || weak.as_ptr() == target_ptr {
                map.remove(&self.device);
            }
        }
    }
}

/// Look up the disk-persisted [`DiskPipelineCache`] associated with `device`, if available.
pub(crate) fn pipeline_cache_for_device(device: &wgpu::Device) -> Option<Arc<DiskPipelineCache>> {
    let map = pipeline_cache_registry().lock();
    map.get(device).and_then(Weak::upgrade)
}

/// Persist any newly compiled pipelines for `device` asynchronously in the background.
pub(crate) fn persist_pipeline_cache_for_device(device: &wgpu::Device) {
    if let Some(cache) = pipeline_cache_for_device(device) {
        cache.persist_async();
    }
}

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
    /// - `High`: discrete GPU with dedicated VRAM `>= 5632 MiB` (~5.5 GiB, catching 6 GB GPUs such as
    ///   RTX 3060/4050 Laptop 6 GB and RTX 2060/GTX 1660 6 GB whose DXGI `DedicatedVideoMemory`
    ///   reports ~5920–6050 MiB, plus all 8 GB+ GPUs).
    /// - `Standard`: mid-range / unknown discrete GPUs (e.g. 4 GB or non-Windows without VRAM query).
    pub fn memory_tier(&self) -> GpuMemoryTier {
        if self.is_integrated_gpu()
            || self.is_software()
            || self.dedicated_vram_mb.is_some_and(|mb| mb <= 3072)
        {
            GpuMemoryTier::Low
        } else if self.dedicated_vram_mb.is_some_and(|mb| mb >= 5632) {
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
fn query_dedicated_vram_mb(_adapter: &wgpu::Adapter, info: &wgpu::AdapterInfo) -> Option<u64> {
    let vendor_id = info.vendor;
    let device_id = info.device;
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

/// Parse `Model:` and `Video Memory:` (MB / MiB / GB / GiB / KB / KiB) from an NVIDIA
/// `/proc/driver/nvidia/gpus/*/information` document.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn parse_nvidia_proc_information(text: &str) -> (Option<String>, Option<u64>) {
    let mut model: Option<String> = None;
    let mut vram_mb: Option<u64> = None;
    for line in text.lines() {
        let Some((key, raw_val)) = line.split_once(':') else {
            continue;
        };
        let key_norm = key.trim().to_ascii_lowercase();
        let val = raw_val.trim();
        if val.is_empty() {
            continue;
        }
        if key_norm == "model" {
            model = Some(val.to_string());
        } else if key_norm == "video memory" {
            let mut parts = val.split_whitespace();
            let Some(num_str) = parts.next() else {
                continue;
            };
            let Ok(num) = num_str.replace(',', "").parse::<u64>() else {
                continue;
            };
            if num == 0 {
                continue;
            }
            let unit = parts.next().unwrap_or("mb").to_ascii_lowercase();
            let mb = match unit.as_str() {
                "mb" | "mib" => num,
                "gb" | "gib" => num.saturating_mul(1024),
                "kb" | "kib" => num / 1024,
                "b" | "bytes" => num / (1024 * 1024),
                _ => num,
            };
            if mb > 0 {
                vram_mb = Some(mb);
            }
        }
    }
    (model, vram_mb)
}

/// Match parsed `/proc/driver/nvidia/gpus/*/information` `(model, vram_mb)` records against
/// the selected `wgpu::AdapterInfo::name`.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn select_nvidia_vram_mb(
    entries: &[(Option<String>, Option<u64>)],
    adapter_name: &str,
) -> Option<u64> {
    let target = adapter_name.trim().to_ascii_lowercase();
    if !target.is_empty() {
        // Exact case-insensitive model match first.
        if let Some(mb) = entries.iter().find_map(|(model, vram)| {
            let m = model.as_deref()?.trim().to_ascii_lowercase();
            if m == target { *vram } else { None }
        }) {
            return Some(mb);
        }
        // Substring match (e.g. Vulkan name vs procfs model string).
        if let Some(mb) = entries.iter().find_map(|(model, vram)| {
            let m = model.as_deref()?.trim().to_ascii_lowercase();
            if !m.is_empty() && (m.contains(&target) || target.contains(&m)) {
                *vram
            } else {
                None
            }
        }) {
            return Some(mb);
        }
    }
    entries.iter().filter_map(|(_, vram)| *vram).max()
}

/// Parse `/sys/class/drm/card*/device/resource` PCI BAR table and return the largest
/// 64-bit prefetchable memory BAR size in MiB when it is at least 1 GiB (Resizable BAR).
/// Smaller apertures (e.g. legacy 256 MiB non-ReBAR BAR1) are ignored so high-VRAM GPUs
/// without Resizable BAR are never misclassified as Low VRAM.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn parse_pci_rebar_vram_mb(resource_text: &str) -> Option<u64> {
    const IORESOURCE_MEM: u64 = 0x0000_0200;
    const IORESOURCE_PREFETCH: u64 = 0x0000_2000;
    let mut max_mb = 0u64;
    for line in resource_text.lines() {
        let mut parts = line.split_whitespace();
        let (Some(start_s), Some(end_s), Some(flags_s)) =
            (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let Ok(start) = u64::from_str_radix(start_s.trim_start_matches("0x"), 16) else {
            continue;
        };
        let Ok(end) = u64::from_str_radix(end_s.trim_start_matches("0x"), 16) else {
            continue;
        };
        let Ok(flags) = u64::from_str_radix(flags_s.trim_start_matches("0x"), 16) else {
            continue;
        };
        if end <= start || (flags & (IORESOURCE_MEM | IORESOURCE_PREFETCH))
            != (IORESOURCE_MEM | IORESOURCE_PREFETCH)
        {
            continue;
        }
        let size_bytes = (end - start).saturating_add(1);
        let mb = size_bytes / (1024 * 1024);
        if mb >= MIN_TRUSTED_PCI_REBAR_VRAM_MB {
            max_mb = max_mb.max(mb);
        }
    }
    (max_mb >= MIN_TRUSTED_PCI_REBAR_VRAM_MB).then_some(max_mb)
}

#[cfg(target_os = "linux")]
fn query_vulkan_dedicated_vram_mb(
    adapter: &wgpu::Adapter,
    info: &wgpu::AdapterInfo,
) -> Option<u64> {
    if info.device_type != wgpu::DeviceType::DiscreteGpu
        || info.backend != wgpu::Backend::Vulkan
    {
        return None;
    }
    // SAFETY: `as_hal` holds wgpu's adapter lock for the duration of the closure, and
    // `vkGetPhysicalDeviceMemoryProperties` is a pure read-only Vulkan physical device query.
    let bytes: Option<u64> = unsafe {
        adapter.as_hal::<wgpu::hal::api::Vulkan, _, _>(|hal_adapter| {
            hal_adapter.map(|a| {
                let props = a
                    .shared_instance()
                    .raw_instance()
                    .get_physical_device_memory_properties(a.raw_physical_device());
                // VK_MEMORY_HEAP_DEVICE_LOCAL_BIT == 0x1
                let count = (props.memory_heap_count as usize).min(props.memory_heaps.len());
                props.memory_heaps[..count]
                    .iter()
                    .filter(|heap| (heap.flags.as_raw() & 0x1) != 0)
                    .map(|heap| heap.size)
                    .max()
                    .unwrap_or(0)
            })
        })
    };
    bytes.filter(|&b| b > 0).map(|b| b.div_ceil(1024 * 1024))
}

#[cfg(target_os = "linux")]
fn query_nvidia_proc_vram_mb(adapter_name: &str) -> Option<u64> {
    let entries: Vec<(Option<String>, Option<u64>)> =
        std::fs::read_dir("/proc/driver/nvidia/gpus")
            .ok()?
            .flatten()
            .filter_map(|gpu_dir| {
                let text = std::fs::read_to_string(gpu_dir.path().join("information")).ok()?;
                Some(parse_nvidia_proc_information(&text))
            })
            .collect();
    select_nvidia_vram_mb(&entries, adapter_name)
}

#[cfg(target_os = "linux")]
fn query_dedicated_vram_mb(adapter: &wgpu::Adapter, info: &wgpu::AdapterInfo) -> Option<u64> {
    // 1. Direct Vulkan HAL `vkGetPhysicalDeviceMemoryProperties` (works across NVIDIA
    //    proprietary/open kernel modules, AMD RADV, and Intel Arc discrete GPUs regardless
    //    of procfs or Resizable BAR).
    if let Some(mb) = query_vulkan_dedicated_vram_mb(adapter, info) {
        return Some(mb);
    }

    let vendor = info.vendor;
    let device = info.device;

    // 2. AMD DRM sysfs `mem_info_vram_total`.
    if vendor != 0 && device != 0 {
        if let Ok(dir) = std::fs::read_dir("/sys/class/drm") {
            let sysfs_mb = dir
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
                .max();
            if sysfs_mb.is_some() {
                return sysfs_mb;
            }
        }
    }

    // 3. NVIDIA procfs `/proc/driver/nvidia/gpus/*/information` (`Video Memory:` line).
    if vendor == 0x10de || info.name.to_ascii_lowercase().contains("nvidia") {
        if let Some(mb) = query_nvidia_proc_vram_mb(&info.name) {
            return Some(mb);
        }
    }

    // 4. Discrete NVIDIA PCI Resizable BAR (`resource` >= 1 GiB) fallback (e.g. OpenGL backend
    //    on modern NVIDIA open kernel drivers where procfs omits `Video Memory:`).
    if info.device_type == wgpu::DeviceType::DiscreteGpu
        && vendor == 0x10de
        && device != 0
    {
        if let Ok(dir) = std::fs::read_dir("/sys/class/drm") {
            return dir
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
                    let res = std::fs::read_to_string(path.join("resource")).ok()?;
                    parse_pci_rebar_vram_mb(&res)
                })
                .max();
        }
    }

    None
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn query_dedicated_vram_mb(_adapter: &wgpu::Adapter, _info: &wgpu::AdapterInfo) -> Option<u64> {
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

/// Choose `wgpu::MemoryHints` for the detected [`GpuMemoryTier`].
/// Both `Low` and `Standard` tiers use `MemoryUsage` so DX12 `gpu_allocator` carves
/// compact blocks instead of 256 MiB performance heaps that risk VRAM exhaustion & TDR.
pub fn memory_hints_for_tier(tier: GpuMemoryTier) -> wgpu::MemoryHints {
    match tier {
        GpuMemoryTier::Low | GpuMemoryTier::Standard => wgpu::MemoryHints::MemoryUsage,
        GpuMemoryTier::High => wgpu::MemoryHints::Performance,
    }
}

/// Returns `true` if an uncaptured `wgpu::Error` indicates device loss, OOM, or an internal
/// driver fault requiring safe GPU device recovery rather than continuing to submit work.
pub fn is_fatal_uncaptured_gpu_error(err: &wgpu::Error) -> bool {
    match err {
        wgpu::Error::OutOfMemory { .. } | wgpu::Error::Internal { .. } => true,
        wgpu::Error::Validation { description, .. } => {
            let lower = description.to_ascii_lowercase();
            lower.contains("device is lost")
                || lower.contains("device lost")
                || lower.contains("device removed")
                || lower.contains("device_removed")
                || lower.contains("device_hung")
                || lower.contains("device_reset")
        }
    }
}

/// Action returned by [`GpuRecoveryState::next_action`] telling the UI event loop whether to
/// recreate the GPU device immediately, wait out a non-blocking cooldown while continuing to
/// pump OS messages, or stay safely parked after exhausting recovery attempts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuRecoveryAction {
    Idle,
    AttemptNow { rebuild_dcomp: bool },
    CooldownWait(Duration),
    Exhausted,
}

/// Rate-limited state machine governing GPU device-lost / swapchain / DirectComposition recovery
/// so the Win32 UI thread NEVER loops into `surface.configure` on a dead DX12 device or stalls
/// Windows' message pump ("Not Responding").
#[derive(Debug, Clone)]
pub struct GpuRecoveryState {
    consecutive_surface_errors: u32,
    last_attempt: Option<Instant>,
    attempts: u32,
    recovery_needed: bool,
    dcomp_rebuild_needed: bool,
    exhausted_logged: bool,
    stable_presents_since_recovery: u32,
}

impl Default for GpuRecoveryState {
    fn default() -> Self {
        Self::new()
    }
}

impl GpuRecoveryState {
    pub const SURFACE_ERROR_THRESHOLD: u32 = 2;
    pub const BASE_COOLDOWN: Duration = Duration::from_millis(500);
    pub const MAX_COOLDOWN: Duration = Duration::from_millis(4000);
    pub const MAX_ATTEMPTS: u32 = 8;
    const STABLE_PRESENTS_TO_RESET: u32 = 60;

    pub const fn new() -> Self {
        Self {
            consecutive_surface_errors: 0,
            last_attempt: None,
            attempts: 0,
            recovery_needed: false,
            dcomp_rebuild_needed: false,
            exhausted_logged: false,
            stable_presents_since_recovery: 0,
        }
    }

    #[inline]
    pub fn is_recovery_pending(&self) -> bool {
        self.recovery_needed
    }

    #[inline]
    pub fn attempts(&self) -> u32 {
        self.attempts
    }

    #[inline]
    pub fn consecutive_surface_errors(&self) -> u32 {
        self.consecutive_surface_errors
    }

    /// Record a `SurfaceError::Lost | Outdated | Timeout` acquisition failure.
    /// Returns `true` when the failure threshold is reached and full GPU recovery is triggered.
    pub fn record_surface_error(&mut self) -> bool {
        self.consecutive_surface_errors = self.consecutive_surface_errors.saturating_add(1);
        self.stable_presents_since_recovery = 0;
        if self.consecutive_surface_errors >= Self::SURFACE_ERROR_THRESHOLD {
            self.recovery_needed = true;
            true
        } else {
            false
        }
    }

    /// Request a full GPU device recovery (and optional DirectComposition visual-tree rebuild).
    pub fn request_recovery(&mut self, rebuild_dcomp: bool) {
        self.recovery_needed = true;
        self.dcomp_rebuild_needed |= rebuild_dcomp;
        self.stable_presents_since_recovery = 0;
    }

    /// Record a clean frame presentation. Resets consecutive surface errors immediately and
    /// clears accumulated recovery attempts once rendering has remained stable.
    pub fn record_present_success(&mut self, now: Instant) {
        self.consecutive_surface_errors = 0;
        if self.attempts > 0 {
            self.stable_presents_since_recovery =
                self.stable_presents_since_recovery.saturating_add(1);
            let elapsed_ok = self
                .last_attempt
                .is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(5));
            if self.stable_presents_since_recovery >= Self::STABLE_PRESENTS_TO_RESET || elapsed_ok {
                self.attempts = 0;
                self.exhausted_logged = false;
                self.stable_presents_since_recovery = 0;
            }
        }
    }

    fn current_cooldown(&self) -> Duration {
        let shift = self.attempts.saturating_sub(1).min(3);
        let mul = 1u32 << shift;
        Self::BASE_COOLDOWN.saturating_mul(mul).min(Self::MAX_COOLDOWN)
    }

    /// Decide whether recovery should run right now, wait for cooldown, or halt after max attempts.
    pub fn next_action(&self, now: Instant) -> GpuRecoveryAction {
        if !self.recovery_needed {
            return GpuRecoveryAction::Idle;
        }
        if self.attempts >= Self::MAX_ATTEMPTS {
            return GpuRecoveryAction::Exhausted;
        }
        if let Some(last) = self.last_attempt {
            let cooldown = self.current_cooldown();
            let elapsed = now.saturating_duration_since(last);
            if elapsed < cooldown {
                return GpuRecoveryAction::CooldownWait(cooldown - elapsed);
            }
        }
        GpuRecoveryAction::AttemptNow {
            rebuild_dcomp: self.dcomp_rebuild_needed,
        }
    }

    pub fn mark_attempt_started(&mut self, now: Instant) {
        self.attempts = self.attempts.saturating_add(1);
        self.last_attempt = Some(now);
    }

    pub fn mark_recovery_succeeded(&mut self) {
        self.recovery_needed = false;
        self.dcomp_rebuild_needed = false;
        self.consecutive_surface_errors = 0;
        self.stable_presents_since_recovery = 0;
    }

    pub fn mark_recovery_failed(&mut self) {
        self.recovery_needed = true;
    }

    /// Returns `true` once when transitioning into the exhausted state so callers log once.
    pub fn take_exhausted_log_once(&mut self) -> bool {
        if self.exhausted_logged {
            false
        } else {
            self.exhausted_logged = true;
            true
        }
    }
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
    pub device_lost: Arc<AtomicBool>,
    pub uncaptured_gpu_error: Arc<AtomicBool>,
    pipeline_cache: Option<PipelineCacheRegistration>,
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
    ) -> Result<(wgpu::Device, wgpu::Queue, Arc<AtomicBool>, Arc<AtomicBool>), String> {
        let adapter_limits = adapter.limits();
        let memory_hints = memory_hints_for_tier(memory_tier);
        let want_pipeline_cache = adapter.features().contains(wgpu::Features::PIPELINE_CACHE);
        let feature_passes: &[wgpu::Features] = if want_pipeline_cache {
            &[wgpu::Features::PIPELINE_CACHE, wgpu::Features::empty()]
        } else {
            &[wgpu::Features::empty()]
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
        for &required_features in feature_passes {
            for (label, required_limits) in &candidates {
                match pollster::block_on(adapter.request_device(
                    &wgpu::DeviceDescriptor {
                        label: Some(label),
                        required_features,
                        required_limits: required_limits.clone(),
                        memory_hints: memory_hints.clone(),
                    },
                    None,
                )) {
                    Ok((device, queue)) => {
                        let device_lost = Arc::new(AtomicBool::new(false));
                        let uncaptured_gpu_error = Arc::new(AtomicBool::new(false));

                        let lost_cb_flag = Arc::clone(&device_lost);
                        device.set_device_lost_callback(move |reason, message| {
                            let was_lost = lost_cb_flag.swap(true, Ordering::AcqRel);
                            if !was_lost {
                                match reason {
                                    wgpu::DeviceLostReason::Destroyed => {
                                        tracing::info!("GPU device destroyed: {message}");
                                    }
                                    wgpu::DeviceLostReason::Unknown => {
                                        tracing::error!(
                                            "GPU device lost (TDR / driver reset): {message}"
                                        );
                                    }
                                }
                            }
                        });

                        let err_cb_flag = Arc::clone(&uncaptured_gpu_error);
                        let err_lost_flag = Arc::clone(&device_lost);
                        device.on_uncaptured_error(Box::new(move |err| {
                            err_cb_flag.store(true, Ordering::Release);
                            if is_fatal_uncaptured_gpu_error(&err) {
                                if !err_lost_flag.swap(true, Ordering::AcqRel) {
                                    tracing::error!(
                                        "Uncaptured fatal GPU error (flagging device lost for recovery): {err}"
                                    );
                                }
                            } else {
                                tracing::error!("Uncaptured GPU error: {err}");
                            }
                        }));

                        return Ok((device, queue, device_lost, uncaptured_gpu_error));
                    }
                    Err(e) => {
                        tracing::debug!(
                            "request_device('{label}', features={required_features:?}) failed: {e}"
                        );
                        last_err = Some(e);
                    }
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
        info.dedicated_vram_mb = query_dedicated_vram_mb(&adapter, &adapter_info);
        let mem_tier = info.memory_tier();
        let (device, queue, device_lost, uncaptured_gpu_error) =
            Self::try_request_device(&adapter, mem_tier)?;
        let supports_view_formats = adapter
            .get_downlevel_capabilities()
            .flags
            .contains(wgpu::DownlevelFlags::VIEW_FORMATS);
        let pipeline_cache = DiskPipelineCache::open_for_device(
            &device,
            &adapter_info,
            default_pipeline_cache_path(&adapter_info),
        )
        .map(|cache| PipelineCacheRegistration::register(device.clone(), Arc::new(cache)));

        if info.is_software() {
            tracing::warn!(
                "Selected software fallback GPU adapter [{}]: '{}' (device_type={}, backend={:?}, vram_mb={:?}, tier={}, driver='{}', view_formats={}, pipeline_cache={})",
                tier.as_str(),
                info.adapter_name,
                info.device_type,
                adapter_info.backend,
                info.dedicated_vram_mb,
                mem_tier.as_str(),
                info.driver,
                supports_view_formats,
                pipeline_cache.is_some(),
            );
        } else {
            tracing::info!(
                "Selected GPU adapter [{}]: '{}' (device_type={}, backend={:?}, vram_mb={:?}, tier={}, driver='{}', view_formats={}, pipeline_cache={})",
                tier.as_str(),
                info.adapter_name,
                info.device_type,
                adapter_info.backend,
                info.dedicated_vram_mb,
                mem_tier.as_str(),
                info.driver,
                supports_view_formats,
                pipeline_cache.is_some(),
            );
        }

        Ok(Self {
            instance,
            adapter,
            device,
            queue,
            info,
            supports_view_formats,
            device_lost,
            uncaptured_gpu_error,
            pipeline_cache,
        })
    }

    /// Access the active disk-persisted [`DiskPipelineCache`] when supported by this device.
    #[inline]
    pub fn pipeline_cache(&self) -> Option<&Arc<DiskPipelineCache>> {
        self.pipeline_cache.as_ref().map(|reg| &reg.cache)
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

    /// Returns `true` if this GPU device has been lost (via `set_device_lost_callback`,
    /// fatal uncaptured error, or proactively via DX12 `ID3D12Device::GetDeviceRemovedReason()`
    /// on Windows).
    ///
    /// Callers MUST check this BEFORE calling `surface.get_current_texture()` or
    /// `surface.configure(...)` so a post-TDR DX12 device never wedges the UI thread inside
    /// `wgpu`'s `Maintain::Wait` or `wait_for_present_queue_idle`.
    pub fn is_device_lost(&self) -> bool {
        if self.device_lost.load(Ordering::Acquire) {
            return true;
        }
        #[cfg(target_os = "windows")]
        {
            let removed_reason: Option<String> = unsafe {
                self.device.as_hal::<wgpu::hal::api::Dx12, _, _>(|hal_dev| {
                    hal_dev.and_then(|dev| {
                        // SAFETY: `dev.raw_device()` is a live `ID3D12Device` held under wgpu's
                        // HAL read lock for the duration of this closure.
                        unsafe { dev.raw_device().GetDeviceRemovedReason() }
                            .err()
                            .map(|e| e.to_string())
                    })
                })
            };
            if let Some(reason) = removed_reason {
                if !self.device_lost.swap(true, Ordering::AcqRel) {
                    tracing::error!(
                        "DX12 ID3D12Device::GetDeviceRemovedReason detected GPU removal/TDR: {reason}"
                    );
                }
                return true;
            }
        }
        false
    }

    /// Manually latch `device_lost` (e.g. after `SurfaceError::OutOfMemory` or repeated faults).
    #[inline]
    pub fn mark_device_lost(&self) {
        self.device_lost.store(true, Ordering::Release);
    }

    /// Returns `true` if any uncaptured `wgpu::Error` has been observed on this device.
    #[inline]
    pub fn has_uncaptured_gpu_error(&self) -> bool {
        self.uncaptured_gpu_error.load(Ordering::Acquire)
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

        // 6 GB Windows discrete GPUs (RTX 3060/4050 Laptop 6 GB, RTX 2060 6 GB, GTX 1660 6 GB)
        // commonly report ~5920-6050 MiB via DXGI DedicatedVideoMemory and must classify as High.
        let rtx4050_6gb_dxgi = GpuBackendInfo {
            adapter_name: "NVIDIA GeForce RTX 4050 Laptop GPU".into(),
            dedicated_vram_mb: Some(5952),
            ..gtx960_2gb.clone()
        };
        assert_eq!(rtx4050_6gb_dxgi.memory_tier(), GpuMemoryTier::High);
        assert!(!rtx4050_6gb_dxgi.is_low_vram());

        let boundary_high = GpuBackendInfo {
            dedicated_vram_mb: Some(5632),
            ..gtx960_2gb.clone()
        };
        assert_eq!(boundary_high.memory_tier(), GpuMemoryTier::High);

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

    #[test]
    fn memory_hints_use_memory_usage_for_low_and_standard_tiers() {
        assert!(matches!(
            memory_hints_for_tier(GpuMemoryTier::Low),
            wgpu::MemoryHints::MemoryUsage
        ));
        assert!(matches!(
            memory_hints_for_tier(GpuMemoryTier::Standard),
            wgpu::MemoryHints::MemoryUsage
        ));
        assert!(matches!(
            memory_hints_for_tier(GpuMemoryTier::High),
            wgpu::MemoryHints::Performance
        ));
    }

    #[test]
    fn fatal_uncaptured_gpu_error_classification() {
        let oom = wgpu::Error::OutOfMemory {
            source: Box::new(std::io::Error::other("oom")),
        };
        assert!(is_fatal_uncaptured_gpu_error(&oom));

        let internal = wgpu::Error::Internal {
            source: Box::new(std::io::Error::other("internal")),
            description: "DXGI_ERROR_DEVICE_REMOVED".into(),
        };
        assert!(is_fatal_uncaptured_gpu_error(&internal));

        let lost_validation = wgpu::Error::Validation {
            source: Box::new(std::io::Error::other("val")),
            description: "Device is lost".into(),
        };
        assert!(is_fatal_uncaptured_gpu_error(&lost_validation));

        let benign_validation = wgpu::Error::Validation {
            source: Box::new(std::io::Error::other("val")),
            description: "Scissor rect out of bounds".into(),
        };
        assert!(!is_fatal_uncaptured_gpu_error(&benign_validation));
    }

    #[test]
    fn gpu_recovery_state_machine_enforces_threshold_backoff_and_reset() {
        let mut st = GpuRecoveryState::new();
        let t0 = Instant::now();
        assert_eq!(st.next_action(t0), GpuRecoveryAction::Idle);

        // Single transient surface error does not immediately force full device recreation.
        assert!(!st.record_surface_error());
        assert_eq!(st.consecutive_surface_errors(), 1);
        assert_eq!(st.next_action(t0), GpuRecoveryAction::Idle);

        // Second consecutive surface error triggers full GPU recovery.
        assert!(st.record_surface_error());
        assert_eq!(
            st.next_action(t0),
            GpuRecoveryAction::AttemptNow {
                rebuild_dcomp: false
            }
        );

        // Failed attempt enforces 500ms base cooldown with exponential backoff.
        st.mark_attempt_started(t0);
        st.mark_recovery_failed();
        assert!(matches!(
            st.next_action(t0 + Duration::from_millis(100)),
            GpuRecoveryAction::CooldownWait(_)
        ));
        // Requesting DComp rebuild latches the rebuild flag across cooldown.
        st.request_recovery(true);
        assert_eq!(
            st.next_action(t0 + Duration::from_millis(500)),
            GpuRecoveryAction::AttemptNow {
                rebuild_dcomp: true
            }
        );

        // Second attempt failed -> 1000ms cooldown.
        let t1 = t0 + Duration::from_millis(500);
        st.mark_attempt_started(t1);
        st.mark_recovery_failed();
        assert!(matches!(
            st.next_action(t1 + Duration::from_millis(750)),
            GpuRecoveryAction::CooldownWait(_)
        ));
        assert_eq!(
            st.next_action(t1 + Duration::from_millis(1000)),
            GpuRecoveryAction::AttemptNow {
                rebuild_dcomp: true
            }
        );

        // Successful recovery clears flags, and stable presents reset the attempt counter.
        st.mark_recovery_succeeded();
        assert_eq!(st.next_action(t1 + Duration::from_millis(1000)), GpuRecoveryAction::Idle);
        st.record_present_success(t1 + Duration::from_secs(6));
        assert_eq!(st.attempts(), 0);

        // Exhausting MAX_ATTEMPTS halts retries cleanly instead of spinning forever.
        st.request_recovery(false);
        let mut now = t1 + Duration::from_secs(10);
        for _ in 0..GpuRecoveryState::MAX_ATTEMPTS {
            assert!(matches!(
                st.next_action(now),
                GpuRecoveryAction::AttemptNow { .. }
            ));
            st.mark_attempt_started(now);
            st.mark_recovery_failed();
            now += Duration::from_secs(5);
        }
        assert_eq!(st.next_action(now), GpuRecoveryAction::Exhausted);
        assert!(st.take_exhausted_log_once());
        assert!(!st.take_exhausted_log_once());
    }

    #[test]
    fn nvidia_proc_information_parsing_and_adapter_matching() {
        let rtx4070_text = "\
Model: \t\t NVIDIA GeForce RTX 4070 Laptop GPU
IRQ:   \t\t 205
Video Memory: \t 8188 MB
Bus Location: \t 0000:01:00.0
";
        let (model, vram) = parse_nvidia_proc_information(rtx4070_text);
        assert_eq!(model.as_deref(), Some("NVIDIA GeForce RTX 4070 Laptop GPU"));
        assert_eq!(vram, Some(8188));

        let gtx960_text = "Model: NVIDIA GeForce GTX 960\nVideo Memory: 2 GB\n";
        let (model_960, vram_960) = parse_nvidia_proc_information(gtx960_text);
        assert_eq!(model_960.as_deref(), Some("NVIDIA GeForce GTX 960"));
        assert_eq!(vram_960, Some(2048));

        let mib_text = "Model: NVIDIA GeForce RTX 4090\nVideo Memory: 24564 MiB\n";
        assert_eq!(parse_nvidia_proc_information(mib_text).1, Some(24564));

        // Modern open-kernel-module NVIDIA drivers omit `Video Memory:` cleanly.
        let open_kmod_text = "\
Model: \t\t NVIDIA GeForce RTX 4070 Laptop GPU
GPU Firmware: \t 620.85.02
GPU Excluded:\t No
";
        let (open_model, open_vram) = parse_nvidia_proc_information(open_kmod_text);
        assert_eq!(
            open_model.as_deref(),
            Some("NVIDIA GeForce RTX 4070 Laptop GPU")
        );
        assert_eq!(open_vram, None);

        // Multi-GPU matching selects the exact adapter name rather than max VRAM.
        let entries = vec![
            (Some("NVIDIA GeForce RTX 4070 Laptop GPU".to_string()), Some(8188)),
            (Some("NVIDIA GeForce GTX 960".to_string()), Some(2048)),
        ];
        assert_eq!(
            select_nvidia_vram_mb(&entries, "NVIDIA GeForce GTX 960"),
            Some(2048)
        );
        assert_eq!(
            select_nvidia_vram_mb(&entries, "NVIDIA GeForce RTX 4070 Laptop GPU"),
            Some(8188)
        );
    }

    #[test]
    fn pci_rebar_vram_parsing_accepts_large_bar_and_ignores_small_bar() {
        // Real RTX 4070 Laptop GPU PCI resource table with 8 GiB Resizable BAR1.
        let rebar_8g = "\
0x0000000081000000 0x0000000081ffffff 0x0000000000040200
0x0000006000000000 0x00000061ffffffff 0x000000000014220c
0x0000006200000000 0x0000006201ffffff 0x000000000014220c
";
        assert_eq!(parse_pci_rebar_vram_mb(rebar_8g), Some(8192));

        // Legacy 256 MiB non-ReBAR BAR1 must return None (never misclassify 8 GB GPU as Low!).
        let non_rebar_256m = "\
0x0000000081000000 0x0000000081ffffff 0x0000000000040200
0x0000006000000000 0x000000600fffffff 0x000000000014220c
";
        assert_eq!(parse_pci_rebar_vram_mb(non_rebar_256m), None);
    }

    #[test]
    fn pipeline_cache_key_and_atomic_disk_roundtrip() {
        let mut info = fake_adapter("RTX 4070", wgpu::DeviceType::DiscreteGpu, wgpu::Backend::Vulkan);
        info.vendor = 0x10de;
        info.device = 0x2820;

        let k1 = pipeline_cache_key_hex(&info, b"shader_v1");
        let k2 = pipeline_cache_key_hex(&info, b"shader_v1");
        let k3 = pipeline_cache_key_hex(&info, b"shader_v2");
        assert_eq!(k1.len(), 64);
        assert_eq!(k1, k2);
        assert_ne!(k1, k3);

        let mut info_drv2 = info.clone();
        info_drv2.driver_info = "2.0".to_string();
        assert_ne!(k1, pipeline_cache_key_hex(&info_drv2, b"shader_v1"));

        let tmp_dir = std::env::temp_dir().join(format!(
            "dmrun-pipe-cache-test-{}-{}",
            std::process::id(),
            PIPELINE_CACHE_SAVE_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let path = pipeline_cache_file_path(&tmp_dir, &info, b"shader_v1");
        assert!(load_pipeline_cache_bytes(&path).is_none());

        write_pipeline_cache_atomic(&path, b"cached-pso-bytes").expect("atomic write succeeds");
        assert_eq!(
            load_pipeline_cache_bytes(&path).as_deref(),
            Some(b"cached-pso-bytes".as_slice())
        );

        // Overwriting replaces cleanly without leaving temp files behind.
        write_pipeline_cache_atomic(&path, b"updated-pso-bytes").expect("atomic overwrite succeeds");
        assert_eq!(
            load_pipeline_cache_bytes(&path).as_deref(),
            Some(b"updated-pso-bytes".as_slice())
        );
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn pipeline_cache_live_gpu_miss_save_and_hit_roundtrip() {
        let Ok(gpu) = GpuContext::initialize_headless() else {
            return;
        };
        if !gpu.device.features().contains(wgpu::Features::PIPELINE_CACHE) {
            return;
        }
        let adapter_info = gpu.adapter.get_info();
        let tmp_dir = std::env::temp_dir().join(format!(
            "dmrun-pipe-cache-live-{}-{}",
            std::process::id(),
            PIPELINE_CACHE_SAVE_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let cache_path = pipeline_cache_file_path(&tmp_dir, &adapter_info, b"trivial_vs_fs");

        // 1. Cold start -> miss, compile a minimal render pipeline, persist synchronously.
        let cold = DiskPipelineCache::open_for_device(
            &gpu.device,
            &adapter_info,
            Some(cache_path.clone()),
        )
        .expect("PIPELINE_CACHE enabled on device");
        assert!(!cold.was_hit());

        let shader = gpu.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("pipeline_cache_test_shader"),
            source: wgpu::ShaderSource::Wgsl(
                "@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> { return vec4<f32>(0.0, 0.0, 0.0, 1.0); }
                 @fragment fn fs() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }"
                    .into(),
            ),
        });
        let layout = gpu
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("pipeline_cache_test_layout"),
                bind_group_layouts: &[],
                push_constant_ranges: &[],
            });
        let _pipe1 = gpu
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("pipeline_cache_test_pipe_1"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: Some(cold.wgpu_cache()),
            });

        let wrote = cold.persist_sync().expect("persist_sync succeeds");
        if wrote {
            // 2. Warm start -> hit from disk!
            let warm = DiskPipelineCache::open_for_device(
                &gpu.device,
                &adapter_info,
                Some(cache_path.clone()),
            )
            .expect("warm pipeline cache opens");
            assert!(warm.was_hit());
            assert!(warm.loaded_bytes() > 0);

            let _pipe2 = gpu
                .device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("pipeline_cache_test_pipe_2"),
                    layout: Some(&layout),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some("vs"),
                        buffers: &[],
                        compilation_options: Default::default(),
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some("fs"),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: wgpu::TextureFormat::Rgba8Unorm,
                            blend: None,
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                        compilation_options: Default::default(),
                    }),
                    primitive: wgpu::PrimitiveState::default(),
                    depth_stencil: None,
                    multisample: wgpu::MultisampleState::default(),
                    multiview: None,
                    cache: Some(warm.wgpu_cache()),
                });
        }
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
