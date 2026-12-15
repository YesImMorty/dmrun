use dmrun_client::app::{
    CliCommand, LaunchOptions, build_synthetic_station_scene, summarize_latencies,
};
use dmrun_client::protocol::{App, AtomRow, DecodedView, ScreenObjRow};
use dmrun_client::render::{
    ATLAS_GUTTER_PX, ColorMatrixGpu, GpuBackendInfo, GpuParticle, GpuParticleEmitter,
    MAX_GPU_PARTICLES, OccluderRect2D, PassKind, PlaneSpec, PointLight2D, RC_CASCADE_LEVELS,
    RC_SCENE_SIZE, RenderGraphBuilder, SHADERS_WGSL, ShelfAtlasAllocator, SpriteInstanceCompact,
    TextureFormatDesc, build_radiance_scene_grid, cascade_interval, extract_emitters_from_view,
    pack_gpu_emitters, pack_rgba8_unorm,
};
use dmrun_client::scene::{
    AssetManager, CameraFollow, DmiMetadata, DmiState, parse_screen_positions, try_frame_uv_rect,
};
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;

#[test]
fn all_3a_wgsl_render_compute_and_gi_shaders_validate_via_naga() {
    let module = naga::front::wgsl::parse_str(SHADERS_WGSL)
        .expect("3A shaders.wgsl must parse cleanly with naga");
    let mut validator = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    );
    validator
        .validate(&module)
        .expect("3A shaders.wgsl must pass full WebGPU-core naga validation");

    let by_name: HashMap<&str, &naga::EntryPoint> = module
        .entry_points
        .iter()
        .map(|ep| (ep.name.as_str(), ep))
        .collect();

    let expected = [
        ("vs_sprite", naga::ShaderStage::Vertex, None),
        ("fs_sprite", naga::ShaderStage::Fragment, None),
        ("vs_sprite_atlas", naga::ShaderStage::Vertex, None),
        ("fs_sprite_atlas", naga::ShaderStage::Fragment, None),
        ("vs_quad", naga::ShaderStage::Vertex, None),
        ("fs_composite", naga::ShaderStage::Fragment, None),
        ("fs_plane_color", naga::ShaderStage::Fragment, None),
        ("fs_alpha_mask", naga::ShaderStage::Fragment, None),
        ("fs_rays", naga::ShaderStage::Fragment, None),
        ("fs_fog_of_war", naga::ShaderStage::Fragment, None),
        ("fs_fog_vis_mask", naga::ShaderStage::Fragment, None),
        ("fs_fog_composite", naga::ShaderStage::Fragment, None),
        (
            "cs_simulate_particles",
            naga::ShaderStage::Compute,
            Some([64, 1, 1]),
        ),
        ("vs_particle", naga::ShaderStage::Vertex, None),
        ("fs_particle", naga::ShaderStage::Fragment, None),
        (
            "cs_extract_rc_scene",
            naga::ShaderStage::Compute,
            Some([8, 8, 1]),
        ),
        ("fs_smooth_light", naga::ShaderStage::Fragment, None),
        ("fs_down_emission", naga::ShaderStage::Fragment, None),
        ("fs_up_resolve", naga::ShaderStage::Fragment, None),
        ("fs_color_filter", naga::ShaderStage::Fragment, None),
        ("fs_present_stage", naga::ShaderStage::Fragment, None),
        ("cs_build_sdf", naga::ShaderStage::Compute, Some([8, 8, 1])),
        (
            "cs_radiance_cascade",
            naga::ShaderStage::Compute,
            Some([8, 8, 1]),
        ),
        ("fs_radiance_composite", naga::ShaderStage::Fragment, None),
    ];

    for (name, stage, wg) in expected {
        let ep = by_name
            .get(name)
            .unwrap_or_else(|| panic!("missing WGSL entry point '{name}'"));
        assert_eq!(ep.stage, stage, "entry point '{name}' stage mismatch");
        if let Some(expected_wg) = wg {
            assert_eq!(
                ep.workgroup_size, expected_wg,
                "compute entry point '{name}' workgroup_size mismatch"
            );
        }
    }
}

#[test]
fn render_graph_topological_sort_dead_pass_culling_and_transient_aliasing() {
    let planes = vec![
        PlaneSpec {
            plane_id: -25,
            render_target: Some("*lighting".into()),
            alpha: 1.0,
            blend_mode: 4,
            render_sources: vec![],
            filter_sources: vec![("blur".into(), None)],
            has_sprites: true,
        },
        PlaneSpec {
            plane_id: -20,
            render_target: Some("*game_plate".into()),
            alpha: 1.0,
            blend_mode: 0,
            render_sources: vec!["*lighting".into()],
            filter_sources: vec![
                ("alpha".into(), Some("*lighting".into())),
                ("rays".into(), None),
            ],
            has_sprites: true,
        },
        PlaneSpec {
            plane_id: 0,
            render_target: None,
            alpha: 1.0,
            blend_mode: 0,
            render_sources: vec!["*game_plate".into()],
            filter_sources: vec![],
            has_sprites: true,
        },
        // Unused `*` render target chain + disabled plane (must be dead-pass culled!)
        PlaneSpec {
            plane_id: -120,
            render_target: Some("*dead_upper_lighting".into()),
            alpha: 1.0,
            blend_mode: 4,
            render_sources: vec![],
            filter_sources: vec![],
            has_sprites: true,
        },
        PlaneSpec {
            plane_id: -110,
            render_target: Some("*dead_upper_plate".into()),
            alpha: 0.0,
            blend_mode: 0,
            render_sources: vec!["*dead_upper_lighting".into()],
            filter_sources: vec![],
            has_sprites: true,
        },
        PlaneSpec {
            plane_id: 99,
            render_target: Some("*orphan_star".into()),
            alpha: 1.0,
            blend_mode: 0,
            render_sources: vec![],
            filter_sources: vec![],
            has_sprites: true,
        },
    ];

    let (builder, _out) = RenderGraphBuilder::build_ss13_frame(
        &planes,
        TextureFormatDesc::rgba8(1280, 800),
        true,
        true,
        true,
    );
    let compiled = builder.compile();

    assert!(!compiled.stats.cycle_detected);
    assert_eq!(compiled.stats.passes_culled, 3);
    assert!(compiled.culled_passes.iter().any(|n| n == "plane_render_-120"));
    assert!(compiled.culled_passes.iter().any(|n| n == "plane_render_-110"));
    assert!(compiled.culled_passes.iter().any(|n| n == "plane_render_99"));

    // Verify topological producer -> consumer order.
    let pos_of = |name: &str| {
        compiled
            .execution_order
            .iter()
            .position(|p| p.name == name)
            .unwrap_or_else(|| panic!("expected live pass '{name}'"))
    };
    assert!(pos_of("plane_render_-25") < pos_of("plane_-25_filter_0_blur"));
    assert!(pos_of("plane_-25_filter_0_blur") < pos_of("plane_render_-20"));
    assert!(pos_of("plane_render_-20") < pos_of("plane_-20_filter_0_alpha"));
    assert!(pos_of("plane_-20_filter_0_alpha") < pos_of("plane_-20_filter_1_rays"));
    assert!(pos_of("plane_-20_filter_1_rays") < pos_of("plane_render_0"));
    assert!(pos_of("plane_render_0") < pos_of("composite_plane_0"));
    assert!(pos_of("composite_plane_0") < pos_of("gpu_compute_particles"));
    assert!(pos_of("gpu_compute_particles") < pos_of("radiance_cascades_2d_gi"));
    assert!(pos_of("radiance_cascades_2d_gi") < pos_of("fog_of_war_dda"));

    // Verify transient texture aliasing reused slots AND no overlapping lifetimes share a slot!
    assert!(
        compiled.stats.aliases_reused >= 3,
        "expected significant transient texture aliasing, got {:?}",
        compiled.stats
    );
    assert!(compiled.stats.physical_textures_allocated < compiled.stats.transient_resources_live);

    let lifetimes: Vec<_> = compiled.lifetimes.values().copied().collect();
    for i in 0..lifetimes.len() {
        for j in (i + 1)..lifetimes.len() {
            if lifetimes[i].pool_slot == lifetimes[j].pool_slot {
                let disjoint = lifetimes[i].last_use < lifetimes[j].first_use
                    || lifetimes[j].last_use < lifetimes[i].first_use;
                assert!(
                    disjoint,
                    "overlapping lifetimes {:?} and {:?} must never share pool slot {}",
                    lifetimes[i], lifetimes[j], lifetimes[i].pool_slot
                );
            }
        }
    }
}

#[test]
fn render_graph_detects_cycles_and_falls_back_safely() {
    let mut builder = RenderGraphBuilder::new();
    let desc = TextureFormatDesc::rgba8(512, 512);
    let r0 = builder.declare_transient("r0", desc);
    let r1 = builder.declare_transient("r1", desc);
    let out = builder.declare_external("out", desc);

    builder.add_pass(
        "cycle_a",
        PassKind::PlaneRender {
            plane_id: 1,
            render_target: Some("*a".into()),
            is_star_target: true,
        },
        vec![r1],
        vec![r0],
        false,
    );
    builder.add_pass(
        "cycle_b",
        PassKind::PlaneRender {
            plane_id: 2,
            render_target: Some("*b".into()),
            is_star_target: true,
        },
        vec![r0],
        vec![r1],
        false,
    );
    builder.add_pass("present", PassKind::PresentOutput, vec![r0], vec![out], true);

    let compiled = builder.compile();
    assert!(compiled.stats.cycle_detected);
    assert_eq!(compiled.cycle_nodes.len(), 3);
    assert_eq!(compiled.execution_order.len(), 3);
}

#[test]
fn render_graph_respects_format_and_size_boundaries_when_aliasing() {
    // 1. Matching format & size across non-overlapping passes -> 1 aliased physical texture!
    let mut b1 = RenderGraphBuilder::new();
    let fmt8 = TextureFormatDesc::rgba8(640, 480);
    let t0 = b1.declare_transient("t0", fmt8);
    let t1 = b1.declare_transient("t1", fmt8);
    let t2 = b1.declare_transient("t2", fmt8);
    let out1 = b1.declare_external("out", fmt8);
    b1.add_pass("p0", PassKind::PresentOutput, vec![], vec![t0], false);
    b1.add_pass("p1", PassKind::PresentOutput, vec![t0], vec![t1], false);
    b1.add_pass("p2", PassKind::PresentOutput, vec![t1], vec![t2], false);
    b1.add_pass("p3", PassKind::PresentOutput, vec![t2], vec![out1], true);
    let c1 = b1.compile();
    assert_eq!(c1.stats.transient_resources_live, 3);
    assert_eq!(c1.stats.physical_textures_allocated, 2);
    assert_eq!(c1.stats.aliases_reused, 1);

    // 2. Different formats (`Rgba8Unorm` vs `Rgba16Float`) -> NEVER alias!
    let mut b2 = RenderGraphBuilder::new();
    let fmt16 = TextureFormatDesc::rgba16f(640, 480);
    let a0 = b2.declare_transient("a0", fmt8);
    let a1 = b2.declare_transient("a1", fmt16);
    let out2 = b2.declare_external("out", fmt8);
    b2.add_pass("p0", PassKind::PresentOutput, vec![], vec![a0], false);
    b2.add_pass("p1", PassKind::PresentOutput, vec![a0], vec![a1], false);
    b2.add_pass("p2", PassKind::PresentOutput, vec![a1], vec![out2], true);
    let c2 = b2.compile();
    assert_eq!(c2.stats.physical_textures_allocated, 2);
    assert_eq!(c2.stats.aliases_reused, 0);
}

#[test]
fn mega_atlas_shelf_packing_uv_subrects_multi_layer_and_lru_eviction() {
    let mut alloc = ShelfAtlasAllocator::new(256, 3);
    alloc.pin_layer(0, true);

    // Pack varied sprite sheet sizes across multiple shelves and layers.
    let mut placed = Vec::new();
    for i in 0..20u32 {
        let w = if i % 3 == 0 { 96 } else if i % 3 == 1 { 64 } else { 48 };
        let h = if i % 2 == 0 { 64 } else { 48 };
        let key = format!("sheet_{i}.dmi");
        let outcome = alloc
            .allocate(&key, w, h, u64::from(i + 1))
            .expect("allocation must succeed");
        assert!(outcome.newly_allocated);
        let r = outcome.region;
        assert_eq!((r.width, r.height), (w, h));
        assert!(r.u0 >= 0.0 && r.u1 <= 1.0 && r.u0 < r.u1);
        assert!(r.v0 >= 0.0 && r.v1 <= 1.0 && r.v0 < r.v1);
        placed.push((key, r));
    }

    // Verify sub_uv maps sheet-local DMI frame coordinates inside the region accurately.
    let sample = placed[0].1;
    let sub = sample.sub_uv([0.25, 0.5, 0.5, 0.75]);
    assert!(sub[0] > sample.u0 && sub[2] < sample.u1);
    assert!(sub[1] > sample.v0 && sub[3] < sample.v1);

    // Verify ZERO rectangle overlaps (including 1px gutter!) within any layer.
    let pad = ATLAS_GUTTER_PX;
    for i in 0..placed.len() {
        for j in (i + 1)..placed.len() {
            let a = placed[i].1;
            let b = placed[j].1;
            if a.layer != b.layer {
                continue;
            }
            // Only compare keys still resident (none evicted yet).
            if alloc.peek(&placed[i].0).is_none() || alloc.peek(&placed[j].0).is_none() {
                continue;
            }
            let ax0 = a.x - pad;
            let ay0 = a.y - pad;
            let ax1 = a.x + a.width + pad;
            let ay1 = a.y + a.height + pad;
            let bx0 = b.x - pad;
            let by0 = b.y - pad;
            let bx1 = b.x + b.width + pad;
            let by1 = b.y + b.height + pad;
            let disjoint = ax1 <= bx0 || bx1 <= ax0 || ay1 <= by0 || by1 <= ay0;
            assert!(disjoint, "atlas regions {:?} and {:?} overlapped!", a, b);
        }
    }

    // Force multi-layer growth and LRU eviction on unpinned layer.
    assert!(alloc.active_layers() >= 2);
    // Touch layer 1 recently so layer 2 (or oldest unpinned) becomes LRU victim when overflowing.
    let layer1_key = placed
        .iter()
        .find(|(_, r)| r.layer == 1)
        .map(|(k, _)| k.clone())
        .expect("layer 1 entry");
    let _ = alloc.get(&layer1_key, 10_000);

    for k in 0..12u32 {
        let _ = alloc.allocate(&format!("big_{k}.dmi"), 180, 180, 10_001 + u64::from(k));
    }
    let stats = alloc.stats();
    assert_eq!(stats.active_layers, 3);
    assert!(stats.evictions >= 1, "expected LRU eviction when exceeding 3 layers");
    assert!(stats.utilization > 0.0 && stats.utilization <= 1.0);
    // Pinned layer 0 entry survived eviction!
    assert!(alloc.peek("sheet_0.dmi").is_some());
}

#[test]
fn compact_gpu_struct_sizes_and_rgba_packing_invariants() {
    assert_eq!(std::mem::size_of::<SpriteInstanceCompact>(), 80);
    assert_eq!(std::mem::size_of::<ColorMatrixGpu>(), 80);
    assert_eq!(std::mem::size_of::<GpuParticle>(), 64);
    assert_eq!(std::mem::size_of::<GpuParticleEmitter>(), 144);

    let packed = pack_rgba8_unorm(1.0, 0.5, 0.0, 1.0);
    assert_eq!(packed & 0xFF, 255);
    assert_eq!((packed >> 8) & 0xFF, 128);
    assert_eq!((packed >> 16) & 0xFF, 0);
    assert_eq!((packed >> 24) & 0xFF, 255);
}

