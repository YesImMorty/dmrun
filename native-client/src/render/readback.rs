use super::*;
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
/// Number of persistent staging slots in the non-blocking GPU->CPU readback ring
/// used by the Linux GTK+WebKitGTK overlay presenter. Three slots allow true CPU/GPU
/// pipelining (one copying on GPU, one mapping/presenting, one ready to accept next frame)
/// while bounding in-flight lag to <= 2 frames on slow integrated GPUs.
const ASYNC_READBACK_SLOTS: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum AsyncReadbackSlotState {
    Idle,
    Queued,
    Pending,
}

struct AsyncReadbackSlot {
    buffer: wgpu::Buffer,
    width: u32,
    height: u32,
    padded_bpr: u32,
    state: AsyncReadbackSlotState,
    ready: Arc<AtomicBool>,
    failed: Arc<AtomicBool>,
    seq: u64,
}

pub(super) struct AsyncReadbackRing {
    slots: Vec<AsyncReadbackSlot>,
    next_seq: u64,
    last_delivered_seq: u64,
}

impl AsyncReadbackRing {
    fn new() -> Self {
        Self {
            slots: Vec::with_capacity(ASYNC_READBACK_SLOTS),
            next_seq: 0,
            last_delivered_seq: 0,
        }
    }

    fn has_idle_slot(&self) -> bool {
        self.slots.len() < ASYNC_READBACK_SLOTS
            || self
                .slots
                .iter()
                .any(|s| s.state == AsyncReadbackSlotState::Idle)
    }

    fn has_pending(&self) -> bool {
        self.slots
            .iter()
            .any(|s| s.state == AsyncReadbackSlotState::Pending)
    }

    fn acquire_idle_slot(&mut self, device: &wgpu::Device, w: u32, h: u32) -> Option<usize> {
        let unpadded_bpr = w.saturating_mul(4);
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bpr = unpadded_bpr.div_ceil(align) * align;
        let buf_size = u64::from(padded_bpr) * u64::from(h);

        if let Some(idx) = self
            .slots
            .iter()
            .position(|s| s.state == AsyncReadbackSlotState::Idle)
        {
            let slot = &mut self.slots[idx];
            if slot.width != w || slot.height != h || slot.padded_bpr != padded_bpr {
                slot.buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("dmrun_async_readback_staging"),
                    size: buf_size.max(256),
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                });
                slot.width = w;
                slot.height = h;
                slot.padded_bpr = padded_bpr;
            }
            return Some(idx);
        }

        if self.slots.len() < ASYNC_READBACK_SLOTS {
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("dmrun_async_readback_staging"),
                size: buf_size.max(256),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            self.slots.push(AsyncReadbackSlot {
                buffer,
                width: w,
                height: h,
                padded_bpr,
                state: AsyncReadbackSlotState::Idle,
                ready: Arc::new(AtomicBool::new(false)),
                failed: Arc::new(AtomicBool::new(false)),
                seq: 0,
            });
            return Some(self.slots.len() - 1);
        }

        None
    }
}

impl WgpuCompositor {
    /// Read back the current GPU-rendered offscreen viewport texture into tightly-packed RGBA8 bytes.
    pub fn readback_output_rgba(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<(u32, u32, Vec<u8>), String> {
        let w = self.output_target.width;
        let h = self.output_target.height;
        let unpadded_bpr = w * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bpr = unpadded_bpr.div_ceil(align) * align;
        let buf_size = u64::from(padded_bpr) * u64::from(h);

        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("dmrun_screenshot_staging"),
            size: buf_size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("dmrun_screenshot_copy"),
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.output_target.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bpr),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(Some(encoder.finish()));

        let slice = staging.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        device.poll(wgpu::Maintain::Wait);
        rx.recv()
            .map_err(|e| format!("screenshot channel closed: {e}"))?
            .map_err(|e| format!("screenshot map_async failed: {e:?}"))?;

        let mapped = slice.get_mapped_range();
        let mut pixels = vec![0u8; (unpadded_bpr * h) as usize];
        for row in 0..h as usize {
            let src_start = row * padded_bpr as usize;
            let dst_start = row * unpadded_bpr as usize;
            pixels[dst_start..dst_start + unpadded_bpr as usize]
                .copy_from_slice(&mapped[src_start..src_start + unpadded_bpr as usize]);
        }
        drop(mapped);
        staging.unmap();
        Ok((w, h, pixels))
    }

    /// Returns `true` if the non-blocking async readback ring has capacity for another frame.
    /// When `false`, all staging slots are in flight on the GPU (automatic backpressure).
    pub fn has_idle_readback_slot(&self) -> bool {
        self.async_readback
            .as_ref()
            .is_none_or(AsyncReadbackRing::has_idle_slot)
    }

    /// Returns `true` when at least one async GPU->CPU readback copy is still in flight.
    pub fn has_pending_readback(&self) -> bool {
        self.async_readback
            .as_ref()
            .is_some_and(AsyncReadbackRing::has_pending)
    }

