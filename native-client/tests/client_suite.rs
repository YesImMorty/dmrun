use dmrun_client::audio::{AudioBus, AudioEngine, AudioHost, AudioMixerConfig, SOUND_UPDATE, classify_sound_bus};
use dmrun_client::config::AppConfig;
use dmrun_client::protocol::{
    App, AtomRow, ParsedAddress, ServerPacket, SoundCue, SyncDeflateDecoder, SyncDeflateEncoder,
    ViewAppearances, ViewportMetrics, WingetMsg, WsConnectOptions,
    address::parse_address,
    http::parse_atlas_batch,
    ws::answer_winget,
};
use dmrun_client::render::SHADERS_WGSL;
use dmrun_client::scene::{
    BACKGROUND_LAYER, CameraFollow, DecodedSpriteSheet, DpiScale, EFFECTS_LAYER, FLOAT_PLANE,
    LogicalPx, LogicalVec2, PlateMasterInfo, PlateRelayOp, build_fog_grid, compare_layers,
    compute_overscan_planes, dir_to_slot, flatten_atom, hit_test, is_game_color_plate,
    order_grouped_ops, parse_dmi_description, parse_dmi_from_png, parse_screen_loc,
    select_active_game_color_plate,
};
use dmrun_client::ui::{
    AnimatedTabPill, CardHoverLift, SmoothCollapse, SpringConfig, SpringF32, ToastSeverity,
    ToastStack, parse_chat_html,
};
use dmrun_client::webview::WebViewHost;
use flate2::Compression;
use flate2::write::ZlibEncoder;
use serde_json::json;
use std::collections::HashMap;
use std::io::Write;
use std::sync::Arc;

#[test]
fn wgsl_shaders_parse_and_validate_cleanly_via_naga() {
    let module = naga::front::wgsl::parse_str(SHADERS_WGSL)
        .expect("shaders.wgsl must parse without syntax errors");
    let mut validator = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    );
    validator
        .validate(&module)
        .expect("shaders.wgsl must pass full naga validation");

    let entry_names: Vec<&str> = module.entry_points.iter().map(|e| e.name.as_str()).collect();
    for required in [
        "vs_sprite",
        "fs_sprite",
        "vs_quad",
        "fs_composite",
        "fs_alpha_mask",
        "fs_rays",
        "fs_fog_of_war",
    ] {
        assert!(
            entry_names.contains(&required),
            "missing WGSL entry point {required}; found {entry_names:?}"
        );
    }
}

#[test]
fn raw_deflate_sync_flush_roundtrip_persists_dictionary_across_frames() {
    let mut enc = SyncDeflateEncoder::new();
    let mut dec = SyncDeflateDecoder::new();

    let payload_1 = r#"{"t":"view","cx":10,"cy":10,"rx":7,"ry":7,"atoms":[[1,10,10,0,"floor",{"i":"icons/turf/floors.dmi","s":"plating"}]]}"#;
    let payload_2 = r#"{"t":"view_delta","cx":11,"cy":10,"rx":7,"ry":7,"atoms":[[2,11,10,0,"floor",{"i":"icons/turf/floors.dmi","s":"plating"}]],"atom_order":[1,2],"screen":[],"screen_order":[]}"#;

    let frame_1 = enc.encode_frame(payload_1.as_bytes());
    let frame_2 = enc.encode_frame(payload_2.as_bytes());

    // Second frame should compress much better thanks to the persistent LZ77 sliding window!
    assert!(frame_2.len() < payload_2.len());
    assert_eq!(dec.decode_frame_text(&frame_1).unwrap(), payload_1);
    assert_eq!(dec.decode_frame_text(&frame_2).unwrap(), payload_2);
}

#[test]
fn view_appearances_decodes_slots_layers_order_runs_poses_and_loc_plane() {
    let mut va = ViewAppearances::new();

    // Full view with ac=1, layered=1, 12-element AtomRow carrying locPlane=14 at index 11 (Bug 8!)
    let full = json!({
        "t": "view",
        "ac": 1,
        "cx": 50,
        "cy": 50,
        "rx": 7,
        "ry": 7,
        "tl": 0.5,
        "atoms": [
            [101, 50, 50, 0, "plating", [0, {"i": "turf.dmi", "s": "floor", "p": -2}]],
            [102, 50, 50, 2, "assistant", [1, {
                "i": "human.dmi",
                "s": "body",
                "d": 2,
                "x": 4,
                "y": 2,
                "step": [4, 0],
                "o": [[0, {"i": "uniform.dmi", "s": "grey"}], 0]
            }, 1]],
            // client.images row with FLOAT_PLANE (-32767) and loc_plane = 14 at index 11
            [103, 50, 50, 1, "hud_marker", [2, {"i": "hud.dmi", "s": "ping", "p": -32767}], 0, 102, 0, 0, 0, 14]
        ],
        "screen": [
            [201, "CENTER", "reticle", [3, {"i": "screen.dmi", "s": "aim"}]]
        ]
    });

    let v0 = va.decode_view_json(&full).expect("decode full view");
    assert_eq!(v0.atoms.len(), 3);
    assert_eq!(v0.atoms[1].app.o.as_ref().unwrap().len(), 2);
    assert_eq!(
        v0.atoms[1].app.o.as_ref().unwrap()[1].s.as_deref(),
        Some("grey")
    );
    assert_eq!(v0.atoms[2].loc_plane, Some(14));

    // Flatten the FLOAT_PLANE image and verify it inherits loc_plane = 14 (Bug 8!)
    let mut ops = Vec::new();
    let mut mt = Vec::new();
    let mut seq = 1;
    flatten_atom(&v0.atoms[2], &mut ops, &mut mt, &mut seq, None);
    assert_eq!(ops.len(), 1);
    assert_eq!(ops[0].plane, 14);
    assert_eq!(ops[0].id, 102); // draws/clicks as loc

    // Delta view reusing slot 0, order runs `[0, 2]` + new ID 104, and PoseDelta moving mob 102
    let delta = json!({
        "t": "view_delta",
        "ac": 1,
        "cx": 51,
        "cy": 50,
        "rx": 7,
        "ry": 7,
        "atom_runs": [[0, 2], 104],
        "atom_order": [],
        "atoms": [
            [104, 51, 50, 0, "plating2", 0]
        ],
        "poses": [
            [102, 51, 50, 2, -3, 4, 8]
        ],
        "screen_runs": null,
        "screen_order": [],
        "screen": []
    });

    let v1 = va.decode_view_json(&delta).expect("decode view_delta");
    let ids: Vec<u64> = v1.atoms.iter().map(|a| a.id).collect();
    assert_eq!(ids, vec![101, 102, 104]);
    assert_eq!(v1.atoms[2].app.i.as_deref(), Some("turf.dmi"));
    // PoseDelta preserved base pixel_x (4 - 4 = 0) + new sx (2) = 2, and base pixel_y (2 - 0 = 2) + new sy (-3) = -1
    let mob = &v1.atoms[1];
    assert_eq!(mob.x, 51);
    assert_eq!(mob.app.d, Some(4));
    assert_eq!(mob.app.step, Some([2.0, -3.0]));
    assert_eq!(mob.app.x, Some(2.0));
    assert_eq!(mob.app.y, Some(-1.0));
    assert_eq!(mob.glide, Some(8.0));
}

