use crate::protocol::DecodedView;
use crate::scene::{CameraFollow, TILE_LOGICAL};
use bytemuck::{Pod, Zeroable};
use serde_json::Value;

/// Maximum simultaneously GPU-simulated particle slots.
pub const MAX_GPU_PARTICLES: u32 = 16_384;
/// Maximum active particle emitters processed per frame.
pub const MAX_GPU_EMITTERS: u32 = 128;
/// Compute shader workgroup size (`@workgroup_size(64)`).
pub const PARTICLE_WORKGROUP_SIZE: u32 = 64;

/// Uniform parameters for `cs_simulate_particles` and `vs_particle`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct ParticleSimUniform {
    pub dt: f32,
    pub time: f32,
    pub emitter_count: u32,
    pub active_particles: u32,
    pub logical_size: [f32; 2],
    pub camera_offset: [f32; 2],
    pub frame_seed: u32,
    pub _pad: [u32; 3],
}

/// Per-emitter GPU descriptor uploaded once per frame into a read-only storage buffer (144 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct GpuParticleEmitter {
    /// `[world_x, world_y, spawn_radius_x, spawn_radius_y]` in logical pixels.
    pub origin_radius: [f32; 4],
    /// `[vel_x, vel_y, spread_x, spread_y]` in logical px/sec.
    pub vel_spread: [f32; 4],
    /// `[accel_x, accel_y, drag, spin_rad_per_sec]`.
    pub accel_drag_spin: [f32; 4],
    /// `[lifespan_sec, base_size_px, grow_px_per_sec, spawn_rate_per_sec]`.
    pub life_size_grow_rate: [f32; 4],
    /// Owner 2×2 affine transform `[a, b, d, e]` propagated onto spawned positions & velocities.
    pub owner_transform: [f32; 4],
    /// 3-stop RGBA color ramp evaluated over normalized lifetime `[0.0 -> 0.5 -> 1.0]`.
    pub color_start: [f32; 4],
    pub color_mid: [f32; 4],
    pub color_end: [f32; 4],
    /// `[slot_start, slot_count, active_flag, seed]`.
    pub slot_range: [u32; 4],
}

const _: () = assert!(std::mem::size_of::<GpuParticleEmitter>() == 144);

/// Per-particle state stored in GPU storage buffer (64 bytes, 16-byte aligned).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct GpuParticle {
    /// `[pos_x, pos_y, vel_x, vel_y]` in logical viewport pixels.
    pub pos_vel: [f32; 4],
    /// `[age_sec, lifespan_sec, rotation_rad, spin_rad_per_sec]`.
    pub age_life_rot_spin: [f32; 4],
    /// `[size_px, grow_px_per_sec, drag, emitter_index_f32]`.
    pub size_grow_drag_em: [f32; 4],
    /// Evaluated premultiplied-ready RGBA color.
    pub color: [f32; 4],
}

const _: () = assert!(std::mem::size_of::<GpuParticle>() == 64);

/// CPU-side particle emitter configuration extracted from BYOND `app.particles` or synthetic scenes.
#[derive(Debug, Clone)]
pub struct ParticleEmitterDesc {
    pub world_pos: [f32; 2],
    pub spawn_radius: [f32; 2],
    pub velocity: [f32; 2],
    pub velocity_spread: [f32; 2],
    pub acceleration: [f32; 2],
    pub drag: f32,
    pub spin: f32,
    pub lifespan_s: f32,
    pub size_px: f32,
    pub grow_px_s: f32,
    pub spawn_rate: f32,
    pub max_count: u32,
    pub owner_transform: [f32; 4],
    pub color_start: [f32; 4],
    pub color_mid: [f32; 4],
    pub color_end: [f32; 4],
    pub seed: u32,
}

impl Default for ParticleEmitterDesc {
    fn default() -> Self {
        Self {
            world_pos: [0.0, 0.0],
            spawn_radius: [6.0, 6.0],
            velocity: [0.0, 28.0],
            velocity_spread: [18.0, 14.0],
            acceleration: [0.0, 12.0],
            drag: 0.35,
            spin: 2.2,
            lifespan_s: 1.6,
            size_px: 7.0,
            grow_px_s: -1.5,
            spawn_rate: 90.0,
            max_count: 128,
            owner_transform: [1.0, 0.0, 0.0, 1.0],
            color_start: [1.0, 0.85, 0.45, 0.95],
            color_mid: [0.95, 0.42, 0.18, 0.78],
            color_end: [0.35, 0.18, 0.55, 0.0],
            seed: 1,
        }
    }
}