    /// Final presentation pass for GTK. The compositor retains its RGBA scene
    /// targets for BYOND filters and screenshots. Only the Cairo surface uses BGRA.
    #[cfg(all(target_os = "linux", feature = "webview"))]
    pub fn present_gtk(
        &mut self,
        gpu: &crate::render::GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        settings: &RenderSettings,
        size: [u32; 2],
        bgra: bool,
    ) {
        let format = if bgra {
            wgpu::TextureFormat::Bgra8Unorm
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        };
        let [width, height] = size.map(|v| v.clamp(1, self.max_output_dim()));
        if self
            .gtk_target
            .as_ref()
            .is_none_or(|(t, _)| t.width() != width || t.height() != height || t.format() != format)
        {
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("GTK presentation"),
                format,
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                dimension: wgpu::TextureDimension::D2,
                mip_level_count: 1,
                sample_count: 1,
                view_formats: &[],
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            });
            let view = texture.create_view(&Default::default());
            self.gtk_target = Some((texture, view));
        }
        let view = self.gtk_target.as_ref().unwrap().1.clone();
        self.present_to_surface_view(
            &gpu.device,
            &gpu.queue,
            encoder,
            &view,
            format,
            [width, height],
            wgpu::Color::BLACK,
            settings,
        );
    }

    /// Encode a `copy_texture_to_buffer` of `output_target` onto an existing render
    /// `CommandEncoder` using a persistent staging buffer from the async ring.
    /// Call `begin_async_readback_map(slot)` immediately after `queue.submit(...)`.
    pub fn encode_async_readback(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
    ) -> Option<usize> {
        let source = self
            .gtk_target
            .as_ref()
            .map_or(&self.output_target.texture, |(texture, _)| texture);
        let (w, h) = (source.width(), source.height());
        if w == 0 || h == 0 {
            return None;
        }
        let ring = self
            .async_readback
            .get_or_insert_with(AsyncReadbackRing::new);
        let idx = ring.acquire_idle_slot(device, w, h)?;
        ring.next_seq = ring.next_seq.wrapping_add(1).max(1);
        let seq = ring.next_seq;
        let slot = &mut ring.slots[idx];
        slot.seq = seq;
        slot.ready.store(false, AtomicOrdering::Release);
        slot.failed.store(false, AtomicOrdering::Release);
        slot.state = AsyncReadbackSlotState::Queued;

        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: source,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &slot.buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(slot.padded_bpr),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        Some(idx)
    }

    /// Initiate non-blocking `map_async(Read)` for a slot returned by `encode_async_readback`
    /// right after submitting the command encoder to `queue`.
    pub fn begin_async_readback_map(&mut self, slot_idx: usize) {
        let Some(ring) = self.async_readback.as_mut() else {
            return;
        };
        let Some(slot) = ring.slots.get_mut(slot_idx) else {
            return;
        };
        if slot.state != AsyncReadbackSlotState::Queued {
            return;
        }
        slot.state = AsyncReadbackSlotState::Pending;
        let ready = Arc::clone(&slot.ready);
        let failed = Arc::clone(&slot.failed);
        slot.buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |res| {
                if res.is_err() {
                    failed.store(true, AtomicOrdering::Release);
                }
                ready.store(true, AtomicOrdering::Release);
            });
    }

    /// Non-blocking poll for completed async readback frames. Invokes `on_frame` at most once
    /// with the newest completed `(width, height, padded_bpr, rgba_bytes)` slice directly from
    /// mapped staging memory (zero intermediate `Vec` allocation), unmapping and recycling all
    /// completed slots.
    pub fn poll_async_readback_with<F>(&mut self, device: &wgpu::Device, mut on_frame: F) -> bool
    where
        F: FnMut(u32, u32, u32, &[u8]),
    {
        let Some(ring) = self.async_readback.as_mut() else {
            return false;
        };
        if !ring.has_pending() {
            return false;
        }
        device.poll(wgpu::Maintain::Poll);

        let mut newest_idx: Option<usize> = None;
        let mut newest_seq: u64 = ring.last_delivered_seq;
        for (i, slot) in ring.slots.iter().enumerate() {
            if slot.state == AsyncReadbackSlotState::Pending
                && slot.ready.load(AtomicOrdering::Acquire)
                && !slot.failed.load(AtomicOrdering::Acquire)
                && slot.seq > newest_seq
            {
                newest_seq = slot.seq;
                newest_idx = Some(i);
            }
        }

        let mut delivered = false;
        for (i, slot) in ring.slots.iter_mut().enumerate() {
            if slot.state != AsyncReadbackSlotState::Pending
                || !slot.ready.load(AtomicOrdering::Acquire)
            {
                continue;
            }
            let ok = !slot.failed.load(AtomicOrdering::Acquire);
            if ok {
                // A mapping that became ready after the selection pass belongs
                // to the next poll. Never recycle an undelivered newer frame.
                if slot.seq > newest_seq {
                    continue;
                }
                if newest_idx == Some(i) {
                    let mapped = slot.buffer.slice(..).get_mapped_range();
                    on_frame(slot.width, slot.height, slot.padded_bpr, &mapped);
                    drop(mapped);
                    ring.last_delivered_seq = slot.seq;
                    delivered = true;
                }
                slot.buffer.unmap();
            }
            slot.ready.store(false, AtomicOrdering::Release);
            slot.failed.store(false, AtomicOrdering::Release);
            slot.state = AsyncReadbackSlotState::Idle;
        }
        delivered
    }

    /// Capture the current GPU-rendered offscreen viewport texture directly to a PNG file.
    pub fn capture_output_png(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        path: &Path,
    ) -> Result<(u32, u32), String> {
        let (w, h, pixels) = self.readback_output_rgba(device, queue)?;
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create screenshot directory: {e}"))?;
        }
        let img = image::RgbaImage::from_raw(w, h, pixels)
            .ok_or_else(|| "failed to construct RgbaImage from GPU readback".to_string())?;
        img.save_with_format(path, image::ImageFormat::Png)
            .map_err(|e| format!("failed to save screenshot PNG {}: {e}", path.display()))?;
        Ok((w, h))
    }
}