#[test]
fn winget_always_reports_dpi_1_and_hwmode_true() {
    let req = WingetMsg {
        id: 77,
        controls: vec!["".to_string(), "mainwindow.map".to_string()],
        props: vec!["dpi".to_string(), "hwmode".to_string(), "size".to_string()],
    };
    let reply = answer_winget(
        &req,
        ViewportMetrics {
            map_width: 1024,
            map_height: 768,
            window_width: 1440,
            window_height: 900,
        },
    );
    assert_eq!(reply.get(".dpi").and_then(|v| v.as_str()), Some("1"));
    assert_eq!(reply.get(".hwmode").and_then(|v| v.as_str()), Some("true"));
    assert_eq!(
        reply.get("mainwindow.map.size").and_then(|v| v.as_str()),
        Some("1024x768")
    );
}

#[test]
fn address_parser_handles_all_schemes_and_preserves_mount_paths() {
    let ep = match parse_address("https://station.example.org/play").unwrap() {
        ParsedAddress::Dmrun(e) => e,
        _ => panic!("expected Dmrun"),
    };
    assert_eq!(ep.http_base, "https://station.example.org/play/");
    assert_eq!(ep.api_url("/status"), "https://station.example.org/play/status");
    let ws = ep.ws_url(&WsConnectOptions::default()).unwrap();
    assert!(ws.as_str().starts_with("wss://station.example.org/play/?"));
    assert!(ws.as_str().contains("compress=deflate"));
    assert!(ws.as_str().contains("view=delta"));
    assert!(ws.as_str().contains("sight=shade"));
    assert!(ws.as_str().contains("sight_turf=1"));

    let local = match parse_address("dmrun://127.0.0.1:8380").unwrap() {
        ParsedAddress::Dmrun(e) => e,
        _ => panic!("expected Dmrun"),
    };
    assert_eq!(local.http_base, "http://127.0.0.1:8380/");
    assert!(!local.secure);

    let byond = parse_address("byond://game.example.org:2500").unwrap();
    for (address, expected) in [
        ("byond://game.example.org:80", 80),
        ("byond://[::1]:80?join", 80),
        ("byond://[::1]", 1337),
    ] {
        assert!(matches!(parse_address(address), Ok(ParsedAddress::Byond { port, .. }) if port == expected));
    }
    assert!(matches!(
        byond,
        ParsedAddress::Byond {
            port: 2500,
            ..
        }
    ));
}

#[test]
fn layer_ordering_handles_background_layer_and_keep_together_depth_sorting() {
    // BACKGROUND_LAYER (20000) MUST sort before ordinary layers (2.0) and EFFECTS_LAYER (5000)!
    assert!(compare_layers(BACKGROUND_LAYER, 2.0, false, false).is_lt());
    assert!(compare_layers(BACKGROUND_LAYER, EFFECTS_LAYER, false, false).is_lt());
    // Screen objects sort above map objects on the same layer band
    assert!(compare_layers(4.0, 4.0, false, true).is_lt());

    // Bugs 6 & 11: KEEP_TOGETHER group members must stay contiguous AND sort by depth (layer, sub, seq)
    let atom = AtomRow {
        id: 1,
        x: 5,
        y: 5,
        rank: 2,
        name: "mob".into(),
        app: Arc::new(App {
            i: Some("mob.dmi".into()),
            s: Some("base".into()),
            l: Some(4.0),
            f: Some(32), // KEEP_TOGETHER
            tr: Some([1.0, 0.0, 0.0, 0.0, 1.0, 0.0]),
            o: Some(vec![
                // High float layer emitted FIRST in wire order
                App {
                    i: Some("hat.dmi".into()),
                    s: Some("hat".into()),
                    l: Some(-2.0),
                    ..Default::default()
                },
                // Lower float layer emitted SECOND in wire order — must draw BEFORE hat!
                App {
                    i: Some("shirt.dmi".into()),
                    s: Some("shirt".into()),
                    l: Some(-10.0),
                    ..Default::default()
                },
            ]),
            ..Default::default()
        }),
        glide: None,
        loc: None,
        anchor_x: None,
        anchor_y: None,
        loc_mouse: None,
        loc_plane: None,
    };

    let mut ops = Vec::new();
    let mut mt = Vec::new();
    let mut seq = 1;
    flatten_atom(&atom, &mut ops, &mut mt, &mut seq, None);
    let ordered = order_grouped_ops(ops);

    let states: Vec<&str> = ordered
        .iter()
        .filter(|o| !o.group_anchor)
        .map(|o| o.state.as_str())
        .collect();
    assert_eq!(states, vec!["base", "shirt", "hat"]);
}

#[test]
fn overscan_and_active_game_plate_respect_multi_z_and_filter_consistency() {
    let mut targets = HashMap::new();
    targets.insert(
        "*Game rendering plate #0: AUTOGENERATED RENDER TGT".to_string(),
        -10,
    );
    targets.insert(
        "*Non-Game rendering plate #0: AUTOGENERATED RENDER TGT".to_string(),
        -9,
    );
    targets.insert(
        "*Game rendering plate #1: AUTOGENERATED RENDER TGT".to_string(),
        -20,
    );
    targets.insert(
        "*Non-Game rendering plate #1: AUTOGENERATED RENDER TGT".to_string(),
        -19,
    );
    targets.insert("*lighting".to_string(), -25);
    targets.insert("*mask_src".to_string(), -26);

    assert!(is_game_color_plate(
        Some("*Game rendering plate #1: AUTOGENERATED RENDER TGT"),
        &targets
    ));

    let mut masters = HashMap::new();
    // Active master plane 0 draws plate #1 (-20) directly to screen
    masters.insert(0, PlateMasterInfo { rt: None, alpha: 255.0, ..Default::default() });
    // Upper unused master plane 10 draws plate #0 (-10) directly to screen
    masters.insert(10, PlateMasterInfo { rt: None, alpha: 255.0, ..Default::default() });
    // Disabled upper lighting plane with alpha=0 consuming *mask_src — MUST NOT block overscan!
    masters.insert(
        50,
        PlateMasterInfo {
            rt: Some("*disabled_light".into()),
            alpha: 0.0,
            ..Default::default()
        },
    );
    masters.insert(
        -20,
        PlateMasterInfo {
            rt: Some("*Game rendering plate #1: AUTOGENERATED RENDER TGT".into()),
            alpha: 255.0,
            filters: vec![dmrun_client::protocol::AppearanceFilter {
                filter_type: Some("alpha".into()),
                render_source: Some("*mask_src".into()),
                ..Default::default()
            }],
            ..Default::default()
        },
    );
    masters.insert(
        -25,
        PlateMasterInfo {
            rt: Some("*lighting".into()),
            alpha: 255.0,
            ..Default::default()
        },
    );
    masters.insert(
        -26,
        PlateMasterInfo {
            rt: Some("*mask_src".into()),
            alpha: 255.0,
            ..Default::default()
        },
    );

    let checks = vec![
        PlateRelayOp {
            plane: 0,
            source: Some("*Game rendering plate #1: AUTOGENERATED RENDER TGT".into()),
            alpha: 1.0,
            ..Default::default()
        },
        PlateRelayOp {
            plane: 10,
            source: Some("*Game rendering plate #0: AUTOGENERATED RENDER TGT".into()),
            alpha: 1.0,
            ..Default::default()
        },
        PlateRelayOp {
            plane: -20,
            source: Some("*lighting".into()),
            alpha: 1.0,
            ..Default::default()
        },
        PlateRelayOp {
            plane: 50,
            source: Some("*mask_src".into()),
            alpha: 1.0,
            ..Default::default()
        },
    ];

    let active = select_active_game_color_plate(&targets, &checks, &masters);
    // Bug 10: active floor has lowest visible consumer plane (0 < 10) -> plate #1 (-20)
    assert_eq!(active, Some(-20));

    let mut plane_ops: HashMap<i32, Vec<PlateRelayOp>> = HashMap::new();
    for op in &checks {
        plane_ops.entry(op.plane).or_default().push(op.clone());
    }

    // Bug 5: live-consumer BFS ignores alpha=0 plane 50, so -20, -25, and -26 all overscan together!
    let overscan = compute_overscan_planes(
        &targets,
        &plane_ops,
        &checks,
        &masters,
        active,
        |_| false,
        |_| false,
    );
    assert!(overscan.contains(&-20));
    assert!(overscan.contains(&-25));
    assert!(overscan.contains(&-26));

    // If *mask_src (-26) has screen-anchored art so it CANNOT overscan, fixed-point pass
    // must reject -20 too so no filter mixes overscanned dst with non-overscanned render_source!
    let rejected = compute_overscan_planes(
        &targets,
        &plane_ops,
        &checks,
        &masters,
        active,
        |_| false,
        |id| id == -26,
    );
    assert!(rejected.is_empty());
}