/// Pack CPU emitter descriptors into contiguous GPU storage slots capped at `max_particles`.
pub fn pack_gpu_emitters(
    descs: &[ParticleEmitterDesc],
    max_particles: u32,
) -> (Vec<GpuParticleEmitter>, u32) {
    let cap = max_particles.min(MAX_GPU_PARTICLES);
    let mut out = Vec::with_capacity(descs.len().min(MAX_GPU_EMITTERS as usize));
    let mut cursor = 0u32;

    for desc in descs.iter().take(MAX_GPU_EMITTERS as usize) {
        if cursor >= cap {
            break;
        }
        let count = desc.max_count.max(1).min(cap - cursor);
        out.push(GpuParticleEmitter {
            origin_radius: [
                desc.world_pos[0],
                desc.world_pos[1],
                desc.spawn_radius[0].max(0.5),
                desc.spawn_radius[1].max(0.5),
            ],
            vel_spread: [
                desc.velocity[0],
                desc.velocity[1],
                desc.velocity_spread[0].max(0.5),
                desc.velocity_spread[1].max(0.5),
            ],
            accel_drag_spin: [
                desc.acceleration[0],
                desc.acceleration[1],
                desc.drag.clamp(0.0, 8.0),
                desc.spin,
            ],
            life_size_grow_rate: [
                desc.lifespan_s.clamp(0.1, 20.0),
                desc.size_px.clamp(1.0, 64.0),
                desc.grow_px_s,
                desc.spawn_rate.max(1.0),
            ],
            owner_transform: desc.owner_transform,
            color_start: desc.color_start,
            color_mid: desc.color_mid,
            color_end: desc.color_end,
            slot_range: [cursor, count, 1, desc.seed.max(1)],
        });
        cursor += count;
    }

    (out, cursor)
}

/// Extract active particle emitters from live DMRun `DecodedView` atoms carrying `app.particles`.
pub fn extract_emitters_from_view(
    view: &DecodedView,
    camera: &CameraFollow,
    now_ms: f64,
) -> Vec<ParticleEmitterDesc> {
    let mut emitters = Vec::new();
    let tile = TILE_LOGICAL.get();
    let cam = camera.camera_offset(now_ms);

    for atom in &view.atoms {
        let Some(spec) = atom.app.particles.as_ref() else {
            continue;
        };
        let [gx, gy] = camera.atom_offset(atom.id, now_ms);
        let base_x = ((atom.x - (camera.cx - camera.rx)) as f32 + 0.5) * tile
            + atom.app.x.unwrap_or(0.0)
            + gx
            - cam.x.get();
        let base_y = ((atom.y - (camera.cy - camera.ry)) as f32 + 0.5) * tile
            + atom.app.y.unwrap_or(0.0)
            + gy
            - cam.y.get();

        let owner_tr = atom
            .app
            .tr
            .map_or([1.0, 0.0, 0.0, 1.0], |t| [t[0], t[1], t[3], t[4]]);

        let count = spec
            .get("count")
            .and_then(Value::as_u64)
            .unwrap_or(96)
            .clamp(8, 2048) as u32;
        let spawning = spec
            .get("spawning")
            .and_then(Value::as_f64)
            .unwrap_or(10.0) as f32;
        // BYOND lifespan is in deciseconds; convert to seconds.
        let lifespan_s = (json_num(spec.get("lifespan"), 16.0) * 0.1).clamp(0.25, 12.0);
        let vel = json_vec2(spec.get("velocity"), [0.0, 2.5]);
        let grav = json_vec2(spec.get("gravity"), [0.0, 0.4]);
        let friction = json_num(spec.get("friction"), 0.08).clamp(0.0, 0.95);
        let spin_deg = json_num(spec.get("spin"), 18.0);
        let scale = json_vec2(spec.get("scale"), [1.0, 1.0]);
        let grow = json_vec2(spec.get("grow"), [-0.04, -0.04]);

        let (c0, c1, c2) = parse_particle_ramp(spec);

        emitters.push(ParticleEmitterDesc {
            world_pos: [base_x, base_y],
            spawn_radius: [8.0, 8.0],
            velocity: [vel[0] * 10.0, vel[1] * 10.0],
            velocity_spread: [16.0, 16.0],
            acceleration: [grav[0] * 10.0, grav[1] * 10.0],
            drag: friction * 4.0,
            spin: spin_deg.to_radians() * 10.0,
            lifespan_s,
            size_px: (scale[0].abs().max(scale[1].abs()) * 6.0).clamp(2.0, 24.0),
            grow_px_s: grow[0] * 12.0,
            spawn_rate: (spawning * 10.0).max(10.0),
            max_count: count,
            owner_transform: owner_tr,
            color_start: c0,
            color_mid: c1,
            color_end: c2,
            seed: (atom.id as u32).wrapping_mul(2654435761) ^ 0x9E37_79B9,
        });
    }
    emitters
}