#[test]
fn gpu_particle_emitter_extraction_and_slot_packing() {
    let view = DecodedView {
        is_delta: false,
        mob_id: None,
        eye_id: None,
        eye_step: None,
        eye_pixel: [0.0, 0.0],
        client_anim: None,
        eye_glide: None,
        eye_mount: None,
        sight_shade: None,
        sight_opaque: None,
        ack_seq: None,
        eye_step_frac: None,
        sight_solid_opaque: None,
        visible_lights: None,
        sight_turf_opaque: None,
        sight_flags: 0,
        cx: 10,
        cy: 10,
        cz: Some(1),
        rx: 5,
        ry: 5,
        wt: Some(10.0),
        tl: 0.5,
        pipeline: true,
        atoms: vec![AtomRow {
            id: 42,
            x: 11,
            y: 12,
            rank: 1,
            name: "plasma_vent".into(),
            app: Arc::new(App {
                i: Some("vent.dmi".into()),
                tr: Some([0.0, -1.0, 0.0, 1.0, 0.0, 0.0]), // 90 deg rotation
                particles: Some(json!({
                    "count": 256,
                    "spawning": 15,
                    "lifespan": 20,
                    "velocity": [1.5, 2.5],
                    "gravity": [0.0, -0.5],
                    "friction": 0.1,
                    "spin": 25,
                    "gradient": ["#ffff88", "#ff6622", "#441188"]
                })),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
        }],
        screen: vec![],
    };

    let cam = CameraFollow::new(false);
    let emitters = extract_emitters_from_view(&view, &cam, 0.0);
    assert_eq!(emitters.len(), 1);
    assert_eq!(emitters[0].max_count, 256);
    assert_eq!(emitters[0].owner_transform, [0.0, -1.0, 1.0, 0.0]);

    let (packed, total_slots) = pack_gpu_emitters(&emitters, MAX_GPU_PARTICLES);
    assert_eq!(packed.len(), 1);
    assert_eq!(total_slots, 256);
    assert_eq!(packed[0].slot_range[0], 0);
    assert_eq!(packed[0].slot_range[1], 256);
    assert_eq!(packed[0].slot_range[2], 1);
}

#[test]
fn radiance_cascades_intervals_and_scene_grid_extraction() {
    let base = 0.022f32;
    let mut prev_end = 0.0f32;
    for lvl in 0..RC_CASCADE_LEVELS {
        let (start, end) = cascade_interval(lvl, base);
        assert!((start - prev_end).abs() < 1e-6);
        assert!(end > start);
        prev_end = end;
    }
    assert!(prev_end > 1.0, "coarsest cascade must span full viewport diagonal");

    let view = DecodedView {
        is_delta: false,
        mob_id: None,
        eye_id: None,
        eye_step: None,
        eye_pixel: [0.0, 0.0],
        client_anim: None,
        eye_glide: None,
        eye_mount: None,
        sight_shade: None,
        sight_opaque: None,
        ack_seq: None,
        eye_step_frac: None,
        sight_solid_opaque: None,
        visible_lights: None,
        sight_turf_opaque: None,
        sight_flags: 0,
        cx: 5,
        cy: 5,
        cz: Some(1),
        rx: 2,
        ry: 2,
        wt: Some(1.0),
        tl: 0.5,
        pipeline: true,
        atoms: vec![
            AtomRow {
                id: 1,
                x: 4,
                y: 5,
                rank: 0,
                name: "wall".into(),
                app: Arc::new(App {
                    i: Some("walls.dmi".into()),
                    ..Default::default()
                }),
                glide: None,
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
            },
            AtomRow {
                id: 2,
                x: 6,
                y: 5,
                rank: 1,
                name: "AI toy".into(),
                app: Arc::new(App {
                    i: Some("toy.dmi".into()),
                    s: Some("AI".into()),
                    ..Default::default()
                }),
                glide: None,
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
            },
        ],
        screen: vec![],
    };

    let mut cam = CameraFollow::new(false);
    cam.on_view(&view, 0.0);
    let grid = build_radiance_scene_grid(
        Some(&view),
        &cam,
        &[PointLight2D {
            uv: [0.75, 0.5],
            radius_uv: 0.05,
            color: [0.3, 0.9, 1.0],
            intensity: 2.0,
        }],
        &[OccluderRect2D {
            x0: 0.1,
            y0: 0.1,
            x1: 0.2,
            y1: 0.9,
        }],
        0.0,
    );
    assert_eq!((grid.width, grid.height), (RC_SCENE_SIZE, RC_SCENE_SIZE));
    assert!(grid.light_count >= 2);
    assert!(grid.occluder_cells > 50);
    assert!(grid.rgba.chunks_exact(4).any(|px| px[3] == 255));
    assert!(grid.rgba.chunks_exact(4).any(|px| px[0] > 0 || px[1] > 0 || px[2] > 0));
}

#[test]
fn synthetic_station_scene_hits_2000_sprites_2048_particles_and_render_graph_aliasing() {
    let assets = AssetManager::new(64);
    let (view, extras) = build_synthetic_station_scene(&assets, 2000, 2048);

    assert_eq!(assets.loaded_count(), 16);
    assert_eq!(view.atoms.len(), 2000);
    assert_eq!(extras.extra_emitters.len(), 8);
    let (_, active_slots) = pack_gpu_emitters(&extras.extra_emitters, MAX_GPU_PARTICLES);
    assert_eq!(active_slots, 2048);
    assert!(!extras.extra_lights.is_empty());
    assert!(!extras.extra_occluders.is_empty());

    let (builder, _) = RenderGraphBuilder::build_ss13_frame(
        &extras.extra_planes,
        TextureFormatDesc::rgba8(1280, 800),
        true,
        true,
        false,
    );
    let compiled = builder.compile();
    assert!(!compiled.stats.cycle_detected);
    assert_eq!(compiled.stats.passes_culled, 3);
    assert!(compiled.stats.aliases_reused >= 2);

    let lat = summarize_latencies(&[1.0, 2.0, 3.0, 4.0, 10.0]);
    assert!((lat.mean - 4.0).abs() < 1e-6);
    assert_eq!(lat.p50, 3.0);
    assert_eq!(lat.max, 10.0);
}

#[test]
fn headless_gpu_cli_parsing_discrete_guard_and_render_graph_budget() {
    let cmd = LaunchOptions::parse_args([
        "--headless-gpu",
        "--require-discrete-gpu",
        "--connect",
        "http://127.0.0.1:8390",
        "--key",
        "LinuxRTX",
        "--viewport",
        "1280x800",
        "--benchmark-frames",
        "120",
        "--radiance-cascades",
        "--report-json",
        "/tmp/out.json",
        "--screenshot",
        "/tmp/out.png",
        "--wait-ms",
        "2000",
        "--command",
        "Observe",
    ])
    .expect("valid headless CLI args must parse");

    let CliCommand::Run(opts) = cmd else {
        panic!("expected CliCommand::Run");
    };
    assert!(opts.headless_gpu);
    assert!(opts.require_discrete_gpu);
    assert!(opts.radiance_cascades);
    assert_eq!(opts.initial_address.as_deref(), Some("http://127.0.0.1:8390"));
    assert_eq!(opts.initial_player.as_deref(), Some("LinuxRTX"));
    assert_eq!(opts.viewport_size, Some([1280, 800]));
    assert_eq!(opts.benchmark_frames, Some(120));
    assert_eq!(opts.live_settle_ms, Some(2000));
    assert_eq!(opts.startup_commands, vec!["Observe".to_string()]);
    assert_eq!(
        opts.report_json.as_deref(),
        Some(std::path::Path::new("/tmp/out.json"))
    );
    assert_eq!(
        opts.screenshot_path.as_deref(),
        Some(std::path::Path::new("/tmp/out.png"))
    );

    // Invalid viewport / zero frames must error cleanly instead of panicking.
    assert!(LaunchOptions::parse_args(["--viewport", "32x32"]).is_err());
    assert!(LaunchOptions::parse_args(["--benchmark-frames", "0"]).is_err());
    assert!(LaunchOptions::parse_args(["--unknown-flag"]).is_err());
    assert_eq!(LaunchOptions::parse_args(["--help"]).unwrap(), CliCommand::Help);
    assert_eq!(
        LaunchOptions::parse_args(["--version"]).unwrap(),
        CliCommand::Version
    );

    // Hardware DiscreteGpu vs software llvmpipe/Lavapipe guard checks.
    let nvidia = GpuBackendInfo {
        adapter_name: "Discrete GPU".into(),
        backend: "Vulkan".into(),
        device_type: "DiscreteGpu".into(),
        driver: "NVIDIA (595.112.07)".into(),
        dedicated_vram_mb: None,
    };
    assert!(nvidia.is_discrete_gpu());
    assert!(!nvidia.is_software());

    let llvmpipe = GpuBackendInfo {
        adapter_name: "llvmpipe (LLVM 19.1.7, 256 bits)".into(),
        backend: "Vulkan".into(),
        device_type: "Cpu".into(),
        driver: "llvmpipe".into(),
        dedicated_vram_mb: None,
    };
    assert!(!llvmpipe.is_discrete_gpu());
    assert!(llvmpipe.is_software());

    let igpu = GpuBackendInfo {
        adapter_name: "Intel(R) Iris(R) Xe Graphics".into(),
        backend: "Vulkan".into(),
        device_type: "IntegratedGpu".into(),
        driver: "Intel open-source Mesa driver".into(),
        dedicated_vram_mb: None,
    };
    assert!(!igpu.is_discrete_gpu());
    assert!(!igpu.is_software());
}

#[test]
fn ss13_dmi_missing_state_and_screen_loc_ranges_swapped_axes_and_submaps() {
    // 1. DMI with declared named states but NO "" state: requesting "" must return None (invisible in BYOND!).
    let mut states = HashMap::new();
    states.insert(
        "blue-red".to_string(),
        DmiState {
            name: "blue-red".to_string(),
            dirs: 1,
            frames: 2,
            delays: vec![2.0, 2.0],
            rewind: false,
            movement: false,
            loop_count: 0,
            first_frame: 0,
        },
    );
    let dmi = DmiMetadata {
        version: "4.0".into(),
        width: 32,
        height: 32,
        states,
        total_frames: 2,
    };
    assert!(
        try_frame_uv_rect(&dmi, 64, 32, "", 2, 0.0).is_none(),
        "missing state on DMI without default \"\" state must not render slot 0"
    );
    assert!(try_frame_uv_rect(&dmi, 64, 32, "blue-red", 2, 0.0).is_some());

    // Plain PNG (empty states map) renders full image frame.
    let plain_png = DmiMetadata {
        version: "4.0".into(),
        width: 480,
        height: 480,
        states: HashMap::new(),
        total_frames: 1,
    };
    assert_eq!(
        try_frame_uv_rect(&plain_png, 480, 480, "", 2, 0.0),
        Some(([0.0, 0.0, 1.0, 1.0], [480.0, 480.0]))
    );

    // 2. screen_loc swapped axes ("NORTH-0,1" from Goonstation & "SOUTH:6,CENTER-3" from tg).
    assert_eq!(
        parse_screen_positions("NORTH-0,1", 21, 15),
        vec![[0.0, 14.0 * 32.0]]
    );
    assert_eq!(
        parse_screen_positions("SOUTH:6,CENTER-3", 15, 15),
        vec![[4.0 * 32.0, 6.0]]
    );

    // 3. Tile range expansion ("1,1 to 3,2" -> 6 tiles).
    let range = parse_screen_positions("1,1 to 3,2", 15, 15);
    assert_eq!(range.len(), 6);
    assert_eq!(range[0], [0.0, 0.0]);
    assert_eq!(*range.last().unwrap(), [64.0, 32.0]);

    // 4. Secondary map prefix must be skipped on the main viewport!
    assert!(parse_screen_positions("character_preview_1:1,1", 15, 15).is_empty());
    assert!(parse_screen_positions("lobby_map:CENTER", 15, 15).is_empty());

    // 5. Radiance Cascades emissive detection must not treat "chair" or "airlock" as an "AI" emitter.
    let chair_view = DecodedView {
        is_delta: false,
        mob_id: None,
        eye_id: None,
        eye_step: None,
        eye_pixel: [0.0, 0.0],
        client_anim: None,
        eye_glide: None,
        eye_mount: None,
        sight_shade: None,
        sight_opaque: None,
        ack_seq: None,
        eye_step_frac: None,
        sight_solid_opaque: None,
        visible_lights: None,
        sight_turf_opaque: None,
        sight_flags: 0,
        cx: 5,
        cy: 5,
        cz: Some(1),
        rx: 2,
        ry: 2,
        wt: Some(1.0),
        tl: 0.5,
        pipeline: true,
        atoms: vec![
            AtomRow {
                id: 10,
                x: 4,
                y: 5,
                rank: 1,
                name: "steel chair".into(),
                app: Arc::new(App {
                    i: Some("chairs.dmi".into()),
                    s: Some("chair".into()),
                    ..Default::default()
                }),
                glide: None,
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
            },
            AtomRow {
                id: 11,
                x: 6,
                y: 5,
                rank: 1,
                name: "airlock".into(),
                app: Arc::new(App {
                    i: Some("doors.dmi".into()),
                    s: Some("airlock_closed".into()),
                    ..Default::default()
                }),
                glide: None,
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
            },
        ],
        screen: vec![],
    };
    let mut cam = CameraFollow::new(false);
    cam.on_view(&chair_view, 0.0);
    let grid = build_radiance_scene_grid(Some(&chair_view), &cam, &[], &[], 0.0);
    // Only the single player shoulder lantern should be emitted (not chair or airlock!).
    assert_eq!(grid.light_count, 1);
}

#[test]
fn bug1_and_bug5_srgb_egui_view_ss13_lighting_contrast_and_vsync_present_mode() {
    use dmrun_client::app::select_present_mode;
    use dmrun_client::protocol::{App, AtomRow, DecodedView, ScreenObjRow, WireColor};
    use dmrun_client::render::{GpuContext, RenderSettings, SHADERS_WGSL, WgpuCompositor};
    use dmrun_client::scene::{
        AssetManager, CameraFollow, DecodedSpriteSheet, DmiMetadata, DpiScale, PLANE_MASTER,
    };
    use std::sync::Arc;

    // RenderSettings defaults to vsync = true (preventing iGPU 100% spin & DX12 staging heap growth),
    // while users can still disable VSync manually to unlock 120–240+ FPS via Mailbox/Immediate.
    let def = RenderSettings::default();
    assert!(def.vsync, "VSync must default ON to prevent iGPU spin/VRAM exhaustion");
    let legacy: RenderSettings = serde_json::from_str(
        r#"{"preset":"CrispPixel","resolution_scale":1.0,"smooth_camera":true,"anti_aliasing":false,"fog_of_war":true}"#,
    )
    .expect("legacy RenderSettings JSON must deserialize cleanly");
    assert!(legacy.vsync);

    // Bug 5: PresentMode selection order (Mailbox -> Immediate -> AutoNoVsync -> AutoVsync when !vsync).
    assert_eq!(
        select_present_mode(
            &[
                wgpu::PresentMode::Fifo,
                wgpu::PresentMode::Immediate,
                wgpu::PresentMode::Mailbox,
            ],
            false,
        ),
        wgpu::PresentMode::Mailbox
    );
    assert_eq!(
        select_present_mode(&[wgpu::PresentMode::Fifo, wgpu::PresentMode::Immediate], false),
        wgpu::PresentMode::Immediate
    );
    assert_eq!(
        select_present_mode(&[wgpu::PresentMode::Fifo, wgpu::PresentMode::AutoNoVsync], false),
        wgpu::PresentMode::AutoNoVsync
    );
    assert_eq!(
        select_present_mode(
            &[
                wgpu::PresentMode::Fifo,
                wgpu::PresentMode::Mailbox,
                wgpu::PresentMode::Immediate,
            ],
            true,
        ),
        wgpu::PresentMode::AutoVsync
    );

    // Bug 1B: Verify WGSL compositor shader parity (BLEND_ADD alpha, snapshot alpha, swap_channels).
    assert!(SHADERS_WGSL.contains("clamp(dst_p.a + src.a, 0.0, 1.0)"));
    assert!(SHADERS_WGSL.contains("return src_p * clamp(post.p0.y, 0.0, 1.0);"));
    assert!(SHADERS_WGSL.contains("return vec4<f32>(m.rgb * a, a);"));

    // Bug 1A + 1B: Headless GPU verification (if a wgpu adapter is available on this host).
    let Ok(gpu) = GpuContext::initialize_headless() else {
        return;
    };
    let mut comp = WgpuCompositor::new(&gpu.device, &gpu.queue, 96, 96);
    assert_eq!(
        comp.output_texture_format(),
        wgpu::TextureFormat::Rgba8UnormSrgb
    );
    assert_eq!(
        comp.output_egui_view_format(),
        wgpu::TextureFormat::Rgba8UnormSrgb,
        "egui_wgpu view MUST be Rgba8UnormSrgb so hardware sRGB decode prevents double-gamma washout"
    );

    // Build a 3x3 SS13 lighting scene:
    // - Plane 0: neutral mid-grey floor (RGB 160,160,160) across all 9 tiles
    // - Plane -1 (`LIGHTING_PLANE`): `BLEND_MULTIPLY` (mode 4) with dark ambient backdrop (#181818)
    //   plus one bright white light overlay at center tile (1, 1)
    // - Secondary-map plane master at `character_preview_map:CENTER` trying to clobber plane -1
    //   with `BLEND_DEFAULT` (must be ignored!)
    let assets = AssetManager::new(16);
    let make_solid_sheet = |path: &str, r: u8, g: u8, b: u8, a: u8| {
        let mut rgba = Vec::with_capacity(32 * 32 * 4);
        for _ in 0..(32 * 32) {
            rgba.extend_from_slice(&[r, g, b, a]);
        }
        DecodedSpriteSheet {
            path: path.to_string(),
            width: 32,
            height: 32,
            rgba,
            meta: DmiMetadata {
                width: 32,
                height: 32,
                ..Default::default()
            },
        }
    };
    assets.insert_sheet(make_solid_sheet("floor.dmi", 160, 160, 160, 255));
    assets.insert_sheet(make_solid_sheet("white.dmi", 255, 255, 255, 255));

    let mut atoms = Vec::new();
    let mut next_id = 1u64;
    for ty in 0..3 {
        for tx in 0..3 {
            // Floor on plane 0
            atoms.push(AtomRow {
                id: next_id,
                x: tx,
                y: ty,
                rank: 0,
                name: "floor".into(),
                app: Arc::new(App {
                    i: Some("floor.dmi".into()),
                    p: Some(0),
                    l: Some(2.0),
                    ..Default::default()
                }),
                glide: None,
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
            });
            next_id += 1;
            // Lighting tile on plane 10 (LIGHTING_PLANE > FLOOR_PLANE=0): bright at center (1,1), dark (#181818) elsewhere
            let light_color = if tx == 1 && ty == 1 {
                "#ffffff"
            } else {
                "#181818"
            };
            atoms.push(AtomRow {
                id: next_id,
                x: tx,
                y: ty,
                rank: 1,
                name: "lighting".into(),
                app: Arc::new(App {
                    i: Some("white.dmi".into()),
                    p: Some(10),
                    l: Some(20000.0), // BACKGROUND_LAYER
                    c: Some(WireColor::Hex(light_color.into())),
                    ..Default::default()
                }),
                glide: None,
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
            });
            next_id += 1;
        }
    }

    let screen = vec![
        ScreenObjRow {
            id: 5000,
            name: "lighting_master".into(),
            screen_loc: "CENTER".into(),
            app: Arc::new(App {
                p: Some(10),
                b: Some(4), // BLEND_MULTIPLY
                f: Some(PLANE_MASTER),
                ..Default::default()
            }),
        },
        // Secondary-map plane master must NOT overwrite main map's lighting master!
        ScreenObjRow {
            id: 5001,
            name: "preview_lighting_master".into(),
            screen_loc: "character_preview_map:CENTER".into(),
            app: Arc::new(App {
                p: Some(10),
                b: Some(0),
                f: Some(PLANE_MASTER),
                ..Default::default()
            }),
        },
    ];

    let view = DecodedView {
        is_delta: false,
        mob_id: None,
        eye_id: None,
        eye_step: None,
        eye_pixel: [0.0, 0.0],
        client_anim: None,
        eye_glide: None,
        eye_mount: None,
        sight_shade: None,
        sight_opaque: None,
        ack_seq: None,
        eye_step_frac: None,
        sight_solid_opaque: None,
        visible_lights: None,
        sight_turf_opaque: None,
        sight_flags: 0,
        cx: 1,
        cy: 1,
        cz: Some(1),
        rx: 1,
        ry: 1,
        wt: Some(1.0),
        tl: 0.5,
        pipeline: true,
        atoms,
        screen,
    };

    let mut cam = CameraFollow::new(false);
    cam.on_view(&view, 0.0);
    let mut settings = RenderSettings::default();
    settings.fog_of_war = false;
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("bug1_lighting_test"),
        });
    comp.render_scene(
        &gpu.device,
        &gpu.queue,
        &mut encoder,
        Some(&view),
        &cam,
        &assets,
        &settings,
        DpiScale::new(1.0),
        0.0,
        0.0,
    );
    gpu.queue.submit(Some(encoder.finish()));

    let (w, h, rgba) = comp
        .readback_output_rgba(&gpu.device, &gpu.queue)
        .expect("readback must succeed");
    assert_eq!((w, h), (96, 96));

    // Sample dark corner tile (pixel 16, 16) and bright center tile (pixel 48, 48).
    let sample_r = |px: u32, py: u32| -> u8 { rgba[((py * w + px) * 4) as usize] };
    let dark_r = sample_r(16, 16);
    let lit_r = sample_r(48, 48);
    // Floor 160 * (24/255) ~= 15 (dark corridor, NOT milky washed-out grey > 50!)
    assert!(
        dark_r < 32,
        "dark unlit corridor pixel must stay dark (got R={dark_r}, lit R={lit_r})"
    );
    // Floor 160 * 1.0 ~= 160 (clearly illuminated center tile!)
    assert!(
        lit_r >= 140 && lit_r <= 175,
        "lit center tile should match floor albedo ~160 (got R={lit_r}, dark R={dark_r})"
    );
}