#[test]
fn dmi_ztxt_png_parser_extracts_states_dirs_and_delays() {
    let desc = "\
# BEGIN DMI
version = 4.0
\twidth = 32
\theight = 32
state = \"floor\"
\tdirs = 1
\tframes = 1
state = \"walk\"
\tdirs = 4
\tframes = 3
\tdelay = 2,3,2
\trewind = 1
\tmovement = 1
# END DMI
";
    let meta_direct = parse_dmi_description(desc);
    assert_eq!(meta_direct.width, 32);
    assert_eq!(meta_direct.states["floor"].first_frame, 0);
    let walk = &meta_direct.states["walk"];
    assert_eq!(walk.dirs, 4);
    assert_eq!(walk.frames, 3);
    assert_eq!(walk.delays, vec![2.0, 3.0, 2.0]);
    assert!(walk.rewind);
    assert!(walk.movement);
    assert_eq!(walk.first_frame, 1);

    // Synthesize a valid PNG with a real zlib-compressed `zTXt` Description chunk
    let mut zenc = ZlibEncoder::new(Vec::new(), Compression::default());
    zenc.write_all(desc.as_bytes()).unwrap();
    let compressed = zenc.finish().unwrap();

    let mut chunk_data = Vec::new();
    chunk_data.extend_from_slice(b"Description\0");
    chunk_data.push(0); // zlib compression method
    chunk_data.extend_from_slice(&compressed);

    let mut png = Vec::new();
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    png.extend_from_slice(&(chunk_data.len() as u32).to_be_bytes());
    png.extend_from_slice(b"zTXt");
    png.extend_from_slice(&chunk_data);
    png.extend_from_slice(&0u32.to_be_bytes()); // crc placeholder
    png.extend_from_slice(&0u32.to_be_bytes());
    png.extend_from_slice(b"IEND");
    png.extend_from_slice(&0u32.to_be_bytes());

    let parsed = parse_dmi_from_png(&png).expect("must extract zTXt Description chunk");
    assert_eq!(parsed, meta_direct);
    assert_eq!(dir_to_slot(1, 4), 1); // NORTH -> 1
    assert_eq!(dir_to_slot(6, 8), 4); // SE -> 4
}

#[test]
fn logical_physical_units_fog_grid_screen_loc_and_hit_testing() {
    let logical = LogicalVec2::new(480.0, 480.0);
    let scale = DpiScale::new(2.0);
    let phys = logical.to_physical(scale);
    assert_eq!(phys.dimensions_u32(), (960, 960));
    assert_eq!(phys.to_logical(scale), logical);
    assert_eq!(LogicalPx(32.0).to_physical(scale).get(), 64.0);

    // Fog grid unpacks 3x3 (rx=1, ry=1 -> 9 bits -> 3 hex nibbles):
    // R = any_opaque, G = turf_opaque (fallback to sight_opaque when absent), B = sight_shade, A = 255.
    let fog_legacy = build_fog_grid(Some("100"), Some("200"), None, 1, 1).unwrap();
    assert_eq!((fog_legacy.cols, fog_legacy.rows), (3, 3));
    assert_eq!(fog_legacy.rgba[0], 0); // cell 0 open
    assert_eq!(fog_legacy.rgba[1], 0); // cell 0 not turf-opaque
    assert_eq!(fog_legacy.rgba[2], 255); // cell 0 sightShade
    assert_eq!(fog_legacy.rgba[3], 255);
    assert_eq!(fog_legacy.rgba[4], 255); // cell 1 any_opaque
    assert_eq!(fog_legacy.rgba[5], 255); // cell 1 fallback turf_opaque == sight_opaque

    // Distinct movable-only opaque cell (smoke: bit 1 -> R=255, G=0) vs solid wall (bit 2 -> R=255, G=255)
    let fog_2bit = build_fog_grid(Some("100"), Some("600"), Some("400"), 1, 1).unwrap();
    assert_eq!((fog_2bit.rgba[4], fog_2bit.rgba[5], fog_2bit.rgba[6]), (255, 0, 0)); // cell 1 = smoke
    assert_eq!((fog_2bit.rgba[8], fog_2bit.rgba[9], fog_2bit.rgba[10]), (255, 255, 0)); // cell 2 = solid wall
    assert_eq!((fog_2bit.rgba[0], fog_2bit.rgba[1], fog_2bit.rgba[2]), (0, 0, 255)); // cell 0 = sightShade only

    // BYOND screen_loc parsing
    assert_eq!(parse_screen_loc("WEST,SOUTH", 15, 15), Some([0.0, 0.0]));
    assert_eq!(parse_screen_loc("EAST,NORTH", 15, 15), Some([14.0 * 32.0, 14.0 * 32.0]));
    assert_eq!(parse_screen_loc("CENTER", 15, 15), Some([7.0 * 32.0, 7.0 * 32.0]));

    // Pixel-accurate hit testing distinguishes transparent vs opaque pixels
    let mut rgba = vec![0u8; 32 * 32 * 4];
    // Make bottom-left pixel (ix=5, iy=5 => PNG row 26, col 5) opaque
    let idx = ((26 * 32 + 5) * 4) as usize;
    rgba[idx + 3] = 255;
    let sheet = Arc::new(DecodedSpriteSheet {
        path: "item.dmi".into(),
        width: 32,
        height: 32,
        rgba,
        meta: Default::default(),
    });
    let atom = AtomRow {
        id: 42,
        x: 0,
        y: 0,
        rank: 1,
        name: "toolbox".into(),
        app: Arc::new(App {
            i: Some("item.dmi".into()),
            ..Default::default()
        }),
        glide: None,
        loc: None,
        anchor_x: None,
        anchor_y: None,
        loc_mouse: None,
        loc_plane: None,
    };
    let mut ops = Vec::new();
    let mut mt = Vec::new();
    let mut seq = 1;
    flatten_atom(&atom, &mut ops, &mut mt, &mut seq, Some([0.0, 0.0]));
    let cam = CameraFollow::new(false);
    // Transparent corner misses
    assert!(hit_test(&ops, &cam, LogicalVec2::new(1.0, 1.0), 0.0, 0.0, |_| Some(Arc::clone(&sheet))).is_none());
    // Opaque pixel hits ID 42 at (5, 5)
    let hit = hit_test(&ops, &cam, LogicalVec2::new(5.5, 5.5), 0.0, 0.0, |_| Some(Arc::clone(&sheet))).unwrap();
    assert_eq!((hit.id, hit.ix, hit.iy), (42, 5, 5));
}