fn json_num(val: Option<&Value>, fallback: f32) -> f32 {
    let Some(v) = val else {
        return fallback;
    };
    if let Some(n) = v.as_f64() {
        return n as f32;
    }
    if let Some(obj) = v.as_object() {
        // Handle BYOND generator objects `{ "gen": "...", "a": ..., "b": ... }`
        let a = obj.get("a").and_then(Value::as_f64);
        let b = obj.get("b").and_then(Value::as_f64);
        if let (Some(a), Some(b)) = (a, b) {
            return ((a + b) * 0.5) as f32;
        }
        if let Some(a) = a {
            return a as f32;
        }
    }
    fallback
}

fn json_vec2(val: Option<&Value>, fallback: [f32; 2]) -> [f32; 2] {
    let Some(v) = val else {
        return fallback;
    };
    if let Some(n) = v.as_f64() {
        return [n as f32, n as f32];
    }
    if let Some(arr) = v.as_array() {
        let x = arr.first().and_then(Value::as_f64).map_or(fallback[0], |f| f as f32);
        let y = arr.get(1).and_then(Value::as_f64).map_or(fallback[1], |f| f as f32);
        return [x, y];
    }
    fallback
}

fn parse_hex_rgba(s: &str) -> Option<[f32; 4]> {
    let hex = s.trim().strip_prefix('#')?;
    if hex.len() == 6 {
        let r = u8::from_str_radix(&hex[0..2], 16).ok()? as f32 / 255.0;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()? as f32 / 255.0;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()? as f32 / 255.0;
        return Some([r, g, b, 0.92]);
    }
    if hex.len() == 8 {
        let r = u8::from_str_radix(&hex[0..2], 16).ok()? as f32 / 255.0;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()? as f32 / 255.0;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()? as f32 / 255.0;
        let a = u8::from_str_radix(&hex[6..8], 16).ok()? as f32 / 255.0;
        return Some([r, g, b, a]);
    }
    None
}

fn parse_particle_ramp(spec: &Value) -> ([f32; 4], [f32; 4], [f32; 4]) {
    if let Some(grad) = spec.get("gradient") {
        let stops = grad
            .as_array()
            .or_else(|| grad.get("stops").and_then(Value::as_array));
        if let Some(arr) = stops {
            let cols: Vec<[f32; 4]> = arr
                .iter()
                .filter_map(|v| v.as_str().and_then(parse_hex_rgba))
                .collect();
            if cols.len() >= 3 {
                return (cols[0], cols[cols.len() / 2], *cols.last().unwrap());
            } else if cols.len() == 2 {
                let mid = [
                    (cols[0][0] + cols[1][0]) * 0.5,
                    (cols[0][1] + cols[1][1]) * 0.5,
                    (cols[0][2] + cols[1][2]) * 0.5,
                    (cols[0][3] + cols[1][3]) * 0.5,
                ];
                return (cols[0], mid, cols[1]);
            }
        }
    }
    if let Some(col_str) = spec.get("color").and_then(Value::as_str) {
        if let Some(c) = parse_hex_rgba(col_str) {
            return (c, [c[0] * 0.85, c[1] * 0.85, c[2] * 0.85, c[3] * 0.7], [c[0] * 0.4, c[1] * 0.4, c[2] * 0.4, 0.0]);
        }
    }
    (
        [1.0, 0.88, 0.52, 0.95],
        [0.45, 0.78, 1.0, 0.75],
        [0.52, 0.35, 0.95, 0.0],
    )
}

/// GPU Compute Particle Simulator + 1-Draw-Call Instanced Particle Renderer.
pub struct GpuParticleSystem {
    compute_pipeline: wgpu::ComputePipeline,
    render_pipeline: wgpu::RenderPipeline,
    sim_uniform_buf: wgpu::Buffer,
    emitters_buf: wgpu::Buffer,
    _particles_buf: wgpu::Buffer,
    compute_bg: wgpu::BindGroup,
    render_bg: wgpu::BindGroup,
    frame_counter: u32,
    active_particles: u32,
    emitter_count: u32,
}

