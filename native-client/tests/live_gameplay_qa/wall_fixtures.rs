//! #214. The Node-only fixture generator is shared with check-wall-fixtures.mjs.
//! DME/DMM and four directional DMI atlases go through the real local server.
//! Run with DMRUN_BIN pointing to dmrun, or the existing DMRUN_QA_GPU=1 gate.
use super::*;
use dmrun_client::scene::{LogicalVec2, PLANE_MASTER, build_hit_test_ops, camera::HitTestCache};
use std::fs;

const ROWS: [(&str, i32); 4] = [
    ("QA fixture", 5),
    ("QA wall", 2),
    ("QA camera", 3),
    ("QA airlock", 7),
];

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn load_world(root: &Path, binary: &Path, relayed: bool) -> (DecodedView, AssetManager) {
    let port = free_loopback_port();
    let dir = std::env::temp_dir().join(format!("dmrun-wall-{}-{port}", std::process::id()));
    fs::create_dir(&dir).expect("create isolated wall fixture");
    let _scratch = Scratch(dir.clone());
    let status = Command::new("node")
        .current_dir(root)
        .args([
            "--input-type=module",
            "--eval",
            "import {fixtures} from './client/scripts/wall-fixture-world.mjs';
             fixtures(process.argv[1], process.argv[2] === 'relay');",
        ])
        .arg(&dir)
        .arg(if relayed { "relay" } else { "direct" })
        .status()
        .expect("the wall fixture needs Node.js 22+ (no npm packages)");
    assert!(status.success(), "generate wall fixture");
    let origin = format!("http://127.0.0.1:{port}");
    let mut server = ChildGuard(
        Command::new(binary)
            .current_dir(&dir)
            .env("HOME", &dir)
            .env("DMRUN_BIND", "127.0.0.1")
            .args([
                "run",
                "fixture.dme",
                "--http",
                &port.to_string(),
                "--no-cache",
            ])
            .stdout(Stdio::null())
            .spawn()
            .expect("start fixture server"),
    );
    wait_server_ready(&origin, &mut server.0);
    let ParsedAddress::Dmrun(endpoint) = parse_address(&origin).unwrap() else {
        unreachable!();
    };
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()
        .unwrap();
    let assets = AssetManager::with_disk_cache_dir(16, None, 0);
    assets.attach_endpoint(rt.handle(), endpoint.clone());
    let mut ws = spawn_session_with_binary_opt_in(
        rt.handle(),
        endpoint,
        WsConnectOptions {
            key: "OfflineFixtureQA".into(),
            ..Default::default()
        },
        true,
    );
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut ready = None;
    let mut closing = false;
    loop {
        for event in ws.poll_events() {
            match event {
                SessionEvent::View(view) => {
                    let count = view
                        .atoms
                        .iter()
                        .filter(|a| ROWS.iter().any(|(name, _)| a.name.as_ref() == *name))
                        .count();
                    if count == 16 {
                        ready = Some(std::sync::Arc::unwrap_or_clone(view));
                    }
                }
                SessionEvent::Disconnected(_) if closing => {
                    return (ready.unwrap(), assets);
                }
                SessionEvent::Disconnected(reason) => panic!("fixture disconnected: {reason}"),
                _ => {}
            }
        }
        if ready.is_some() && !closing {
            let loaded = ["base.dmi", "strip.dmi", "camera.dmi", "door.dmi"]
                .iter()
                .filter(|path| assets.get_or_request(path).is_some())
                .count();
            if loaded == 4 {
                assert!(ws.binary_view_active(), "expected the binary DMRB view");
                assets.detach();
                closing = true;
                ws.disconnect();
            }
        }
        assert!(
            Instant::now() < deadline,
            "incomplete fixture, view={} sheets={} disconnecting={closing}",
            ready.is_some(),
            assets.loaded_count()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

// The WebView host presents directly to a swapchain subrect, unlike the
// egui test in the same suite. Read the final sRGB stage at 1:1 pixel scale.
fn render_stage(
    gpu: &GpuContext,
    view: &DecodedView,
    assets: &AssetManager,
    camera: &CameraFollow,
) -> (WgpuCompositor, Vec<u8>) {
    let size = camera.logical_view_size();
    let (w, h) = (size.x.get() as u32, size.y.get() as u32);
    let mut comp = WgpuCompositor::new(&gpu.device, &gpu.queue, w, h);
    let settings = RenderSettings::default();
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    let wt = view.wt.unwrap_or(0.0);
    comp.notify_view_revision(1);
    comp.sync_clock(wt, view.tl);
    comp.render_scene(
        &gpu.device,
        &gpu.queue,
        &mut encoder,
        Some(view),
        camera,
        assets,
        &settings,
        DpiScale::new(1.0),
        0.0,
        wt,
    );
    let target = qa_present_target(gpu, w, h);
    comp.present_to_surface_view(
        &gpu.device,
        &gpu.queue,
        &mut encoder,
        &target.create_view(&Default::default()),
        target.format(),
        [w, h],
        wgpu::Color::BLACK,
        &settings,
    );
    (comp, read_presented_rgba(gpu, encoder, &target))
}

// Rows in the DMI grow downwards. The expected rectangles are specified
// directly in world coordinates (+Y up), with no DMI or renderer lookups.
fn expected_channel(name: &str, dir: u8, marker: bool, x: i32, y: i32) -> Option<usize> {
    let (side, edge) = match dir {
        2 => (x, y),
        1 => (x, 31 - y),
        4 => (y, 31 - x),
        8 => (y, x),
        _ => unreachable!(),
    };
    let strip = if name == "QA fixture" { 0..3 } else { 6..9 };
    if (8..24).contains(&side) && strip.contains(&edge) {
        Some(if marker { 2 } else { 1 })
    } else if !marker && (6..26).contains(&side) && edge < 4 {
        Some(0)
    } else {
        None
    }
}

fn check_path(gpu: &GpuContext, view: &DecodedView, assets: &AssetManager, relayed: bool) {
    let master = |plane| {
        view.screen
            .iter()
            .any(|s| s.app.p == Some(plane) && s.app.f.unwrap_or(0) & PLANE_MASTER != 0)
    };
    assert!(master(-46));
    assert_eq!(master(-4), relayed);
    assert_eq!(master(11), relayed);
    for source in ["*game", "*olight"] {
        assert_eq!(
            view.screen.iter().any(|s| s.app.rs.as_deref() == Some(source) && s.app.f.unwrap_or(0) & 1056 == 1056),
            relayed, "{source}"
        );
    }
    let ops = build_hit_test_ops(view);
    let mut camera = CameraFollow::new(false);
    camera.on_view(view, 0.0);
    let (comp, pixels) = render_stage(gpu, view, assets, &camera);
    let (width, height) = (32 * (2 * view.rx + 1), 32 * (2 * view.ry + 1));
    let mut hits = HitTestCache::new();
    let mut pick = |point| {
        hits.hit_test(
            view,
            1,
            comp.anim(),
            comp.anim().world_time(),
            0.0,
            &camera,
            point,
            0.0,
            view.wt.unwrap_or(0.0),
            |path| assets.get_or_request(path),
        )
        .map(|h| h.id)
    };
    let mut checked = 0;
    let mut bad_hits = 0;
    let mut bad_rgb = 0;

    // Independent oracle: explicit world coordinates, not sprite bounds,
    // sampled atlas data, rendered colors, or a renderer-derived hit map.
    let at = |name: &str, x, y| {
        view.atoms
            .iter()
            .find(|a| a.x == x && a.y == y && a.name.as_ref() == name)
            .unwrap_or_else(|| panic!("missing {name} at {x},{y}"))
    };
    for (name, ty) in ROWS {
        for (dir, tx, dx, dy) in [(2, 2, 0, -1), (1, 4, 0, 1), (4, 6, 1, 0), (8, 9, -1, 0)] {
            let item = at(name, tx, ty);
            let door = name == "QA airlock";
            assert_eq!(item.app.d.unwrap_or(2), dir);
            let layers = if door { 6 } else { 3 };
            assert_eq!(item.app.o.as_ref().map(Vec::len), Some(layers - 1));
            assert_eq!(
                ops.iter()
                    .filter(|op| op.id == item.id && !op.icon.is_empty())
                    .count(),
                layers
            );
            for marker in [false, true] {
                if marker && !door {
                    continue;
                }
                let (x, y) = if marker { (tx + dx, ty + dy) } else { (tx, ty) };
                let back = at("QA back", x, y);
                let mut fixture_hits = 0;
                for pixel in 0..1024 {
                    let (i, j) = (pixel % 32, pixel / 32);
                    let channel = expected_channel(name, dir, marker, i, j);
                    let solid = !marker && channel.is_some();

                    let expected_id = if solid { item.id } else { back.id };
                    let px = (x - view.cx + view.rx) * 32 + i;
                    let py = (y - view.cy + view.ry) * 32 + j;
                    let point = LogicalVec2::new(px as f32 + 0.5, py as f32 + 0.5);
                    let hit = pick(point);
                    if hit == Some(item.id) {
                        fixture_hits += 1;
                    }
                    let index = (((height - 1 - py) * width + px) * 4) as usize;
                    let rgb = &pixels[index..index + 3];
                    let color_ok = rgb.iter().enumerate().all(|(c, &v)| {
                        if Some(c) == channel {
                            v >= 200
                        } else {
                            v <= 50
                        }
                    });
                    if (hit != Some(expected_id) || !color_ok) && bad_hits + bad_rgb < 5 {
                        eprintln!(
                            "[#214] {name} dir={dir} marker={marker} x={i} y={j} expected id={expected_id} channel={channel:?} got id={hit:?} rgb={rgb:?}"
                        );
                    }
                    bad_hits += usize::from(hit != Some(expected_id));
                    bad_rgb += usize::from(!color_ok);
                    checked += 1;
                }
                let expected = if marker {
                    0
                } else if name == "QA fixture" {
                    80
                } else {
                    128
                };
                assert_eq!(fixture_hits, expected, "{name} dir={dir} marker={marker}");
            }
        }
    }
    eprintln!("[#214] relayed={relayed} pixels={checked} wrong_hit={bad_hits} wrong_rgb={bad_rgb}");
    assert_eq!((checked, bad_hits, bad_rgb), (20 * 1024, 0, 0));
}

#[test]
fn native_wall_fixture_pixels_and_hits_214() {
    let required = std::env::var("DMRUN_QA_GPU").is_ok_and(|s| s == "1");
    if !required && std::env::var_os("DMRUN_BIN").is_none() {
        eprintln!("[#214] set DMRUN_BIN to run the live fixture outside GPU qualification");
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let binary = locate_dmrun_bin(root)
        .expect("build dmrun for #214")
        .canonicalize()
        .unwrap();
    let gpu = GpuContext::initialize_headless().expect("headless GPU for #214");
    if required {
        gpu.require_discrete_gpu()
            .expect("DMRUN_QA_GPU=1 requires discrete GPU");
    }
    eprintln!("[#214] {} ({})", gpu.info.adapter_name, gpu.info.backend);
    for relayed in [false, true] {
        let (view, assets) = load_world(root, &binary, relayed);
        check_path(&gpu, &view, &assets, relayed);
    }
}
