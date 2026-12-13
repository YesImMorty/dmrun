use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet, VecDeque};

/// Texture dimensions and format key used by the Render Graph transient aliasing pool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TextureFormatDesc {
    pub width: u32,
    pub height: u32,
    pub format: wgpu::TextureFormat,
}

impl TextureFormatDesc {
    pub fn rgba8(width: u32, height: u32) -> Self {
        Self {
            width: width.max(1),
            height: height.max(1),
            format: wgpu::TextureFormat::Rgba8Unorm,
        }
    }

    pub fn rgba16f(width: u32, height: u32) -> Self {
        Self {
            width: width.max(1),
            height: height.max(1),
            format: wgpu::TextureFormat::Rgba16Float,
        }
    }
}

/// Virtual handle to a texture resource declared inside a `RenderGraphBuilder`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GraphResourceId(pub usize);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResourceKind {
    /// Graph-managed offscreen texture eligible for lifetime aliasing.
    Transient,
    /// External texture supplied by the caller (e.g. final viewport output).
    External,
}

#[derive(Debug, Clone)]
pub struct GraphResourceDesc {
    pub id: GraphResourceId,
    pub name: String,
    pub desc: TextureFormatDesc,
    pub kind: ResourceKind,
}

/// High-level pass taxonomy for SS13 plane composition and 3A GPU passes.
#[derive(Debug, Clone, PartialEq)]
pub enum PassKind {
    PlaneRender {
        plane_id: i32,
        render_target: Option<String>,
        is_star_target: bool,
    },
    PlaneFilter {
        plane_id: i32,
        filter_type: String,
        render_source: Option<String>,
    },
    PlaneComposite {
        plane_id: i32,
        blend_mode: u8,
        alpha: f32,
    },
    ComputeParticles {
        max_particles: u32,
    },
    RadianceCascadesGi {
        cascade_levels: u32,
    },
    FogOfWar,
    PresentOutput,
}

/// Single node in the Render Graph DAG.
#[derive(Debug, Clone)]
pub struct RenderPassNode {
    pub id: usize,
    pub name: String,
    pub kind: PassKind,
    pub reads: Vec<GraphResourceId>,
    pub writes: Vec<GraphResourceId>,
    /// Side-effect passes (e.g., writing the final presented output) act as reachability roots.
    pub has_side_effect: bool,
}

/// Plane description extracted from an SS13 frame (`PLANE_MASTER`, relays, filters).
#[derive(Debug, Clone)]
pub struct PlaneSpec {
    pub plane_id: i32,
    pub render_target: Option<String>,
    pub alpha: f32,
    pub blend_mode: u8,
    pub render_sources: Vec<String>,
    pub filter_sources: Vec<(String, Option<String>)>,
    pub has_sprites: bool,
}

impl Default for PlaneSpec {
    fn default() -> Self {
        Self {
            plane_id: 0,
            render_target: None,
            alpha: 1.0,
            blend_mode: 0,
            render_sources: Vec::new(),
            filter_sources: Vec::new(),
            has_sprites: true,
        }
    }
}

/// Inclusive pass execution lifetime `[first_use, last_use]` and assigned physical pool slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceLifetime {
    pub resource: GraphResourceId,
    pub first_use: usize,
    pub last_use: usize,
    pub pool_slot: usize,
}

/// Telemetry emitted after every Render Graph compilation.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenderGraphStats {
    pub passes_total: usize,
    pub passes_live: usize,
    pub passes_culled: usize,
    pub transient_resources_total: usize,
    pub transient_resources_live: usize,
    pub physical_textures_allocated: usize,
    pub aliases_reused: usize,
    pub cycle_detected: bool,
}

/// Compiled, topologically ordered, dead-pass-culled, texture-aliased Render Graph.
#[derive(Debug, Clone)]
pub struct CompiledRenderGraph {
    pub resources: Vec<GraphResourceDesc>,
    pub execution_order: Vec<RenderPassNode>,
    pub culled_passes: Vec<String>,
    pub lifetimes: HashMap<GraphResourceId, ResourceLifetime>,
    pub pool_slots: Vec<TextureFormatDesc>,
    pub cycle_nodes: Vec<String>,
    pub stats: RenderGraphStats,
}

impl CompiledRenderGraph {
    /// Look up the physical transient pool slot allocated for a virtual resource.
    pub fn slot_for(&self, id: GraphResourceId) -> Option<usize> {
        self.lifetimes.get(&id).map(|l| l.pool_slot)
    }
}