#[test]
fn cafeteria_stress_307_textures_82_planes_3915_sprites_rtx4070() {
    use dmrun_client::protocol::{
        AnimStep, AnimTrack, AppearanceFilter, ScreenObjRow, WireColor,
    };
    use dmrun_client::render::{GpuContext, RenderSettings, WgpuCompositor};
    use dmrun_client::scene::{DecodedSpriteSheet, DpiScale, PLANE_MASTER};
    use std::time::Instant;

    let gpu = GpuContext::initialize_headless()
        .expect("headless Vulkan GPU must be available for Cafeteria stress test");
    gpu.require_discrete_gpu()
        .expect("Cafeteria stress test must execute on hardware DiscreteGpu");

    let mut comp = WgpuCompositor::new(&gpu.device, &gpu.queue, 1280, 800);
    let assets = AssetManager::new(512);

    // 1. Generate 307 distinct synthetic DMI textures matching SPLURT-zh Cafeteria sheet sizes
    //    (exceeds the old 16-layer Mega-Atlas ceiling so 64-layer dynamic growth is genuinely exercised!).
    const TEXTURE_COUNT: usize = 307;
    let mut sheet_paths = Vec::with_capacity(TEXTURE_COUNT);
    for i in 0..TEXTURE_COUNT {
        let path = format!("icons/cafeteria/sheet_{i:03}.dmi");
        let (sw, sh) = if i < 40 {
            (1024u32, 1024u32)
        } else if i < 100 {
            (768, 768)
        } else if i < 200 {
            (512, 512)
        } else {
            (256, 256)
        };
        let r = ((i * 53 + 40) % 215 + 40) as u8;
        let g = ((i * 97 + 60) % 195 + 40) as u8;
        let b = ((i * 131 + 80) % 175 + 50) as u8;
        let pixel = [r, g, b, 255u8];
        let mut rgba = vec![0u8; (sw as usize) * (sh as usize) * 4];
        for chunk in rgba.chunks_exact_mut(4) {
            chunk.copy_from_slice(&pixel);
        }
        let mut states = HashMap::new();
        let is_anim_dmi = i % 19 == 0;
        states.insert(
            "base".to_string(),
            DmiState {
                name: "base".to_string(),
                dirs: 1,
                frames: if is_anim_dmi { 2 } else { 1 },
                delays: if is_anim_dmi { vec![5.0, 5.0] } else { vec![1.0] },
                rewind: false,
                movement: false,
                loop_count: 0,
                first_frame: 0,
            },
        );
        assets.insert_sheet(DecodedSpriteSheet {
            path: path.clone(),
            width: sw,
            height: sh,
            rgba,
            meta: DmiMetadata {
                version: "4.0".into(),
                width: 32,
                height: 32,
                states,
                total_frames: if is_anim_dmi { 2 } else { 1 },
            },
        });
        sheet_paths.push(path);
    }
    assert_eq!(assets.loaded_count(), TEXTURE_COUNT);

    // 2. Construct 82 SS13 planes matching SPLURT-zh Cafeteria:
    //    - 50 empty planes (inactive Z-levels / FX planes with PLANE_MASTER)
    //    - 20 active simple world planes (-10..=9)
    //    - *emissive star target (plane 12), lighting BLEND_MULTIPLY with inverse alpha mask (plane 15),
    //      emissive BLEND_ADD relay (plane 16), plus 9 HUD/overlay planes (20..=28)
    let mut screen = Vec::new();
    let mut next_id = 100_000u64;

    // 50 empty PLANE_MASTER planes (inactive multi-Z / unused FX planes)
    for z in 0..50i32 {
        let pid = -100 - z;
        screen.push(ScreenObjRow {
            id: next_id,
            name: format!("empty_plane_master_{pid}").into(),
            screen_loc: "CENTER".into(),
            app: Arc::new(App {
                p: Some(pid),
                f: Some(PLANE_MASTER),
                rt: if z % 3 == 0 {
                    Some(format!("*unused_star_{z}"))
                } else {
                    None
                },
                ..Default::default()
            }),
        });
        next_id += 1;
    }

    // 20 active world planes (-10..=9)
    for pid in -10..=9i32 {
        screen.push(ScreenObjRow {
            id: next_id,
            name: format!("world_plane_master_{pid}").into(),
            screen_loc: "CENTER".into(),
            app: Arc::new(App {
                p: Some(pid),
                f: Some(PLANE_MASTER),
                ..Default::default()
            }),
        });
        next_id += 1;
    }

    // Star emissive plane (12)
    screen.push(ScreenObjRow {
        id: next_id,
        name: "emissive_master".into(),
        screen_loc: "CENTER".into(),
        app: Arc::new(App {
            p: Some(12),
            f: Some(PLANE_MASTER),
            rt: Some("*emissive".into()),
            ..Default::default()
        }),
    });
    next_id += 1;

    // Lighting plane (15) with BLEND_MULTIPLY + inverse alpha mask referencing *emissive
    screen.push(ScreenObjRow {
        id: next_id,
        name: "lighting_master".into(),
        screen_loc: "CENTER".into(),
        app: Arc::new(App {
            p: Some(15),
            b: Some(4), // BLEND_MULTIPLY
            f: Some(PLANE_MASTER),
            filters: Some(vec![AppearanceFilter {
                filter_type: Some("alpha".into()),
                render_source: Some("*emissive".into()),
                flags: Some(1), // inverse mask so emissives pierce darkness
                ..Default::default()
            }]),
            ..Default::default()
        }),
    });
    next_id += 1;

    // Emissive relay plane (16, BLEND_ADD)
    screen.push(ScreenObjRow {
        id: next_id,
        name: "emissive_relay_master".into(),
        screen_loc: "CENTER".into(),
        app: Arc::new(App {
            p: Some(16),
            b: Some(2), // BLEND_ADD
            f: Some(PLANE_MASTER),
            ..Default::default()
        }),
    });
    next_id += 1;
    screen.push(ScreenObjRow {
        id: next_id,
        name: "emissive_relay_obj".into(),
        screen_loc: "CENTER".into(),
        app: Arc::new(App {
            p: Some(16),
            rs: Some("*emissive".into()),
            ..Default::default()
        }),
    });
    next_id += 1;

    // 9 HUD planes (20..=28) -> total 50 + 20 + 3 + 9 = 82 planes!
    for h in 0..9i32 {
        let pid = 20 + h;
        screen.push(ScreenObjRow {
            id: next_id,
            name: format!("hud_plane_master_{pid}").into(),
            screen_loc: "CENTER".into(),
            app: Arc::new(App {
                p: Some(pid),
                f: Some(PLANE_MASTER),
                ..Default::default()
            }),
        });
        next_id += 1;
    }

    // 3. Populate 3,915 sprites across all 307 textures, active world planes, lighting, emissive,
    //    animated/orbiting sprites, and HUD!
    let turn_m = |deg: f32, rad_px: f32| -> serde_json::Value {
        let r = deg.to_radians();
        json!([r.cos(), r.sin(), rad_px * r.sin(), -r.sin(), r.cos(), rad_px * r.cos()])
    };
    let mut atoms = Vec::with_capacity(3880);
    let mut atom_id = 1u64;
    let total_world_sprites = 3880usize;
    for i in 0..total_world_sprites {
        let tx = (i % 21) as i32;
        let ty = ((i / 21) % 15) as i32;
        let sheet = &sheet_paths[i % TEXTURE_COUNT];
        let plane = if i < 2400 {
            -10 + (i % 20) as i32
        } else if i < 3500 {
            15 // lighting tiles
        } else {
            12 // emissive tiles
        };
        let color = if plane == 15 {
            Some(WireColor::Hex(
                if (tx + ty) % 3 == 0 {
                    "#ffffff".into()
                } else {
                    "#667088".into()
                },
            ))
        } else if i % 7 == 0 {
            Some(WireColor::Hex("#ffd8b0".into()))
        } else {
            None
        };
        // Include 12 continuously orbiting/spinning animated sprites (ghosts/machines)!
        let an = if i >= 100 && i < 112 {
            Some(vec![AnimTrack {
                s: 0.0,
                l: Some(-1),
                parallel: Some(false),
                mode: None,
                st: vec![
                    AnimStep {
                        t: 10.0,
                        e: 0,
                        f: None,
                        v: vec![json!(["tr", turn_m(0.0, 14.0), turn_m(120.0, 14.0)])],
                    },
                    AnimStep {
                        t: 10.0,
                        e: 0,
                        f: None,
                        v: vec![json!(["tr", turn_m(120.0, 14.0), turn_m(240.0, 14.0)])],
                    },
                    AnimStep {
                        t: 10.0,
                        e: 0,
                        f: None,
                        v: vec![json!(["tr", turn_m(240.0, 14.0), turn_m(0.0, 14.0)])],
                    },
                ],
            }])
        } else {
            None
        };

        atoms.push(AtomRow {
            id: atom_id,
            x: tx,
            y: ty,
            rank: (i % 3) as u8,
            name: format!("caf_atom_{i}").into(),
            app: Arc::new(App {
                i: Some(sheet.clone()),
                s: Some("base".into()),
                p: Some(plane),
                l: Some(2.0 + (i % 5) as f32),
                c: color,
                an,
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
        });
        atom_id += 1;
    }

    // Add 35 HUD sprites (total = 3880 + 35 = 3,915 sprites!), including 4 animated HUD buttons!
    for h in 0..35usize {
        let an = if h < 4 {
            Some(vec![AnimTrack {
                s: 0.0,
                l: Some(-1),
                parallel: Some(false),
                mode: None,
                st: vec![
                    AnimStep {
                        t: 5.0,
                        e: 1, // SINE_EASING
                        f: None,
                        v: vec![json!(["y", 0.0, 6.0]), json!(["a", 180.0, 255.0])],
                    },
                    AnimStep {
                        t: 5.0,
                        e: 1,
                        f: None,
                        v: vec![json!(["y", 6.0, 0.0]), json!(["a", 255.0, 180.0])],
                    },
                ],
            }])
        } else {
            None
        };
        screen.push(ScreenObjRow {
            id: next_id,
            name: format!("hud_btn_{h}").into(),
            screen_loc: format!("{},{}", (h % 15) + 1, 1 + (h / 15)).into(),
            app: Arc::new(App {
                i: Some(sheet_paths[h % TEXTURE_COUNT].clone()),
                s: Some("base".into()),
                p: Some(20 + (h % 9) as i32),
                an,
                ..Default::default()
            }),
        });
        next_id += 1;
    }

    let mut view = DecodedView {
        is_delta: false,
        mob_id: None,
        eye_id: None,
        eye_step: Some([0.0, 0.0]),
        eye_pixel: [0.0, 0.0],
        client_anim: None,
        eye_glide: None,
        eye_mount: None,
        sight_shade: None,
        sight_opaque: None,
        ack_seq: None,
        eye_step_frac: None,
        sight_solid_opaque: None,
        visible_lights: None,
        sight_turf_opaque: None,
        sight_flags: 0,
        cx: 10,
        cy: 7,
        cz: Some(1),
        rx: 10,
        ry: 7,
        wt: Some(0.0),
        tl: 0.5,
        pipeline: true,
        atoms,
        screen,
    };

    let mut cam = CameraFollow::new(true);
    cam.on_view(&view, 0.0);
    let mut settings = RenderSettings::default();
    settings.fog_of_war = false;
    comp.notify_view_revision(1);

    // Warmup 5 frames to upload all 307 sheets into the 64-layer Mega-Atlas & populate BindGroup caches.
    for w in 0..5u32 {
        comp.set_world_time(f64::from(w) * 0.5);
        let mut enc = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("cafeteria_warmup"),
            });
        comp.render_scene(
            &gpu.device,
            &gpu.queue,
            &mut enc,
            Some(&view),
            &cam,
            &assets,
            &settings,
            DpiScale::new(1.0),
            f64::from(w) * 16.0,
            f64::from(w) * 0.5,
        );
        gpu.queue.submit(Some(enc.finish()));
        gpu.device.poll(wgpu::Maintain::Wait);
    }

    // 4. Measure 60 consecutive ACTIVE panning + animating frames!
    let mut active_ms = Vec::with_capacity(60);
    for frame in 0..60u32 {
        let now_ms = 100.0 + f64::from(frame) * 5.0;
        let wt = f64::from(frame) * 0.5;
        // Smooth camera pan across viewport while animated ghosts & HUD tick continuously!
        cam.eye_step = [(frame as f32 * 0.75) % 32.0, (frame as f32 * 0.45) % 32.0];
        comp.set_world_time(wt);

        let t0 = Instant::now();
        let mut enc = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("cafeteria_active_frame"),
            });
        comp.render_scene(
            &gpu.device,
            &gpu.queue,
            &mut enc,
            Some(&view),
            &cam,
            &assets,
            &settings,
            DpiScale::new(1.0),
            now_ms,
            wt,
        );
        gpu.queue.submit(Some(enc.finish()));
        gpu.device.poll(wgpu::Maintain::Wait);
        active_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
    }

    let active_tel = comp.telemetry.clone();
    let active_summary = summarize_latencies(&active_ms);
    let active_fps = 1000.0 / active_summary.mean.max(1e-6);

    // 5. Measure 60 consecutive STATIC-CACHED frames on the same 307-texture / 82-plane / 3,915-sprite scene
    //    (clearing `an` so the scene is stationary and exercises the output_target skip cache!).
    for a in &mut view.atoms {
        if a.app.an.is_some() {
            let mut app = (*a.app).clone();
            app.an = None;
            a.app = Arc::new(app);
        }
    }
    for s in &mut view.screen {
        if s.app.an.is_some() {
            let mut app = (*s.app).clone();
            app.an = None;
            s.app = Arc::new(app);
        }
    }
    cam.eye_step = [0.0, 0.0];
    comp.notify_view_revision(2);
    // Prime static frame once.
    {
        let mut enc = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("cafeteria_static_prime"),
            });
        comp.render_scene(
            &gpu.device,
            &gpu.queue,
            &mut enc,
            Some(&view),
            &cam,
            &assets,
            &settings,
            DpiScale::new(1.0),
            500.0,
            0.0,
        );
        gpu.queue.submit(Some(enc.finish()));
        gpu.device.poll(wgpu::Maintain::Wait);
    }

    let mut static_ms = Vec::with_capacity(60);
    let mut cache_hits = 0usize;
    for frame in 0..60u32 {
        let t0 = Instant::now();
        let mut enc = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("cafeteria_static_cached_frame"),
            });
        comp.render_scene(
            &gpu.device,
            &gpu.queue,
            &mut enc,
            Some(&view),
            &cam,
            &assets,
            &settings,
            DpiScale::new(1.0),
            500.0 + f64::from(frame),
            0.0,
        );
        if comp.telemetry.frame_cache_hit {
            cache_hits += 1;
        }
        gpu.queue.submit(Some(enc.finish()));
        gpu.device.poll(wgpu::Maintain::Wait);
        static_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    let static_summary = summarize_latencies(&static_ms);
    let static_fps = 1000.0 / static_summary.mean.max(1e-6);

    println!(
        "[CAFETERIA RTX4070 BENCH] GPU='{}' ({}/{}) | Active Pan+Anim: {:.2} FPS (avg {:.3} ms, p50 {:.3} ms, p99 {:.3} ms) | \
         Static-Cached: {:.1} FPS (avg {:.3} ms, hits={}/60) | Draws={} (sprites={}) | Instances={} | Planes={} | \
         Textures={} | AtlasLayers={}/{} | Evictions={}",
        gpu.info.adapter_name,
        gpu.info.backend,
        gpu.info.device_type,
        active_fps,
        active_summary.mean,
        active_summary.p50,
        active_summary.p99,
        static_fps,
        static_summary.mean,
        cache_hits,
        active_tel.draw_calls,
        active_tel.sprite_draw_calls,
        active_tel.sprite_instances,
        active_tel.active_planes,
        active_tel.uploaded_textures,
        active_tel.mega_atlas.active_layers,
        active_tel.mega_atlas.max_layers,
        active_tel.atlas_evictions,
    );

    assert!(gpu.info.is_discrete_gpu());
    assert_eq!(active_tel.atlas_evictions, 0, "Mega-Atlas MUST have 0 evictions for 307 sheets!");
    assert_eq!(active_tel.mega_atlas.evictions, 0);
    assert!(
        active_tel.mega_atlas.active_layers > 16,
        "307 Cafeteria sheets must exceed old 16-layer ceiling (got {} layers)",
        active_tel.mega_atlas.active_layers
    );
    assert!(active_tel.uploaded_textures >= TEXTURE_COUNT);
    assert!(active_tel.sprite_instances >= 3900);
    assert!(active_tel.active_planes >= 80);
    assert!(
        active_summary.mean < 5.5,
        "Active panning+animating Cafeteria avg frame time must be < 5.5 ms (>= 180 FPS), got {:.3} ms ({:.1} FPS)",
        active_summary.mean,
        active_fps
    );
    assert_eq!(cache_hits, 60, "Static frames must hit the output_target GPU skip cache");
}