#[test]
fn spring_motion_chat_html_audio_webview_atlas_batch_and_config() {
    // Spring convergence with dt clamping
    let mut spring = SpringF32::new(0.0, SpringConfig::critically_damped(20.0));
    spring.set_target(100.0);
    for _ in 0..80 {
        spring.step(0.016);
    }
    assert!((spring.value - 100.0).abs() < 0.05);

    let mut pill = AnimatedTabPill::new();
    let (x, w, _) = pill.move_to(10.0, 80.0, 0.016);
    assert_eq!((x, w), (10.0, 80.0));

    let mut collapse = SmoothCollapse::new(true);
    collapse.toggle();
    let (v, anim) = collapse.step(0.016);
    assert!(anim && v < 1.0);

    let mut hover = CardHoverLift::new();
    let (lift, _, _) = hover.update(true, 0.016);
    assert!(lift > 0.0);

    let mut toasts = ToastStack::default();
    toasts.push("Connected!", ToastSeverity::Success, 3.0);
    assert_eq!(toasts.items().len(), 1);

    // Rich SS13 HTML chat parser with clickable byond:// link & classes
    let runs = parse_chat_html(
        "<span class='danger'><b>ALERT:</b></span> Hull breach at <a href='byond://?src=1;go=1'>Bridge &amp; Hall</a>!",
    );
    assert!(runs.iter().any(|r| r.bold && r.text.contains("ALERT:")));
    assert!(runs.iter().any(|r| r.href.as_deref() == Some("byond://?src=1;go=1") && r.text == "Bridge & Hall"));

    // Audio mixer classification & SOUND_UPDATE
    let mut audio = AudioHost::new();
    let mixer = AudioMixerConfig::default();
    let cue = SoundCue {
        file: Some("sound/music/lobby.ogg".into()),
        channel: 1,
        volume: 80.0,
        repeat: 1,
        ..Default::default()
    };
    assert_eq!(classify_sound_bus(&cue), AudioBus::Music);
    audio.handle_cue(&cue, &mixer);
    assert_eq!(audio.active_channels(), 1);
    audio.handle_cue(
        &SoundCue {
            channel: 1,
            volume: 40.0,
            status: SOUND_UPDATE,
            ..Default::default()
        },
        &mixer,
    );
    assert_eq!(audio.active_channels(), 1);

    // WebView browse() / winset() lifecycle
    let mut wv = WebViewHost::new();
    wv.open_or_update(
        "window=tgui_apc;size=420x360;title=APC Control",
        "<html><body><a href='byond://?act=toggle'>Toggle</a></body></html>",
    );
    assert_eq!(wv.visible_window_ids(), vec!["tgui_apc"]);
    wv.apply_winset("tgui_apc", "is-visible=false");
    assert!(wv.visible_window_ids().is_empty());

    // Atlas batch binary framing
    let mut batch_wire = Vec::new();
    batch_wire.extend_from_slice(&3u32.to_le_bytes());
    batch_wire.extend_from_slice(b"PNG");
    batch_wire.extend_from_slice(&0u32.to_le_bytes());
    let parsed_batch = parse_atlas_batch(&batch_wire, 2).unwrap();
    assert_eq!(parsed_batch, vec![Some(b"PNG".to_vec()), None]);

    // ServerPacket parses all aliases cleanly
    assert!(matches!(
        ServerPacket::from_json_str(r#"{"t":"out","text":"hi"}"#).unwrap(),
        ServerPacket::ChatOutput { .. }
    ));
    assert!(matches!(
        ServerPacket::from_json_str(r#"{"t":"reboot"}"#).unwrap(),
        ServerPacket::Reboot
    ));

    // Config save/load roundtrip in a temporary path
    let tmp = std::env::temp_dir().join("dmrun_native_client_test_config.json");
    let cfg = AppConfig::default();
    cfg.save_to(&tmp).unwrap();
    let loaded = AppConfig::load_from(&tmp).unwrap();
    assert_eq!(loaded.player_name, cfg.player_name);
    let _ = std::fs::remove_file(&tmp);
}

#[test]
fn rays_filter_defaults_flags_to_3_in_flatten() {
    let atom = AtomRow {
        id: 7,
        x: 2,
        y: 3,
        rank: 1,
        name: "beacon".into(),
        app: Arc::new(App {
            i: Some("beacon.dmi".into()),
            filters: Some(vec![dmrun_client::protocol::AppearanceFilter {
                filter_type: Some("rays".into()),
                size: Some(24.0),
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
    };
    let mut ops = Vec::new();
    let mut mt = Vec::new();
    let mut seq = 1;
    flatten_atom(&atom, &mut ops, &mut mt, &mut seq, None);
    let anchor = ops.iter().find(|o| o.group_anchor).expect("filtered anchor");
    assert_eq!(anchor.filters.as_ref().unwrap()[0].flags, Some(3));
    assert_eq!(FLOAT_PLANE, -32767);
}

#[test]
fn loopback_websocket_session_handles_deflate_view_delta_and_winget_dpi_hwmode() {
    use dmrun_client::protocol::{SessionEvent, spawn_session};
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()
        .unwrap();

    let (addr, server_handle) = rt.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
            let mut enc = SyncDeflateEncoder::new();

            // 1. Send compressed full view frame
            let full_view = json!({
                "t": "view",
                "ac": 1,
                "cx": 10,
                "cy": 10,
                "rx": 5,
                "ry": 5,
                "atoms": [[1, 10, 10, 0, "floor", [0, {"i": "turf.dmi", "s": "steel"}]]],
                "screen": []
            })
            .to_string();
            ws.send(Message::Binary(enc.encode_frame(full_view.as_bytes()).into()))
                .await
                .unwrap();

            // 2. Send winget query for empty control dpi & hwmode
            let winget = json!({
                "t": "winget",
                "id": 99,
                "controls": [""],
                "props": ["dpi", "hwmode"]
            })
            .to_string();
            ws.send(Message::Text(winget.into())).await.unwrap();

            // 3. Wait for winget_reply and verify invariants!
            loop {
                let Some(Ok(msg)) = ws.next().await else {
                    panic!("socket closed before winget_reply");
                };
                if let Message::Text(txt) = msg {
                    let v: serde_json::Value = serde_json::from_str(&txt).unwrap();
                    if v["t"] == "winget_reply" {
                        assert_eq!(v["id"], 99);
                        assert_eq!(v["values"][".dpi"], "1");
                        assert_eq!(v["values"][".hwmode"], "true");
                        break;
                    }
                }
            }

            // 4. Send compressed delta frame + chat output
            let delta = json!({
                "t": "view_delta",
                "ac": 1,
                "cx": 11,
                "cy": 10,
                "rx": 5,
                "ry": 5,
                "atom_runs": [[0, 1], 2],
                "atom_order": [],
                "atoms": [[2, 11, 10, 2, "crew", 0]],
                "screen_runs": null,
                "screen_order": [],
                "screen": []
            })
            .to_string();
            ws.send(Message::Binary(enc.encode_frame(delta.as_bytes()).into()))
                .await
                .unwrap();
            ws.send(Message::Text(r#"{"t":"msg","text":"<b>Welcome aboard!</b>"}"#.into()))
                .await
                .unwrap();
            let _ = ws.close(None).await;
        });
        (addr, handle)
    });

    let ep = match parse_address(&format!("http://{addr}")).unwrap() {
        ParsedAddress::Dmrun(e) => e,
        _ => panic!("expected Dmrun"),
    };
    let mut handle = spawn_session(rt.handle(), ep, WsConnectOptions::default());

    let mut views = Vec::new();
    let mut chats = Vec::new();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < deadline && (views.len() < 2 || chats.is_empty()) {
        for ev in handle.poll_events() {
            match ev {
                SessionEvent::View(v) => views.push(std::sync::Arc::unwrap_or_clone(v)),
                SessionEvent::ChatOutput { text, .. } => chats.push(text),
                _ => {}
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    handle.disconnect();
    rt.block_on(server_handle).unwrap();
    assert_eq!(views.len(), 2);
    assert_eq!(views[0].atoms.len(), 1);
    assert_eq!(views[1].atoms.len(), 2);
    assert_eq!(views[1].atoms[1].app.i.as_deref(), Some("turf.dmi"));
    assert_eq!(chats, vec!["<b>Welcome aboard!</b>".to_string()]);
}

#[test]
fn aaa_launcher_cover_uv_preserves_aspect_and_i18n_auth_errors() {
    use dmrun_client::ui::{LauncherState, UiLocale, cover_uv_rect, localize_auth_error};

    // The launcher opens directly on the station stage.
    let launcher = LauncherState::new();
    assert_eq!(launcher.active_nav, dmrun_client::ui::launcher::NavSection::Discover);

    // 2. Hero `object-fit: cover` UV math preserves exact 16:9 image aspect ratio
    //    across ultrawide fullscreen (e.g., 2032x1230 -> hero 1320x380) and narrow vertical splits!
    let tex = egui::Vec2::new(1672.0, 941.0);
    for container in [
        egui::Vec2::new(1320.0, 380.0), // wide fullscreen hero
        egui::Vec2::new(600.0, 340.0),  // narrow tiling WM split
        egui::Vec2::new(400.0, 500.0),  // tall portrait
        egui::Vec2::new(1672.0, 941.0), // exact match
    ] {
        let uv = cover_uv_rect(container, tex, 0.64, 0.44);
        assert!(uv.min.x >= 0.0 && uv.max.x <= 1.0 + 1e-5);
        assert!(uv.min.y >= 0.0 && uv.max.y <= 1.0 + 1e-5);
        let sampled_w = uv.width() * tex.x;
        let sampled_h = uv.height() * tex.y;
        let sampled_aspect = sampled_w / sampled_h;
        let container_aspect = container.x / container.y;
        assert!(
            (sampled_aspect - container_aspect).abs() < 1e-3,
            "aspect ratio distortion detected: sampled={sampled_aspect:.4} vs container={container_aspect:.4}"
        );
    }

    // 3. Full multi-locale i18n and auth error localization
    assert_eq!(UiLocale::from_code("zh-Hans"), UiLocale::ZhHans);
    assert_eq!(UiLocale::from_code("en"), UiLocale::En);
    assert_eq!(UiLocale::ZhHans.toggle(), UiLocale::ZhHant);
    assert_eq!(UiLocale::ZhHant.toggle(), UiLocale::En);
    assert!(localize_auth_error(UiLocale::ZhHans, "session_expired").contains("凭证已过期"));
    assert!(localize_auth_error(UiLocale::ZhHans, "invalid_code (HTTP 400)").contains("验证码"));
    assert!(localize_auth_error(UiLocale::ZhHans, "account_unavailable (HTTP 409)").contains("已被占用"));
    assert!(localize_auth_error(UiLocale::En, "rate_limited (HTTP 429)").contains("60 seconds"));
}

#[test]
fn local_identity_ed25519_tofu_sign_verify_and_persist_0600() {
    use dmrun_client::protocol::{
        LocalIdentity, normalize_ckey, tofu_challenge_message, verify_tofu_signature,
    };

    let unique = format!(
        "dmrun_d3_identity_{}_{}.pkcs8",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let tmp = std::env::temp_dir().join(unique);
    let _ = std::fs::remove_file(&tmp);

    let id1 = LocalIdentity::load_or_create_at(&tmp).expect("create identity");
    assert!(tmp.exists());

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&tmp).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "identity.pkcs8 must be 0600 on Unix");
    }

    let id2 = LocalIdentity::load_or_create_at(&tmp).expect("reload identity");
    let _ = std::fs::remove_file(&tmp);

    assert_eq!(id1.pubkey_hex(), id2.pubkey_hex());
    assert_eq!(id1.pubkey_hex().len(), 64);
    assert!(id1.pubkey_hex().bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));

    let fp = id1.fingerprint();
    assert!(fp.starts_with("ed25519:"));
    assert!(fp.contains("..."));
    assert_eq!(
        fp,
        format!(
            "ed25519:{}...{}",
            &id1.pubkey_hex()[..8],
            &id1.pubkey_hex()[60..]
        )
    );

    let ckey = normalize_ckey("Captain_42!");
    assert_eq!(ckey, "captain42");
    assert_eq!(normalize_ckey("@FakeKey"), "@fakekey");
    let nonce = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    assert_eq!(
        tofu_challenge_message(&ckey, nonce),
        format!("dmrun-tofu-v1\ncaptain42\n{nonce}")
    );

    let sig = id1.sign_tofu_challenge(&ckey, nonce);
    assert_eq!(sig.len(), 128);
    assert!(sig.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));

    verify_tofu_signature(&id2.pubkey_hex(), &ckey, nonce, &sig)
        .expect("valid Ed25519 TOFU signature must verify");
    assert!(verify_tofu_signature(&id2.pubkey_hex(), "otherckey", nonce, &sig).is_err());
    assert!(verify_tofu_signature(&id2.pubkey_hex(), &ckey, "wrongnonce", &sig).is_err());

    let other = LocalIdentity::generate_ephemeral().unwrap();
    assert!(verify_tofu_signature(&other.pubkey_hex(), &ckey, nonce, &sig).is_err());
}

#[test]
fn http_pubkey_tofu_and_passport_exchange_wire_roundtrip() {
    use dmrun_client::protocol::{HttpClient, LocalIdentity, verify_tofu_signature};
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let nonce = "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789";

    let server = std::thread::spawn(move || {
        for _ in 0..3 {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut req_line = String::new();
            reader.read_line(&mut req_line).unwrap();
            let path = req_line.split_whitespace().nth(1).unwrap_or("").to_string();

            let mut content_len = 0usize;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                if let Some((k, v)) = line.split_once(':') {
                    if k.eq_ignore_ascii_case("content-length") {
                        content_len = v.trim().parse().unwrap_or(0);
                    }
                }
            }
            let mut body_buf = vec![0u8; content_len];
            reader.read_exact(&mut body_buf).unwrap();
            let req_json: serde_json::Value = serde_json::from_slice(&body_buf).unwrap();

            let resp_body = match path.as_str() {
                "/auth/pubkey/challenge" => {
                    assert_eq!(req_json["key"], "Captain_42");
                    assert_eq!(req_json["pubkey"].as_str().unwrap().len(), 64);
                    json!({
                        "nonce": nonce,
                        "ckey": "captain42",
                        "expires_in": 60
                    })
                    .to_string()
                }
                "/auth/pubkey/verify" => {
                    let pk = req_json["pubkey"].as_str().unwrap();
                    let n = req_json["nonce"].as_str().unwrap();
                    let sig = req_json["signature"].as_str().unwrap();
                    assert_eq!(n, nonce);
                    verify_tofu_signature(pk, "captain42", n, sig)
                        .expect("server verifies client TOFU signature");
                    json!({
                        "session_token": "tok_tofu_0123456789abcdef0123456789abcdef",
                        "key": "Captain_42",
                        "ckey": "captain42",
                        "email_verified": true
                    })
                    .to_string()
                }
                "/auth/passport/exchange" => {
                    assert_eq!(req_json["passport"], "dmrp1.eyJzdWIiOiIxIn0.c2ln");
                    json!({
                        "session_token": "tok_passport_0123456789abcdef0123456789ab",
                        "key": "HubTraveler",
                        "ckey": "hubtraveler",
                        "email_verified": true
                    })
                    .to_string()
                }
                other => panic!("unexpected mock path: {other}"),
            };

            let raw = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                resp_body.len(),
                resp_body
            );
            stream.write_all(raw.as_bytes()).unwrap();
        }
    });

    let ep = match parse_address(&format!("http://{addr}")).unwrap() {
        ParsedAddress::Dmrun(e) => e,
        _ => panic!("expected Dmrun endpoint"),
    };
    let http = HttpClient::new();
    let id = LocalIdentity::generate_ephemeral().unwrap();

    let tofu_session = http
        .auth_pubkey_tofu_login(&ep, "Captain_42", &id)
        .expect("TOFU 2-step login");
    assert_eq!(tofu_session.key, "Captain_42");
    assert_eq!(tofu_session.ckey, "captain42");
    assert!(tofu_session.session_token.starts_with("tok_tofu_"));

    let pass_session = http
        .auth_passport_exchange(&ep, "dmrp1.eyJzdWIiOiIxIn0.c2ln")
        .expect("passport exchange");
    assert_eq!(pass_session.key, "HubTraveler");
    assert!(pass_session.session_token.starts_with("tok_passport_"));

    server.join().unwrap();
}

#[test]
fn directory_response_parsing_multi_mirror_fallback_and_config_compat() {
    use dmrun_client::protocol::{
        fetch_directory_with_fallback, normalize_directory_mirror_url, parse_directory_json,
        validate_http_url,
    };
    use std::io::{Read, Write};
    use std::net::TcpListener;

    // 1. Validate URL guards & mirror normalization
    assert_eq!(
        normalize_directory_mirror_url("https://hub.dmrun.org").unwrap(),
        "https://hub.dmrun.org/api/v1/servers"
    );
    assert_eq!(
        normalize_directory_mirror_url("https://mirror.example.cn/servers.json").unwrap(),
        "https://mirror.example.cn/servers.json"
    );
    assert!(validate_http_url("file:///etc/passwd").is_err());
    assert!(validate_http_url("https://user:pass@example.com/a.png").is_err());

    // 2. Parse D1 exact `/api/v1/servers` payload schema
    let sample = json!({
        "schema_version": 1,
        "generated_at": 1765190400000u64,
        "hub_name": "DMRun Community Directory",
        "pubkey_hex": "0".repeat(64),
        "servers": [
            {
                "id": "orbit-flagship",
                "name": "Orbit Station",
                "address": "https://station.example.org/play/",
                "tagline": "Flagship NovaSector station",
                "banner_url": "https://station.example.org/banner.webp",
                "codebase": "NovaSector",
                "language": "zh-Hans",
                "tags": ["MRP", "CN"],
                "players": 42,
                "max_players": 120,
                "auth_mode": "email-verify",
                "pubkey_auth": true,
                "sso_label": "社区反馈中心",
                "online": true,
                "last_seen_ms": 1765190395000u64
            }
        ]
    })
    .to_string();

    let parsed = parse_directory_json(&sample).expect("parse D1 directory");
    assert_eq!(parsed.schema_version.as_deref(), Some("1"));
    assert_eq!(parsed.hub_name.as_deref(), Some("DMRun Community Directory"));
    assert_eq!(parsed.servers.len(), 1);
    let srv = &parsed.servers[0];
    assert_eq!(srv.id, "orbit-flagship");
    assert_eq!(srv.codebase.as_deref(), Some("NovaSector"));
    assert_eq!(srv.language.as_deref(), Some("zh-Hans"));
    assert_eq!(srv.tags, vec!["MRP", "CN"]);
    assert_eq!((srv.players, srv.max_players), (42, 120));
    assert!(srv.pubkey_auth);
    assert_eq!(srv.sso_label.as_deref(), Some("社区反馈中心"));
    assert!(srv.online);

    // 3. Multi-mirror fallback: mirror #1 returns HTTP 503, mirror #2 returns 200 OK
    let bad_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let bad_addr = bad_listener.local_addr().unwrap();
    let bad_srv = std::thread::spawn(move || {
        if let Ok((mut s, _)) = bad_listener.accept() {
            let mut buf = [0u8; 512];
            let _ = s.read(&mut buf);
            let _ = s.write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        }
    });

    let good_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let good_addr = good_listener.local_addr().unwrap();
    let sample_clone = sample.clone();
    let good_srv = std::thread::spawn(move || {
        if let Ok((mut s, _)) = good_listener.accept() {
            let mut buf = [0u8; 512];
            let _ = s.read(&mut buf);
            let raw = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                sample_clone.len(),
                sample_clone
            );
            let _ = s.write_all(raw.as_bytes());
        }
    });

    let m1 = format!("http://{bad_addr}/api/v1/servers");
    let m2 = format!("http://{good_addr}/servers.json");
    let (used_mirror, dir) =
        fetch_directory_with_fallback(&[m1, m2.clone()]).expect("must fall back to healthy mirror");
    assert_eq!(used_mirror, m2);
    assert_eq!(dir.servers.len(), 1);
    assert_eq!(dir.servers[0].id, "orbit-flagship");

    bad_srv.join().unwrap();
    good_srv.join().unwrap();

    // 4. Backward compatibility: old config.json without `directory_mirrors` loads cleanly
    let legacy_cfg: AppConfig = serde_json::from_str(r#"{"player_name":"LegacyPilot"}"#)
        .expect("old config.json without directory_mirrors must deserialize");
    assert_eq!(legacy_cfg.player_name, "LegacyPilot");
    assert!(!legacy_cfg.directory_mirrors.is_empty());
}

#[test]
fn os_protocol_desktop_entry_windows_reg_and_cli_flag() {
    use dmrun_client::app::{CliCommand, LaunchOptions};
    use dmrun_client::protocol::{render_linux_desktop_entry, windows_reg_commands};

    let simple = render_linux_desktop_entry("/opt/dmrun/dmrun-client");
    assert!(simple.contains("[Desktop Entry]"));
    assert!(simple.contains("Exec=/opt/dmrun/dmrun-client %u\n"));
    assert!(simple.contains("MimeType=x-scheme-handler/dmrun;x-scheme-handler/dmruns;\n"));

    let spaced = render_linux_desktop_entry("/home/my user/DMRun Client/dmrun-client");
    assert!(spaced.contains("Exec=\"/home/my user/DMRun Client/dmrun-client\" %u\n"));

    let reg_cmds = windows_reg_commands(r"C:\Program Files\DMRun\dmrun-client.exe");
    assert_eq!(reg_cmds.len(), 8);
    assert!(reg_cmds.iter().any(|args| {
        args.contains(&r"HKCU\Software\Classes\dmrun".to_string())
            && args.contains(&"URL Protocol".to_string())
    }));
    assert!(reg_cmds.iter().any(|args| {
        args.contains(&r"HKCU\Software\Classes\dmruns\shell\open\command".to_string())
            && args.contains(&"\"C:\\Program Files\\DMRun\\dmrun-client.exe\" \"%1\"".to_string())
    }));

    match LaunchOptions::parse_args(["--register-protocol"]).unwrap() {
        CliCommand::Run(opts) => assert!(opts.register_protocol),
        other => panic!("expected Run with register_protocol=true, got {other:?}"),
    }
}

#[test]
fn server_status_branding_and_auth_config_pubkey_passport_serde() {
    use dmrun_client::protocol::{AuthConfig, ServerStatus};

    // Full new branding & auth fields
    let status: ServerStatus = serde_json::from_value(json!({
        "name": "Orbital Alpha",
        "players": 19,
        "tagline": "Heavy RP 中文空间站",
        "banner_url": "https://cdn.example.com/alpha.png",
        "codebase": "tgstation",
        "language": "zh-Hans",
        "tags": ["HRP", "CN"]
    }))
    .unwrap();
    assert_eq!(status.name, "Orbital Alpha");
    assert_eq!(status.tagline.as_deref(), Some("Heavy RP 中文空间站"));
    assert_eq!(status.banner_url.as_deref(), Some("https://cdn.example.com/alpha.png"));
    assert_eq!(status.codebase.as_deref(), Some("tgstation"));
    assert_eq!(status.language.as_deref(), Some("zh-Hans"));
    assert_eq!(status.tags, vec!["HRP", "CN"]);

    // Minimal legacy status still parses cleanly
    let legacy_status: ServerStatus = serde_json::from_str(r#"{"name":"Old","players":3}"#).unwrap();
    assert_eq!(legacy_status.name, "Old");
    assert!(legacy_status.tagline.is_none());
    assert!(legacy_status.tags.is_empty());

    // Extended AuthConfig with pubkey_auth + passport_hub + SSO
    let auth_cfg: AuthConfig = serde_json::from_value(json!({
        "mode": "email-verify",
        "pubkey_auth": true,
        "passport_hub": {
            "enabled": true,
            "issuer": "https://hub.dmrun.org"
        },
        "sso": {
            "enabled": true,
            "entry_url": "/feedback/dmrun-sso",
            "login_url": "/feedback/",
            "label": "社区反馈中心",
            "label_en": "Community Feedback"
        }
    }))
    .unwrap();
    assert_eq!(auth_cfg.mode, "email-verify");
    assert!(auth_cfg.pubkey_auth);
    let ph = auth_cfg.passport_hub.expect("passport_hub present");
    assert!(ph.enabled);
    assert_eq!(ph.issuer.as_deref(), Some("https://hub.dmrun.org"));
    let sso = auth_cfg.sso.expect("sso present");
    assert_eq!(sso.login_url, "/feedback/");
    assert_eq!(sso.entry_url, "/feedback/dmrun-sso");

    // Legacy AuthConfig without new fields defaults safely
    let legacy_auth: AuthConfig = serde_json::from_str(r#"{"mode":"legacy"}"#).unwrap();
    assert!(!legacy_auth.pubkey_auth);
    assert!(legacy_auth.passport_hub.is_none());
}

#[test]
fn desktop_appearance_config_migrates_and_clamps() {
    use dmrun_client::config::ThemeMode;
    let old: AppConfig = serde_json::from_str("{}").unwrap();
    assert_eq!((old.theme_mode, old.ui_scale), (ThemeMode::Dark, 1.));
    for (input, expected) in [(0.1, 0.85), (1.15, 1.15), (3.0, 1.6)] {
        let cfg: AppConfig =
            serde_json::from_value(json!({"ui_scale":input,"theme_mode":"light"})).unwrap();
        assert_eq!(cfg.ui_scale, expected);
        assert_eq!(cfg.theme_mode, ThemeMode::Light);
        assert_eq!(serde_json::to_value(cfg).unwrap()["theme_mode"], "light");
    }
}

#[test]
fn voluntary_directory_mirrors_parse() {
    use dmrun_client::protocol::parse_directory_json;
    let directory = parse_directory_json(r#"{"mirrors":[{"url":"https://mirror.example","operator":"Crew","region":"CN","last_verified_ms":42}]}"#).unwrap();
    let m = &directory.mirrors[0];
    assert_eq!(
        (&*m.url, &*m.region, &*m.operator, m.last_verified_ms),
        ("https://mirror.example", "CN", "Crew", 42)
    );
    assert!(parse_directory_json("[]").unwrap().mirrors.is_empty());
}

#[test]
fn system_font_uses_regular_static_face_if_installed() {
    if let Some((path, index)) = dmrun_client::ui::theme::discover_system_cjk_font() {
        assert!(path.is_file() && index < 65536);
        if path.ends_with("SourceHanSans.ttc") {
            assert_eq!(index, 17);
        }
    }
}

#[test]
fn desktop_sso_loopback_accepts_browser_handoffs() {
    use dmrun_client::protocol::desktop_sso::DesktopSsoListener;
    use std::{io::Read, net::TcpStream, time::Duration};
    let rt = tokio::runtime::Runtime::new().unwrap();
    let server = "https://station.example/play/";
    for method in ["GET", "form", "json"] {
        let listener = DesktopSsoListener::start(rt.handle(), server, server).unwrap();
        let send = |request: String| {
            let mut socket = TcpStream::connect(("127.0.0.1", listener.port)).unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            socket.write_all(request.as_bytes()).unwrap();
            let mut response = String::new();
            socket.read_to_string(&mut response).unwrap();
            response
        };
        assert_eq!(listener.state.len(), 32);
        let wrong = send(
            "GET /sso-callback?state=wrong&token=test HTTP/1.1\r\nHost: localhost\r\n\r\n".into(),
        );
        assert!(wrong.starts_with("HTTP/1.1 403"));
        assert!(listener.receiver.try_recv().is_err());
        let form = format!(
            "state={}&token=a%2Bb&key=Pilot%20One&ckey=pilotone",
            listener.state
        );
        let request = if method == "GET" {
            format!("GET /sso-callback?{form} HTTP/1.1\r\nHost: localhost\r\n\r\n")
        } else {
            let (kind, body) = if method == "json" {
                ("application/json",json!({"state":listener.state,"token":"a+b","key":"Pilot One","ckey":"pilotone"}).to_string())
            } else {
                ("application/x-www-form-urlencoded", form)
            };
            format!(
                "POST /sso-callback HTTP/1.1\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )
        };
        let reply = send(request);
        assert!(
            reply.starts_with("HTTP/1.1 200")
                && reply.contains("登录成功")
                && reply.contains("Signed in")
        );
        let cb = listener
            .receiver
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        assert_eq!(
            (&*cb.server_address, &*cb.key, &*cb.ckey, &*cb.token),
            (server, "Pilot One", "pilotone", "a+b")
        );
    }
}

#[test]
fn hovering_hero_and_its_buttons_keeps_content_stationary() {
    use dmrun_client::ui::{LauncherState, apply_obsidian_violet_theme};
    let rt = tokio::runtime::Runtime::new().unwrap();
    let ctx = egui::Context::default();
    apply_obsidian_violet_theme(&ctx);
    let mut config = AppConfig {
        locale: "en".into(),
        favorites: vec![dmrun_client::config::FavoriteServer {
            name: "Orbital Station".into(),
            address: "https://station.example/play/".into(),
            description: "Discovered test station".into(),
            featured: true,
        }],
        ..Default::default()
    };
    let mut launcher = LauncherState::new();
    launcher.set_ephemeral_identity_only(true);
    launcher.prepare_offline_preview(&config, false);
    let mut frame = |pointer: egui::Pos2| {
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(920., 1050.),
                )),
                events: vec![egui::Event::PointerMoved(pointer)],
                ..Default::default()
            },
            |ctx| {
                launcher.show(
                    ctx,
                    rt.handle(),
                    &mut config,
                    &Default::default(),
                    0.016,
                    0.,
                );
            },
        );
        let find = |label: &str| {
            output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => Some(text.pos),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing label: {label}"))
        };
        [
            find("Station line"),
            find("Play station"),
            find("Dossier"),
        ]
    };
    let outside = egui::pos2(5., 5.);
    for _ in 0..4 {
        frame(outside);
    }
    let baseline = frame(outside);
    for point in [
        egui::pos2(640., 145.),
        baseline[1] + egui::vec2(8., 6.),
        outside,
    ] {
        for _ in 0..8 {
            assert_eq!(frame(point), baseline);
        }
    }
}

#[test]
fn station_stage_fits_each_viewport_at_supported_zoom_levels() {
    use dmrun_client::ui::{LauncherState, UiLocale, theme};
    let rt = tokio::runtime::Runtime::new().unwrap();
    let ctx = egui::Context::default();
    theme::install_fonts(&ctx);
    let mut launcher = LauncherState::new();
    launcher.set_ephemeral_identity_only(true);
    let mut config = AppConfig::default();
    config.favorites.insert(
        0,
        dmrun_client::config::FavoriteServer {
            name: "Orbit Station".into(),
            address: "https://station.example.org/play/".into(),
            description: "Preview featured station fixture".into(),
            featured: true,
        },
    );
    launcher.apply_preview_fixture(&config, false);
    for (locale, dark) in [(UiLocale::ZhHans, false), (UiLocale::En, true)] {
        config.locale = locale.as_code().into();
        theme::apply_theme(&ctx, dark);
        for (width, height) in [(2032., 1230.), (920., 1050.), (1280., 800.)] {
            for scale in [0.9, 1., 1.15, 1.25, 1.4] {
                let screen =
                    egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, height) / scale);
                let frame = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ctx| {
                        launcher.show(
                            ctx,
                            rt.handle(),
                            &mut config,
                            &Default::default(),
                            0.016,
                            0.,
                        );
                    },
                );
                let bounds = |label: &str| {
                    frame.shapes.iter().find_map(|s| {
                    if let egui::Shape::Text(t)=&s.shape {
                        if t.galley.text()==label {
                            let rect=egui::Rect::from_min_size(t.pos,t.galley.size());
                            assert!(screen.expand(1.).contains_rect(rect) && s.clip_rect.expand(1.).contains_rect(rect),
                                "{label} exceeds its viewport at {width}x{height} / {scale}: {rect:?}");
                            return Some(rect);
                        }
                    }
                    None
                }).unwrap_or_else(||panic!("Missing {label} at {width}x{height} / {scale}"))
                };
                let eyebrow = bounds(locale.tr("精选空间站", "Featured station"));
                let title = bounds("Orbit Station");
                let play = bounds(locale.tr("进入空间站", "Play station"));
                let dossier = bounds(locale.tr("站点档案", "Dossier"));
                let ribbon = bounds(locale.tr("站点航线", "Station line"));
                let discover = bounds(locale.tr("探索", "Discover"));
                assert!(discover.bottom() < eyebrow.top() && eyebrow.bottom() <= title.top());
                assert!(title.bottom() < play.top() && play.right() < dossier.left());
                assert!(play.bottom() < ribbon.top());
            }
        }
    }
}