/// Builder for declaring resources and passes before compiling a `CompiledRenderGraph`.
#[derive(Debug, Default)]
pub struct RenderGraphBuilder {
    resources: Vec<GraphResourceDesc>,
    passes: Vec<RenderPassNode>,
}

impl RenderGraphBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn declare_transient(
        &mut self,
        name: impl Into<String>,
        desc: TextureFormatDesc,
    ) -> GraphResourceId {
        let id = GraphResourceId(self.resources.len());
        self.resources.push(GraphResourceDesc {
            id,
            name: name.into(),
            desc,
            kind: ResourceKind::Transient,
        });
        id
    }

    pub fn declare_external(
        &mut self,
        name: impl Into<String>,
        desc: TextureFormatDesc,
    ) -> GraphResourceId {
        let id = GraphResourceId(self.resources.len());
        self.resources.push(GraphResourceDesc {
            id,
            name: name.into(),
            desc,
            kind: ResourceKind::External,
        });
        id
    }

    pub fn add_pass(
        &mut self,
        name: impl Into<String>,
        kind: PassKind,
        reads: Vec<GraphResourceId>,
        writes: Vec<GraphResourceId>,
        has_side_effect: bool,
    ) -> usize {
        let id = self.passes.len();
        self.passes.push(RenderPassNode {
            id,
            name: name.into(),
            kind,
            reads,
            writes,
            has_side_effect,
        });
        id
    }

    /// Build a complete SS13 plane-master + filter + particle + optional GI/Fog Render Graph.
    ///
    /// Automatically models:
    /// - `*`-prefixed render targets (do not composite directly to screen; culled if unreferenced)
    /// - `alpha <= 0.0` disabled planes (e.g. inactive multi-Z floors; culled cleanly)
    /// - `render_source` relay edges and filter `render_source` edges
    /// - Chained filter ping-pong transient targets (aliased via lifetime coloring)
    /// - Optional GPU Compute Particles, Radiance Cascades 2D GI, and 2D DDA Fog-of-War passes.
    pub fn build_ss13_frame(
        planes: &[PlaneSpec],
        viewport_desc: TextureFormatDesc,
        has_particles: bool,
        radiance_cascades: bool,
        fog_of_war: bool,
    ) -> (Self, GraphResourceId) {
        let mut builder = Self::new();
        let output_id = builder.declare_external("viewport_output", viewport_desc);

        // Sort planes deterministically by BYOND plane ID.
        let mut sorted_planes = planes.to_vec();
        sorted_planes.sort_by_key(|p| p.plane_id);

        // Allocate a transient surface for every plane's initial render output and index render_targets.
        let mut target_to_res: HashMap<String, GraphResourceId> = HashMap::new();
        let mut plane_initial_res: HashMap<i32, GraphResourceId> = HashMap::new();
        let mut plane_final_res: HashMap<i32, GraphResourceId> = HashMap::new();

        for p in &sorted_planes {
            let res = builder.declare_transient(
                format!("plane_{}_surface", p.plane_id),
                viewport_desc,
            );
            plane_initial_res.insert(p.plane_id, res);
            plane_final_res.insert(p.plane_id, res);
        }

        // Pre-allocate final filtered surfaces so downstream render_source lookups bind the
        // post-filter output of each render_target plane!
        let mut plane_filter_chain: HashMap<i32, Vec<(String, Option<String>, GraphResourceId)>> =
            HashMap::new();
        for p in &sorted_planes {
            let mut cur = plane_initial_res[&p.plane_id];
            let mut chain = Vec::new();
            for (idx, (ftype, fsrc)) in p.filter_sources.iter().enumerate() {
                let next_res = builder.declare_transient(
                    format!("plane_{}_filter_{}_{}", p.plane_id, idx, ftype),
                    viewport_desc,
                );
                chain.push((ftype.clone(), fsrc.clone(), next_res));
                cur = next_res;
            }
            plane_final_res.insert(p.plane_id, cur);
            if let Some(rt) = &p.render_target {
                target_to_res.insert(rt.clone(), cur);
            }
            plane_filter_chain.insert(p.plane_id, chain);
        }

        // 1. Emit per-plane render & filter passes.
        for p in &sorted_planes {
            let is_star = p
                .render_target
                .as_deref()
                .is_some_and(|rt| rt.starts_with('*'));
            let mut reads = Vec::new();
            for src in &p.render_sources {
                if let Some(&src_res) = target_to_res.get(src) {
                    if !reads.contains(&src_res) {
                        reads.push(src_res);
                    }
                }
            }
            let init_res = plane_initial_res[&p.plane_id];
            builder.add_pass(
                format!("plane_render_{}", p.plane_id),
                PassKind::PlaneRender {
                    plane_id: p.plane_id,
                    render_target: p.render_target.clone(),
                    is_star_target: is_star,
                },
                reads,
                vec![init_res],
                false,
            );

            // Emit filter chain passes (ping-ponging through transient resources).
            let mut prev = init_res;
            if let Some(chain) = plane_filter_chain.get(&p.plane_id) {
                for (idx, (ftype, fsrc, out_res)) in chain.iter().enumerate() {
                    let mut freads = vec![prev];
                    if let Some(src_name) = fsrc {
                        if let Some(&src_res) = target_to_res.get(src_name) {
                            if !freads.contains(&src_res) {
                                freads.push(src_res);
                            }
                        }
                    }
                    builder.add_pass(
                        format!("plane_{}_filter_{}_{}", p.plane_id, idx, ftype),
                        PassKind::PlaneFilter {
                            plane_id: p.plane_id,
                            filter_type: ftype.clone(),
                            render_source: fsrc.clone(),
                        },
                        freads,
                        vec![*out_res],
                        false,
                    );
                    prev = *out_res;
                }
            }
        }

        // 2. Composite visible non-star planes into the scene color buffer.
        let need_post = has_particles || radiance_cascades || fog_of_war;
        let scene_target = if need_post {
            builder.declare_transient("scene_composed", viewport_desc)
        } else {
            output_id
        };

        let mut visible_inputs = Vec::new();
        for p in &sorted_planes {
            let is_star = p
                .render_target
                .as_deref()
                .is_some_and(|rt| rt.starts_with('*'));
            if is_star || p.alpha <= 0.0 {
                continue;
            }
            if !p.has_sprites && p.render_sources.is_empty() && p.filter_sources.is_empty() {
                continue;
            }
            visible_inputs.push((p.plane_id, p.blend_mode, p.alpha, plane_final_res[&p.plane_id]));
        }

        if visible_inputs.is_empty() {
            builder.add_pass(
                "clear_scene",
                PassKind::PresentOutput,
                vec![],
                vec![scene_target],
                !need_post,
            );
        } else {
            let last_idx = visible_inputs.len() - 1;
            for (idx, (plane_id, blend_mode, alpha, src_res)) in
                visible_inputs.into_iter().enumerate()
            {
                let is_sink = !need_post && idx == last_idx;
                builder.add_pass(
                    format!("composite_plane_{plane_id}"),
                    PassKind::PlaneComposite {
                        plane_id,
                        blend_mode,
                        alpha,
                    },
                    vec![src_res],
                    vec![scene_target],
                    is_sink,
                );
            }
        }

        let mut current = scene_target;

        // 3. Optional GPU Compute Particle pass.
        if has_particles {
            let is_last = !radiance_cascades && !fog_of_war;
            let next = if is_last {
                output_id
            } else {
                builder.declare_transient("post_particles", viewport_desc)
            };
            builder.add_pass(
                "gpu_compute_particles",
                PassKind::ComputeParticles {
                    max_particles: 16_384,
                },
                vec![current],
                vec![next],
                is_last,
            );
            current = next;
        }

        // 4. Optional 2D Radiance Cascades Global Illumination pass.
        if radiance_cascades {
            let is_last = !fog_of_war;
            let next = if is_last {
                output_id
            } else {
                builder.declare_transient("post_radiance_cascades", viewport_desc)
            };
            builder.add_pass(
                "radiance_cascades_2d_gi",
                PassKind::RadianceCascadesGi { cascade_levels: 4 },
                vec![current],
                vec![next],
                is_last,
            );
            current = next;
        }

        // 5. Optional 2D DDA Fog-of-War pass.
        if fog_of_war {
            builder.add_pass(
                "fog_of_war_dda",
                PassKind::FogOfWar,
                vec![current],
                vec![output_id],
                true,
            );
        }

        (builder, output_id)
    }

    /// Compile the Render Graph:
    /// 1. Dead-pass culling via backward reachability from side-effect sinks.
    /// 2. Deterministic Kahn topological sort with cycle detection & safe fallback.
    /// 3. Exact `[first_use, last_use]` transient texture lifetime computation & pool aliasing.
    pub fn compile(self) -> CompiledRenderGraph {
        let passes_total = self.passes.len();
        let transient_resources_total = self
            .resources
            .iter()
            .filter(|r| r.kind == ResourceKind::Transient)
            .count();

        // Map each resource -> ordered list of passes that write to it.
        let mut writers_of: HashMap<GraphResourceId, Vec<usize>> = HashMap::new();
        for pass in &self.passes {
            for &w in &pass.writes {
                writers_of.entry(w).or_default().push(pass.id);
            }
        }

        // ── Phase 1: Dead-Pass Culling (Backward Reachability BFS from side-effect sinks) ──
        let mut live = vec![false; passes_total];
        let mut queue = VecDeque::new();
        for pass in &self.passes {
            if pass.has_side_effect {
                live[pass.id] = true;
                queue.push_back(pass.id);
            }
        }

        // Also treat earlier writers to the same resource written by a live pass as live
        // (e.g. multi-plane compositing into the shared scene buffer!).
        while let Some(pid) = queue.pop_front() {
            let pass = &self.passes[pid];
            for &r in &pass.reads {
                if let Some(ws) = writers_of.get(&r) {
                    for &w in ws {
                        if !live[w] {
                            live[w] = true;
                            queue.push_back(w);
                        }
                    }
                }
            }
            for &wres in &pass.writes {
                if let Some(ws) = writers_of.get(&wres) {
                    for &prev_w in ws {
                        if prev_w < pid && !live[prev_w] {
                            live[prev_w] = true;
                            queue.push_back(prev_w);
                        }
                    }
                }
            }
        }

        let mut culled_passes = Vec::new();
        let mut live_ids = Vec::new();
        for pass in &self.passes {
            if live[pass.id] {
                live_ids.push(pass.id);
            } else {
                culled_passes.push(pass.name.clone());
            }
        }

        // ── Phase 2: Topological Sort (Kahn's Algorithm) + Cycle Detection ──
        let mut adj: HashMap<usize, Vec<usize>> = HashMap::new();
        let mut in_degree: HashMap<usize, usize> = HashMap::new();
        let mut edges_seen: HashSet<(usize, usize)> = HashSet::new();

        for &pid in &live_ids {
            adj.entry(pid).or_default();
            in_degree.insert(pid, 0);
        }

        let mut add_edge = |u: usize, v: usize| {
            if u == v || !live[u] || !live[v] {
                return;
            }
            if edges_seen.insert((u, v)) {
                adj.entry(u).or_default().push(v);
                *in_degree.entry(v).or_insert(0) += 1;
            }
        };

        // Producer -> Consumer edges (write -> read)
        for &pid in &live_ids {
            let pass = &self.passes[pid];
            for &r in &pass.reads {
                if let Some(ws) = writers_of.get(&r) {
                    for &w in ws {
                        add_edge(w, pid);
                    }
                }
            }
        }

        // Sequential write-after-write ordering edges on shared targets
        for ws in writers_of.values() {
            let live_ws: Vec<usize> = ws.iter().copied().filter(|&w| live[w]).collect();
            for pair in live_ws.windows(2) {
                add_edge(pair[0], pair[1]);
            }
        }

        let mut ready: BinaryHeap<Reverse<usize>> = BinaryHeap::new();
        for (&pid, &deg) in &in_degree {
            if deg == 0 {
                ready.push(Reverse(pid));
            }
        }

        let mut ordered_ids = Vec::with_capacity(live_ids.len());
        while let Some(Reverse(u)) = ready.pop() {
            ordered_ids.push(u);
            if let Some(neighbors) = adj.get(&u) {
                for &v in neighbors {
                    if let Some(deg) = in_degree.get_mut(&v) {
                        *deg = deg.saturating_sub(1);
                        if *deg == 0 {
                            ready.push(Reverse(v));
                        }
                    }
                }
            }
        }

        let mut cycle_detected = false;
        let mut cycle_nodes = Vec::new();
        if ordered_ids.len() < live_ids.len() {
            cycle_detected = true;
            let placed: HashSet<usize> = ordered_ids.iter().copied().collect();
            for &pid in &live_ids {
                if !placed.contains(&pid) {
                    cycle_nodes.push(self.passes[pid].name.clone());
                    ordered_ids.push(pid);
                }
            }
        }

        let execution_order: Vec<RenderPassNode> = ordered_ids
            .into_iter()
            .map(|pid| self.passes[pid].clone())
            .collect();

        // ── Phase 3: Transient Texture Lifetime Analysis & Aliasing Pool ──
        let mut intervals: HashMap<GraphResourceId, (usize, usize)> = HashMap::new();
        for (exec_idx, pass) in execution_order.iter().enumerate() {
            for &res in pass.reads.iter().chain(pass.writes.iter()) {
                if self.resources[res.0].kind != ResourceKind::Transient {
                    continue;
                }
                intervals
                    .entry(res)
                    .and_modify(|(first, last)| {
                        *first = (*first).min(exec_idx);
                        *last = (*last).max(exec_idx);
                    })
                    .or_insert((exec_idx, exec_idx));
            }
        }

        let mut sorted_intervals: Vec<(GraphResourceId, usize, usize)> = intervals
            .into_iter()
            .map(|(res, (f, l))| (res, f, l))
            .collect();
        sorted_intervals.sort_by_key(|&(res, first, last)| (first, last, res.0));

        // Greedy first-fit interval coloring per TextureFormatDesc.
        let mut slot_descs: Vec<TextureFormatDesc> = Vec::new();
        let mut slot_last_use: Vec<usize> = Vec::new();
        let mut lifetimes: HashMap<GraphResourceId, ResourceLifetime> = HashMap::new();

        for (res, first_use, last_use) in sorted_intervals {
            let desc = self.resources[res.0].desc;
            let mut assigned = None;
            for (slot_idx, (&slot_desc, &prev_last)) in
                slot_descs.iter().zip(slot_last_use.iter()).enumerate()
            {
                // Strict `<` ensures a texture read during pass `k` is NEVER aliased
                // with a texture written during pass `k`.
                if slot_desc == desc && prev_last < first_use {
                    assigned = Some(slot_idx);
                    break;
                }
            }
            let pool_slot = match assigned {
                Some(slot_idx) => {
                    slot_last_use[slot_idx] = last_use;
                    slot_idx
                }
                None => {
                    let slot_idx = slot_descs.len();
                    slot_descs.push(desc);
                    slot_last_use.push(last_use);
                    slot_idx
                }
            };
            lifetimes.insert(
                res,
                ResourceLifetime {
                    resource: res,
                    first_use,
                    last_use,
                    pool_slot,
                },
            );
        }

        let passes_live = execution_order.len();
        let passes_culled = culled_passes.len();
        let transient_resources_live = lifetimes.len();
        let physical_textures_allocated = slot_descs.len();
        let aliases_reused = transient_resources_live.saturating_sub(physical_textures_allocated);

        CompiledRenderGraph {
            resources: self.resources,
            execution_order,
            culled_passes,
            lifetimes,
            pool_slots: slot_descs,
            cycle_nodes,
            stats: RenderGraphStats {
                passes_total,
                passes_live,
                passes_culled,
                transient_resources_total,
                transient_resources_live,
                physical_textures_allocated,
                aliases_reused,
                cycle_detected,
            },
        }
    }
}