#[test]
fn ghost_orbit_polar_rotation_animate_gpu_verification() {
    use dmrun_client::protocol::{AnimStep, AnimTrack};
    use dmrun_client::render::{GpuContext, RenderSettings, WgpuCompositor};
    use dmrun_client::scene::{DecodedSpriteSheet, DpiScale};

    let gpu = GpuContext::initialize_headless()
        .expect("headless GPU required for ghost orbit verification");
    let mut comp = WgpuCompositor::new(&gpu.device, &gpu.queue, 128, 128);
    let assets = AssetManager::new(16);

    // 16x16 bright cyan ghost sprite
    let mut rgba = Vec::with_capacity(16 * 16 * 4);
    for _ in 0..(16 * 16) {
        rgba.extend_from_slice(&[0, 240, 255, 255]);
    }
    assets.insert_sheet(DecodedSpriteSheet {
        path: "ghost.dmi".into(),
        width: 16,
        height: 16,
        rgba,
        meta: DmiMetadata {
            width: 16,
            height: 16,
            ..Default::default()
        },
    });

    let radius = 24.0f32;
    let orbit_mat = |deg: f32| -> serde_json::Value {
        let r = deg.to_radians();
        // Translate(0, radius) then Turn(deg)
        json!([r.cos(), r.sin(), radius * r.sin(), -r.sin(), r.cos(), radius * r.cos()])
    };

    let view = DecodedView {
        is_delta: false,
        mob_id: None,
        eye_id: None,
        eye_step: None,
        eye_pixel: [0.0, 0.0],
        client_anim: None,
        eye_glide: None,
        eye_mount: None,
        sight_shade: None,
        sight_opaque: None,
        ack_seq: None,
        eye_step_frac: None,
        sight_solid_opaque: None,
        visible_lights: None,
        sight_turf_opaque: None,
        sight_flags: 0,
        cx: 1,
        cy: 1,
        cz: Some(1),
        rx: 1,
        ry: 1,
        wt: Some(0.0),
        tl: 0.5,
        pipeline: true,
        atoms: vec![AtomRow {
            id: 77,
            x: 1,
            y: 1,
            rank: 2,
            name: "orbiting_ghost".into(),
            app: Arc::new(App {
                i: Some("ghost.dmi".into()),
                p: Some(0),
                x: Some(8.0), // center 16x16 ghost inside 32x32 center tile -> logical (48, 48)
                y: Some(8.0),
                an: Some(vec![AnimTrack {
                    s: 0.0,
                    l: Some(-1), // infinite orbit!
                    parallel: Some(false),
                    mode: None,
                    st: vec![
                        AnimStep {
                            t: 10.0,
                            e: 0,
                            f: None,
                            v: vec![json!(["tr", orbit_mat(0.0), orbit_mat(120.0)])],
                        },
                        AnimStep {
                            t: 10.0,
                            e: 0,
                            f: None,
                            v: vec![json!(["tr", orbit_mat(120.0), orbit_mat(240.0)])],
                        },
                        AnimStep {
                            t: 10.0,
                            e: 0,
                            f: None,
                            v: vec![json!(["tr", orbit_mat(240.0), orbit_mat(0.0)])],
                        },
                    ],
                }]),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
        }],
        screen: vec![],
    };

    let mut cam = CameraFollow::new(false);
    cam.on_view(&view, 0.0);
    let mut settings = RenderSettings::default();
    settings.fog_of_war = false;

    let sample_centroid = |comp: &mut WgpuCompositor, wt: f64| -> (f32, f32, usize) {
        comp.set_world_time(wt);
        let mut enc = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("ghost_orbit_sample"),
            });
        comp.render_scene(
            &gpu.device,
            &gpu.queue,
            &mut enc,
            Some(&view),
            &cam,
            &assets,
            &settings,
            DpiScale::new(1.0),
            wt * 100.0,
            wt,
        );
        gpu.queue.submit(Some(enc.finish()));
        let (w, h, pixels) = comp.readback_output_rgba(&gpu.device, &gpu.queue).unwrap();
        let mut sx = 0.0f64;
        let mut sy = 0.0f64;
        let mut count = 0usize;
        for y in 0..h {
            for x in 0..w {
                let off = ((y * w + x) * 4) as usize;
                // Bright cyan ghost pixels (G > 180 && B > 200 && R < 40)
                if pixels[off] < 40 && pixels[off + 1] > 180 && pixels[off + 2] > 200 {
                    sx += f64::from(x);
                    sy += f64::from(y);
                    count += 1;
                }
            }
        }
        assert!(count > 100, "ghost pixels must be visible at wt={wt} (count={count})");
        ((sx / count as f64) as f32, (sy / count as f64) as f32, count)
    };

    // Sample across 3 orbital phases (0°, 120°, 240°) AND verify infinite-loop wrap at 5 full revolutions (wt=150.0)!
    let c0 = sample_centroid(&mut comp, 0.0);
    let c1 = sample_centroid(&mut comp, 10.0); // 1/3 revolution (120°)
    let c2 = sample_centroid(&mut comp, 20.0); // 2/3 revolution (240°)
    let c_wrap = sample_centroid(&mut comp, 150.0); // 5 full revolutions -> back to 0°!

    let dist = |a: (f32, f32, usize), b: (f32, f32, usize)| -> f32 {
        ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
    };
    assert!(
        dist(c0, c1) > 25.0 && dist(c1, c2) > 25.0 && dist(c2, c0) > 25.0,
        "orbiting ghost must visibly revolve around orbit perimeter: c0={c0:?}, c1={c1:?}, c2={c2:?}"
    );
    assert!(
        dist(c0, c_wrap) < 1.5,
        "infinite loop (-1) must wrap cleanly back to start position: c0={c0:?}, c_wrap={c_wrap:?}"
    );
}

#[test]
fn hud_screen_animate_pixel_y_alpha_color_gpu_verification() {
    use dmrun_client::protocol::{AnimStep, AnimTrack, ScreenObjRow, WireColor};
    use dmrun_client::render::{GpuContext, RenderSettings, WgpuCompositor};
    use dmrun_client::scene::{DecodedSpriteSheet, DpiScale};

    let gpu = GpuContext::initialize_headless()
        .expect("headless GPU required for HUD animation verification");
    let mut comp = WgpuCompositor::new(&gpu.device, &gpu.queue, 96, 96);
    let assets = AssetManager::new(16);

    let mut white_rgba = Vec::with_capacity(32 * 32 * 4);
    for _ in 0..(32 * 32) {
        white_rgba.extend_from_slice(&[255, 255, 255, 255]);
    }
    assets.insert_sheet(DecodedSpriteSheet {
        path: "hud_box.dmi".into(),
        width: 32,
        height: 32,
        rgba: white_rgba,
        meta: DmiMetadata {
            width: 32,
            height: 32,
            ..Default::default()
        },
    });

    // HUD sprite at `1,1` (bottom-left logical 0..32, 0..32) animating pixel_y 0->64, alpha 80->255, color #ff0000->#00ff00
    let view = DecodedView {
        is_delta: false,
        mob_id: None,
        eye_id: None,
        eye_step: None,
        eye_pixel: [0.0, 0.0],
        client_anim: None,
        eye_glide: None,
        eye_mount: None,
        sight_shade: None,
        sight_opaque: None,
        ack_seq: None,
        eye_step_frac: None,
        sight_solid_opaque: None,
        visible_lights: None,
        sight_turf_opaque: None,
        sight_flags: 0,
        cx: 1,
        cy: 1,
        cz: Some(1),
        rx: 1,
        ry: 1,
        wt: Some(0.0),
        tl: 0.5,
        pipeline: false,
        atoms: vec![],
        screen: vec![ScreenObjRow {
            id: 900,
            name: "animated_hud_alert".into(),
            screen_loc: "1,1".into(),
            app: Arc::new(App {
                i: Some("hud_box.dmi".into()),
                y: Some(64.0),
                a: Some(255.0),
                c: Some(WireColor::Hex("#00ff00".into())),
                an: Some(vec![AnimTrack {
                    s: 0.0,
                    l: Some(1),
                    parallel: Some(false),
                    mode: None,
                    st: vec![AnimStep {
                        t: 10.0,
                        e: 0,
                        f: None,
                        v: vec![
                            json!(["y", 0.0, 64.0]),
                            json!(["a", 80.0, 255.0]),
                            json!(["c", "#ff0000", "#00ff00"]),
                        ],
                    }],
                }]),
                ..Default::default()
            }),
        }],
    };

    let mut cam = CameraFollow::new(false);
    cam.on_view(&view, 0.0);
    let mut settings = RenderSettings::default();
    settings.fog_of_war = false;

    let render_at = |comp: &mut WgpuCompositor, wt: f64| -> Vec<u8> {
        comp.set_world_time(wt);
        let mut enc = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("hud_anim_frame"),
            });
        comp.render_scene(
            &gpu.device,
            &gpu.queue,
            &mut enc,
            Some(&view),
            &cam,
            &assets,
            &settings,
            DpiScale::new(1.0),
            wt * 100.0,
            wt,
        );
        gpu.queue.submit(Some(enc.finish()));
        comp.readback_output_rgba(&gpu.device, &gpu.queue).unwrap().2
    };

    // Note: texture row y=0 is TOP of viewport (logical y=96); row y=80 is BOTTOM (logical y=16)!
    let px = |buf: &[u8], x: u32, y: u32| -> [u8; 4] {
        let off = ((y * 96 + x) * 4) as usize;
        [buf[off], buf[off + 1], buf[off + 2], buf[off + 3]]
    };

    let f0 = render_at(&mut comp, 0.0);
    let f5 = render_at(&mut comp, 5.0);
    let f10 = render_at(&mut comp, 10.0);

    // t=0: dim red at bottom (x=16, row=80)
    let bot0 = px(&f0, 16, 80);
    assert!(
        bot0[0] > 60 && bot0[0] < 130 && bot0[1] < 25,
        "t=0 HUD must be dim red at bottom, got {bot0:?}"
    );
    // t=5: mid yellow-orange at middle (x=16, row=48)
    let mid5 = px(&f5, 16, 48);
    assert!(
        mid5[0] > 60 && mid5[1] > 60,
        "t=5 HUD must have animated upward & blended R+G color, got {mid5:?}"
    );
    // t=10: bright opaque green at top (x=16, row=16), and bottom is back to background!
    let top10 = px(&f10, 16, 16);
    let bot10 = px(&f10, 16, 80);
    assert!(
        top10[1] > 230 && top10[0] < 20,
        "t=10 HUD must reach top as bright green, got {top10:?}"
    );
    assert!(
        bot10[0] < 30 && bot10[1] < 30,
        "t=10 bottom tile must no longer hold HUD sprite, got {bot10:?}"
    );
}

#[test]
fn flick_temporary_state_override_and_restore_gpu_verification() {
    use dmrun_client::protocol::FlickMsg;
    use dmrun_client::render::{GpuContext, RenderSettings, WgpuCompositor};
    use dmrun_client::scene::{DecodedSpriteSheet, DpiScale};

    let gpu = GpuContext::initialize_headless()
        .expect("headless GPU required for flick verification");
    let mut comp = WgpuCompositor::new(&gpu.device, &gpu.queue, 96, 96);
    let assets = AssetManager::new(16);

    // 64x32 2-state DMI sheet: col 0 ("idle") = blue, col 1 ("spark") = bright yellow (delay 4.0ds = 0.4s)
    let mut rgba = vec![0u8; 64 * 32 * 4];
    for y in 0..32usize {
        for x in 0..64usize {
            let off = (y * 64 + x) * 4;
            if x < 32 {
                rgba[off..off + 4].copy_from_slice(&[20, 60, 230, 255]); // idle: blue
            } else {
                rgba[off..off + 4].copy_from_slice(&[250, 235, 20, 255]); // spark: yellow
            }
        }
    }
    let mut states = HashMap::new();
    states.insert(
        "idle".to_string(),
        DmiState {
            name: "idle".to_string(),
            dirs: 1,
            frames: 1,
            delays: vec![1.0],
            rewind: false,
            movement: false,
            loop_count: 0,
            first_frame: 0,
        },
    );
    states.insert(
        "spark".to_string(),
        DmiState {
            name: "spark".to_string(),
            dirs: 1,
            frames: 1,
            delays: vec![4.0], // 0.4 seconds
            rewind: false,
            movement: false,
            loop_count: 0,
            first_frame: 1,
        },
    );
    assets.insert_sheet(DecodedSpriteSheet {
        path: "machine.dmi".into(),
        width: 64,
        height: 32,
        rgba,
        meta: DmiMetadata {
            version: "4.0".into(),
            width: 32,
            height: 32,
            states,
            total_frames: 2,
        },
    });

    let view = DecodedView {
        is_delta: false,
        mob_id: None,
        eye_id: None,
        eye_step: None,
        eye_pixel: [0.0, 0.0],
        client_anim: None,
        eye_glide: None,
        eye_mount: None,
        sight_shade: None,
        sight_opaque: None,
        ack_seq: None,
        eye_step_frac: None,
        sight_solid_opaque: None,
        visible_lights: None,
        sight_turf_opaque: None,
        sight_flags: 0,
        cx: 1,
        cy: 1,
        cz: Some(1),
        rx: 1,
        ry: 1,
        wt: Some(0.0),
        tl: 0.5,
        pipeline: false,
        atoms: vec![AtomRow {
            id: 555,
            x: 1,
            y: 1,
            rank: 1,
            name: "vending_machine".into(),
            app: Arc::new(App {
                i: Some("machine.dmi".into()),
                s: Some("idle".into()),
                p: Some(0),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
        }],
        screen: vec![],
    };

    let mut cam = CameraFollow::new(false);
    cam.on_view(&view, 0.0);
    let mut settings = RenderSettings::default();
    settings.fog_of_war = false;
    comp.notify_view_revision(1);

    let sample_center = |comp: &mut WgpuCompositor, now_ms: f64| -> [u8; 4] {
        let mut enc = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("flick_sample"),
            });
        comp.render_scene(
            &gpu.device,
            &gpu.queue,
            &mut enc,
            Some(&view),
            &cam,
            &assets,
            &settings,
            DpiScale::new(1.0),
            now_ms,
            now_ms * 0.01,
        );
        gpu.queue.submit(Some(enc.finish()));
        let (w, _, buf) = comp.readback_output_rgba(&gpu.device, &gpu.queue).unwrap();
        let off = ((48 * w + 48) * 4) as usize;
        [buf[off], buf[off + 1], buf[off + 2], buf[off + 3]]
    };

    // 1. Before flick: blue "idle" state
    let before = sample_center(&mut comp, 0.0);
    assert!(
        before[2] > 200 && before[0] < 40,
        "before flick must render blue idle state, got {before:?}"
    );

    // 2. Apply flick("spark", atom 555) at t = 1.0s (duration = 0.4s from DMI metadata!)
    comp.apply_flick_with_assets(
        &FlickMsg {
            id: 555,
            kind: "state".into(),
            value: "spark".into(),
            icon: None,
        },
        Some(&view),
        &assets,
        1.0,
    );
    let during = sample_center(&mut comp, 1150.0); // t = 1.15s < 1.4s -> yellow!
    assert!(
        during[0] > 220 && during[1] > 200 && during[2] < 40,
        "during active flick must render yellow spark state, got {during:?}"
    );

    // 3. After flick duration expires (t = 1.5s > 1.4s): cleanly restored to blue "idle"!
    let after = sample_center(&mut comp, 1500.0);
    assert!(
        after[2] > 200 && after[0] < 40,
        "after flick expires must restore original blue idle state, got {after:?}"
    );
}

#[test]
fn bug4_offcenter_sprite_rays_anchor_on_group_pivot_not_viewport_center() {
    use dmrun_client::protocol::{AppearanceFilter, ThresholdValue, WireColor};
    use dmrun_client::render::{GpuContext, RenderSettings, WgpuCompositor};
    use dmrun_client::scene::{DecodedSpriteSheet, DpiScale};

    let gpu = GpuContext::initialize_headless()
        .expect("headless GPU required for Bug 4 rays verification");
    let mut comp = WgpuCompositor::new(&gpu.device, &gpu.queue, 160, 160);
    let assets = AssetManager::new(16);

    let solid = |rgba_px: [u8; 4]| -> Vec<u8> {
        let mut buf = Vec::with_capacity(32 * 32 * 4);
        for _ in 0..(32 * 32) {
            buf.extend_from_slice(&rgba_px);
        }
        buf
    };
    let make_sheet = |path: &str, rgba: Vec<u8>| DecodedSpriteSheet {
        path: path.into(),
        width: 32,
        height: 32,
        rgba,
        meta: DmiMetadata {
            version: "4.0".into(),
            width: 32,
            height: 32,
            states: HashMap::new(),
            total_frames: 1,
        },
    };
    assets.insert_sheet(make_sheet("crystal.dmi", solid([20, 180, 220, 255])));
    assets.insert_sheet(make_sheet("ghost.dmi", solid([220, 220, 220, 255])));

    // 5x5 tile viewport (160x160): center tile (10,10) = viewport center (80,80);
    // Supermatter crystal at off-center tile (8,10) = logical [0..32, 64..96], pivot = (16, 80).
    let view = DecodedView {
        is_delta: false,
        mob_id: None,
        eye_id: None,
        eye_step: None,
        eye_pixel: [0.0, 0.0],
        client_anim: None,
        eye_glide: None,
        eye_mount: None,
        sight_shade: None,
        sight_opaque: None,
        ack_seq: None,
        eye_step_frac: None,
        sight_solid_opaque: None,
        visible_lights: None,
        sight_turf_opaque: None,
        sight_flags: 0,
        cx: 10,
        cy: 10,
        cz: Some(1),
        rx: 2,
        ry: 2,
        wt: Some(0.0),
        tl: 0.5,
        pipeline: true,
        atoms: vec![
            AtomRow {
                id: 1,
                x: 8,
                y: 10,
                rank: 1,
                name: "supermatter".into(),
                app: Arc::new(App {
                    i: Some("crystal.dmi".into()),
                    p: Some(0),
                    filters: Some(vec![AppearanceFilter {
                        filter_type: Some("rays".into()),
                        size: Some(36.0),
                        density: Some(12.0),
                        threshold: Some(ThresholdValue::Num(0.0)),
                        factor: Some(0.0),
                        color: Some(WireColor::Hex("#ff0000".into())),
                        flags: Some(3),
                        ..Default::default()
                    }]),
                    ..Default::default()
                }),
                glide: None,
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
            },
            AtomRow {
                id: 2,
                x: 10,
                y: 10,
                rank: 2,
                name: "ghost".into(),
                app: Arc::new(App {
                    i: Some("ghost.dmi".into()),
                    p: Some(0),
                    ..Default::default()
                }),
                glide: None,
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
            },
        ],
        screen: vec![],
    };

    let mut cam = CameraFollow::new(false);
    cam.on_view(&view, 0.0);
    let mut settings = RenderSettings::default();
    settings.fog_of_war = false;
    comp.notify_view_revision(1);

    let mut enc = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("bug4_rays"),
        });
    comp.render_scene(
        &gpu.device,
        &gpu.queue,
        &mut enc,
        Some(&view),
        &cam,
        &assets,
        &settings,
        DpiScale::new(1.0),
        0.0,
        0.0,
    );
    gpu.queue.submit(Some(enc.finish()));
    let (w, _, buf) = comp.readback_output_rgba(&gpu.device, &gpu.queue).unwrap();
    let px = |x: u32, y: u32| -> [u8; 4] {
        let off = ((y * w + x) * 4) as usize;
        [buf[off], buf[off + 1], buf[off + 2], buf[off + 3]]
    };

    // Sample a ring 20px outside the off-center crystal center (16, 80) -> must have bright red rays!
    let mut crystal_red_max = 0u8;
    for dy in -22i32..=22 {
        let x = 36u32;
        let y = (80 + dy) as u32;
        let p = px(x, y);
        if p[0] > p[1].saturating_add(20) {
            crystal_red_max = crystal_red_max.max(p[0]);
        }
    }
    assert!(
        crystal_red_max > 35,
        "rays must emanate around off-center crystal pivot (16, 80), got max red={crystal_red_max}"
    );

    // Sample a ring 20px outside the ghost at viewport center (80, 80) -> must have ZERO red rays!
    let mut ghost_red_max = 0u8;
    for dy in -22i32..=22 {
        let x = 100u32;
        let y = (80 + dy) as u32;
        let p = px(x, y);
        ghost_red_max = ghost_red_max.max(p[0]);
    }
    assert!(
        ghost_red_max < 15,
        "ghost at viewport center must NOT emit Supermatter red rays, got max red={ghost_red_max}"
    );
}