impl GpuParticleSystem {
    pub fn new(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        target_format: wgpu::TextureFormat,
    ) -> Self {
        let compute_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("gpu_particle_compute_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let render_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("gpu_particle_render_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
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
            ],
        });

        let compute_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("gpu_particle_compute_layout"),
            bind_group_layouts: &[&compute_bgl],
            push_constant_ranges: &[],
        });

        let compute_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("gpu_particle_compute_pipeline"),
            layout: Some(&compute_layout),
            module: shader,
            entry_point: Some("cs_simulate_particles"),
            compilation_options: Default::default(),
            cache: None,
        });

        let render_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("gpu_particle_render_layout"),
            bind_group_layouts: &[&render_bgl],
            push_constant_ranges: &[],
        });

        let premul_blend = wgpu::BlendState {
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
        };

        let render_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("gpu_particle_render_pipeline"),
            layout: Some(&render_layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_particle"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fs_particle"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(premul_blend),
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
            cache: None,
        });

        let sim_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gpu_particle_sim_uniform"),
            size: std::mem::size_of::<ParticleSimUniform>() as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let emitters_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gpu_particle_emitters"),
            size: (std::mem::size_of::<GpuParticleEmitter>() * MAX_GPU_EMITTERS as usize)
                as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let particles_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gpu_particles_storage"),
            size: (std::mem::size_of::<GpuParticle>() * MAX_GPU_PARTICLES as usize)
                as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let compute_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("gpu_particle_compute_bg"),
            layout: &compute_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: sim_uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: emitters_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: particles_buf.as_entire_binding(),
                },
            ],
        });

        let render_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("gpu_particle_render_bg"),
            layout: &render_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: sim_uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: particles_buf.as_entire_binding(),
                },
            ],
        });

        Self {
            compute_pipeline,
            render_pipeline,
            sim_uniform_buf,
            emitters_buf,
            _particles_buf: particles_buf,
            compute_bg,
            render_bg,
            frame_counter: 0,
            active_particles: 0,
            emitter_count: 0,
        }
    }

    pub fn active_particles(&self) -> u32 {
        self.active_particles
    }

    pub fn emitter_count(&self) -> u32 {
        self.emitter_count
    }

    /// Upload current emitters and dispatch the `@compute @workgroup_size(64)` simulation pass.
    #[allow(clippy::too_many_arguments)]
    pub fn simulate(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        emitters: &[ParticleEmitterDesc],
        logical_size: [f32; 2],
        camera_offset: [f32; 2],
        dt: f32,
        time_s: f32,
    ) -> u32 {
        let (gpu_emitters, active_slots) = pack_gpu_emitters(emitters, MAX_GPU_PARTICLES);
        self.emitter_count = gpu_emitters.len() as u32;
        self.active_particles = active_slots;

        if active_slots == 0 || gpu_emitters.is_empty() {
            return 0;
        }

        self.frame_counter = self.frame_counter.wrapping_add(1);
        let uniform = ParticleSimUniform {
            dt: dt.clamp(0.001, 0.05),
            time: time_s,
            emitter_count: self.emitter_count,
            active_particles: active_slots,
            logical_size,
            camera_offset,
            frame_seed: self.frame_counter.wrapping_mul(747796405).wrapping_add(2891336453),
            _pad: [0; 3],
        };

        queue.write_buffer(&self.sim_uniform_buf, 0, bytemuck::bytes_of(&uniform));
        queue.write_buffer(&self.emitters_buf, 0, bytemuck::cast_slice(&gpu_emitters));

        let groups = active_slots.div_ceil(PARTICLE_WORKGROUP_SIZE);
        let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("dmrun_gpu_particles_compute"),
            timestamp_writes: None,
        });
        cpass.set_pipeline(&self.compute_pipeline);
        cpass.set_bind_group(0, &self.compute_bg, &[]);
        cpass.dispatch_workgroups(groups, 1, 1);

        active_slots
    }

    /// Render all simulated GPU particles in **1 instanced draw call** directly from storage buffer.
    pub fn render_in_pass(&self, rpass: &mut wgpu::RenderPass<'_>) -> bool {
        if self.active_particles == 0 {
            return false;
        }
        rpass.set_pipeline(&self.render_pipeline);
        rpass.set_bind_group(0, &self.render_bg, &[]);
        rpass.draw(0..6, 0..self.active_particles);
        true
    }
}