struct PooledTexture {
    desc: TextureFormatDesc,
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
}

/// Physical GPU texture pool backing a `CompiledRenderGraph`'s aliased transient slots.
pub struct TransientTexturePool {
    slots: Vec<PooledTexture>,
}

impl Default for TransientTexturePool {
    fn default() -> Self {
        Self::new()
    }
}

impl TransientTexturePool {
    pub fn new() -> Self {
        Self { slots: Vec::new() }
    }

    /// Ensure every physical slot required by `graph.pool_slots` exists with matching
    /// `(width, height, format)`, reusing existing textures across frames without reallocation.
    pub fn sync_with_graph(&mut self, device: &wgpu::Device, graph: &CompiledRenderGraph) {
        let needed = graph.pool_slots.len();
        if self.slots.len() > needed {
            self.slots.truncate(needed);
        }
        for (idx, &desc) in graph.pool_slots.iter().enumerate() {
            let needs_create = match self.slots.get(idx) {
                Some(existing) => existing.desc != desc,
                None => true,
            };
            if needs_create {
                let tex = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some(&format!("rg_transient_slot_{idx}")),
                    size: wgpu::Extent3d {
                        width: desc.width.max(1),
                        height: desc.height.max(1),
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: desc.format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING
                        | wgpu::TextureUsages::COPY_SRC
                        | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                });
                let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
                let entry = PooledTexture {
                    desc,
                    _texture: tex,
                    view,
                };
                if idx < self.slots.len() {
                    self.slots[idx] = entry;
                } else {
                    self.slots.push(entry);
                }
            }
        }
    }

    pub fn clear(&mut self) {
        self.slots.clear();
    }

    pub fn view_for(&self, graph: &CompiledRenderGraph, id: GraphResourceId) -> Option<&wgpu::TextureView> {
        let slot = graph.slot_for(id)?;
        self.slots.get(slot).map(|p| &p.view)
    }

    pub fn slot_view(&self, slot_idx: usize) -> Option<&wgpu::TextureView> {
        self.slots.get(slot_idx).map(|p| &p.view)
    }

    pub fn allocated_count(&self) -> usize {
        self.slots.len()
    }
}