#[test]
fn bug7_offcenter_canister_alpha_mask_and_inset_overlay_do_not_bleed() {
    use dmrun_client::protocol::AppearanceFilter;
    use dmrun_client::render::{GpuContext, RenderSettings, WgpuCompositor};
    use dmrun_client::scene::{DecodedSpriteSheet, DpiScale};

    let gpu = GpuContext::initialize_headless()
        .expect("headless GPU required for Bug 7 canister mask verification");
    let mut comp = WgpuCompositor::new(&gpu.device, &gpu.queue, 160, 160);
    let assets = AssetManager::new(16);

    let make_sheet = |path: &str, rgba: Vec<u8>| DecodedSpriteSheet {
        path: path.into(),
        width: 32,
        height: 32,
        rgba,
        meta: DmiMetadata {
            version: "4.0".into(),
            width: 32,
            height: 32,
            states: HashMap::new(),
            total_frames: 1,
        },
    };
    let solid = |px: [u8; 4]| -> Vec<u8> { px.repeat(32 * 32) };

    // Canister viewing-port mask: opaque ONLY in 8x8 box at PNG rows 20..28, cols 4..12.
    let mut mask_rgba = vec![0u8; 32 * 32 * 4];
    for y in 20..28usize {
        for x in 4..12usize {
            let off = (y * 32 + x) * 4;
            mask_rgba[off..off + 4].copy_from_slice(&[255, 255, 255, 255]);
        }
    }
    // KEEP_TOGETHER parent body silhouette: opaque blue ONLY in 8x8 center box (rows 12..20, cols 12..20).
    let mut body_rgba = vec![0u8; 32 * 32 * 4];
    for y in 12..20usize {
        for x in 12..20usize {
            let off = (y * 32 + x) * 4;
            body_rgba[off..off + 4].copy_from_slice(&[20, 40, 220, 255]);
        }
    }

    assets.insert_sheet(make_sheet("floor.dmi", solid([20, 180, 20, 255])));
    assets.insert_sheet(make_sheet("gas.dmi", solid([245, 245, 245, 255])));
    assets.insert_sheet(make_sheet("window_mask.dmi", mask_rgba));
    assets.insert_sheet(make_sheet("body.dmi", body_rgba));
    assets.insert_sheet(make_sheet("blood.dmi", solid([240, 20, 20, 255])));

    let mut atoms = Vec::new();
    let mut id_counter = 10u64;
    for ty in 8..=12 {
        for tx in 8..=12 {
            atoms.push(AtomRow {
                id: id_counter,
                x: tx,
                y: ty,
                rank: 0,
                name: "floor".into(),
                app: Arc::new(App {
                    i: Some("floor.dmi".into()),
                    p: Some(0),
                    ..Default::default()
                }),
                glide: None,
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
            });
            id_counter += 1;
        }
    }
    // 1. Off-center canister at tile (8, 10) with nested alpha-filtered gas overlay.
    atoms.push(AtomRow {
        id: 1001,
        x: 8,
        y: 10,
        rank: 1,
        name: "canister".into(),
        app: Arc::new(App {
            p: Some(0),
            o: Some(vec![App {
                i: Some("gas.dmi".into()),
                l: Some(-1.0),
                filters: Some(vec![AppearanceFilter {
                    filter_type: Some("alpha".into()),
                    icon: Some("window_mask.dmi".into()),
                    ..Default::default()
                }]),
                ..Default::default()
            }]),
            ..Default::default()
        }),
        glide: None,
        loc: None,
        anchor_x: None,
        anchor_y: None,
        loc_mouse: None,
        loc_plane: None,
    });
    // 2. Off-center KEEP_TOGETHER atom at tile (12, 10) with BLEND_INSET_OVERLAY (b=5) blood overlay.
    atoms.push(AtomRow {
        id: 1002,
        x: 12,
        y: 10,
        rank: 1,
        name: "bloodied_mob".into(),
        app: Arc::new(App {
            i: Some("body.dmi".into()),
            f: Some(32), // KEEP_TOGETHER
            p: Some(0),
            o: Some(vec![App {
                i: Some("blood.dmi".into()),
                b: Some(5), // BLEND_INSET_OVERLAY
                l: Some(-1.0),
                ..Default::default()
            }]),
            ..Default::default()
        }),
        glide: None,
        loc: None,
        anchor_x: None,
        anchor_y: None,
        loc_mouse: None,
        loc_plane: None,
    });

    let view = DecodedView {
        is_delta: false,
        mob_id: None,
        eye_id: None,
        eye_step: None,
        eye_pixel: [0.0, 0.0],
        client_anim: None,
        eye_glide: None,
        eye_mount: None,
        sight_shade: None,
        sight_opaque: None,
        ack_seq: None,
        eye_step_frac: None,
        sight_solid_opaque: None,
        visible_lights: None,
        sight_turf_opaque: None,
        sight_flags: 0,
        cx: 10,
        cy: 10,
        cz: Some(1),
        rx: 2,
        ry: 2,
        wt: Some(0.0),
        tl: 0.5,
        pipeline: true,
        atoms,
        screen: vec![],
    };

    let mut cam = CameraFollow::new(false);
    cam.on_view(&view, 0.0);
    let mut settings = RenderSettings::default();
    settings.fog_of_war = false;
    comp.notify_view_revision(1);

    let mut enc = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("bug7_canister_mask"),
        });
    comp.render_scene(
        &gpu.device,
        &gpu.queue,
        &mut enc,
        Some(&view),
        &cam,
        &assets,
        &settings,
        DpiScale::new(1.0),
        0.0,
        0.0,
    );
    gpu.queue.submit(Some(enc.finish()));
    let (w, _, buf) = comp.readback_output_rgba(&gpu.device, &gpu.queue).unwrap();
    let px = |x: u32, y: u32| -> [u8; 4] {
        let off = ((y * w + x) * 4) as usize;
        [buf[off], buf[off + 1], buf[off + 2], buf[off + 3]]
    };

    // Canister tile (8, 10) occupies cols 0..32, framebuffer rows 64..96.
    // Inside viewing port (PNG row 24 -> fb row 88, col 8): white gas visible!
    let in_port = px(8, 88);
    assert!(
        in_port[0] > 210 && in_port[1] > 210 && in_port[2] > 210,
        "gas must be visible inside off-center canister viewing port, got {in_port:?}"
    );
    // Outside viewing port on same tile (PNG row 4 -> fb row 68, col 28): green floor, NO gas bleed!
    let out_port = px(28, 68);
    assert!(
        out_port[1] > 150 && out_port[0] < 40 && out_port[2] < 40,
        "gas must NOT bleed outside canister viewing port onto floor, got {out_port:?}"
    );

    // BLEND_INSET_OVERLAY tile (12, 10) occupies cols 128..160, framebuffer rows 64..96.
    // Inside 8x8 body silhouette (fb row 80, col 144): red inset blood!
    let in_body = px(144, 80);
    assert!(
        in_body[0] > 200 && in_body[1] < 40,
        "BLEND_INSET_OVERLAY must paint inside KEEP_TOGETHER body silhouette, got {in_body:?}"
    );
    // Outside body silhouette on same tile (fb row 68, col 132): pure green floor, NO red bleed!
    let out_body = px(132, 68);
    assert!(
        out_body[1] > 150 && out_body[0] < 40,
        "BLEND_INSET_OVERLAY must NOT bleed onto floor outside KEEP_TOGETHER body, got {out_body:?}"
    );
}

#[test]
fn bug6_keep_together_parallax_offscreen_child_translated_onscreen_not_white() {
    use dmrun_client::protocol::ScreenObjRow;
    use dmrun_client::render::{GpuContext, RenderSettings, WgpuCompositor};
    use dmrun_client::scene::{DecodedSpriteSheet, DpiScale};

    let gpu = GpuContext::initialize_headless()
        .expect("headless GPU required for Bug 6 shuttle parallax verification");
    let mut comp = WgpuCompositor::new(&gpu.device, &gpu.queue, 480, 480);
    let assets = AssetManager::new(16);

    let make_480 = |path: &str, px: [u8; 4]| DecodedSpriteSheet {
        path: path.into(),
        width: 480,
        height: 480,
        rgba: px.repeat(480 * 480),
        meta: DmiMetadata {
            version: "4.0".into(),
            width: 480,
            height: 480,
            states: HashMap::new(),
            total_frames: 1,
        },
    };
    assets.insert_sheet(make_480("white_space.dmi", [255, 255, 255, 255]));
    assets.insert_sheet(make_480("starfield.dmi", [14, 22, 54, 255]));

    // 15x15 tile viewport (480x480): pure white space background on plane 0,
    // plus KEEP_TOGETHER parallax layer on plane 1 with an offscreen child tile at
    // `pixel_z = -480` and `transform = Translate(0, +380)` (shuttle moving NORTH).
    let view = DecodedView {
        is_delta: false,
        mob_id: None,
        eye_id: None,
        eye_step: None,
        eye_pixel: [0.0, 0.0],
        client_anim: None,
        eye_glide: None,
        eye_mount: None,
        sight_shade: None,
        sight_opaque: None,
        ack_seq: None,
        eye_step_frac: None,
        sight_solid_opaque: None,
        visible_lights: None,
        sight_turf_opaque: None,
        sight_flags: 0,
        cx: 8,
        cy: 8,
        cz: Some(1),
        rx: 7,
        ry: 7,
        wt: Some(0.0),
        tl: 0.5,
        pipeline: true,
        atoms: vec![],
        screen: vec![
            ScreenObjRow {
                id: 1,
                screen_loc: "1,1".into(),
                name: "space_backdrop".into(),
                app: Arc::new(App {
                    i: Some("white_space.dmi".into()),
                    p: Some(0),
                    ..Default::default()
                }),
            },
            ScreenObjRow {
                id: 2,
                screen_loc: "1,1".into(),
                name: "parallax_layer".into(),
                app: Arc::new(App {
                    i: Some("starfield.dmi".into()),
                    f: Some(32), // KEEP_TOGETHER
                    p: Some(1),
                    tr: Some([1.0, 0.0, 0.0, 0.0, 1.0, 380.0]),
                    o: Some(vec![App {
                        i: Some("starfield.dmi".into()),
                        z: Some(-480.0), // offscreen below viewport before Translate(0, +380)!
                        l: Some(-1.0),
                        ..Default::default()
                    }]),
                    ..Default::default()
                }),
            },
        ],
    };

    let mut cam = CameraFollow::new(false);
    cam.on_view(&view, 0.0);
    let mut settings = RenderSettings::default();
    settings.fog_of_war = false;
    comp.notify_view_revision(1);

    let mut enc = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("bug6_parallax"),
        });
    comp.render_scene(
        &gpu.device,
        &gpu.queue,
        &mut enc,
        Some(&view),
        &cam,
        &assets,
        &settings,
        DpiScale::new(1.0),
        0.0,
        0.0,
    );
    gpu.queue.submit(Some(enc.finish()));
    let (w, _, buf) = comp.readback_output_rgba(&gpu.device, &gpu.queue).unwrap();
    let px = |x: u32, y: u32| -> [u8; 4] {
        let off = ((y * w + x) * 4) as usize;
        [buf[off], buf[off + 1], buf[off + 2], buf[off + 3]]
    };

    // Top 20% (fb row 40, logical y=440) AND bottom 80% (fb rows 240, 440) must all show
    // dark navy starfield, NEVER clipped to pure white space turf!
    for &(label, row) in &[("top", 40u32), ("middle", 240u32), ("bottom", 440u32)] {
        let p = px(240, row);
        assert!(
            p[0] < 40 && p[1] < 40 && p[2] > 35 && p[2] < 80,
            "Bug 6 regression: {label} row={row} must show translated starfield, not white turf; got {p:?}"
        );
    }
}

#[test]
fn bug3_unloaded_fetching_sprite_emits_zero_opaque_black_pixels() {
    use dmrun_client::render::{GpuContext, RenderSettings, WgpuCompositor};
    use dmrun_client::scene::{DecodedSpriteSheet, DpiScale};

    let gpu = GpuContext::initialize_headless()
        .expect("headless GPU required for Bug 3 loading-placeholder verification");
    let mut comp = WgpuCompositor::new(&gpu.device, &gpu.queue, 96, 96);
    let assets = AssetManager::new(16);

    assets.insert_sheet(DecodedSpriteSheet {
        path: "cyan_floor.dmi".into(),
        width: 32,
        height: 32,
        rgba: [40u8, 200, 220, 255].repeat(32 * 32),
        meta: DmiMetadata {
            version: "4.0".into(),
            width: 32,
            height: 32,
            states: HashMap::new(),
            total_frames: 1,
        },
    });

    for pipeline in [false, true] {
        let view = DecodedView {
            is_delta: false,
            mob_id: None,
            eye_id: None,
            eye_step: None,
            eye_pixel: [0.0, 0.0],
            client_anim: None,
            eye_glide: None,
            eye_mount: None,
            sight_shade: None,
            sight_opaque: None,
            ack_seq: None,
            eye_step_frac: None,
            sight_solid_opaque: None,
            visible_lights: None,
            sight_turf_opaque: None,
            sight_flags: 0,
            cx: 1,
            cy: 1,
            cz: Some(1),
            rx: 1,
            ry: 1,
            wt: Some(0.0),
            tl: 0.5,
            pipeline,
            atoms: vec![
                AtomRow {
                    id: 1,
                    x: 1,
                    y: 1,
                    rank: 0,
                    name: "floor".into(),
                    app: Arc::new(App {
                        i: Some("cyan_floor.dmi".into()),
                        p: Some(0),
                        ..Default::default()
                    }),
                    glide: None,
                    loc: None,
                    anchor_x: None,
                    anchor_y: None,
                    loc_mouse: None,
                    loc_plane: None,
                },
                AtomRow {
                    id: 2,
                    x: 1,
                    y: 1,
                    rank: 1,
                    name: "quantum_sparks".into(),
                    app: Arc::new(App {
                        i: Some("icons/effects/not_loaded_yet.dmi".into()),
                        s: Some("sparks".into()),
                        p: Some(0),
                        ..Default::default()
                    }),
                    glide: None,
                    loc: None,
                    anchor_x: None,
                    anchor_y: None,
                    loc_mouse: None,
                    loc_plane: None,
                },
            ],
            screen: vec![],
        };

        let mut cam = CameraFollow::new(false);
        cam.on_view(&view, 0.0);
        let mut settings = RenderSettings::default();
        settings.fog_of_war = false;
        comp.notify_view_revision(if pipeline { 2 } else { 1 });

        let mut enc = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("bug3_unloaded"),
            });
        comp.render_scene(
            &gpu.device,
            &gpu.queue,
            &mut enc,
            Some(&view),
            &cam,
            &assets,
            &settings,
            DpiScale::new(1.0),
            0.0,
            0.0,
        );
        gpu.queue.submit(Some(enc.finish()));
        let (w, _, buf) = comp.readback_output_rgba(&gpu.device, &gpu.queue).unwrap();
        let off = ((48 * w + 48) * 4) as usize;
        let center = [buf[off], buf[off + 1], buf[off + 2], buf[off + 3]];
        assert!(
            center[0] < 60 && center[1] > 180 && center[2] > 200,
            "Bug 3 regression (pipeline={pipeline}): unloaded sprite drew dark placeholder instead of floor; got {center:?}"
        );
    }
}