#[test]
fn community_station_can_be_selected_from_ribbon_and_launched() {
    use dmrun_client::{
        protocol::DirectoryServerEntry,
        ui::{LauncherAction, LauncherState, apply_obsidian_violet_theme},
    };
    let rt = tokio::runtime::Runtime::new().unwrap();
    let ctx = egui::Context::default();
    apply_obsidian_violet_theme(&ctx);
    let mut config = AppConfig {
        locale: "en".into(),
        favorites: vec![dmrun_client::config::FavoriteServer {
            name: "Horizon".into(),
            address: "https://horizon.example/play/".into(),
            description: "Primary fixture station".into(),
            featured: true,
        }],
        ..Default::default()
    };
    let mut launcher = LauncherState::new();
    launcher.set_ephemeral_identity_only(true);
    launcher.apply_preview_fixture(&config, false);
    let address = "https://community.example/play/";
    config
        .session_tokens
        .insert(address.to_string(), "fixture-token".into());
    launcher.directory_servers.push(DirectoryServerEntry {
        name: "Aurora".into(),
        address: address.into(),
        players: 7,
        tags: vec!["RP".into()],
        ..Default::default()
    });
    let mut actions = Vec::new();
    let mut frame = |events: Vec<egui::Event>| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(2032., 1230.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                actions.extend(
                    launcher
                        .show(
                            ctx,
                            rt.handle(),
                            &mut config,
                            &Default::default(),
                            0.016,
                            0.,
                        )
                        .0,
                );
            },
        )
    };
    frame(vec![]);
    let initial = frame(vec![]);
    let tile = launcher_label(&initial, "Aurora");
    frame(primary_pointer(tile, true));
    frame(primary_pointer(tile, false));
    let selected = frame(vec![]);
    assert!(launcher_label(&selected, "Aurora").y < tile.y);
    assert!(selected.shapes.iter().any(|s|matches!(&s.shape,egui::Shape::Text(t) if t.galley.text().contains("7 players") && t.galley.text().contains("RP"))));
    let play = launcher_label(&selected, "Play station");
    frame(primary_pointer(play, true));
    frame(primary_pointer(play, false));
    assert!(actions.iter().any(|a| matches!(a,LauncherAction::Connect{title,session_token:Some(token),..} if title=="Aurora" && token=="fixture-token")));
}

