//! Compositor initialization and lazily constructed GPU pipelines.
use super::*;

impl WgpuCompositor {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        init_width: u32,
        init_height: u32,
    ) -> Self {
        Self::new_with_memory_tier_and_vram(
            device,
            queue,
            init_width,
            init_height,
            true,
            GpuMemoryTier::High,
            Some(crate::render::atlas::MEGA_ATLAS_ULTRA_VRAM_MB),
        )
    }

    pub fn new_for_gpu(
        gpu: &crate::render::pipeline::GpuContext,
        init_width: u32,
        init_height: u32,
    ) -> Self {
        Self::new_with_memory_tier_and_vram_inner(
            &gpu.device,
            &gpu.queue,
            init_width,
            init_height,
            gpu.supports_view_formats,
            gpu.info.memory_tier(),
            gpu.info.dedicated_vram_mb,
            default_passes_per_submit_for_backend(&gpu.info.backend),
            None,
        )
        .expect("uncancelled WgpuCompositor initialization must succeed")
    }

    pub fn new_with_capabilities(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        init_width: u32,
        init_height: u32,
        supports_view_formats: bool,
    ) -> Self {
        Self::new_with_memory_tier(
            device,
            queue,
            init_width,
            init_height,
            supports_view_formats,
            GpuMemoryTier::High,
        )
    }

    const BLEND_STATES: [wgpu::BlendState; 5] = [
        // 0: Normal premultiplied source-over
        wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
        },
        // 1: BLEND_ADD (matching WebGL2 gl.blendFuncSeparate(ONE, ONE, ONE, ONE))
        wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        },
        // 2: BLEND_SUBTRACT
        wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::ReverseSubtract,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        },
        // 3: BLEND_MULTIPLY (alpha-masked via DstColor + OneMinusSrcAlpha)
        wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Dst,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        },
        // 4: BLEND_INSET_OVERLAY (source-atop)
        wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::DstAlpha,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        },
    ];

    pub(super) fn create_post_pipeline(
        device: &wgpu::Device,
        post_layout: &wgpu::PipelineLayout,
        shader: &wgpu::ShaderModule,
        label: &str,
        entry: &str,
    ) -> wgpu::RenderPipeline {
        let disk_cache = crate::render::pipeline::pipeline_cache_for_device(device);
        let pipe = Self::create_post_pipeline_with_cache(
            device,
            post_layout,
            shader,
            label,
            entry,
            disk_cache.as_ref().map(|c| c.wgpu_cache()),
        );
        if let Some(c) = disk_cache.as_ref() {
            c.persist_async();
        }
        pipe
    }

    fn create_post_pipeline_with_cache(
        device: &wgpu::Device,
        post_layout: &wgpu::PipelineLayout,
        shader: &wgpu::ShaderModule,
        label: &str,
        entry: &str,
        pipeline_cache: Option<&wgpu::PipelineCache>,
    ) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(post_layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_quad"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some(entry),
                targets: &[Some(wgpu::ColorTargetState {
                    format: TARGET_FORMAT,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: pipeline_cache,
        })
    }

    pub(super) fn ensure_transformed_relay_pipeline(
        &mut self,
        device: &wgpu::Device,
        pipe_idx: usize,
    ) {
        if self.transformed_relay_pipelines[pipe_idx].is_some() {
            return;
        }
        let disk_cache = crate::render::pipeline::pipeline_cache_for_device(device);
        let blend = Self::BLEND_STATES[pipe_idx];
        self.transformed_relay_pipelines[pipe_idx] = Some(device.create_render_pipeline(
            &wgpu::RenderPipelineDescriptor {
                label: Some("transformed_relay_hw_composite_pipeline"),
                layout: Some(&self.post_layout),
                vertex: wgpu::VertexState {
                    module: &self.shader_module,
                    entry_point: Some("vs_quad"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.shader_module,
                    entry_point: Some("fs_transformed_relay"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: TARGET_FORMAT,
                        blend: Some(blend),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: disk_cache.as_ref().map(|c| c.wgpu_cache()),
            },
        ));
        if let Some(c) = disk_cache.as_ref() {
            c.persist_async();
        }
    }

    pub(super) fn ensure_plane_color_blend_pipeline(
        &mut self,
        device: &wgpu::Device,
        pipe_idx: usize,
    ) {
        let idx = pipe_idx.min(self.plane_color_blend_pipelines.len() - 1);
        if self.plane_color_blend_pipelines[idx].is_some() {
            return;
        }
        let disk_cache = crate::render::pipeline::pipeline_cache_for_device(device);
        let blend = Self::BLEND_STATES[idx];
        self.plane_color_blend_pipelines[idx] = Some(device.create_render_pipeline(
            &wgpu::RenderPipelineDescriptor {
                label: Some("plane_color_blend_pipeline"),
                layout: Some(&self.plane_color_layout),
                vertex: wgpu::VertexState {
                    module: &self.shader_module,
                    entry_point: Some("vs_quad"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.shader_module,
                    entry_point: Some("fs_plane_color"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: TARGET_FORMAT,
                        blend: Some(blend),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: disk_cache.as_ref().map(|c| c.wgpu_cache()),
            },
        ));
        if let Some(c) = disk_cache.as_ref() {
            c.persist_async();
        }
    }

    pub(super) fn ensure_color_filter_pipeline(&mut self, device: &wgpu::Device) {
        if self.color_filter_pipeline.is_some() {
            return;
        }
        let disk_cache = crate::render::pipeline::pipeline_cache_for_device(device);
        self.color_filter_pipeline = Some(device.create_render_pipeline(
            &wgpu::RenderPipelineDescriptor {
                label: Some("color_filter_pipeline"),
                layout: Some(&self.color_filter_layout),
                vertex: wgpu::VertexState {
                    module: &self.shader_module,
                    entry_point: Some("vs_quad"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.shader_module,
                    entry_point: Some("fs_color_filter"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: TARGET_FORMAT,
                        blend: Some(wgpu::BlendState::REPLACE),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: disk_cache.as_ref().map(|c| c.wgpu_cache()),
            },
        ));
        if let Some(c) = disk_cache.as_ref() {
            c.persist_async();
        }
    }

    pub(super) fn ensure_fog_vis_pipeline(&mut self, device: &wgpu::Device) {
        if self.fog_vis_pipeline.is_none() {
            self.fog_vis_pipeline = Some(Self::create_post_pipeline(
                device,
                &self.post_layout,
                &self.shader_module,
                "fog_vis_pipeline",
                "fs_fog_vis_mask",
            ));
        }
    }

    pub(super) fn ensure_fog_composite_pipeline(&mut self, device: &wgpu::Device) {
        if self.fog_composite_pipeline.is_none() {
            self.fog_composite_pipeline = Some(Self::create_post_pipeline(
                device,
                &self.post_layout,
                &self.shader_module,
                "fog_composite_pipeline",
                "fs_fog_composite",
            ));
        }
    }

    pub(super) fn ensure_present_pipeline(
        &mut self,
        device: &wgpu::Device,
        surface_format: wgpu::TextureFormat,
    ) {
        if self.present_pipelines.contains_key(&surface_format) {
            return;
        }
        let disk_cache = crate::render::pipeline::pipeline_cache_for_device(device);
        let pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("present_stage_pipeline"),
            layout: Some(&self.post_layout),
            vertex: wgpu::VertexState {
                module: &self.shader_module,
                entry_point: Some("vs_quad"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &self.shader_module,
                entry_point: Some("fs_present_stage"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: surface_format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: disk_cache.as_ref().map(|c| c.wgpu_cache()),
        });
        self.present_pipelines.insert(surface_format, pipe);
        if let Some(c) = disk_cache.as_ref() {
            c.persist_async();
        }
    }

    /// Pre-compile interactive Frame #1 presentation & plane-clear pipelines (used on the
    /// background `dmrun-compositor-init` thread so Frame #1 never stalls synchronously inside
    /// `present_to_surface_view()` or `ensure_clear_transparent_pipeline()`).
    pub fn prewarm_interactive_pipelines(
        &mut self,
        device: &wgpu::Device,
        surface_format: wgpu::TextureFormat,
    ) {
        self.ensure_present_pipeline(device, surface_format);
        self.ensure_clear_transparent_pipeline_entry(device);
        crate::render::pipeline::persist_pipeline_cache_for_device(device);
    }

    fn ensure_clear_transparent_pipeline_entry(&mut self, device: &wgpu::Device) {
        if self.world_pipelines.contains_key("fs_clear_transparent") {
            return;
        }
        let disk_cache = crate::render::pipeline::pipeline_cache_for_device(device);
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("dmrun_clear_transparent_layout"),
            bind_group_layouts: &[],
            push_constant_ranges: &[],
        });
        let pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("dmrun_clear_transparent_pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &self.shader_module,
                entry_point: Some("vs_quad"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &self.shader_module,
                entry_point: Some("fs_clear_transparent"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: TARGET_FORMAT,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: disk_cache.as_ref().map(|c| c.wgpu_cache()),
        });
        self.world_pipelines.insert("fs_clear_transparent", pipe);
        if let Some(c) = disk_cache.as_ref() {
            c.persist_async();
        }
    }

    pub(super) fn ensure_blur_pipeline(&mut self, device: &wgpu::Device) {
        if self.blur_pipeline.is_none() {
            self.blur_pipeline = Some(Self::create_post_pipeline(
                device,
                &self.post_layout,
                &self.shader_module,
                "blur_separable_pipeline",
                "fs_blur_separable",
            ));
        }
    }

    pub(super) fn ensure_drop_shadow_pipeline(&mut self, device: &wgpu::Device) {
        if self.drop_shadow_pipeline.is_none() {
            self.drop_shadow_pipeline = Some(Self::create_post_pipeline(
                device,
                &self.post_layout,
                &self.shader_module,
                "drop_shadow_pipeline",
                "fs_drop_shadow",
            ));
        }
    }

    pub(super) fn ensure_outline_pipeline(&mut self, device: &wgpu::Device) {
        if self.outline_pipeline.is_none() {
            self.outline_pipeline = Some(Self::create_post_pipeline(
                device,
                &self.post_layout,
                &self.shader_module,
                "outline_pipeline",
                "fs_outline",
            ));
        }
    }

    pub(super) fn ensure_bloom_extract_pipeline(&mut self, device: &wgpu::Device) {
        if self.bloom_extract_pipeline.is_none() {
            self.bloom_extract_pipeline = Some(Self::create_post_pipeline(
                device,
                &self.post_layout,
                &self.shader_module,
                "bloom_extract_pipeline",
                "fs_bloom_extract",
            ));
        }
    }

    pub(super) fn ensure_bloom_composite_pipeline(&mut self, device: &wgpu::Device) {
        if self.bloom_composite_pipeline.is_none() {
            self.bloom_composite_pipeline = Some(Self::create_post_pipeline(
                device,
                &self.post_layout,
                &self.shader_module,
                "bloom_composite_pipeline",
                "fs_bloom_composite",
            ));
        }
    }

    pub(super) fn ensure_displace_pipeline(&mut self, device: &wgpu::Device) {
        if self.displace_pipeline.is_none() {
            self.displace_pipeline = Some(Self::create_post_pipeline(
                device,
                &self.post_layout,
                &self.shader_module,
                "displace_pipeline",
                "fs_displace",
            ));
        }
    }

    pub(super) fn ensure_wave_pipeline(&mut self, device: &wgpu::Device) {
        if self.wave_pipeline.is_none() {
            self.wave_pipeline = Some(Self::create_post_pipeline(
                device,
                &self.post_layout,
                &self.shader_module,
                "wave_pipeline",
                "fs_wave",
            ));
        }
    }

    pub(super) fn ensure_ripple_pipeline(&mut self, device: &wgpu::Device) {
        if self.ripple_pipeline.is_none() {
            self.ripple_pipeline = Some(Self::create_post_pipeline(
                device,
                &self.post_layout,
                &self.shader_module,
                "ripple_pipeline",
                "fs_ripple",
            ));
        }
    }

    pub(super) fn ensure_rays_pipeline(&mut self, device: &wgpu::Device) {
        if self.rays_pipeline.is_none() {
            self.rays_pipeline = Some(Self::create_post_pipeline(
                device,
                &self.post_layout,
                &self.shader_module,
                "rays_pipeline",
                "fs_rays",
            ));
        }
    }

    pub(super) fn ensure_layer_filter_pipeline(&mut self, device: &wgpu::Device) {
        if self.layer_filter_pipeline.is_none() {
            self.layer_filter_pipeline = Some(Self::create_post_pipeline(
                device,
                &self.post_layout,
                &self.shader_module,
                "layer_filter_pipeline",
                "fs_layer_filter",
            ));
        }
    }

    pub(super) fn ensure_directional_blur_pipeline(&mut self, device: &wgpu::Device) {
        if self.directional_blur_pipeline.is_none() {
            self.directional_blur_pipeline = Some(Self::create_post_pipeline(
                device,
                &self.post_layout,
                &self.shader_module,
                "directional_blur_pipeline",
                "fs_directional_blur",
            ));
        }
    }

    pub fn new_with_budget(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        init_width: u32,
        init_height: u32,
        supports_view_formats: bool,
        is_constrained_gpu: bool,
    ) -> Self {
        let tier = if is_constrained_gpu {
            GpuMemoryTier::Low
        } else {
            GpuMemoryTier::High
        };
        Self::new_with_memory_tier(
            device,
            queue,
            init_width,
            init_height,
            supports_view_formats,
            tier,
        )
    }

    pub fn new_with_memory_tier(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        init_width: u32,
        init_height: u32,
        supports_view_formats: bool,
        memory_tier: GpuMemoryTier,
    ) -> Self {
        Self::new_with_memory_tier_and_vram(
            device,
            queue,
            init_width,
            init_height,
            supports_view_formats,
            memory_tier,
            None,
        )
    }

    pub fn new_with_memory_tier_and_vram(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        init_width: u32,
        init_height: u32,
        supports_view_formats: bool,
        memory_tier: GpuMemoryTier,
        dedicated_vram_mb: Option<u64>,
    ) -> Self {
        Self::new_with_memory_tier_and_vram_inner(
            device,
            queue,
            init_width,
            init_height,
            supports_view_formats,
            memory_tier,
            dedicated_vram_mb,
            default_passes_per_submit_for_platform(),
            None,
        )
        .expect("uncancelled WgpuCompositor initialization must succeed")
    }

    /// Background-thread constructor with cooperative cancellation (`cancel` / `device_lost`) and
    /// eager prewarming of `present_stage_pipeline` (`surface_format`), `fs_clear_transparent`,
    /// and (when `prewarm_fog` is enabled) the fog-of-war pipelines, keeping the Win32/winit UI
    /// message pump 100% unblocked during shader compilation.
    #[allow(clippy::too_many_arguments)]
    pub fn new_for_background_init(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        init_width: u32,
        init_height: u32,
        supports_view_formats: bool,
        memory_tier: GpuMemoryTier,
        dedicated_vram_mb: Option<u64>,
        surface_format: wgpu::TextureFormat,
        prewarm_fog: bool,
        cancel: &std::sync::atomic::AtomicBool,
        device_lost: &std::sync::atomic::AtomicBool,
    ) -> Option<Self> {
        let should_abort = || {
            cancel.load(std::sync::atomic::Ordering::Acquire)
                || device_lost.load(std::sync::atomic::Ordering::Acquire)
        };
        let mut comp = Self::new_with_memory_tier_and_vram_inner(
            device,
            queue,
            init_width,
            init_height,
            supports_view_formats,
            memory_tier,
            dedicated_vram_mb,
            default_passes_per_submit_for_platform(),
            Some((cancel, device_lost)),
        )?;
        if should_abort() {
            return None;
        }
        comp.ensure_present_pipeline(device, surface_format);
        if should_abort() {
            return None;
        }
        comp.ensure_clear_transparent_pipeline_entry(device);
        if should_abort() {
            return None;
        }
        // Prewarm src-over fused plane-color relay and 2-stage color-filter pipelines on the
        // background init thread so Windows DX12 (which lacks `PIPELINE_CACHE` and compiles HLSL
        // via FXC) never incurs a Frame #1 UI-thread shader-compile stutter.
        comp.ensure_plane_color_blend_pipeline(device, 0);
        if should_abort() {
            return None;
        }
        comp.ensure_color_filter_pipeline(device);
        if prewarm_fog {
            if should_abort() {
                return None;
            }
            comp.ensure_fog_vis_pipeline(device);
            if should_abort() {
                return None;
            }
            comp.ensure_fog_composite_pipeline(device);
        }
        if should_abort() {
            return None;
        }
        crate::render::pipeline::persist_pipeline_cache_for_device(device);
        Some(comp)
    }

    #[allow(clippy::too_many_arguments)]
    fn new_with_memory_tier_and_vram_inner(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        init_width: u32,
        init_height: u32,
        supports_view_formats: bool,
        memory_tier: GpuMemoryTier,
        dedicated_vram_mb: Option<u64>,
        passes_per_submit: usize,
        abort_flags: Option<(&std::sync::atomic::AtomicBool, &std::sync::atomic::AtomicBool)>,
    ) -> Option<Self> {
        let should_abort = || {
            abort_flags.is_some_and(|(cancel, lost)| {
                cancel.load(std::sync::atomic::Ordering::Acquire)
                    || lost.load(std::sync::atomic::Ordering::Acquire)
            })
        };
        if should_abort() {
            return None;
        }
        let is_constrained_gpu = memory_tier == GpuMemoryTier::Low;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("DMRun 3A Compositor WGSL"),
            source: wgpu::ShaderSource::Wgsl(SHADERS_WGSL.into()),
        });

        let atlas_scene_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("atlas_scene_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let atlas_tex_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mega_atlas_tex_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let post_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("post_pass_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<PostUniformRaw>() as u64,
                        ),
                    },
                    count: None,
                },
            ],
        });

        let plane_color_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("plane_color_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<
                            ColorFilterUniformRaw,
                        >() as u64),
                    },
                    count: None,
                },
            ],
        });

        let color_filter_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("color_filter_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<
                            ColorFilterPairUniformRaw,
                        >() as u64),
                    },
                    count: None,
                },
            ],
        });

        let atlas_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mega_atlas_pipeline_layout"),
            bind_group_layouts: &[&atlas_scene_bgl, &atlas_tex_bgl],
            push_constant_ranges: &[],
        });

        let blend_states = Self::BLEND_STATES;
        let disk_cache = crate::render::pipeline::pipeline_cache_for_device(device);
        let pipeline_cache = disk_cache.as_ref().map(|c| c.wgpu_cache());

        let mut atlas_pipelines_vec = Vec::with_capacity(blend_states.len());
        for blend in blend_states {
            if should_abort() {
                return None;
            }
            atlas_pipelines_vec.push(device.create_render_pipeline(
                &wgpu::RenderPipelineDescriptor {
                    label: Some("mega_atlas_sprite_pipeline"),
                    layout: Some(&atlas_layout),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some("vs_sprite_atlas"),
                        buffers: &[],
                        compilation_options: Default::default(),
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some("fs_sprite_atlas"),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: TARGET_FORMAT,
                            blend: Some(blend),
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                        compilation_options: Default::default(),
                    }),
                    primitive: wgpu::PrimitiveState {
                        topology: wgpu::PrimitiveTopology::TriangleList,
                        ..Default::default()
                    },
                    depth_stencil: None,
                    multisample: wgpu::MultisampleState::default(),
                    multiview: None,
                    cache: pipeline_cache,
                },
            ));
        }
        let atlas_pipelines: [wgpu::RenderPipeline; 5] = atlas_pipelines_vec.try_into().ok()?;

        let post_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("post_pipeline_layout"),
            bind_group_layouts: &[&post_bgl],
            push_constant_ranges: &[],
        });

        let mut plane_composite_vec = Vec::with_capacity(blend_states.len());
        for blend in blend_states {
            if should_abort() {
                return None;
            }
            plane_composite_vec.push(device.create_render_pipeline(
                &wgpu::RenderPipelineDescriptor {
                    label: Some("plane_hw_composite_pipeline"),
                    layout: Some(&post_layout),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some("vs_quad"),
                        buffers: &[],
                        compilation_options: Default::default(),
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some("fs_composite"),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: TARGET_FORMAT,
                            blend: Some(blend),
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                        compilation_options: Default::default(),
                    }),
                    primitive: wgpu::PrimitiveState {
                        topology: wgpu::PrimitiveTopology::TriangleStrip,
                        ..Default::default()
                    },
                    depth_stencil: None,
                    multisample: wgpu::MultisampleState::default(),
                    multiview: None,
                    cache: pipeline_cache,
                },
            ));
        }
        let plane_composite_pipelines: [wgpu::RenderPipeline; 5] =
            plane_composite_vec.try_into().ok()?;

        // Only eagerly compile the 13 core pipelines required on every standard frame
        // (5 atlas + 5 plane_composite + composite + alpha_mask + plane_color).
        // Fog-of-war (`fog_vis`, `fog_composite`) and the 18 filter / transformed-relay pipelines
        // compile lazily on first use, so players with `fog_of_war == false` pay 0 ms for FoW.
        if should_abort() {
            return None;
        }
        let composite_pipeline = Self::create_post_pipeline_with_cache(
            device,
            &post_layout,
            &shader,
            "composite_pipeline",
            "fs_composite",
            pipeline_cache,
        );
        if should_abort() {
            return None;
        }
        let alpha_mask_pipeline = Self::create_post_pipeline_with_cache(
            device,
            &post_layout,
            &shader,
            "alpha_mask_pipeline",
            "fs_alpha_mask",
            pipeline_cache,
        );

        let plane_color_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("plane_color_pipeline_layout"),
            bind_group_layouts: &[&plane_color_bgl],
            push_constant_ranges: &[],
        });
        if should_abort() {
            return None;
        }
        let plane_color_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("plane_color_pipeline"),
            layout: Some(&plane_color_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_quad"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_plane_color"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: TARGET_FORMAT,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: pipeline_cache,
        });
        if let Some(c) = disk_cache.as_ref() {
            c.persist_async();
        }

        let color_filter_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("color_filter_pipeline_layout"),
            bind_group_layouts: &[&color_filter_bgl],
            push_constant_ranges: &[],
        });

        let nearest_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("nearest_sampler"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let linear_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("linear_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let viewport_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("viewport_uniform"),
            contents: bytemuck::bytes_of(&ViewportUniformRaw {
                logical_size: [480.0, 480.0],
                camera_offset: [0.0, 0.0],
                aa_params: [0.0; 4],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let instance_buf = create_storage_buf(
            device,
            "mega_atlas_sprite_instances",
            INITIAL_INSTANCE_CAPACITY * std::mem::size_of::<SpriteInstanceCompact>(),
        );
        let color_matrix_buf = create_storage_buf(
            device,
            "mega_atlas_color_matrices",
            INITIAL_CM_CAPACITY * std::mem::size_of::<ColorMatrixGpu>(),
        );
        let atlas_scene_bg = create_atlas_scene_bg(
            device,
            &atlas_scene_bgl,
            &viewport_buf,
            &instance_buf,
            &color_matrix_buf,
        );

        let max_slots = Self::max_uniform_ring_slots(device);
        let post_capacity = INITIAL_POST_SLOTS.min(max_slots);
        let plane_color_capacity = INITIAL_PLANE_COLOR_SLOTS.min(max_slots);
        let post_buf_bytes = post_capacity * (UNIFORM_SLOT_STRIDE as usize);
        let plane_color_buf_bytes = plane_color_capacity * (UNIFORM_SLOT_STRIDE as usize);
        let post_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("post_uniform_ring"),
            size: post_buf_bytes as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let present_post_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("present_post_uniform"),
            size: UNIFORM_SLOT_STRIDE,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let plane_color_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("plane_color_uniform_ring"),
            size: plane_color_buf_bytes as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let atlas_max_layers = max_atlas_layers_for_tier_and_vram(
            memory_tier,
            dedicated_vram_mb,
            device.limits().max_texture_array_layers,
        );
        let use_incremental_atlas = memory_tier != GpuMemoryTier::High;
        let mega_atlas = GpuMegaAtlas::new_with_budget(
            device,
            queue,
            &atlas_tex_bgl,
            &nearest_sampler,
            &linear_sampler,
            MEGA_ATLAS_SIZE,
            atlas_max_layers,
            use_incremental_atlas,
        );
        let maptext = if memory_tier == GpuMemoryTier::Low {
            MaptextEngine::with_memory_budget(
                LOW_VRAM_MAPTEXT_GLYPH_ATLAS_SIZE,
                LOW_VRAM_MAPTEXT_CACHE_BYTES,
            )
        } else {
            MaptextEngine::with_memory_budget(
                DEFAULT_MAPTEXT_GLYPH_ATLAS_SIZE,
                DEFAULT_MAPTEXT_CACHE_BYTES,
            )
        };

        let max_output_dim = if is_constrained_gpu {
            IGPU_MAX_OUTPUT_DIM
        } else {
            DISCRETE_GPU_MAX_OUTPUT_DIM
        };
        let max_group_depth = if is_constrained_gpu {
            IGPU_MAX_GROUP_DEPTH
        } else {
            DISCRETE_GPU_MAX_GROUP_DEPTH
        };
        let w = init_width.clamp(64, max_output_dim);
        let h = init_height.clamp(64, max_output_dim);
        let output_target =
            create_offscreen_target(device, "dmrun_viewport_out", w, h, supports_view_formats);

        if should_abort() {
            return None;
        }
        Some(Self {
            shader_module: shader,
            atlas_pipelines,
            plane_composite_pipelines,
            transformed_relay_pipelines: [None, None, None, None, None],
            composite_pipeline,
            alpha_mask_pipeline,
            rays_pipeline: None,
            fog_vis_pipeline: None,
            fog_composite_pipeline: None,
            plane_color_pipeline,
            plane_color_blend_pipelines: std::array::from_fn(|_| None),
            color_filter_pipeline: None,
            blur_pipeline: None,
            drop_shadow_pipeline: None,
            outline_pipeline: None,
            bloom_extract_pipeline: None,
            bloom_composite_pipeline: None,
            displace_pipeline: None,
            wave_pipeline: None,
            ripple_pipeline: None,
            directional_blur_pipeline: None,
            layer_filter_pipeline: None,
            present_pipelines: HashMap::new(),
            atlas_scene_bgl,
            atlas_tex_bgl,
            post_bgl,
            plane_color_bgl,
            color_filter_bgl,
            post_layout,
            plane_color_layout,
            color_filter_layout,
            viewport_buf,
            instance_buf,
            instance_capacity: INITIAL_INSTANCE_CAPACITY,
            color_matrix_buf,
            cm_capacity: INITIAL_CM_CAPACITY,
            atlas_scene_bg,
            post_buf,
            post_capacity,
            present_post_buf,
            plane_color_buf,
            plane_color_capacity,
            post_staging: vec![0u8; post_buf_bytes],
            plane_color_staging: vec![0u8; plane_color_buf_bytes],
            frame_retired_buffers: Vec::new(),
            flushed_post_slots: 0,
            flushed_color_slots: 0,
            unsubmitted_passes: 0,
            submitted_passes: 0,
            passes_per_submit,
            nearest_sampler,
            linear_sampler,
            cached_post_bgs: BoundedFrameCache::new(MAX_CACHED_POST_BGS),
            cached_post_linear_bgs: BoundedFrameCache::new(MAX_CACHED_POST_LINEAR_BGS),
            cached_present_bgs: [None, None, None, None],
            cached_plane_color_bgs: BoundedFrameCache::new(MAX_CACHED_PLANE_COLOR_BGS),
            cached_color_filter_bgs: BoundedFrameCache::new(MAX_CACHED_COLOR_FILTER_BGS),
            filter_icon_textures: Vec::new(),
            filter_icon_map: HashMap::new(),
            cpu_filter_masks: HashMap::new(),
            displaced_sprite_cache: HashMap::new(),
            last_transient_sig: (0, 0, 0),
            mega_atlas,
            transient_pool: TransientTexturePool::new(),
            plane_targets: Vec::new(),
            plane_targets_shrink_countdown: 0,
            world_pipelines: HashMap::new(),
            filter_half_targets: None,
            particles: None,
            sprite_particles: SpriteParticleManager::new(),
            fallback_particle_dot_uploaded: false,
            maptext,
            dmi_timelines: DmiTimelineTracker::new(),
            animate_dust: false,
            reuse_static_gi: false,
            rc_grid: Default::default(),
            radiance_cascades: None,
            output_target,
            supports_view_formats,
            memory_tier,
            is_constrained_gpu,
            max_output_dim,
            max_group_depth,
            stage_viewport: None,
            viewport_config: ViewportConfig::default(),
            last_logical_size: [480.0, 480.0],
            last_egui_filter: None,
            fog_tex: None,
            fog_polar_tex: None,
            fog_polar_buf: Box::new([255u8; crate::scene::FOG_POLAR_BINS * 4]),
            fog_polar_cache_key: None,
            fog_vis_target: None,
            fog_vis_cache_key: None,
            fog_uploaded_rev: 0,
            fog_data_rev: 0,
            frame_id: 0,
            anim: AnimationState::new(),
            scratch_instances: Vec::with_capacity(4096),
            scratch_instance_gens: Vec::with_capacity(4096),
            scratch_cms: Vec::with_capacity(128),
            scratch_blend_runs: Vec::with_capacity(32),
            scratch_hud_blend_runs: Vec::with_capacity(16),
            scratch_plane_items: HashMap::with_capacity(64),
            scratch_planes_seen: HashSet::with_capacity(64),
            scratch_plane_has_world: HashSet::with_capacity(32),
            scratch_plane_has_screen: HashSet::with_capacity(32),
            scratch_dynamic_ops: Vec::with_capacity(64),
            scratch_dynamic_maptext: Vec::with_capacity(16),
            scratch_dynamic_keys: Vec::with_capacity(64),
            grouped_mt: Default::default(),
            grouped_pt: Default::default(),
            ungrouped_extras: Default::default(),
            group_stack: Default::default(),
            scratch_ready_maptext: Vec::with_capacity(32),
            scratch_ready_particles: Vec::with_capacity(128),
            mp_scratch: MultiPlaneScratch::default(),
            incoming_view_rev: 0,
            cached_view_rev: 0,
            cached_flick_rev: u64::MAX,
            pending_edge_screen_icons: Vec::new(),
            cached_fog_setting: true,
            cached_sight_flags: 0,
            cached_view_pipeline: true,
            map_format: None,
            cached_side_map: false,
            cached_static_ops: Vec::new(),
            static_atom_cache: StaticAtomCache::new(),
            cached_static_maptext: Vec::new(),
            cached_particle_anchors: Vec::new(),
            cached_dynamic_atoms: Vec::new(),
            has_game_plate: false,
            cached_base_plane_masters: HashMap::new(),
            cached_anim_plane_masters: Vec::new(),
            cached_plane_masters: HashMap::new(),
            cached_plane_specs: Vec::new(),
            cached_plane_specs_dirty: true,
            cached_fog_grid: None,
            cached_has_view_particles: false,
            cached_has_static_relays: false,
            cached_has_static_groups_or_targets: false,
            prepared_static_dirty: true,
            prepared_static_ops: Vec::new(),
            unresolved_static_indices: Vec::new(),
            prepared_dmi_anim_indices: Vec::new(),
            prepared_used_layers: Vec::new(),
            prepared_active_icons: Vec::new(),
            unresolved_frame_icons: Vec::new(),
            last_frame_used_layers_mask: 0,
            resolved_sheets: Vec::new(),
            next_sheet_serial: 1,
            free_sheet_slots: Vec::new(),
            icon_to_sheet: HashMap::with_capacity(512),
            baked_cell_cache: HashMap::with_capacity(512),
            scratch_static_keys: Vec::with_capacity(2048),
            scratch_op_sheets: Vec::with_capacity(2048),
            scratch_checked_sheets: Vec::with_capacity(512),
            scratch_need_resolve_ops: Vec::with_capacity(64),
            last_assets_rev: 0,
            last_assets_invalidation_gen: 0,
            last_atlas_evictions: 0,
            cached_departing_key: None,
            cached_departing_assets_rev: 0,
            cached_static_departing_ops: Vec::new(),
            cached_static_departing_keys: Vec::new(),
            cached_static_departing_maptext: Vec::new(),
            cached_dynamic_departing_atoms: Vec::new(),
            cached_graph_key: None,
            cached_compiled_graph: None,
            last_frame_sig: None,
            last_dmi_frame_hash: 0,
            last_dynamic_anim_hash: None,
            async_readback: None,
            gtk_target: None,
            egui_texture_id: None,
            telemetry: RenderTelemetry::default(),
        })
    }
}