#[test]
fn bug5_same_plane_star_target_prerendered_before_world_relay() {
    use dmrun_client::render::{GpuContext, RenderSettings, WgpuCompositor};
    use dmrun_client::scene::{DecodedSpriteSheet, DpiScale};

    let gpu = GpuContext::initialize_headless()
        .expect("headless GPU required for Bug 5 same-plane star target verification");
    let mut comp = WgpuCompositor::new(&gpu.device, &gpu.queue, 96, 96);
    let assets = AssetManager::new(16);

    assets.insert_sheet(DecodedSpriteSheet {
        path: "starlight_blue.dmi".into(),
        width: 32,
        height: 32,
        rgba: [30u8, 80, 210, 255].repeat(32 * 32),
        meta: DmiMetadata {
            version: "4.0".into(),
            width: 32,
            height: 32,
            states: HashMap::new(),
            total_frames: 1,
        },
    });
    assets.insert_sheet(DecodedSpriteSheet {
        path: "dummy_extra.dmi".into(),
        width: 32,
        height: 32,
        rgba: [220u8, 40, 40, 255].repeat(32 * 32),
        meta: DmiMetadata {
            version: "4.0".into(),
            width: 32,
            height: 32,
            states: HashMap::new(),
            total_frames: 1,
        },
    });

    // Frame 1 & Frame 2 alternate an unrelated sprite target (`*a_ephemeral_target`) so
    // `*space_overlay_target0` shifts slot index across frames (reproducing departing-atom slot churn).
    for (frame_idx, add_churn_target) in [(1u64, false), (2u64, true), (3u64, false)] {
        let mut screen = vec![
            // Same plane (10) screen producer (`screen = true` sorts AFTER world relay `screen = false`!).
            ScreenObjRow {
                id: 100,
                screen_loc: "1,1".into(),
                name: "starlight_object".into(),
                app: Arc::new(App {
                    i: Some("starlight_blue.dmi".into()),
                    p: Some(10),
                    l: Some(15.0),
                    rt: Some("*space_overlay_target0".into()),
                    ..Default::default()
                }),
            },
        ];
        if add_churn_target {
            screen.push(ScreenObjRow {
                id: 101,
                screen_loc: "1,1".into(),
                name: "ephemeral_target".into(),
                app: Arc::new(App {
                    i: Some("dummy_extra.dmi".into()),
                    p: Some(10),
                    l: Some(14.0),
                    rt: Some("*a_ephemeral_target".into()),
                    ..Default::default()
                }),
            });
        }
        let view = DecodedView {
            is_delta: false,
            mob_id: None,
            eye_id: None,
            eye_step: None,
            eye_pixel: [0.0, 0.0],
            client_anim: None,
            eye_glide: None,
            eye_mount: None,
            sight_shade: None,
            sight_opaque: None,
            ack_seq: None,
            eye_step_frac: None,
            sight_solid_opaque: None,
            visible_lights: None,
            sight_turf_opaque: None,
            sight_flags: 0,
            cx: 1,
            cy: 1,
            cz: Some(1),
            rx: 1,
            ry: 1,
            wt: Some(frame_idx as f64),
            tl: 0.5,
            pipeline: true,
            atoms: vec![AtomRow {
                id: 50,
                x: 1,
                y: 1,
                rank: 0,
                name: "space_turf_starlight".into(),
                app: Arc::new(App {
                    p: Some(10),
                    l: Some(15.0),
                    b: Some(2), // BLEND_ADD
                    rs: Some("*space_overlay_target0".into()),
                    ..Default::default()
                }),
                glide: None,
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
            }],
            screen,
        };

        let mut cam = CameraFollow::new(true);
        cam.on_view(&view, frame_idx as f64 * 50.0);
        let mut settings = RenderSettings::default();
        settings.fog_of_war = false;
        comp.notify_view_revision(frame_idx);

        let mut enc = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("bug5_starlight"),
            });
        comp.render_scene(
            &gpu.device,
            &gpu.queue,
            &mut enc,
            Some(&view),
            &cam,
            &assets,
            &settings,
            DpiScale::new(1.0),
            frame_idx as f64,
            frame_idx as f64 * 50.0,
        );
        gpu.queue.submit(Some(enc.finish()));
        let (w, _, buf) = comp.readback_output_rgba(&gpu.device, &gpu.queue).unwrap();
        let off = ((48 * w + 48) * 4) as usize;
        let p = [buf[off], buf[off + 1], buf[off + 2], buf[off + 3]];
        assert!(
            p[0] < 50 && p[1] > 60 && p[2] > 180,
            "Bug 5 regression (frame={frame_idx}, churn={add_churn_target}): same-plane `*space_overlay_target0` relay sampled stale/empty slot; got {p:?}"
        );
    }
}

#[test]
fn bug8_nonexistent_state_flick_keeps_base_sprite_visible() {
    use dmrun_client::protocol::FlickMsg;
    use dmrun_client::render::{GpuContext, RenderSettings, WgpuCompositor};
    use dmrun_client::scene::dmi::DmiState;
    use dmrun_client::scene::{DecodedSpriteSheet, DpiScale};

    let gpu = GpuContext::initialize_headless()
        .expect("headless GPU required for Bug 8 flick fallback verification");
    let mut comp = WgpuCompositor::new(&gpu.device, &gpu.queue, 96, 96);
    let assets = AssetManager::new(16);

    // Simulate pre-load race: flick arrives BEFORE `screen_ghost.dmi` finishes loading!
    let flick = FlickMsg {
        id: 77,
        kind: "state".into(),
        value: "dnr_anim".into(),
        icon: Some("icons/hud/screen_ghost.dmi".into()),
    };
    comp.apply_flick_with_assets(&flick, None, &assets, 0.0);

    // Now the DMI arrives with `"dnr"` (green) and `""` (red) — NO `"dnr_anim"`!
    let mut states = HashMap::new();
    states.insert(
        "".into(),
        DmiState {
            name: "".into(),
            dirs: 1,
            frames: 1,
            delays: vec![1.0],
            loop_count: 0,
            rewind: false,
            movement: false,
            first_frame: 0,
        },
    );
    states.insert(
        "dnr".into(),
        DmiState {
            name: "dnr".into(),
            dirs: 1,
            frames: 1,
            delays: vec![1.0],
            loop_count: 0,
            rewind: false,
            movement: false,
            first_frame: 1,
        },
    );
    let mut rgba = vec![0u8; 64 * 32 * 4];
    for y in 0..32usize {
        for x in 0..32usize {
            let off0 = (y * 64 + x) * 4;
            rgba[off0..off0 + 4].copy_from_slice(&[220, 30, 30, 255]); // "" = red
            let off1 = (y * 64 + 32 + x) * 4;
            rgba[off1..off1 + 4].copy_from_slice(&[40, 210, 60, 255]); // "dnr" = green
        }
    }
    assets.insert_sheet(DecodedSpriteSheet {
        path: "icons/hud/screen_ghost.dmi".into(),
        width: 64,
        height: 32,
        rgba,
        meta: DmiMetadata {
            version: "4.0".into(),
            width: 32,
            height: 32,
            states,
            total_frames: 2,
        },
    });

    let view = DecodedView {
        is_delta: false,
        mob_id: None,
        eye_id: None,
        eye_step: None,
        eye_pixel: [0.0, 0.0],
        client_anim: None,
        eye_glide: None,
        eye_mount: None,
        sight_shade: None,
        sight_opaque: None,
        ack_seq: None,
        eye_step_frac: None,
        sight_solid_opaque: None,
        visible_lights: None,
        sight_turf_opaque: None,
        sight_flags: 0,
        cx: 1,
        cy: 1,
        cz: Some(1),
        rx: 1,
        ry: 1,
        wt: Some(0.0),
        tl: 0.5,
        pipeline: true,
        atoms: vec![],
        screen: vec![ScreenObjRow {
            id: 77,
            screen_loc: "2,2".into(),
            name: "Do Not Revive".into(),
            app: Arc::new(App {
                i: Some("icons/hud/screen_ghost.dmi".into()),
                s: Some("dnr".into()),
                p: Some(20),
                ..Default::default()
            }),
        }],
    };
    let mut cam = CameraFollow::new(false);
    cam.on_view(&view, 0.0);
    let mut settings = RenderSettings::default();
    settings.fog_of_war = false;
    comp.notify_view_revision(1);

    let mut enc = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("bug8_dnr_flick"),
        });
    comp.render_scene(
        &gpu.device,
        &gpu.queue,
        &mut enc,
        Some(&view),
        &cam,
        &assets,
        &settings,
        DpiScale::new(1.0),
        0.05,
        50.0,
    );
    gpu.queue.submit(Some(enc.finish()));
    let (w, _, buf) = comp.readback_output_rgba(&gpu.device, &gpu.queue).unwrap();
    let off = ((48 * w + 48) * 4) as usize;
    let p = [buf[off], buf[off + 1], buf[off + 2], buf[off + 3]];
    assert!(
        p[0] < 60 && p[1] > 180 && p[2] < 80 && p[3] > 200,
        "Bug 8 regression: missing state flick hid or replaced `dnr` HUD button; got {p:?}"
    );
}

#[test]
fn two_pass_fog_of_war_hi_dpi_performance_and_visibility_rtx4070() {
    use dmrun_client::protocol::{App, AtomRow, DecodedView, ScreenObjRow, WireColor};
    use dmrun_client::render::{GpuContext, RenderSettings, WgpuCompositor};
    use dmrun_client::scene::{
        AssetManager, CameraFollow, DecodedSpriteSheet, DmiMetadata, DmiState, DpiScale,
        PLANE_MASTER,
    };
    use std::time::Instant;

    let gpu = GpuContext::initialize_headless()
        .expect("headless GPU must be available for 2-pass HiDPI fog benchmark");
    gpu.require_discrete_gpu()
        .expect("HiDPI 2-pass fog benchmark must execute on hardware DiscreteGpu");

    // Simulate a 2560x1600 monitor stage (`1520x1200` optimal supersampled output, 1.82M pixels!).
    let mut comp = WgpuCompositor::new_for_gpu(&gpu, 1520, 1200);
    let assets = AssetManager::new(32);

    let mut states = HashMap::new();
    states.insert(
        "tile".to_string(),
        DmiState {
            name: "tile".to_string(),
            dirs: 1,
            frames: 1,
            delays: vec![1.0],
            rewind: false,
            movement: false,
            loop_count: 0,
            first_frame: 0,
        },
    );
    let mut rgba = vec![0u8; 32 * 32 * 4];
    for px in rgba.chunks_exact_mut(4) {
        px.copy_from_slice(&[200, 210, 220, 255]);
    }
    assets.insert_sheet(DecodedSpriteSheet {
        path: "icons/fog_bench.dmi".into(),
        width: 32,
        height: 32,
        rgba,
        meta: DmiMetadata {
            version: "4.0".into(),
            width: 32,
            height: 32,
            states,
            total_frames: 1,
        },
    });

    // Build a 19x15 room with an opaque vertical bulkhead wall at x=12 (y=2..=12),
    // player eye at center (9, 7): left of wall is open & lit, behind wall at (15, 7) is occluded!
    let mut atoms = Vec::new();
    let cols = 19usize;
    let rows = 15usize;
    let mut nibbles = vec![0u8; (cols * rows).div_ceil(4)];
    let mut next_id = 1u64;
    for ty in 0..15i32 {
        for tx in 0..19i32 {
            let is_wall = tx == 12 && (2..=12).contains(&ty);
            if is_wall {
                let idx = (ty as usize) * cols + (tx as usize);
                nibbles[idx >> 2] |= 1u8 << (idx & 3);
            }
            atoms.push(AtomRow {
                id: next_id,
                x: tx,
                y: ty,
                rank: 0,
                name: if is_wall { "wall".into() } else { "floor".into() },
                app: Arc::new(App {
                    i: Some("icons/fog_bench.dmi".into()),
                    s: Some("tile".into()),
                    p: Some(0),
                    l: Some(2.0),
                    c: Some(WireColor::Hex(if is_wall { "#8899aa".into() } else { "#d0d8e0".into() })),
                    ..Default::default()
                }),
                glide: None,
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
            });
            next_id += 1;
        }
    }
    let opaque_hex: String = nibbles
        .iter()
        .map(|&n| char::from_digit(u32::from(n), 16).unwrap())
        .collect();
    let view = DecodedView {
        is_delta: false,
        mob_id: None,
        eye_id: None,
        eye_step: Some([0.0, 0.0]),
        eye_pixel: [0.0, 0.0],
        client_anim: None,
        eye_glide: None,
        eye_mount: None,
        sight_shade: None,
        sight_opaque: Some(opaque_hex),
        ack_seq: None,
        eye_step_frac: None,
        sight_solid_opaque: None,
        visible_lights: None,
        sight_turf_opaque: None,
        sight_flags: 0,
        cx: 9,
        cy: 7,
        cz: Some(1),
        rx: 9,
        ry: 7,
        wt: Some(0.0),
        tl: 0.5,
        pipeline: true,
        atoms,
        screen: vec![ScreenObjRow {
            id: 90_000,
            name: "world_plane".into(),
            screen_loc: "CENTER".into(),
            app: Arc::new(App {
                p: Some(0),
                f: Some(PLANE_MASTER),
                ..Default::default()
            }),
        }],
    };
    let mut cam = CameraFollow::new(true);
    cam.on_view(&view, 0.0);
    let mut settings = RenderSettings::default();
    settings.fog_of_war = true;
    comp.notify_view_revision(1);

    // Warmup 3 frames.
    for w in 0..3u32 {
        cam.eye_step = [w as f32 * 0.5, 0.0];
        let mut enc = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("fog_2pass_warmup"),
            });
        comp.render_scene(
            &gpu.device,
            &gpu.queue,
            &mut enc,
            Some(&view),
            &cam,
            &assets,
            &settings,
            DpiScale::new(2.5),
            f64::from(w) * 16.0,
            0.0,
        );
        gpu.queue.submit(Some(enc.finish()));
        gpu.device.poll(wgpu::Maintain::Wait);
    }

    // Benchmark 40 active frames with 2-pass soft-ray DDA fog ON at 1520x1200!
    let mut frame_ms = Vec::with_capacity(40);
    for f in 0..40u32 {
        cam.eye_step = [(f as f32 * 0.25) % 8.0, 0.0];
        let t0 = Instant::now();
        let mut enc = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("fog_2pass_bench"),
            });
        comp.render_scene(
            &gpu.device,
            &gpu.queue,
            &mut enc,
            Some(&view),
            &cam,
            &assets,
            &settings,
            DpiScale::new(2.5),
            100.0 + f64::from(f) * 16.0,
            0.0,
        );
        gpu.queue.submit(Some(enc.finish()));
        gpu.device.poll(wgpu::Maintain::Wait);
        frame_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    let summary = summarize_latencies(&frame_ms);
    let tel = comp.telemetry.clone();
    println!(
        "[2-PASS FOG HIDPI RTX4070] GPU='{}' ({}) | 1520x1200 Fog=ON: avg {:.3} ms (p50 {:.3} ms, p99 {:.3} ms, {:.0} FPS) | Draws={} | PlaneTargets={}",
        gpu.info.adapter_name,
        gpu.info.backend,
        summary.mean,
        summary.p50,
        summary.p99,
        1000.0 / summary.mean.max(1e-6),
        tel.draw_calls,
        tel.plane_target_count,
    );
    assert!(tel.fog_enabled, "2-pass fog must be active");
    assert!(
        summary.p50 < 3.0,
        "2-pass soft-ray DDA fog at 1520x1200 must achieve p50 < 3.0 ms on hardware DiscreteGpu (got p50 {:.3} ms, avg {:.3} ms)",
        summary.p50,
        summary.mean
    );

    // Visual correctness check: eye tile (9,7) is bright, tile behind bulkhead (15,7) is shadowed!
    cam.eye_step = [0.0, 0.0];
    let mut enc = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("fog_2pass_verify"),
        });
    comp.render_scene(
        &gpu.device,
        &gpu.queue,
        &mut enc,
        Some(&view),
        &cam,
        &assets,
        &settings,
        DpiScale::new(2.5),
        900.0,
        0.0,
    );
    gpu.queue.submit(Some(enc.finish()));
    let (rw, rh, pixels) = comp.readback_output_rgba(&gpu.device, &gpu.queue).unwrap();
    let sample_tile = |tx: i32, ty: i32| -> [u8; 4] {
        let u = (tx as f32 + 0.5) / 19.0;
        let v = 1.0 - (ty as f32 + 0.5) / 15.0;
        let px = ((u * rw as f32) as u32).min(rw - 1);
        let py = ((v * rh as f32) as u32).min(rh - 1);
        let o = ((py * rw + px) * 4) as usize;
        [pixels[o], pixels[o + 1], pixels[o + 2], pixels[o + 3]]
    };
    let lit = sample_tile(9, 7);
    let shadowed = sample_tile(15, 7);
    assert!(
        lit[0] > 120 && lit[1] > 120 && lit[2] > 120,
        "player tile (9,7) must stay bright under 2-pass fog; got {lit:?}"
    );
    assert!(
        shadowed[0] < 35 && shadowed[1] < 35 && shadowed[2] < 35,
        "occluded tile (15,7) behind bulkhead must be shadowed under 2-pass fog; got {shadowed:?}"
    );
}