fn launcher_label(out: &egui::FullOutput, label: &str) -> egui::Pos2 {
    out.shapes
        .iter()
        .find_map(|s| {
            if let egui::Shape::Text(t) = &s.shape {
                if t.galley.text() == label {
                    return Some(t.pos + t.galley.size() * 0.5);
                }
            }
            None
        })
        .unwrap_or_else(|| panic!("Missing {label}"))
}

fn primary_pointer(pos: egui::Pos2, pressed: bool) -> Vec<egui::Event> {
    vec![
        egui::Event::PointerMoved(pos),
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        },
    ]
}

#[test]
fn both_sso_buttons_handoff_and_cancel_inside_station_access() {
    use dmrun_client::ui::{LauncherState, apply_obsidian_violet_theme};
    let rt = tokio::runtime::Runtime::new().unwrap();
    let ctx = egui::Context::default();
    apply_obsidian_violet_theme(&ctx);
    let mut config = AppConfig {
        locale: "en".into(),
        favorites: vec![dmrun_client::config::FavoriteServer {
            name: "OrbitStation".into(),
            address: "https://station.example.org/play/".into(),
            description: "Fixture station".into(),
            featured: true,
        }],
        ..Default::default()
    };
    let mut launcher = LauncherState::new();
    launcher.apply_preview_fixture(&config, true);
    let mut frame = |events| {
        ctx.run(
            egui::RawInput {
                events,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1440., 900.),
                )),
                ..Default::default()
            },
            |ctx| {
                launcher.show(
                    ctx,
                    rt.handle(),
                    &mut config,
                    &Default::default(),
                    0.016,
                    0.,
                );
            },
        )
    };
    for _ in 0..3 {
        frame(vec![]);
    }
    for (button, action) in [
        ("Continue with Community SSO", "entry"),
        ("Sign in to Community SSO", "login"),
    ] {
        let ready = frame(vec![]);
        launcher_label(&ready, "Sign In & Enter Station");
        let pos = launcher_label(&ready, button);
        frame(primary_pointer(pos, true));
        let clicked = frame(primary_pointer(pos, false));
        let url = clicked
            .platform_output
            .commands
            .iter()
            .find_map(|command| {
                if let egui::OutputCommand::OpenUrl(link) = command {
                    url::Url::parse(&link.url).ok()
                } else {
                    None
                }
            })
            .expect("SSO button must request a browser handoff");
        let fields: HashMap<_, _> = url.query_pairs().collect();
        assert_eq!(fields["desktop_sso_action"], action);
        assert!(fields["desktop_sso_port"].parse::<u16>().unwrap() > 0);
        assert_eq!(fields["desktop_sso_state"].len(), 32);
        frame(vec![]);
        let waiting = frame(vec![]);
        let cancel = launcher_label(&waiting, "Cancel");
        frame(primary_pointer(cancel, true));
        frame(primary_pointer(cancel, false));
        let idle = frame(vec![]);
        assert!(
            !idle
                .shapes
                .iter()
                .any(|s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()=="Cancel"))
        );
    }
}