#[test]
fn async_readback_ring_matches_sync_readback_handles_resize_and_backpressure() {
    use dmrun_client::render::{GpuContext, RenderSettings, WgpuCompositor};
    use dmrun_client::scene::{DecodedSpriteSheet, DpiScale};

    let gpu = GpuContext::initialize_headless()
        .expect("headless GPU required for async readback ring test");
    let mut comp = WgpuCompositor::new_for_gpu(&gpu, 128, 96);
    let assets = AssetManager::new(16);
    assets.insert_sheet(DecodedSpriteSheet {
        path: "probe_tile.dmi".into(),
        width: 32,
        height: 32,
        rgba: [64u8, 180, 240, 255].repeat(32 * 32),
        meta: DmiMetadata {
            version: "4.0".into(),
            width: 32,
            height: 32,
            states: HashMap::new(),
            total_frames: 1,
        },
    });
    let view = DecodedView {
        is_delta: false,
        mob_id: None,
        eye_id: None,
        eye_step: None,
        eye_pixel: [0.0, 0.0],
        client_anim: None,
        eye_glide: None,
        eye_mount: None,
        sight_shade: None,
        sight_opaque: None,
        ack_seq: None,
        eye_step_frac: None,
        sight_solid_opaque: None,
        visible_lights: None,
        sight_turf_opaque: None,
        sight_flags: 0,
        cx: 1,
        cy: 1,
        cz: Some(1),
        rx: 1,
        ry: 1,
        wt: Some(0.0),
        tl: 0.5,
        pipeline: false,
        atoms: vec![AtomRow {
            id: 1,
            x: 1,
            y: 1,
            rank: 0,
            name: "tile".into(),
            app: Arc::new(App {
                i: Some("probe_tile.dmi".into()),
                p: Some(0),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
        }],
        screen: Vec::new(),
    };
    let mut cam = CameraFollow::default();
    cam.cx = 1;
    cam.cy = 1;
    cam.rx = 1;
    cam.ry = 1;
    let settings = RenderSettings::default();

    // 1. Render + async readback in ONE submit must match synchronous readback byte-for-byte.
    let mut enc = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("async_rb_test_1"),
        });
    comp.notify_view_revision(1);
    comp.render_scene(
        &gpu.device,
        &gpu.queue,
        &mut enc,
        Some(&view),
        &cam,
        &assets,
        &settings,
        DpiScale::new(1.0),
        0.0,
        0.0,
    );
    let slot = comp
        .encode_async_readback(&gpu.device, &mut enc)
        .expect("slot 0 available");
    gpu.queue.submit(Some(enc.finish()));
    comp.begin_async_readback_map(slot);
    assert!(comp.has_pending_readback());

    let (sw, sh, sync_rgba) = comp.readback_output_rgba(&gpu.device, &gpu.queue).unwrap();
    let mut async_rgba = Vec::new();
    let mut got_dims = (0u32, 0u32);
    for _ in 0..200 {
        if comp.poll_async_readback_with(&gpu.device, |w, h, bpr, mapped| {
            got_dims = (w, h);
            async_rgba.clear();
            for row in 0..(h as usize) {
                let s = row * (bpr as usize);
                async_rgba.extend_from_slice(&mapped[s..s + (w as usize) * 4]);
            }
        }) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(got_dims, (sw, sh));
    assert_eq!(async_rgba, sync_rgba, "async readback must match sync readback byte-for-byte");
    assert!(!comp.has_pending_readback());

    // 2. Backpressure: filling all 3 slots pauses new copies until drained, plus handles resize.
    comp.resize_output(&gpu.device, 160, 112);
    let mut slots = Vec::new();
    for i in 0..4 {
        let mut e = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("async_rb_bp"),
            });
        comp.notify_view_revision(2 + i);
        comp.render_scene(
            &gpu.device,
            &gpu.queue,
            &mut e,
            Some(&view),
            &cam,
            &assets,
            &settings,
            DpiScale::new(1.0),
            (i as f64) * 16.0,
            0.0,
        );
        let s = comp.encode_async_readback(&gpu.device, &mut e);
        gpu.queue.submit(Some(e.finish()));
        if let Some(idx) = s {
            comp.begin_async_readback_map(idx);
            slots.push(idx);
        }
    }
    assert_eq!(slots.len(), 3, "3-slot ring must apply backpressure on the 4th unpolled frame");
    assert!(!comp.has_idle_readback_slot());

    // Drain all 3 slots cleanly -> delivers the newest resized frame once and recycles all slots.
    gpu.device.poll(wgpu::Maintain::Wait);
    let mut delivered_count = 0usize;
    let mut final_dims = (0u32, 0u32);
    let delivered = comp.poll_async_readback_with(&gpu.device, |w, h, _, _| {
        delivered_count += 1;
        final_dims = (w, h);
    });
    assert!(delivered);
    assert_eq!(delivered_count, 1, "coalesces multiple completed slots to newest frame");
    assert_eq!(final_dims, (160, 112));
    assert!(comp.has_idle_readback_slot());
    assert!(!comp.has_pending_readback());
}

mod lighting_readback {
    use super::*;
    use dmrun_client::protocol::{AppearanceFilter, WireColor, WireColorEntry};
    use dmrun_client::render::{GpuContext, GraphicsPreset, RenderSettings, WgpuCompositor};
    use dmrun_client::scene::{DecodedSpriteSheet, DpiScale, PLANE_MASTER};
    use dmrun_client_core::graphics_quality as reference;

    const PRESETS: [GraphicsPreset; 4] = [
        GraphicsPreset::Performance,
        GraphicsPreset::Original,
        GraphicsPreset::High,
        GraphicsPreset::Ultra,
    ];
    const MASK: &str = "*RENDER_PLANE_EMISSIVE";

    // A 3x3 room, a multiply lightmap and an inverse emissive cutout.
    // Keep the real sprite atlas, plane allocator and frame cache in the loop.
    struct Room {
        gpu: GpuContext,
        comp: WgpuCompositor,
        assets: AssetManager,
        rev: u64,
    }

    impl Room {
        fn new() -> Self {
            let gpu =
                GpuContext::initialize_headless().expect("GPU required for lighting readback");
            eprintln!(
                "Lighting readback on {} ({})",
                gpu.info.adapter_name, gpu.info.backend
            );
            let comp = WgpuCompositor::new_for_gpu(&gpu, 96, 96);
            let assets = AssetManager::new(32);
            for (name, rgb) in [
                ("black", [0; 3]),
                ("gray", [128; 3]),
                ("white", [255; 3]),
                ("dim", [64; 3]),
                ("red", [192, 0, 0]),
                ("blue", [0, 0, 192]),
                ("dark", [10, 24, 64]),
            ] {
                let [r, g, b] = rgb;
                assets.insert_sheet(DecodedSpriteSheet {
                    path: format!("{name}.dmi"),
                    width: 32,
                    height: 32,
                    rgba: [r, g, b, 255].repeat(1024),
                    meta: DmiMetadata {
                        width: 32,
                        height: 32,
                        ..Default::default()
                    },
                });
            }
            Self {
                gpu,
                comp,
                assets,
                rev: 0,
            }
        }
        fn render(&mut self, view: &DecodedView, settings: &RenderSettings) -> Vec<u8> {
            self.render_at(view, settings, 0.)
        }
        fn render_at(&mut self, view: &DecodedView, settings: &RenderSettings, ms: f64) -> Vec<u8> {
            let mut camera = CameraFollow::new(false);
            camera.on_view(view, 0.);
            self.rev += 1;
            self.comp.notify_view_revision(self.rev);
            let (device, queue) = (&self.gpu.device, &self.gpu.queue);
            let mut enc = device.create_command_encoder(&Default::default());
            self.comp.render_scene(
                device,
                queue,
                &mut enc,
                Some(view),
                &camera,
                &self.assets,
                settings,
                DpiScale::new(1.),
                ms,
                ms / 100.,
            );
            queue.submit(Some(enc.finish()));
            let (w, h, rgba) = self.comp.readback_output_rgba(device, queue).unwrap();
            assert_eq!((w, h), (96, 96));
            rgba
        }
    }

    fn master(plane: i32, app: App) -> ScreenObjRow {
        ScreenObjRow {
            id: 500 + plane as u64,
            screen_loc: "CENTER".into(),
            name: "master".into(),
            app: Arc::new(App {
                f: Some(PLANE_MASTER),
                p: Some(plane),
                ..app
            }),
        }
    }

    fn room(floor: [&str; 3], light: [&str; 3], mask: Option<&str>) -> DecodedView {
        let mut atoms = Vec::new();
        for y in 0..3 {
            for x in 0..3 {
                let mut tile = |p, icon: &str| {
                    atoms.push(AtomRow {
                        id: 1 + atoms.len() as u64,
                        x: x as i32,
                        y,
                        rank: 0,
                        name: "plating".into(),
                        app: Arc::new(App {
                            i: Some(format!("{icon}.dmi")),
                            p: Some(p),
                            l: Some(2.),
                            ..Default::default()
                        }),
                        glide: None,
                        loc: None,
                        anchor_x: None,
                        anchor_y: None,
                        loc_mouse: None,
                        loc_plane: None,
                    })
                };
                tile(0, floor[x]);
                tile(15, light[x]);
                if x == 1 && y == 1 {
                    if let Some(icon) = mask {
                        tile(14, icon);
                    }
                }
            }
        }
        DecodedView {
            is_delta: false,
            mob_id: None,
            eye_id: None,
            eye_step: None,
            eye_pixel: [0.; 2],
            client_anim: None,
            eye_glide: None,
            eye_mount: None,
            sight_shade: None,
            sight_opaque: None,
            ack_seq: None,
            eye_step_frac: None,
            sight_solid_opaque: None,
            visible_lights: None,
            sight_turf_opaque: Some("000".into()),
            sight_flags: 0,
            cx: 1,
            cy: 1,
            cz: Some(1),
            rx: 1,
            ry: 1,
            wt: Some(0.),
            tl: 0.5,
            pipeline: true,
            atoms,
            screen: vec![
                master(
                    14,
                    App {
                        rt: Some(MASK.into()),
                        ..Default::default()
                    },
                ),
                master(
                    15,
                    App {
                        rt: Some("lighting_plane".into()),
                        b: Some(4),
                        filters: Some(vec![AppearanceFilter {
                            filter_type: Some("alpha".into()),
                            flags: Some(1),
                            render_source: Some(MASK.into()),
                            ..Default::default()
                        }]),
                        ..Default::default()
                    },
                ),
            ],
        }
    }

    fn pixel(buf: &[u8], x: usize, y: usize) -> [u8; 4] {
        let i = (y * 96 + x) * 4;
        buf[i..i + 4].try_into().unwrap()
    }

    #[test]
    fn additive_turf_decals_are_not_a_grid_of_white_emitters() {
        let mut v = room(["gray"; 3], ["white"; 3], None);
        v.screen.clear();
        v.atoms.retain(|a| a.app.p == Some(0));
        let mut camera = CameraFollow::new(false);
        camera.on_view(&v, 0.);
        let baseline = build_radiance_scene_grid(Some(&v), &camera, &[], &[], 0.);
        for tile in &mut v.atoms {
            let app = Arc::make_mut(&mut tile.app);
            app.c = Some(WireColor::Hex("#ffffff".into()));
            app.b = Some(2);
        }
        let grid = build_radiance_scene_grid(Some(&v), &camera, &[], &[], 0.);
        assert_eq!(grid.light_count, baseline.light_count);
        assert!(grid.rgba == baseline.rgba);
    }

    #[test]
    fn temporal_colored_irradiance_reprojects_and_resets_across_z() {
        let mut r = Room::new();
        let mut s = ray_settings();
        s.gi_intensity = 1.5;
        let mut v = room(["gray", "white", "gray"], ["white"; 3], Some("white"));
        // Saturated red center, neutral receiver, fixed physical emitter.
        for a in &mut v.atoms {
            if a.x == 1 && a.y == 1 && a.app.p == Some(0) {
                Arc::make_mut(&mut a.app).i = Some("red.dmi".into());
            }
        }
        v.visible_lights = Some(vec![]);
        let first = r.render_at(&v, &s, 10.);
        let bounced = r.render_at(&v, &s, 30.);
        let max_gain = first
            .chunks_exact(4)
            .zip(bounced.chunks_exact(4))
            .map(|(a, b)| b[0].saturating_sub(a[0]))
            .max()
            .unwrap();
        eprintln!("Temporal red bounce gain {max_gain}");
        assert!(max_gain > 0);
        v.cz = Some(2);
        let reset = r.render_at(&v, &s, 50.);
        assert_eq!(first, reset);
    }

    fn ray_settings() -> RenderSettings {
        let mut s = RenderSettings::default_for_preset(GraphicsPreset::Ultra);
        s.bloom = dmrun_client::render::Bloom::Off;
        s.fog_of_war = false;
        s
    }

    fn bulb() -> dmrun_client::protocol::VisibleLight {
        dmrun_client::protocol::VisibleLight {
            x_px: -28.,
            y_px: 16.,
            radius_px: 180.,
            bulb_r: 9.,
            rgb: [255; 3],
            dir_deg: 0,
            cone_half_deg: 0,
        }
    }

    #[test]
    fn native_volumetric_corridor_airlock_and_drifting_dust() {
        let mut r = Room::new();
        let mut s = ray_settings();
        assert!(s.volumetric_beams);
        s.gi_intensity = 0.;
        let mut v = room(["black"; 3], ["white"; 3], None);
        v.visible_lights = Some(vec![dmrun_client::protocol::VisibleLight {
            cone_half_deg: 15,
            rgb: [255, 128, 32],
            ..bulb()
        }]);
        s.volumetric_beams = false;
        let baseline = r.render(&v, &s);
        assert!(baseline.chunks_exact(4).all(|p| p == [0, 0, 0, 255]));
        s.volumetric_beams = true;
        s.dust_density = 0.;
        let shaft = r.render(&v, &s);
        s.dust_density = 1.;
        let open = r.render(&v, &s);
        let a = pixel(&shaft, 80, 48);
        assert!(a[0] > 30 && a[0] > a[1] && a[1] > a[2]);
        assert_eq!(pixel(&open, 80, 4), [0, 0, 0, 255]);
        // Same view revision: dust must move even when the GI textures are reused.
        r.rev -= 1;
        let later = r.render_at(&v, &s, 750.);
        assert!(r.comp.telemetry.radiance_cache_hit);
        let mut gain = 0;
        let mut changed = 0;
        for y in 32..64 {
            for x in 64..96 {
                let c = pixel(&open, x, y);
                gain = gain.max(c[0].saturating_sub(pixel(&shaft, x, y)[0]));
                changed += usize::from(c != pixel(&later, x, y));
            }
        }
        assert!(gain > 10 && changed > 10, "gain {gain}, changed {changed}");
        v.sight_solid_opaque = Some("010".into());
        let closed = r.render_at(&v, &s, 766.);
        assert!(!r.comp.telemetry.radiance_cache_hit);
        eprintln!(
            "beam RGB {a:?}, dust max +{gain} R, changed {changed}/1024, closed {:?}",
            pixel(&closed, 80, 48)
        );
        for y in 32..64 {
            for x in 64..96 {
                assert_eq!(pixel(&closed, x, y), [0, 0, 0, 255], "{x},{y}");
            }
        }
        assert!(pixel(&closed, 16, 48)[0] > 30);
        v.sight_solid_opaque = None;
        s.volumetric_beams = false;
        assert_eq!(baseline, r.render_at(&v, &s, 800.));
        // Compare non-black output with the independently rendered unscattered scene.
        let mut gray = room(["gray"; 3], ["white"; 3], None);
        gray.visible_lights = v.visible_lights;
        let expected = r.render(&gray, &s);
        s.volumetric_beams = true;
        assert_ne!(expected, r.render(&gray, &s));
        s.volumetric_beams = false;
        assert_eq!(expected, r.render(&gray, &s));
    }

    #[test]
    fn native_warm_round_keeps_atlas_without_reupload() {
        let mut r = Room::new();
        let scene = room(["red", "blue", "gray"], ["white"; 3], None);
        let settings = ray_settings();
        let before = r.render(&scene, &settings);
        let atlas = r.comp.telemetry.mega_atlas.clone();
        assert!(atlas.entries > 0);
        r.comp.reset_round();
        let after = r.render(&scene, &settings);
        assert_eq!(atlas, r.comp.telemetry.mega_atlas);
        assert_eq!(before, after);
    }

    #[test]
    fn native_lens_replicates_exact_three_by_three_texels() {
        use dmrun_client::render::InteractionLens;
        let mut r = Room::new();
        r.assets.insert_sheet(DecodedSpriteSheet {
            path: "pattern.dmi".into(),
            width: 32,
            height: 32,
            rgba: (0..1024)
                .flat_map(|i| [((i % 32) * 7) as u8, ((i / 32) * 7) as u8, 100, 255])
                .collect(),
            meta: DmiMetadata {
                width: 32,
                height: 32,
                ..Default::default()
            },
        });
        let v = room(["pattern"; 3], ["white"; 3], None);
        let mut s = RenderSettings::default();
        s.fog_of_war = false;
        let src = r.render(&v, &s);
        assert_ne!(pixel(&src, 32, 32), pixel(&src, 33, 32));
        assert_ne!(pixel(&src, 32, 32), pixel(&src, 32, 33));
        let fmt = wgpu::TextureFormat::Rgba8Unorm;
        let target = texture(
            &r.gpu,
            384,
            fmt,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        );
        let lens = InteractionLens {
            active: true,
            cursor_x: 128,
            cursor_y: 128,
            ..Default::default()
        };
        r.comp.interaction_lens = lens;
        let gpu = &r.gpu;
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        r.comp.present_to_surface_view(
            &gpu.device,
            &gpu.queue,
            &mut enc,
            &target.create_view(&Default::default()),
            fmt,
            [384; 2],
            wgpu::Color::BLACK,
            &s,
        );
        gpu.queue.submit(Some(enc.finish()));
        let out = read(gpu, &target, 4);
        let [x, y, n] = lens.placement([0, 0, 384, 384]).unwrap();
        assert_eq!(n, 160);
        for dy in -25i32..=25 {
            for dx in -25i32..=25 {
                for j in -1..=1 {
                    for i in -1..=1 {
                        let (u, v) = (dx * 3 + i, dy * 3 + j);
                        if (u == 0 || v == 0) && (3..=9).contains(&u.abs().max(v.abs())) {
                            continue;
                        }
                        let index = (((y as i32 + 80 + v) * 384 + x as i32 + 80 + u) * 4) as usize;
                        assert_eq!(
                            out[index..index + 4],
                            pixel(&src, (32 + dx) as usize, (32 + dy) as usize),
                            "{dx},{dy} + {i},{j}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn raytraced_airlock_and_emissive_console() {
        let mut r = Room::new();
        let s = ray_settings();
        let mut v = room(["gray"; 3], ["white"; 3], None);
        v.visible_lights = Some(vec![bulb()]);
        let open = r.render(&v, &s);
        v.sight_solid_opaque = Some("290".into());
        let closed = r.render(&v, &s);
        let a = pixel(&open, 80, 48);
        let b = pixel(&closed, 80, 48);
        eprintln!("door open {a:?}, closed {b:?}");
        assert_eq!(a, [128, 128, 128, 255]);
        assert!(b[0] < 55 && pixel(&closed, 16, 48)[0] > 110);
        v.sight_solid_opaque = None;
        v.atoms[8].rank = 1;
        v.atoms[8].name = "closed airlock".into();
        assert!(pixel(&r.render(&v, &s), 80, 48)[0] < 55);
        let mut console = room(["gray"; 3], ["dim"; 3], Some("white"));
        console.sight_solid_opaque = Some("290".into());
        console.visible_lights = v.visible_lights;
        let on = r.render(&console, &s);
        eprintln!("console {:?}", pixel(&on, 48, 48));
        assert_eq!(pixel(&on, 48, 48), [128, 128, 128, 255]);
    }
    #[test]
    fn raytraced_pillar_penumbra_and_flashlight() {
        let mut r = Room::new();
        let mut s = ray_settings();
        s.gi_intensity = 0.;
        let mut v = room(["gray"; 3], ["white"; 3], None);
        v.sight_solid_opaque = Some("010".into());
        v.visible_lights = Some(vec![dmrun_client::protocol::VisibleLight {
            x_px: -80.,
            ..bulb()
        }]);
        let p = r.render(&v, &s);
        let ramp = |x| {
            (0..48)
                .filter(|&y| (55..120).contains(&pixel(&p, x, y)[0]))
                .count()
        };
        eprintln!(
            "pillar penumbra near {} far {}, {:?}",
            ramp(65),
            ramp(94),
            (0..48)
                .step_by(4)
                .map(|y| pixel(&p, 94, y)[0])
                .collect::<Vec<_>>()
        );
        assert!(pixel(&p, 65, 48)[0] < 55 && pixel(&p, 94, 48)[0] < 55);
        assert!(ramp(94) > ramp(65));
        assert!(p.chunks_exact(4).all(|c| c[0] <= 128));
        v.sight_solid_opaque = None;
        v.visible_lights.as_mut().unwrap()[0].cone_half_deg = 15;
        s.volumetric_beams = false; // Isolate legacy scalar cone visibility.
        let beam = r.render(&v, &s);
        assert_eq!(pixel(&beam, 80, 48)[0], 128);
        assert!(pixel(&beam, 80, 4)[0] < 55);
    }
    #[test]
    fn sixteen_ray_diagonal_bounce_and_solid_corridor() {
        let mut r = Room::new();
        let mut s = ray_settings();
        s.gi_intensity = 1.5;
        let mut v = room(["gray", "red", "gray"], ["dim"; 3], Some("white"));
        v.visible_lights = Some(vec![]);
        let p = r.render(&v, &s);
        for (x, y) in [(29, 29), (66, 29), (29, 66), (66, 66)] {
            let c = pixel(&p, x, y);
            eprintln!("off-axis {x},{y}: {c:?}");
            assert!(c[0] > c[1]);
        }
        let mut v = room(["gray"; 3], ["red", "dim", "dim"], None);
        v.sight_solid_opaque = Some("290".into());
        v.visible_lights = Some(vec![]);
        let p = r.render(&v, &s);
        for y in 0..96 {
            for x in 64..96 {
                let c = pixel(&p, x, y);
                assert_eq!(c[0], c[1], "leak {x},{y}");
            }
        }
    }

    #[test]
    fn anti_whiteout_neutral_floor_black_neighbors_and_mask_hue() {
        let mut r = Room::new();
        for preset in PRESETS {
            let mut settings = RenderSettings::default_for_preset(preset);
            settings.gi_intensity = 1.5;
            for (tile, byte) in [("black", 0), ("gray", 128), ("white", 255)] {
                let v = room([tile; 3], ["white"; 3], None);
                let pixels = r.render(&v, &settings);
                let linear = reference::srgb_to_linear(byte as f32 / 255.);
                let expected = if settings.tonemap == dmrun_client::render::Tonemap::Aces {
                    (255.
                        * reference::linear_to_srgb(
                            reference::soft_shoulder_tonemap([linear; 3])[0],
                        ))
                    .round() as u8
                } else {
                    byte
                };
                for (i, p) in pixels.chunks_exact(4).enumerate() {
                    assert_eq!(
                        p,
                        [expected, expected, expected, 255],
                        "{preset:?} {tile} at {},{}",
                        i % 96,
                        i / 96
                    );
                }
                eprintln!(
                    "{preset:?} {tile} (9216 pixels) {:?}",
                    pixel(&pixels, 48, 48)
                );
            }
            let mut render_mask = |icon| {
                r.render(
                    &room(["black", "red", "gray"], ["dim"; 3], Some(icon)),
                    &settings,
                )
            };
            let white = render_mask("white");
            let blue = render_mask("blue");
            assert!(white == blue, "mask RGB leaked into {preset:?}");
            for y in 0..96 {
                for x in 0..32 {
                    assert_eq!(
                        pixel(&white, x, y),
                        [0, 0, 0, 255],
                        "{preset:?} black edge {x},{y}"
                    );
                }
            }
            let lamp = pixel(&white, 48, 48);
            let next = pixel(&white, 64, 48);
            eprintln!("{preset:?} white mask over red {lamp:?}, adjacent {next:?}");
            assert!(lamp[0] >= 192 && lamp[1..] == [0, 0, 255]);
            assert_eq!(next[1..], [32, 32, 255]);
            if preset == GraphicsPreset::Ultra {
                assert!(next[0] > next[1], "missing red bounce");
            }
        }
    }

    #[test]
    fn anti_whiteout_wall_and_emissive_cutout_order() {
        let mut r = Room::new();
        // Full-strength GI with a one-tile bulkhead separating a red lamp
        // from a neutral receiver. Compare with the lamp switched off.
        let mut settings = RenderSettings::default_for_preset(GraphicsPreset::Ultra);
        settings.gi_intensity = 1.5;
        settings.fog_of_war = false;
        let mut lit = room(["gray"; 3], ["red", "dim", "dim"], None);
        let mut unlit = room(["gray"; 3], ["dim"; 3], None);
        lit.sight_turf_opaque = Some("290".into());
        unlit.sight_turf_opaque = lit.sight_turf_opaque.clone();
        let on = r.render(&lit, &settings);
        let off = r.render(&unlit, &settings);
        assert_ne!(pixel(&on, 16, 48), pixel(&off, 16, 48));
        for y in 0..96 {
            for x in 64..96 {
                assert_eq!(pixel(&on, x, y), pixel(&off, x, y), "GI leak at {x},{y}");
            }
        }
        for preset in PRESETS {
            let mut settings = RenderSettings::default_for_preset(preset);
            // Isolate smoothing from contact AO, bloom and line-of-sight darkening.
            settings.fog_of_war = false;
            settings.gi_intensity = 0.;
            settings.bloom = dmrun_client::render::Bloom::Off;
            let mut v = room(["gray"; 3], ["dim", "white", "black"], None);
            v.sight_opaque = Some("290".into()); // all three middle cells, including the eye
            let smoke = r.render(&v, &settings);
            v.sight_turf_opaque = Some("290".into());
            let wall = r.render(&v, &settings);
            for x in 0..96 {
                let c = [32, 128, 0][x / 32];
                for y in 0..96 {
                    assert_eq!(pixel(&wall, x, y), [c, c, c, 255], "{preset:?} at {x},{y}");
                }
            }
            let open = pixel(&smoke, 31, 48)[0];
            eprintln!(
                "{preset:?} side of smoke {open}, side of wall {}",
                pixel(&wall, 31, 48)[0]
            );
            assert_eq!(open > 32, settings.smooth_lighting);
            let cutout = r.render(&room(["gray"; 3], ["dim"; 3], Some("white")), &settings);
            for x in 0..96 {
                let c = if (32..64).contains(&x) { 128 } else { 32 };
                assert_eq!(
                    pixel(&cutout, x, 48),
                    [c, c, c, 255],
                    "{preset:?} cutout at {x}"
                );
            }
        }
    }

    #[test]
    fn anti_whiteout_master_then_two_clamped_transparent_color_passes() {
        let mut r = Room::new();
        let matrix =
            |m: [f32; 20]| WireColor::Matrix(m.into_iter().map(WireColorEntry::Num).collect());
        let mut a = [0.; 20];
        a[0] = 2.; // clamp to red=1, alpha=0
        let mut b = [0.; 20];
        b[1] = 0.4; // invisible green
        let mut c = [0.; 20];
        c[6] = 1.;
        c[7] = 2.5; // blue, alpha restored from green
        let color = |m| AppearanceFilter {
            filter_type: Some("color".into()),
            color: Some(matrix(m)),
            ..Default::default()
        };
        for preset in PRESETS {
            let mut v = room(["red"; 3], ["white"; 3], None);
            let mut filters = vec![color(b), color(c)];
            if preset == GraphicsPreset::Performance {
                filters.insert(
                    1,
                    AppearanceFilter {
                        filter_type: Some("blur".into()),
                        size: Some(3.),
                        ..Default::default()
                    },
                );
            }
            v.screen.push(master(
                0,
                App {
                    c: Some(matrix(a)),
                    filters: Some(filters),
                    ..Default::default()
                },
            ));
            let mut settings = RenderSettings::default_for_preset(preset);
            settings.gi_intensity = 0.;
            let px = r.render(&v, &settings);
            assert_eq!(pixel(&px, 48, 48), [0, 0, 102, 255], "{preset:?}");
        }
    }

    fn texture(
        gpu: &GpuContext,
        n: u32,
        format: wgpu::TextureFormat,
        usage: wgpu::TextureUsages,
    ) -> wgpu::Texture {
        gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("lighting probe"),
            size: wgpu::Extent3d {
                width: n,
                height: n,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
    }

    // Probe real render/storage attachments, including float formats before the display transform.
    fn read(gpu: &GpuContext, t: &wgpu::Texture, bpp: u32) -> Vec<u8> {
        let stride = t.width() * bpp;
        assert_eq!(stride % wgpu::COPY_BYTES_PER_ROW_ALIGNMENT, 0);
        let buf = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(stride * t.height()),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: t,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: None,
                },
            },
            t.size(),
        );
        gpu.queue.submit(Some(enc.finish()));
        let (tx, rx) = std::sync::mpsc::channel();
        let slice = buf.slice(..);
        slice.map_async(wgpu::MapMode::Read, move |result| tx.send(result).unwrap());
        gpu.device.poll(wgpu::Maintain::Wait);
        rx.recv().unwrap().unwrap();
        let data = slice.get_mapped_range().to_vec();
        buf.unmap();
        data
    }

    #[test]
    fn anti_whiteout_downlevel_srgb_matches_hardware_before_interpolation() {
        let mut r = Room::new();
        assert!(r.gpu.supports_view_formats);
        let mut fallback =
            WgpuCompositor::new_with_capabilities(&r.gpu.device, &r.gpu.queue, 96, 96, false);
        let v = room(["dark", "white", "black"], ["white"; 3], None);
        let fmt = wgpu::TextureFormat::Rgba8UnormSrgb;
        let target = texture(
            &r.gpu,
            128,
            fmt,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        );
        let view = target.create_view(&Default::default());
        for preset in PRESETS {
            let settings = RenderSettings::default_for_preset(preset);
            let present = |room: &mut Room| {
                room.render(&v, &settings);
                let gpu = &room.gpu;
                let mut enc = gpu.device.create_command_encoder(&Default::default());
                room.comp.present_to_surface_view(
                    &gpu.device,
                    &gpu.queue,
                    &mut enc,
                    &view,
                    fmt,
                    [128; 2],
                    wgpu::Color::BLACK,
                    &settings,
                );
                gpu.queue.submit(Some(enc.finish()));
                read(gpu, &target, 4)
            };
            let hardware = present(&mut r);
            std::mem::swap(&mut r.comp, &mut fallback);
            let manual = present(&mut r);
            std::mem::swap(&mut r.comp, &mut fallback);
            // Fixed-point hardware filtering and IEC pow() can differ by a byte.
            let delta = manual
                .iter()
                .zip(&hardware)
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap();
            eprintln!("{preset:?} hardware/manual sRGB maximum byte delta {delta}");
            assert!(delta <= 1, "{preset:?} max delta {delta}");
            assert_eq!(&manual[..4], &[10, 24, 64, 255]);
            assert_eq!(&manual[124 * 4..125 * 4], &[0, 0, 0, 255]);
        }
    }

    // Use the production entry points and bindings without modifying the WGSL.
    fn dispatch(
        gpu: &GpuContext,
        shader: &wgpu::ShaderModule,
        entry: &str,
        resources: &[wgpu::BindingResource<'_>],
    ) {
        let pipeline = gpu
            .device
            .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: None,
                module: shader,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            });
        let entries: Vec<_> = resources
            .iter()
            .enumerate()
            .map(|(i, r)| wgpu::BindGroupEntry {
                binding: i as u32,
                resource: r.clone(),
            })
            .collect();
        let bg = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &bg, &[]);
            pass.dispatch_workgroups(8, 8, 1);
        }
        gpu.queue.submit(Some(enc.finish()));
    }

    // These fixtures only produce zero and positive normal half-floats.
    fn rgba16(data: &[u8], x: usize, y: usize) -> [f32; 4] {
        std::array::from_fn(|channel| {
            let off = (64 * y + x) * 8 + 2 * channel;
            let h = u16::from_le_bytes([data[off], data[off + 1]]);
            if h == 0 {
                return 0.;
            }
            assert!((0x0400..0x7c00).contains(&h));
            f32::from_bits((u32::from(h) << 13) + (112 << 23))
        })
    }

    #[test]
    fn anti_whiteout_emission_wall_sdf_and_beer_lambert_segments() {
        use dmrun_client::render::{
            RadianceCascadeUniform, radiance_cascades::RadianceExtractUniform,
        };
        use wgpu::{
            BindingResource::TextureView as Tex, TextureFormat as Format, TextureUsages as Usage,
            util::DeviceExt,
        };
        let gpu = GpuContext::initialize_headless().expect("GPU required for radiance readback");
        let shader = gpu
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("radiance probe"),
                source: wgpu::ShaderSource::Wgsl(SHADERS_WGSL.into()),
            });
        let upload = |pixels: &[u8]| {
            let tex = texture(
                &gpu,
                64,
                Format::Rgba8Unorm,
                Usage::COPY_DST | Usage::TEXTURE_BINDING,
            );
            gpu.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                pixels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(256),
                    rows_per_image: None,
                },
                tex.size(),
            );
            tex.create_view(&Default::default())
        };
        let uniform = |contents: &[u8]| {
            gpu.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: None,
                    contents,
                    usage: wgpu::BufferUsages::UNIFORM,
                })
        };
        let output = |format| {
            texture(
                &gpu,
                64,
                format,
                Usage::STORAGE_BINDING | Usage::COPY_SRC | Usage::TEXTURE_BINDING,
            )
        };
        let hdr = output(Format::Rgba16Float);
        let hdr_view = hdr.create_view(&Default::default());
        let mut cells = vec![0u8; 64 * 64 * 4];
        for y in 0..64 {
            cells[(64 * y + 32) * 4 + 3] = 255;
            cells[(64 * y + 40) * 4 + 3] = 89; // 0.349
            cells[(64 * y + 48) * 4 + 3] = 90; // 0.353
        }
        let walls = upload(&cells);
        let mut surfaces = [128, 64, 0, 255].repeat(4096);
        // Full luminance over half the grid must not seed the SDF.
        surfaces[4096 * 2..].fill(255);
        let world = upload(&surfaces);
        let white = upload(&[255; 4096 * 4]);
        let dark = upload(&[0, 0, 0, 255].repeat(4096));
        let sampler = gpu.device.create_sampler(&Default::default());
        let extract = uniform(bytemuck::bytes_of(&RadianceExtractUniform {
            has_lighting: 1,
            has_emissive: 1,
            use_scene_bounce: 1,
            bounce_strength: 1.,
            reproj: [0.; 4],
        }));
        dispatch(
            &gpu,
            &shader,
            "cs_extract_rc_scene",
            &[
                extract.as_entire_binding(),
                Tex(&walls),
                Tex(&world),
                Tex(&dark),
                Tex(&white),
                wgpu::BindingResource::Sampler(&sampler),
                Tex(&hdr_view),
                Tex(&dark),
            ],
        );
        let emission = read(&gpu, &hdr, 8);
        let expected = reference::extract_physical_emission(
            [128. / 255., 64. / 255., 0.],
            [0.; 3],
            [0.; 3],
            1.,
            0.,
        );
        let sample = rgba16(&emission, 16, 48);
        assert_eq!(rgba16(&emission, 16, 16), [1., 1., 1., 0.]);
        for i in 0..3 {
            assert!(
                (sample[i] - expected[i]).abs() < 0.00025,
                "{sample:?} vs {expected:?}"
            );
        }
        assert_eq!(rgba16(&emission, 32, 32), [0., 0., 0., 1.]);

        let sdf = output(Format::Rgba16Float);
        let tmp = output(Format::Rgba16Float);
        let out = sdf.create_view(&Default::default());
        let temp = tmp.create_view(&Default::default());
        for i in 0..6 {
            let input = if i == 0 {
                &hdr_view
            } else if i % 2 == 0 {
                &out
            } else {
                &temp
            };
            dispatch(
                &gpu,
                &shader,
                "cs_build_sdf",
                &[
                    Tex(input),
                    Tex(if i % 2 == 0 { &temp } else { &out }),
                    uniform(bytemuck::bytes_of(&(32u32 >> i))).as_entire_binding(),
                ],
            );
        }
        let dist = read(&gpu, &sdf, 8);
        for i in 0usize..4096 {
            let expected = (i % 64).abs_diff(32).min((i % 64).abs_diff(48)) as f32 / 64.;
            assert_eq!(rgba16(&dist, i % 64, i / 64)[0], expected, "SDF at {i}");
        }
        // Nonzero cascade index stores transmittance in A. A flat open field
        // takes four 2-cell steps at 8 cells/tile. No child cascade is merged.
        let params = uniform(bytemuck::bytes_of(&RadianceCascadeUniform {
            cascade_index: 1,
            cascade_count: 2,
            atlas_size: 64,
            scene_size: 64,
            t_start: 0.,
            t_end: 1.,
            tile_uv: [0.125; 2],
        }));
        let field = upload(&[64, 32, 0, 0].repeat(4096));
        dispatch(
            &gpu,
            &shader,
            "cs_radiance_cascade",
            &[
                params.as_entire_binding(),
                Tex(&field),
                Tex(&white),
                Tex(&dark),
                Tex(&hdr_view),
            ],
        );
        let actual = rgba16(&read(&gpu, &hdr, 8), 8, 8);
        let (mut radiance, mut t) = ([0.; 3], 1.);
        let rgb = [64. / 255., 32. / 255., 0.];
        for i in 0..4 {
            (radiance, t) = reference::radiative_transfer_step(
                radiance,
                t,
                rgb,
                4. * rgb[0],
                0.25,
                i as f32 * 0.25,
            );
        }
        eprintln!(
            "Linear masked emission {sample:?}, SDF 4096 exact, transfer {actual:?} reference {radiance:?} T={t}"
        );
        for (a, b) in actual
            .into_iter()
            .zip([radiance[0], radiance[1], radiance[2], t])
        {
            assert!((a - b).abs() < 0.0003, "{a} vs {b}");
        }
    }
}
