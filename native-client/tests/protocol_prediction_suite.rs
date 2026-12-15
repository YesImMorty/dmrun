use dmrun_client::audio::{
    AcousticGrid, AudioEngine, AudioHost, AudioMixerConfig, CLEAR_LOWPASS_HZ,
    DOUBLE_WALL_LOWPASS_HZ, SINGLE_WALL_LOWPASS_HZ, SpatialAcousticParams, SpatialDspProcessor,
    VACUUM_LOWPASS_HZ, compute_spatial_acoustics,
};
use dmrun_client::config::AppConfig;
use dmrun_client::protocol::{
    App, AtomRow, ByondFrame, ByondHandshakeReply, ByondHandshakeRequest, ByondNativeSession,
    ByondSessionState, ByondTopicResult, ClientPacket, DMRB_FLAG_COMPRESSED_DEFLATE,
    DMRB_FLAG_DELTA, DMRB_FLAG_FULL, DMRB_FLAG_HAS_EXTRAS, DMRB_FLAG_HAS_ORDER_RUNS,
    DMRB_FLAG_HAS_POSES, DMRB_FLAG_HAS_SCREEN, DMRB_FLAG_PIPELINE, DMRB_HEADER_LEN, DecodedView,
    DmrbAppRef, DmrbAppSlotDef, DmrbAtomSpec, DmrbFrameSpec, DmrbLayerRef, DmrbOrderSpec,
    DmrbScreenSpec, OrderRun, ParsedAddress, PoseDelta, SessionEvent, SoundCue, ViewAppearances,
    ViewportMetrics, WingetMsg, WsConnectOptions, answer_winget_with_skin, build_ws_url,
    decode_client_frame, decode_dmrb_frame, decode_topic_response, derive_login_key,
    encode_dmrb_frame, encode_topic_request, encode_topic_response, encode_unsequenced_frame,
    is_dmrb_frame, next_sequence, parse_address, peek_dmrb_header, probe_byond_status,
    read_sleb128, read_uleb128, runsub_decrypt, runsub_encrypt, spawn_session_with_binary_opt_in,
    write_sleb128, write_uleb128,
    byond_native::{KIND_AUTH, KIND_CLIENT_CMD, KIND_CLIENT_TOPIC, KIND_HANDSHAKE},
    prediction::{PredictionEngine, TILE_SIZE_PX, TileWalkability, dir_to_delta},
};
use dmrun_client::ui::{ClientSkinTree, Palette, apply_obsidian_violet_theme};
use dmrun_client::webview::{WebViewAction, WebViewHost, WebViewViewport};
use serde_json::json;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::time::Duration;

fn make_simple_view(cx: i32, cy: i32, cz: Option<i32>, atoms: Vec<AtomRow>) -> DecodedView {
    DecodedView {
        is_delta: false,
        mob_id: Some(100),
        eye_id: Some(100),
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
        cx,
        cy,
        cz,
        rx: 7,
        ry: 7,
        wt: Some(10.0),
        tl: 0.5,
        pipeline: true,
        atoms,
        screen: Vec::new(),
    }
}

fn make_atom(id: u64, x: i32, y: i32, rank: u8, name: &str, icon: &str, state: &str) -> AtomRow {
    AtomRow {
        id,
        x,
        y,
        rank,
        name: name.into(),
        app: Arc::new(App {
            i: Some(icon.to_string()),
            s: Some(state.to_string()),
            l: Some(if rank == 0 { 2.0 } else { 3.0 }),
            ..Default::default()
        }),
        glide: None,
        loc: None,
        anchor_x: None,
        anchor_y: None,
        loc_mouse: None,
        loc_plane: None,
    }
}

#[test]
fn prediction_engine_zero_jitter_at_150ms_rtt_and_wall_blocking() {
    assert_eq!(dir_to_delta(1), (0, 1));
    assert_eq!(dir_to_delta(2), (0, -1));
    assert_eq!(dir_to_delta(4), (1, 0));
    assert_eq!(dir_to_delta(8), (-1, 0));
    assert_eq!(dir_to_delta(5), (1, 1));
    assert_eq!(dir_to_delta(1 | 2), (0, 0));

    // Place a solid steel wall at (10, 11) and closed airlock at (9, 10).
    let atoms = vec![
        make_atom(1, 10, 10, 0, "steel floor", "icons/turf/floors.dmi", "plating"),
        make_atom(2, 11, 10, 0, "steel floor", "icons/turf/floors.dmi", "plating"),
        make_atom(3, 12, 10, 0, "steel floor", "icons/turf/floors.dmi", "plating"),
        make_atom(4, 13, 10, 0, "steel floor", "icons/turf/floors.dmi", "plating"),
        make_atom(5, 10, 11, 0, "reinforced wall", "icons/turf/walls.dmi", "rwall"),
        make_atom(6, 9, 10, 1, "airlock", "icons/obj/doors.dmi", "closed"),
        make_atom(100, 10, 10, 2, "assistant", "icons/mob/human.dmi", "body"),
    ];

    let mut pred = PredictionEngine::new();
    pred.set_rtt_ms(150.0);

    let v0 = make_simple_view(10, 10, Some(1), atoms.clone());
    pred.on_authoritative_view(&v0, 0.0);
    assert_eq!(pred.predicted_tile(), (10, 10));
    assert!(pred.walkability().is_blocked(10, 11));
    assert!(pred.walkability().is_blocked(9, 10));
    assert!(pred.walkability().is_walkable(11, 10));

    // Attempting to predict NORTH into wall or WEST into closed airlock must be rejected!
    assert!(pred.predict_move(1, 10.0).is_none());
    assert!(pred.predict_move(8, 15.0).is_none());
    assert_eq!(pred.predicted_tile(), (10, 10));

    // Pipeline 3 valid EAST steps at 50ms cadence under 150ms RTT
    let in1 = pred.predict_move(4, 20.0).expect("step 1");
    let in2 = pred.predict_move(4, 70.0).expect("step 2");
    let in3 = pred.predict_move(4, 120.0).expect("step 3");
    assert_eq!((in1.predicted_x, in2.predicted_x, in3.predicted_x), (11, 12, 13));
    assert_eq!(pred.predicted_tile(), (13, 10));
    assert_eq!(pred.stats().pending_inputs, 3);

    // At T=100ms, an unrelated periodic view arrives before our first move hit the server:
    // Must keep predicted position at (13, 10) with ZERO jitter!
    let v_still = make_simple_view(10, 10, Some(1), atoms.clone());
    pred.on_authoritative_view(&v_still, 100.0);
    assert_eq!(pred.predicted_tile(), (13, 10));
    assert_eq!(pred.stats().reconcile_error_px, 0.0);
    assert_eq!(pred.stats().mispredictions_total, 0);

    // At T=170ms, server acknowledges step 1 -> eye at (11, 10).
    let mut atoms_11 = atoms.clone();
    atoms_11.last_mut().unwrap().x = 11;
    let v1 = make_simple_view(11, 10, Some(1), atoms_11);
    pred.on_authoritative_view(&v1, 170.0);
    assert_eq!(pred.authoritative_tile(), (11, 10));
    assert_eq!(pred.predicted_tile(), (13, 10));
    assert_eq!(pred.stats().pending_inputs, 2);
    assert_eq!(pred.stats().reconcile_error_px, 0.0);
    assert_eq!(pred.stats().mispredictions_total, 0);

    // At T=270ms, server catches up all the way to (13, 10).
    let mut atoms_13 = atoms;
    atoms_13.last_mut().unwrap().x = 13;
    let v3 = make_simple_view(13, 10, Some(1), atoms_13);
    pred.on_authoritative_view(&v3, 270.0);
    assert_eq!(pred.predicted_tile(), (13, 10));
    assert_eq!(pred.stats().pending_inputs, 0);
    assert_eq!(pred.stats().reconcile_error_px, 0.0);
    assert_eq!(pred.stats().mispredictions_total, 0);

    // Diagonal corner squeezing check
    let mut w = TileWalkability::new(5, 5, 3, 3);
    w.set_blocked(6, 5, true);
    w.set_blocked(5, 6, true);
    assert!(!w.can_step(5, 5, 1, 1));
    w.set_blocked(5, 6, false);
    assert!(w.can_step(5, 5, 1, 1));
}

#[test]
fn prediction_engine_smooth_reconciliation_and_teleport_snap() {
    let mut pred = PredictionEngine::new();
    let v0 = make_simple_view(20, 20, Some(1), vec![make_atom(100, 20, 20, 2, "mob", "m.dmi", "s")]);
    pred.on_authoritative_view(&v0, 0.0);

    // Predict 1 step East to (21, 20), then server pushes us 1 tile West to (19, 20) (2-tile diff <= 3).
    pred.predict_move(4, 10.0).unwrap();
    assert_eq!(pred.predicted_tile(), (21, 20));

    let v_push = make_simple_view(19, 20, Some(1), vec![make_atom(100, 19, 20, 2, "mob", "m.dmi", "s")]);
    pred.on_authoritative_view(&v_push, 60.0);
    assert_eq!(pred.predicted_tile(), (19, 20));
    assert_eq!(pred.stats().mispredictions_total, 1);
    assert_eq!(pred.stats().snaps_total, 0);
    // Old visual was 21*32, new target is 19*32 -> initial smooth offset = +64 px!
    assert!((pred.reconcile_offset_px()[0] - 2.0 * TILE_SIZE_PX).abs() < 0.01);

    // Exponential smoothing decays smoothly toward 0 without overshoot.
    let err_start = pred.stats().reconcile_error_px;
    pred.tick_smoothing(0.05);
    let err_mid = pred.stats().reconcile_error_px;
    assert!(err_mid < err_start && err_mid > 0.0);
    for _ in 0..40 {
        pred.tick_smoothing(0.025);
    }
    assert_eq!(pred.stats().reconcile_error_px, 0.0);

    // Large teleport (> 3 tiles) must snap cleanly to 0 error immediately.
    let v_tele = make_simple_view(50, 80, Some(1), vec![make_atom(100, 50, 80, 2, "mob", "m.dmi", "s")]);
    pred.on_authoritative_view(&v_tele, 300.0);
    assert_eq!(pred.predicted_tile(), (50, 80));
    assert_eq!(pred.stats().reconcile_error_px, 0.0);
    assert_eq!(pred.stats().snaps_total, 1);

    // Z-level transition also snaps cleanly.
    let v_z = make_simple_view(50, 80, Some(2), vec![make_atom(100, 50, 80, 2, "mob", "m.dmi", "s")]);
    pred.on_authoritative_view(&v_z, 350.0);
    assert_eq!(pred.stats().snaps_total, 2);
}

#[test]
fn dmrb_v1_binary_protocol_full_delta_deflate_and_varint_roundtrip() {
    // 1. LEB128 varint sanity across edge values
    let mut buf = Vec::new();
    for &u in &[0u64, 1, 127, 128, 16384, u64::MAX / 2, u64::MAX] {
        buf.clear();
        write_uleb128(&mut buf, u);
        let mut pos = 0;
        assert_eq!(read_uleb128(&buf, &mut pos).unwrap(), u);
        assert_eq!(pos, buf.len());
    }
    for &s in &[0i64, -1, 1, -2, -32767, 32767, i64::MIN / 2, i64::MAX / 2] {
        buf.clear();
        write_sleb128(&mut buf, s);
        let mut pos = 0;
        assert_eq!(read_sleb128(&buf, &mut pos).unwrap(), s);
        assert_eq!(pos, buf.len());
    }

    // 2. Full DMRB v1 frame with layer defs, app slot defs, sparse rows, loc_plane=14, and DEFLATE
    let full_spec = DmrbFrameSpec {
        is_delta: false,
        reset_cache: true,
        pipeline: true,
        use_string_table: true,
        mob_id: Some(102),
        eye_id: Some(102),
        eye_step: Some([4.0, 0.0]),
        eye_pixel: [0.0, 0.0],
        client_anim: None,
        eye_glide: Some(8.0),
        eye_mount: None,
        sight_shade: Some("100".into()),
        sight_opaque: Some("200".into()),
        sight_turf_opaque: Some("000".into()),
        sight_flags: 12,
        cx: 50,
        cy: 50,
        cz: Some(1),
        rx: 7,
        ry: 7,
        wt: Some(1234.5),
        tl: 0.5,
        layer_defs: vec![(
            0,
            App {
                i: Some("icons/mob/uniform.dmi".into()),
                s: Some("grey".into()),
                ..Default::default()
            },
        )],
        app_defs: vec![
            DmrbAppSlotDef {
                slot: 0,
                app: App {
                    i: Some("icons/turf/floors.dmi".into()),
                    s: Some("plating".into()),
                    p: Some(-2),
                    ..Default::default()
                },
                overlay_refs: None,
                underlay_refs: None,
            },
            DmrbAppSlotDef {
                slot: 1,
                app: App {
                    i: Some("icons/mob/human.dmi".into()),
                    s: Some("body".into()),
                    d: Some(2),
                    x: Some(4.0),
                    y: Some(2.0),
                    step: Some([4.0, 0.0]),
                    ..Default::default()
                },
                overlay_refs: Some(vec![DmrbLayerRef::Slot(0)]),
                underlay_refs: None,
            },
        ],
        atom_order: DmrbOrderSpec::Unchanged,
        screen_order: DmrbOrderSpec::Unchanged,
        atoms: vec![
            DmrbAtomSpec {
                id: 101,
                x: 50,
                y: 50,
                rank: 0,
                name: "plating".into(),
                app: DmrbAppRef::Slot(0),
                glide: None,
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
            },
            DmrbAtomSpec {
                id: 102,
                x: 50,
                y: 50,
                rank: 2,
                name: "assistant".into(),
                app: DmrbAppRef::Slot(1),
                glide: Some(8.0),
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
            },
            DmrbAtomSpec {
                id: 103,
                x: 50,
                y: 50,
                rank: 1,
                name: "hud_ping".into(),
                app: DmrbAppRef::Inline(App {
                    i: Some("icons/hud.dmi".into()),
                    s: Some("ping".into()),
                    p: Some(-32767),
                    ..Default::default()
                }),
                glide: None,
                loc: Some(102),
                anchor_x: Some(0.0),
                anchor_y: Some(0.0),
                loc_mouse: Some(0),
                loc_plane: Some(14),
            },
        ],
        poses: Vec::new(),
        screen: vec![DmrbScreenSpec {
            id: 201,
            screen_loc: "CENTER".into(),
            name: "reticle".into(),
            app: DmrbAppRef::Inline(App {
                i: Some("icons/screen.dmi".into()),
                s: Some("aim".into()),
                ..Default::default()
            }),
        }],
    };

    let raw_bin = encode_dmrb_frame(&full_spec, false).unwrap();
    let deflated_bin = encode_dmrb_frame(&full_spec, true).unwrap();
    assert!(is_dmrb_frame(&raw_bin));
    assert!(is_dmrb_frame(&deflated_bin));
    assert!(raw_bin.len() >= DMRB_HEADER_LEN);
    assert!(deflated_bin.len() >= DMRB_HEADER_LEN);
    let (hdr_raw, flags_raw) = peek_dmrb_header(&raw_bin).unwrap();
    let (hdr_def, flags_def) = peek_dmrb_header(&deflated_bin).unwrap();
    assert_eq!(hdr_raw, hdr_def);
    assert_eq!(flags_raw & DMRB_FLAG_FULL, DMRB_FLAG_FULL);
    assert_eq!(flags_raw & DMRB_FLAG_DELTA, 0);
    assert_eq!(flags_raw & DMRB_FLAG_PIPELINE, DMRB_FLAG_PIPELINE);
    assert_eq!(flags_raw & DMRB_FLAG_HAS_SCREEN, DMRB_FLAG_HAS_SCREEN);
    assert_eq!(flags_raw & DMRB_FLAG_HAS_EXTRAS, DMRB_FLAG_HAS_EXTRAS);
    assert_eq!(flags_raw & DMRB_FLAG_COMPRESSED_DEFLATE, 0);
    assert_eq!(
        flags_def & DMRB_FLAG_COMPRESSED_DEFLATE,
        DMRB_FLAG_COMPRESSED_DEFLATE
    );

    let mut va = ViewAppearances::new();
    let decoded_full = decode_dmrb_frame(&deflated_bin, &mut va).unwrap();
    assert!(!decoded_full.is_delta);
    assert_eq!((decoded_full.cx, decoded_full.cy, decoded_full.cz), (50, 50, Some(1)));
    assert_eq!(decoded_full.sight_opaque.as_deref(), Some("200"));
    assert_eq!(decoded_full.sight_turf_opaque.as_deref(), Some("000"));
    assert_eq!(decoded_full.atoms.len(), 3);
    assert_eq!(
        decoded_full.atoms[1].app.o.as_ref().unwrap()[0].s.as_deref(),
        Some("grey")
    );
    assert_eq!(decoded_full.atoms[2].loc_plane, Some(14));
    assert_eq!(decoded_full.screen.len(), 1);
    assert_eq!(decoded_full.screen[0].screen_loc.as_ref(), "CENTER");

    // 3. Delta DMRB v1 frame reusing cached slot 0, order runs, and PoseDelta
    let delta_spec = DmrbFrameSpec {
        is_delta: true,
        cx: 51,
        cy: 50,
        cz: Some(1),
        atom_order: DmrbOrderSpec::Runs(vec![
            OrderRun::Range { start: 0, len: 2 },
            OrderRun::Id(104),
        ]),
        screen_order: DmrbOrderSpec::Unchanged,
        atoms: vec![DmrbAtomSpec {
            id: 104,
            x: 51,
            y: 50,
            rank: 0,
            name: "plating".into(),
            app: DmrbAppRef::Slot(0),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
        }],
        poses: vec![PoseDelta {
            id: 102,
            x: 51,
            y: 50,
            sx: 2.0,
            sy: -3.0,
            dir: 4,
            glide: 8.0,
        }],
        ..Default::default()
    };

    let delta_bin = encode_dmrb_frame(&delta_spec, false).unwrap();
    let (_, delta_flags) = peek_dmrb_header(&delta_bin).unwrap();
    assert_eq!(delta_flags & DMRB_FLAG_DELTA, DMRB_FLAG_DELTA);
    assert_eq!(delta_flags & DMRB_FLAG_HAS_POSES, DMRB_FLAG_HAS_POSES);
    assert_eq!(
        delta_flags & DMRB_FLAG_HAS_ORDER_RUNS,
        DMRB_FLAG_HAS_ORDER_RUNS
    );
    // Canonical 38-byte header + compact body (< 96 bytes for order run + sparse row + pose!).
    assert!(delta_bin.len() < 96, "delta_bin too big: {}", delta_bin.len());

    let decoded_delta = decode_dmrb_frame(&delta_bin, &mut va).unwrap();
    assert!(decoded_delta.is_delta);
    let ids: Vec<u64> = decoded_delta.atoms.iter().map(|a| a.id).collect();
    assert_eq!(ids, vec![101, 102, 104]);
    assert_eq!(decoded_delta.atoms[2].app.i.as_deref(), Some("icons/turf/floors.dmi"));
    assert_eq!(decoded_delta.atoms[1].x, 51);
    assert_eq!(decoded_delta.atoms[1].app.d, Some(4));
    assert_eq!(decoded_delta.atoms[1].app.x, Some(2.0));
    assert_eq!(decoded_delta.atoms[1].app.y, Some(-1.0));
    assert_eq!(decoded_delta.screen.len(), 1);

    // 4. Reject bad headers, truncated frames, trailing garbage, and conflicting flags cleanly
    assert!(decode_dmrb_frame(b"NOPE\x01\x00", &mut va).is_err());
    assert!(decode_dmrb_frame(b"DMRB\x99\x00", &mut va).is_err());
    for cut in 0..raw_bin.len() {
        assert!(
            decode_dmrb_frame(&raw_bin[..cut], &mut va).is_err(),
            "truncation at {cut} must fail"
        );
    }
    let mut with_tail = raw_bin.clone();
    with_tail.push(0xAA);
    assert!(decode_dmrb_frame(&with_tail, &mut va).is_err());
    let mut bad_flags = raw_bin.clone();
    bad_flags[5] |= DMRB_FLAG_FULL | DMRB_FLAG_DELTA;
    assert!(decode_dmrb_frame(&bad_flags, &mut va).is_err());
}

#[test]
fn ws_view_bin_negotiation_handles_dmrb_and_falls_back_to_json_delta() {
    use futures_util::SinkExt;
    use tokio_tungstenite::tungstenite::Message;

    let ep_check = match parse_address("http://127.0.0.1:8380").unwrap() {
        ParsedAddress::Dmrun(e) => e,
        _ => panic!("expected dmrun"),
    };
    let bin_url = build_ws_url(&ep_check, &WsConnectOptions::default(), true).unwrap();
    assert!(bin_url.as_str().contains("view=bin"));
    assert!(bin_url.as_str().contains("view_fallback=delta"));
    assert!(bin_url.as_str().contains("sight_turf=1"));

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()
        .unwrap();

    // Case A: Server speaks DMRB v1 binary frames directly.
    let (addr_bin, srv_bin) = rt.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
            let frame = encode_dmrb_frame(
                &DmrbFrameSpec {
                    is_delta: false,
                    reset_cache: true,
                    cx: 7,
                    cy: 8,
                    app_defs: vec![DmrbAppSlotDef {
                        slot: 0,
                        app: App {
                            i: Some("turf.dmi".into()),
                            s: Some("floor".into()),
                            ..Default::default()
                        },
                        overlay_refs: None,
                        underlay_refs: None,
                    }],
                    atoms: vec![DmrbAtomSpec {
                        id: 1,
                        x: 7,
                        y: 8,
                        rank: 0,
                        name: "floor".into(),
                        app: DmrbAppRef::Slot(0),
                        glide: None,
                        loc: None,
                        anchor_x: None,
                        anchor_y: None,
                        loc_mouse: None,
                        loc_plane: None,
                    }],
                    ..Default::default()
                },
                true,
            )
            .unwrap();
            ws.send(Message::Binary(frame.into())).await.unwrap();
            let _ = ws.close(None).await;
        });
        (addr, handle)
    });

    let ep_bin = match parse_address(&format!("http://{addr_bin}")).unwrap() {
        ParsedAddress::Dmrun(e) => e,
        _ => panic!("expected dmrun"),
    };
    let mut handle_bin =
        spawn_session_with_binary_opt_in(rt.handle(), ep_bin, WsConnectOptions::default(), true);
    assert!(handle_bin.binary_view_requested());

    let mut got_bin_view = None;
    let deadline = std::time::Instant::now() + Duration::from_secs(4);
    while std::time::Instant::now() < deadline && got_bin_view.is_none() {
        for ev in handle_bin.poll_events() {
            if let SessionEvent::View(v) = ev {
                got_bin_view = Some(*v);
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let v = got_bin_view.expect("must receive DMRB binary view");
    assert_eq!((v.cx, v.cy), (7, 8));
    assert!(handle_bin.binary_view_active());
    handle_bin.disconnect();
    rt.block_on(srv_bin).unwrap();

    // Case B: Client requests `?view=bin`, legacy server replies with JSON text -> automatic fallback!
    let (addr_fb, srv_fb) = rt.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
            let text_view = json!({
                "t": "view",
                "cx": 22,
                "cy": 33,
                "rx": 5,
                "ry": 5,
                "atoms": [[9, 22, 33, 0, "plating", {"i": "floors.dmi", "d": 2.0, "p": 0.0}]],
                "screen": []
            })
            .to_string();
            ws.send(Message::Text(text_view.into())).await.unwrap();
            let _ = ws.close(None).await;
        });
        (addr, handle)
    });

    let ep_fb = match parse_address(&format!("http://{addr_fb}")).unwrap() {
        ParsedAddress::Dmrun(e) => e,
        _ => panic!("expected dmrun"),
    };
    let mut handle_fb =
        spawn_session_with_binary_opt_in(rt.handle(), ep_fb, WsConnectOptions::default(), true);
    let mut got_fb_view = None;
    let deadline = std::time::Instant::now() + Duration::from_secs(4);
    while std::time::Instant::now() < deadline && got_fb_view.is_none() {
        for ev in handle_fb.poll_events() {
            if let SessionEvent::View(v) = ev {
                got_fb_view = Some(*v);
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let v_fb = got_fb_view.expect("must gracefully fall back to JSON view");
    assert_eq!((v_fb.cx, v_fb.cy), (22, 33));
    assert!(!handle_fb.binary_view_active());
    handle_fb.disconnect();
    rt.block_on(srv_fb).unwrap();
}

#[test]
fn byond_516_topic_probe_runsub_and_handshake_state_machine() {
    // 1. Canonical 0x0083 Topic framing matches `crates/dmrun-protocol/src/byond.rs`
    assert_eq!(
        encode_topic_request("?ping").unwrap(),
        b"\x00\x83\x00\x0b\x00\x00\x00\x00\x00?ping\x00"
    );
    let num_resp = encode_topic_response(&ByondTopicResult::Number(42.5)).unwrap();
    assert_eq!(
        decode_topic_response(&num_resp[4..]).unwrap(),
        ByondTopicResult::Number(42.5)
    );

    // 2. RUNSUB roundtrip & checksum verification
    let key = 0xdead_beefu32;
    let plain = b"hello BYOND 516 native session";
    let mut enc = runsub_encrypt(plain, key);
    assert_eq!(runsub_decrypt(&enc, key).unwrap(), plain);
    assert!(runsub_decrypt(&enc, key ^ 0x0102_0304).is_err());
    *enc.last_mut().unwrap() ^= 0x01;
    assert!(runsub_decrypt(&enc, key).is_err());

    // 3. Sequence arithmetic
    let s1 = next_sequence(1);
    assert_eq!(s1, 0x43d4);
    assert_ne!(next_sequence(s1), 0);

    // 4. Live loopback TCP 0x0083 `?status` probe
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let srv = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut req_hdr = [0u8; 4];
        stream.read_exact(&mut req_hdr).unwrap();
        assert_eq!(&req_hdr[..2], b"\x00\x83");
        let len = u16::from_be_bytes([req_hdr[2], req_hdr[3]]) as usize;
        let mut body = vec![0u8; len];
        stream.read_exact(&mut body).unwrap();
        let resp = encode_topic_response(&ByondTopicResult::Text(
            b"version=tgstation&mode=extended&players=47&admins=4&round_duration=1820".to_vec(),
        ))
        .unwrap();
        stream.write_all(&resp).unwrap();
    });

    let probe = probe_byond_status("127.0.0.1", port, Duration::from_secs(3)).unwrap();
    srv.join().unwrap();
    assert_eq!(probe.version.as_deref(), Some("tgstation"));
    assert_eq!(probe.mode.as_deref(), Some("extended"));
    assert_eq!(probe.players, Some(47));
    assert_eq!(probe.admins, Some(4));

    // 5. Full BYOND 516 native session handshake state machine
    let mut session = ByondNativeSession::new("127.0.0.1", 1337);
    let seed = 0x1234_5678u32;
    let first_seq = 7u16;
    let hs_wire = session.begin_handshake(seed, first_seq).unwrap();
    assert_eq!(hs_wire.len(), 4 + 22);
    let expected_req = ByondHandshakeRequest::stock(seed, first_seq);
    let base_key = expected_req.base_key();

    // Synthesize a valid server 0x0001 handshake reply with a terminator word + fold word.
    // Find a terminator word satisfying `((w + 0x71bd_632f) >> 1) & 0x0200_4000 == 0`.
    let term_word: u32 = 0u32.wrapping_sub(0x71bd_632f);
    let fold_word: u32 = 0x00ab_cdef;
    let mut reply_plain = Vec::new();
    reply_plain.extend_from_slice(&516u32.to_le_bytes());
    reply_plain.extend_from_slice(&1689u32.to_le_bytes());
    reply_plain.extend_from_slice(&[0x01, 0x00, 0x02]);
    reply_plain.extend_from_slice(&term_word.to_le_bytes());
    reply_plain.extend_from_slice(&fold_word.to_le_bytes());

    let parsed_reply = ByondHandshakeReply::parse(&reply_plain).unwrap();
    let expected_login_key = derive_login_key(base_key, &parsed_reply.nonce).unwrap();
    assert_eq!(expected_login_key, base_key.wrapping_add(fold_word));

    let reply_wire =
        encode_unsequenced_frame(KIND_HANDSHAKE, &runsub_encrypt(&reply_plain, base_key)).unwrap();
    let decoded_reply: ByondFrame = session.handle_server_wire_frame(&reply_wire).unwrap();
    assert_eq!(decoded_reply.kind, KIND_HANDSHAKE);
    assert!(matches!(
        session.state(),
        ByondSessionState::ReadyForAuth {
            login_key,
            server_version: 516,
            server_build: 1689,
            ..
        } if *login_key == expected_login_key
    ));

    // Auth -> Active -> Command + Topic packets verify exact sequence & RUNSUB encryption!
    let auth_wire = session.build_guest_auth_frame("Spaceman", "12345678").unwrap();
    let (auth_seq, auth_frame) =
        decode_client_frame(auth_wire.as_slice(), Some(expected_login_key)).unwrap();
    assert_eq!(auth_seq, first_seq);
    assert_eq!(auth_frame.kind, KIND_AUTH);

    let cmd_wire = session.build_command_frame("say Hello").unwrap();
    let (cmd_seq, cmd_frame) =
        decode_client_frame(cmd_wire.as_slice(), Some(expected_login_key)).unwrap();
    assert_eq!(cmd_seq, next_sequence(first_seq));
    assert_eq!(cmd_frame.kind, KIND_CLIENT_CMD);
    assert_eq!(cmd_frame.body, b"say Hello\0");

    let topic_wire = session.build_topic_frame("?src=1;act=open").unwrap();
    let (topic_seq, topic_frame) =
        decode_client_frame(topic_wire.as_slice(), Some(expected_login_key)).unwrap();
    assert_eq!(topic_seq, next_sequence(cmd_seq));
    assert_eq!(topic_frame.kind, KIND_CLIENT_TOPIC);
    assert_eq!(topic_frame.body, b"?src=1;act=open\0");
}

#[test]
fn spatial_acoustics_wall_occlusion_vacuum_reverb_and_dsp_filtering() {
    let mut grid = AcousticGrid::new(10, 10, 8, 8);
    // Build a hallway along y=10 with walls at y=9 and y=11, plus a transverse wall at x=12, y=10
    // and a second wall at x=14, y=10, and space/vacuum at x=6..=7, y=10.
    for x in 8..=16 {
        grid.set_opaque(x, 9, true);
        grid.set_opaque(x, 11, true);
    }
    grid.set_opaque(12, 10, true);
    grid.set_opaque(14, 10, true);
    grid.set_vacuum(6, 10, true);
    grid.set_vacuum(7, 10, true);

    let cfg = AudioMixerConfig::default();

    // 1. Clear hallway line-of-sight (10,10) -> (11,10): 22 kHz clear, hallway reverb > 0, right pan > 0.
    let clear = compute_spatial_acoustics(&grid, 10, 10, 11, 10, 1.0, &cfg);
    assert_eq!(clear.walls_occluded, 0);
    assert!(!clear.in_vacuum);
    assert!((clear.lowpass_cutoff_hz - CLEAR_LOWPASS_HZ).abs() < 1.0);
    assert!(clear.reverb_mix > 0.02);
    assert!(clear.pan > 0.0);
    assert_eq!(clear.vacuum_attenuation, 1.0);

    // 2. Behind 1 opaque wall (10,10) -> (13,10) crosses wall at (12,10): drops to 900 Hz + gain attenuated!
    let one_wall = compute_spatial_acoustics(&grid, 10, 10, 13, 10, 1.0, &cfg);
    assert_eq!(one_wall.walls_occluded, 1);
    assert!((one_wall.lowpass_cutoff_hz - SINGLE_WALL_LOWPASS_HZ).abs() < 5.0);
    assert!(one_wall.gain < clear.gain * 0.65);

    // 3. Behind 2 opaque walls (10,10) -> (15,10) crosses (12,10) & (14,10): drops to 480 Hz!
    let two_walls = compute_spatial_acoustics(&grid, 10, 10, 15, 10, 1.0, &cfg);
    assert_eq!(two_walls.walls_occluded, 2);
    assert!((two_walls.lowpass_cutoff_hz - DOUBLE_WALL_LOWPASS_HZ).abs() < 5.0);
    assert!(two_walls.gain < one_wall.gain);

    // 4. Sound in space/vacuum (10,10) -> (6,10): sharp vacuum attenuation, cutoff <= 350 Hz, zero reverb!
    let vacuum = compute_spatial_acoustics(&grid, 10, 10, 6, 10, 1.0, &cfg);
    assert!(vacuum.in_vacuum);
    assert!(vacuum.vacuum_attenuation <= 0.1);
    assert!(vacuum.lowpass_cutoff_hz <= VACUUM_LOWPASS_HZ);
    assert_eq!(vacuum.reverb_mix, 0.0);
    assert!(vacuum.pan < 0.0);

    // 5. Pure-Rust Biquad Low-Pass DSP verification: at 900 Hz cutoff (44.1 kHz SR),
    //    200 Hz sine passes strongly while 4000 Hz sine is heavily attenuated!
    let sr = 44_100.0f32;
    let measure_rms = |freq_hz: f32, cutoff_hz: f32| -> f32 {
        let mut dsp = SpatialDspProcessor::new(
            sr as u32,
            SpatialAcousticParams {
                gain: 1.0,
                pan: 0.0,
                lowpass_cutoff_hz: cutoff_hz,
                reverb_mix: 0.0,
                vacuum_attenuation: 1.0,
                walls_occluded: 1,
                in_vacuum: false,
            },
        );
        let mut sum_sq = 0.0f32;
        let skip = 256;
        let count = 1024;
        for i in 0..(skip + count) {
            let s = (2.0 * std::f32::consts::PI * freq_hz * (i as f32) / sr).sin();
            let (out_l, _) = dsp.process_stereo(s, s);
            if i >= skip {
                sum_sq += out_l * out_l;
            }
        }
        (sum_sq / count as f32).sqrt()
    };
    let rms_200 = measure_rms(200.0, SINGLE_WALL_LOWPASS_HZ);
    let rms_4000 = measure_rms(4000.0, SINGLE_WALL_LOWPASS_HZ);
    assert!(rms_200 > 0.65, "200 Hz should pass cleanly, got {rms_200}");
    assert!(
        rms_4000 < rms_200 * 0.12,
        "4000 Hz should be heavily muffled by 900 Hz LPF (200Hz={rms_200}, 4kHz={rms_4000})"
    );

    // 6. AudioHost integrates grid + telemetry cleanly
    let mut host = AudioHost::new();
    host.set_acoustic_grid(grid);
    let cue = SoundCue {
        file: Some("sound/effects/explosion.ogg".into()),
        channel: 12,
        volume: 100.0,
        x: 3.0,
        y: 0.0,
        ..Default::default()
    };
    let p = host.handle_spatial_cue(&cue, &cfg);
    assert_eq!(p.walls_occluded, 1);
    assert_eq!(host.active_channels(), 1);
    assert_eq!(host.acoustic_telemetry().occluded_cues_total, 1);

    // 7. Backwards-compatible config deserialization (legacy JSON without spatial fields)
    let legacy_json = r#"{"player_name":"Tester","audio":{"master":0.8,"music":0.5,"sfx":0.9,"ambience":0.6,"muted":false}}"#;
    let parsed_cfg: AppConfig = serde_json::from_str(legacy_json).unwrap();
    assert!(parsed_cfg.audio.spatial_acoustics);
    assert_eq!(parsed_cfg.audio.occlusion_strength, 1.0);
}

#[test]
fn webview_tgui_html_bridge_custom_protocol_and_ipc_channel() {
    let mut wv = WebViewHost::new();
    wv.set_viewport(WebViewViewport {
        x: 120,
        y: 80,
        width: 1920,
        height: 1080,
    });

    // Register JS bundle, CSS, and binary PNG asset in browse_rsc cache
    wv.register_resource("tgui.bundle.js".into(), "window.TGUI = true;".into());
    wv.register_resource("style.css".into(), "body { margin: 0; }".into());
    wv.register_resource_bytes("icons/logo.png".into(), vec![0x89, b'P', b'N', b'G'], None);

    // Custom protocol `dmrun://rsc/...` resolution + MIME types + traversal guard
    let js_resp = wv.resolve_custom_protocol("dmrun://rsc/tgui.bundle.js?v=42");
    assert_eq!(js_resp.status, 200);
    assert!(js_resp.content_type.contains("javascript"));
    assert_eq!(js_resp.body, b"window.TGUI = true;");

    let png_resp = wv.resolve_custom_protocol("dmrun://rsc/icons/logo.png");
    assert_eq!(png_resp.status, 200);
    assert_eq!(png_resp.content_type, "image/png");
    assert_eq!(png_resp.body, vec![0x89, b'P', b'N', b'G']);

    let bad_resp = wv.resolve_custom_protocol("dmrun://rsc/../../etc/passwd");
    assert_eq!(bad_resp.status, 400);

    // Legacy white-background browse() window gets light theme fallback + Byond bridge + viewport shims
    wv.open_or_update(
        "window=manifest;size=480x360;title=Crew Manifest",
        "<html><head><title>Manifest</title></head><body><a href='byond://?src=0x1;act=print'>Print</a></body></html>",
    );
    let legacy = wv.get("manifest").unwrap();
    assert!(!legacy.is_tgui);
    assert!(legacy.prepared_html.contains("window.Byond="));
    assert!(legacy.prepared_html.contains("sendMessage"));
    assert!(legacy.prepared_html.contains("screenLeft"));
    assert!(legacy.prepared_html.contains("availWidth"));
    assert!(legacy.prepared_html.contains("background-color:#ffffff"));
    assert!(legacy.prepared_html.contains("dmrun://rsc/"));
    assert_eq!(
        legacy.extracted_links,
        vec![("Print".to_string(), "?src=0x1;act=print".to_string())]
    );

    // Modern TGUI window preserves TGUI's own dark canvas (does not force white body background)
    wv.open_or_update(
        "window=tgui_apc;size=420x320",
        "<html><head><script src='tgui.bundle.js'></script></head><body><div id='react-root'>TGUI</div></body></html>",
    );
    let tgui = wv.get("tgui_apc").unwrap();
    assert!(tgui.is_tgui);
    assert!(!tgui.prepared_html.contains("background-color:#ffffff"));
    assert!(tgui.prepared_html.contains("color-scheme"));

    // IPC dispatch -> channel -> drain_actions
    wv.dispatch_ipc(r#"{"type":"topic","href":"byond://?tgui=1&type=act&action=toggle"}"#);
    wv.dispatch_ipc(r#"{"type":"winset","control":"tgui_apc","params":"size=500x400"}"#);
    wv.dispatch_ipc(r#"{"type":"command","text":"say Checked APC"}"#);
    let acts = wv.drain_actions();
    assert_eq!(acts.len(), 3);
    assert_eq!(
        acts[0],
        WebViewAction::Topic("?tgui=1&type=act&action=toggle".into())
    );
    assert_eq!(
        acts[1],
        WebViewAction::Winset {
            control: "tgui_apc".into(),
            params: "size=500x400".into()
        }
    );
    assert_eq!(acts[2], WebViewAction::Command("say Checked APC".into()));
}

#[test]
fn client_skin_tree_winclone_winset_winshow_winget_and_egui_render() {
    let skin_json = json!({
        "windows": {
            "tool_tpl": {
                "elems": [
                    { "id": "tool_tpl", "type": "MAIN", "title": "Station Tool", "size": "360x280", "is-visible": "false" },
                    { "id": "lbl", "type": "LABEL", "text": "Ready" },
                    { "id": "btn", "type": "BUTTON", "text": "Activate", "command": ".activate" },
                    { "id": "in", "type": "INPUT", "text": "42", "command": "set_freq" },
                    { "id": "grid", "type": "GRID", "cells": "2x2", "current-cell": "1,1" },
                    { "id": "tabs", "type": "TAB", "tabs": "General,Alerts", "current-tab": "General" },
                    { "id": "log", "type": "OUTPUT" }
                ]
            },
            "side_dock": {
                "elems": [
                    { "id": "side_dock", "type": "MAIN", "is-pane": "true", "is-visible": "true", "title": "Cargo Dock", "size": "240x320" },
                    { "id": "dock_lbl", "type": "LABEL", "text": "Dock Online" }
                ]
            }
        }
    });

    let mut tree = ClientSkinTree::from_skin_json(&skin_json);
    assert_eq!(tree.winexists("tool_tpl"), "MAIN");
    assert_eq!(tree.winexists("tool_tpl.btn"), "BUTTON");

    // Deep-clone `tool_tpl` -> `tool_1`
    let cloned = tree.winclone("tool_tpl", "tool_1");
    assert_eq!(cloned.len(), 7);
    assert_eq!(tree.winexists("tool_1.btn"), "BUTTON");
    assert_eq!(tree.winget("tool_1", "is-visible"), "false");

    // `winshow` + `winset` mutations across all property types
    assert!(tree.winshow("tool_1", true));
    assert_eq!(tree.winget("tool_1", "is-visible"), "true");

    tree.winset("tool_1.lbl", r#"text="Reactor Online";is-disabled=true"#);
    tree.winset("tool_1.grid", "cells=3x4;current-cell=2,3");
    tree.winset("tool_1.grid", "cells=-1x6"); // preserve cols=3, update rows=6
    tree.winset("tool_1", "pos=120,90;size=420x320");
    assert!(tree.push_output("tool_1.grid", "Cell 2,3"));
    assert!(tree.push_output("tool_1.log", "<b>Log:</b> initialized"));

    assert_eq!(tree.winget("tool_1.lbl", "text"), "Reactor Online");
    assert_eq!(tree.winget("tool_1.lbl", "is-disabled"), "true");
    assert_eq!(tree.winget("tool_1.grid", "cells"), "3x6");
    assert_eq!(tree.winget("tool_1.grid", "current-cell"), "2,3");
    assert_eq!(tree.winget("tool_1", "pos"), "120,90");
    assert_eq!(tree.winget("tool_1", "size"), "420x320");
    assert!(tree.winget("tool_1", "children").contains("tool_1.grid"));
    assert_eq!(tree.winget("", "dpi"), "1");
    assert_eq!(tree.winget("", "hwmode"), "true");
    assert!(tree.winget("", "windows").contains("tool_1"));
    assert!(tree.winget("", "panes").contains("side_dock"));

    // Wire `winget` helper answers both mandatory invariants and cloned skin controls
    let wg_reply = answer_winget_with_skin(
        &WingetMsg {
            id: 5,
            controls: vec!["".into(), "tool_1.grid".into()],
            props: vec!["dpi".into(), "hwmode".into(), "cells".into()],
        },
        ViewportMetrics::default(),
        &tree,
    );
    assert_eq!(wg_reply.get(".dpi").and_then(|v| v.as_str()), Some("1"));
    assert_eq!(wg_reply.get(".hwmode").and_then(|v| v.as_str()), Some("true"));
    assert_eq!(
        wg_reply.get("tool_1.grid.cells").and_then(|v| v.as_str()),
        Some("3x6")
    );

    // Render all visible floating & docked `.dmf` skin windows in a headless egui frame!
    let ctx = egui::Context::default();
    apply_obsidian_violet_theme(&ctx);
    let _ = Palette::ACCENT_LAVENDER;
    let raw_input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(1280.0, 800.0),
        )),
        ..Default::default()
    };
    let output = ctx.run(raw_input, |ctx| {
        let _actions = tree.render_egui(ctx);
    });
    assert!(!output.shapes.is_empty(), "egui must emit rendered shapes for visible DMF windows");

    // Detaching via `parent=none` removes the cloned subtree cleanly
    tree.winset("tool_1", "parent=none");
    assert_eq!(tree.winexists("tool_1"), "");
    assert_eq!(tree.winexists("tool_1.btn"), "");
}

#[test]
fn dm_float_encoded_view_json_decodes_end_to_end() {
    let mut va = ViewAppearances::new();
    let float_view = json!({
        "t": "view",
        "ac": 1.0,
        "mobId": 102.0,
        "eyeId": 102.0,
        "cx": 50.0,
        "cy": 50.0,
        "cz": 1.0,
        "rx": 7.0,
        "ry": 7.0,
        "sightFlags": 12.0,
        "atoms": [
            [101.0, 50.0, 50.0, 0.0, "floor", [0.0, {
                "i": "icons/turf/floors.dmi",
                "s": "plating",
                "d": 2.0,
                "p": -2.0,
                "f": 0.0,
                "b": 1.0,
                "m": 0.0
            }]],
            [102.0, 50.0, 50.0, 2.0, "crew", [1.0, {
                "i": "icons/mob/human.dmi",
                "d": 2.0,
                "p": 0.0,
                "f": 32.0,
                "filters": [{"type": "rays", "flags": 3.0, "blend_mode": 2.0, "space": 0.0}]
            }], 8.0, 101.0, 0.0, 0.0, 1.0, 14.0]
        ],
        "screen": [
            [201.0, "CENTER", "hud", 0.0]
        ]
    });

    let v0 = va.decode_view_json(&float_view).expect("float-encoded view must decode cleanly");
    assert_eq!(v0.atoms.len(), 2);
    assert_eq!(v0.atoms[0].app.d, Some(2));
    assert_eq!(v0.atoms[0].app.p, Some(-2));
    assert_eq!(v0.atoms[0].app.b, Some(1));
    assert_eq!(v0.atoms[1].loc_plane, Some(14));
    assert_eq!(v0.atoms[1].app.filters.as_ref().unwrap()[0].flags, Some(3));
}

#[test]
fn live_dmrun_server_view_bin_e2e_matches_json_delta_and_measures_wire_bytes() {
    use std::path::PathBuf;
    use std::process::{Child, Command, Stdio};

    struct ChildGuard(Child);
    impl Drop for ChildGuard {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir.parent().expect("repo root");
    let dme = repo_root.join("examples/hello/hello.dme");
    assert!(dme.is_file(), "missing hello.dme at {}", dme.display());

    let dmrun_bin = std::env::var_os("DMRUN_BIN")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .or_else(|| {
            [
                "target/fast-release/dmrun",
                "target/release/dmrun",
                "server/target/fast-release/dmrun",
                "server/target/release/dmrun",
                "target/dev-fast/dmrun",
                "target/debug/dmrun",
            ]
            .into_iter()
            .map(|rel| repo_root.join(rel))
            .find(|p| p.is_file())
        })
        .expect(
            "dmrun binary not found; build it with `cargo build -p dmrun --profile fast-release` or set DMRUN_BIN",
        );

    let free_port = {
        let l = TcpListener::bind("127.0.0.1:0").expect("bind free port");
        l.local_addr().unwrap().port()
    };

    let child = Command::new(&dmrun_bin)
        .arg("run")
        .arg(&dme)
        .arg("--http")
        .arg(free_port.to_string())
        .arg("--no-cache")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap_or_else(|e| panic!("failed to spawn {}: {e}", dmrun_bin.display()));
    let _guard = ChildGuard(child);

    // Wait for /readyz HTTP 200
    let ready_url = format!("http://127.0.0.1:{free_port}/readyz");
    let ready_deadline = std::time::Instant::now() + Duration::from_secs(15);
    let mut ready = false;
    while std::time::Instant::now() < ready_deadline {
        if let Ok(resp) = ureq::get(&ready_url).timeout(Duration::from_secs(1)).call() {
            if resp.status() == 200 {
                ready = true;
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    assert!(ready, "dmrun server on port {free_port} did not become ready in time");

    let ep = match parse_address(&format!("http://127.0.0.1:{free_port}")).unwrap() {
        ParsedAddress::Dmrun(e) => e,
        _ => panic!("expected dmrun endpoint"),
    };

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()
        .unwrap();

    #[derive(Default)]
    struct ClientCollector {
        views: Vec<DecodedView>,
        chat_count: usize,
        verbs_count: usize,
        browse_count: usize,
        total_wire_bytes: usize,
        total_inflated_bytes: usize,
        full_wire_bytes: usize,
        delta_wire_bytes: usize,
        delta_count: usize,
        disconnected: Option<String>,
        pending_wire: usize,
    }

    impl ClientCollector {
        fn drain(&mut self, handle: &mut dmrun_client::protocol::WsHandle) {
            for ev in handle.poll_events() {
                match ev {
                    SessionEvent::TrafficBytes {
                        wire_bytes,
                        inflated_bytes,
                    } => {
                        self.total_wire_bytes += wire_bytes;
                        self.total_inflated_bytes += inflated_bytes;
                        self.pending_wire = wire_bytes;
                    }
                    SessionEvent::View(v) => {
                        if v.is_delta {
                            self.delta_wire_bytes += self.pending_wire;
                            self.delta_count += 1;
                        } else if self.full_wire_bytes == 0 {
                            self.full_wire_bytes = self.pending_wire;
                        }
                        self.pending_wire = 0;
                        self.views.push(*v);
                    }
                    SessionEvent::ChatOutput { .. } => self.chat_count += 1,
                    SessionEvent::Verbs(v) => {
                        if !v.is_empty() {
                            self.verbs_count += 1;
                        }
                    }
                    SessionEvent::Browse { .. } => self.browse_count += 1,
                    SessionEvent::Disconnected(reason) => self.disconnected = Some(reason),
                    _ => {}
                }
            }
        }
    }

    for compress_deflate in [false, true] {
        let mut opts_a = WsConnectOptions {
            key: if compress_deflate {
                "BinDeflateA".into()
            } else {
                "BinRawA".into()
            },
            locale: "en".into(),
            compress_deflate,
            ..Default::default()
        };
        opts_a.cid = "10001".into();

        let mut opts_b = WsConnectOptions {
            key: if compress_deflate {
                "JsonDeflateB".into()
            } else {
                "JsonRawB".into()
            },
            locale: "en".into(),
            compress_deflate,
            ..Default::default()
        };
        opts_b.cid = "10002".into();

        let mut client_a =
            spawn_session_with_binary_opt_in(rt.handle(), ep.clone(), opts_a, true);
        let mut client_b =
            spawn_session_with_binary_opt_in(rt.handle(), ep.clone(), opts_b, false);
        assert!(client_a.binary_view_requested());
        assert!(!client_b.binary_view_requested());

        let mut col_a = ClientCollector::default();
        let mut col_b = ClientCollector::default();

        // 1. Wait until both clients receive initial full view, chat, verbs, and match field-for-field.
        let mut parity_matched = false;
        let init_deadline = std::time::Instant::now() + Duration::from_secs(6);
        while std::time::Instant::now() < init_deadline {
            col_a.drain(&mut client_a);
            col_b.drain(&mut client_b);
            assert!(
                col_a.disconnected.is_none(),
                "Client A (?view=bin, deflate={compress_deflate}) disconnected unexpectedly: {:?}",
                col_a.disconnected
            );
            assert!(
                col_b.disconnected.is_none(),
                "Client B (?view=delta, deflate={compress_deflate}) disconnected unexpectedly: {:?}",
                col_b.disconnected
            );
            if let (Some(va), Some(vb)) = (col_a.views.last(), col_b.views.last()) {
                if va.atoms == vb.atoms
                    && va.screen == vb.screen
                    && (va.cx, va.cy, va.cz, va.rx, va.ry) == (vb.cx, vb.cy, vb.cz, vb.rx, vb.ry)
                    && va.pipeline == vb.pipeline
                    && (va.tl - vb.tl).abs() < 1e-5
                    && va.sight_flags == vb.sight_flags
                    && va.sight_shade == vb.sight_shade
                    && va.sight_opaque == vb.sight_opaque
                    && va.sight_turf_opaque == vb.sight_turf_opaque
                    && col_a.chat_count > 0
                    && col_a.verbs_count > 0
                {
                    parity_matched = true;
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }

        assert!(
            client_a.binary_view_active(),
            "Client A must activate DMRB binary view (compress_deflate={compress_deflate})"
        );
        assert!(
            !client_b.binary_view_active(),
            "Client B (?view=delta) must stay on JSON delta"
        );
        assert!(
            parity_matched,
            "Client A (?view=bin) and Client B (?view=delta) views did not match field-for-field!\nA={:?}\nB={:?}",
            col_a.views.last().map(|v| (v.cx, v.cy, v.cz, v.atoms.len(), v.screen.len())),
            col_b.views.last().map(|v| (v.cx, v.cy, v.cz, v.atoms.len(), v.screen.len())),
        );
        assert!(
            !col_a.views[0].is_delta,
            "first DMRB view must be FLAG_FULL"
        );

        // 2. Drive symmetric non-colliding 4-step movement loops + `notebook` browse command!
        //    hello.dmm has open floor across x=2..6, y=4..6:
        //    - Client A (?view=bin):   (4,4) -> East(5,4) -> North(5,5) -> East(6,5) -> South(6,4)
        //    - Client B (?view=delta): (4,4) -> West(3,4) -> North(3,5) -> West(2,5) -> South(2,4)
        let base_a = (col_a.views.last().unwrap().cx, col_a.views.last().unwrap().cy);
        let mut saw_moved_pos = false;
        client_a.send(ClientPacket::Command {
            text: "notebook".into(),
        });
        for (seq,(dir_a, dir_b)) in (1..).zip([(4u8, 8u8), (1, 1), (4, 8), (2, 2)]) {
            client_a.send(ClientPacket::Move { dir: dir_a, seq });
            client_b.send(ClientPacket::Move { dir: dir_b, seq });
            let step_deadline = std::time::Instant::now() + Duration::from_millis(300);
            while std::time::Instant::now() < step_deadline {
                col_a.drain(&mut client_a);
                col_b.drain(&mut client_b);
                if let Some(v) = col_a.views.last() {
                    if (v.cx, v.cy) != base_a {
                        saw_moved_pos = true;
                    }
                }
                std::thread::sleep(Duration::from_millis(15));
            }
        }

        // Wait briefly for post-movement tick consistency and verify every mutually visible
        // atom (including both moved player mobs, floors, walls, toys, and cats) matches
        // 100% field-for-field between ?view=bin and ?view=delta!
        let mut post_move_shared_count = 0usize;
        let mut post_move_parity = false;
        let settle_deadline = std::time::Instant::now() + Duration::from_secs(4);
        while std::time::Instant::now() < settle_deadline {
            col_a.drain(&mut client_a);
            col_b.drain(&mut client_b);
            assert!(
                col_a.disconnected.is_none(),
                "Client A disconnected during movement: {:?}",
                col_a.disconnected
            );
            assert!(
                col_b.disconnected.is_none(),
                "Client B disconnected during movement: {:?}",
                col_b.disconnected
            );
            if let (Some(va), Some(vb)) = (col_a.views.last(), col_b.views.last()) {
                let by_id_b: std::collections::HashMap<u64, &AtomRow> =
                    vb.atoms.iter().map(|a| (a.id, a)).collect();
                let mut shared = 0usize;
                let mut all_equal = true;
                for a in &va.atoms {
                    if let Some(&b) = by_id_b.get(&a.id) {
                        shared += 1;
                        if a != b {
                            all_equal = false;
                            break;
                        }
                    }
                }
                if shared >= 50
                    && all_equal
                    && va.screen == vb.screen
                    && va.cz == vb.cz
                    && (va.rx, va.ry) == (vb.rx, vb.ry)
                    && va.pipeline == vb.pipeline
                    && col_a.browse_count > 0
                {
                    post_move_shared_count = shared;
                    post_move_parity = true;
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }

        assert!(saw_moved_pos, "Client A movement must shift viewport eye coordinates");
        assert!(
            col_a.delta_count > 0,
            "Client A must receive live DMRB v1 delta frames during movement"
        );
        assert!(
            col_a.browse_count > 0,
            "Client A must still receive JSON `browse` windows alongside DMRB binary views"
        );
        assert!(
            post_move_parity,
            "Client A (?view=bin) and Client B (?view=delta) shared atoms must match field-for-field after movement deltas (shared={post_move_shared_count})"
        );

        let avg_delta_a = col_a.delta_wire_bytes as f64 / col_a.delta_count.max(1) as f64;
        let avg_delta_b = col_b.delta_wire_bytes as f64 / col_b.delta_count.max(1) as f64;
        println!(
            "[LIVE E2E compress_deflate={compress_deflate}] ?view=bin full={} B, deltas={} avg={:.1} B (total wire={} B, inflated={} B) | ?view=delta full={} B, deltas={} avg={:.1} B (total wire={} B, inflated={} B) | full savings={:.2}x, delta savings={:.2}x",
            col_a.full_wire_bytes,
            col_a.delta_count,
            avg_delta_a,
            col_a.total_wire_bytes,
            col_a.total_inflated_bytes,
            col_b.full_wire_bytes,
            col_b.delta_count,
            avg_delta_b,
            col_b.total_wire_bytes,
            col_b.total_inflated_bytes,
            col_b.full_wire_bytes as f64 / col_a.full_wire_bytes.max(1) as f64,
            avg_delta_b / avg_delta_a.max(1.0),
        );

        // Verify live ?view=bin full snapshot is strictly smaller on the wire than ?view=delta!
        assert!(
            col_a.full_wire_bytes < col_b.full_wire_bytes,
            "expected ?view=bin full ({} B) < ?view=delta full ({} B) (compress_deflate={compress_deflate})",
            col_a.full_wire_bytes,
            col_b.full_wire_bytes,
        );

        client_a.disconnect();
        client_b.disconnect();
        std::thread::sleep(Duration::from_millis(80));
    }
}

#[test]
fn server_status_admission_accepts_only_json_booleans() {
    use dmrun_client::protocol::ServerStatus;

    for raw in ["false", "true", "null", "0", r#""false""#, "[]", "{}"] {
        let json = format!(r#"{{"players":3,"admission_open":{raw}}}"#);
        let status: ServerStatus = serde_json::from_str(&json).unwrap();
        assert_eq!(status.players, 3);
        assert_eq!(status.admission_open, raw.parse::<bool>().ok());
    }
    let legacy: ServerStatus = serde_json::from_str("{}").unwrap();
    assert_eq!(legacy.admission_open, None);
    let encoded = serde_json::to_value(legacy).unwrap();
    assert!(encoded.get("admission_open").is_none());
}

#[test]
fn live_qa_protocol_fixes_status_boot_winget_and_cache_scope() {
    use dmrun_client::protocol::{ServerPacket, ServerStatus, answer_winget_single};

    // 1. `/status` emits `boot` as integer epoch ms on live DMRun servers (and string on legacy/mocks)
    let int_status: ServerStatus = serde_json::from_str(
        r#"{"name":"Hello Station","players":3,"boot":1796729224333,"hot_reload":{"generation":0}}"#,
    )
    .expect("integer boot must deserialize");
    assert_eq!(int_status.name, "Hello Station");
    assert_eq!(int_status.players, 3);
    assert_eq!(int_status.boot.as_deref(), Some("1796729224333"));

    let str_status: ServerStatus =
        serde_json::from_str(r#"{"name":"Legacy","players":1,"boot":"boot-42"}"#)
            .expect("string boot must deserialize");
    assert_eq!(str_status.boot.as_deref(), Some("boot-42"));

    // 2. `winget(src, "mainwindow", "pos;outer-size;size;inner-size;is-maximized")` (Goonstation skin_input_box.dm)
    let vp = ViewportMetrics {
        map_width: 960,
        map_height: 640,
        window_width: 1440,
        window_height: 900,
    };
    assert_eq!(answer_winget_single("mainwindow", "outer-size", vp), "1440x900");
    assert_eq!(answer_winget_single("mainwindow", "inner-size", vp), "1440x900");
    assert_eq!(answer_winget_single("mainwindow", "size", vp), "1440x900");
    assert_eq!(answer_winget_single("mainwindow", "is-maximized", vp), "true");
    assert_eq!(answer_winget_single("mapwindow.map", "inner-size", vp), "960x640");
    assert_eq!(answer_winget_single("mapwindow.map", "outer-size", vp), "960x640");
    assert_eq!(answer_winget_single("", "dpi", vp), "1");
    assert_eq!(answer_winget_single("", "hwmode", vp), "true");

    // 3. `cache_scope` / `world_cache_scope` / `font_resource` parsing + WebViewHost `<base href>`
    let p_scope = ServerPacket::from_json_str(
        r#"{"t":"world_cache_scope","id":"12345678-1234-1234-1234-123456789abc"}"#,
    )
    .unwrap();
    match p_scope {
        ServerPacket::CacheScope { id, world } => {
            assert_eq!(id, "12345678-1234-1234-1234-123456789abc");
            assert!(world);
        }
        other => panic!("expected CacheScope, got {other:?}"),
    }

    let p_font = ServerPacket::from_json_str(
        r#"{"t":"font_resource","file":"abc123.ttf","name":"FontAwesome.ttf"}"#,
    )
    .unwrap();
    match p_font {
        ServerPacket::FontResource { file, name } => {
            assert_eq!(file, "abc123.ttf");
            assert_eq!(name, "FontAwesome.ttf");
        }
        other => panic!("expected FontResource, got {other:?}"),
    }

    let mut wv = WebViewHost::new();
    wv.set_http_origin(Some("http://127.0.0.1:8390/".into()));
    wv.set_cache_scope(Some("12345678-1234-1234-1234-123456789abc".into()));
    assert_eq!(
        wv.effective_base_url(),
        "http://127.0.0.1:8390/cache/12345678-1234-1234-1234-123456789abc/"
    );
    wv.register_font_resource("abc123.ttf".into(), "FontAwesome.ttf".into());
    assert_eq!(wv.font_resource_count(), 1);
    assert_eq!(wv.resource_count(), 1);
    wv.open_or_update(
        "window=tgui_1;size=400x300",
        "<html><head><script src='tgui-bundle.js'></script></head><body>TGUI</body></html>",
    );
    let win = wv.get("tgui_1").unwrap();
    assert!(win.prepared_html.contains(
        r#"<base href="http://127.0.0.1:8390/cache/12345678-1234-1234-1234-123456789abc/">"#
    ));
}

#[test]
fn bug2_camera_glide_zero_backwards_sliding_and_no_steps_ghost() {
    use dmrun_client::protocol::{App, AtomRow, DecodedView};
    use dmrun_client::scene::{CameraFollow, flatten_atom, order_grouped_ops};
    use std::sync::Arc;

    let make_view = |cx: i32, cy: i32, eye_glide_atom: Option<f32>, view_eye_glide: Option<f32>| {
        DecodedView {
            is_delta: false,
            mob_id: Some(100),
            eye_id: Some(100),
            eye_step: None,
            eye_pixel: [0.0, 0.0],
            client_anim: None,
            eye_glide: view_eye_glide,
            eye_mount: None,
            sight_shade: None,
            sight_opaque: None,
            ack_seq: None,
            eye_step_frac: None,
            sight_solid_opaque: None,
            visible_lights: None,
            sight_turf_opaque: None,
            sight_flags: 0,
            cx,
            cy,
            cz: Some(1),
            rx: 7,
            ry: 7,
            wt: Some(1.0),
            tl: 0.5, // 50ms server tick
            pipeline: true,
            atoms: vec![
                // Stationary world floor at (10, 10)
                AtomRow {
                    id: 1,
                    x: 10,
                    y: 10,
                    rank: 0,
                    name: "floor".into(),
                    app: Arc::new(App {
                        i: Some("floor.dmi".into()),
                        ..Default::default()
                    }),
                    glide: None,
                    loc: None,
                    anchor_x: None,
                    anchor_y: None,
                    loc_mouse: None,
                    loc_plane: None,
                },
                // Player / ghost eye atom at (cx, cy)
                AtomRow {
                    id: 100,
                    x: cx,
                    y: cy,
                    rank: 1,
                    name: "player".into(),
                    app: Arc::new(App {
                        i: Some("mob.dmi".into()),
                        ..Default::default()
                    }),
                    glide: eye_glide_atom,
                    loc: None,
                    anchor_x: None,
                    anchor_y: None,
                    loc_mouse: None,
                    loc_plane: None,
                },
            ],
            screen: vec![],
        }
    };

    // Scenario A: Gliding human mob (`atom.glide = 8.0`, `view.eye_glide = None`), step East 10 -> 11.
    let mut cam = CameraFollow::new(true);
    let v0 = make_view(10, 10, Some(8.0), None);
    cam.on_view(&v0, 1000.0);
    let v1 = make_view(11, 10, Some(8.0), None);
    cam.on_view(&v1, 1050.0);

    let mut ops = Vec::new();
    let mut mt = Vec::new();
    let mut seq = 1u64;
    for a in &v1.atoms {
        flatten_atom(a, &mut ops, &mut mt, &mut seq, None);
    }
    let ops = order_grouped_ops(ops);
    let floor_op = ops.iter().find(|o| o.id == 1).unwrap();
    let player_op = ops.iter().find(|o| o.id == 100).unwrap();

    let dur = cam.eye_glide.expect("human eye should glide").duration_ms;
    assert!(dur > 100.0, "glide_size=8 at 50ms tick should glide ~200ms");

    let mut prev_floor_x = f32::INFINITY;
    for frac in [0.0, 0.25, 0.5, 0.75, 1.0] {
        let t = 1050.0 + dur * frac;
        let [px, py] = cam.sprite_logical_pos(player_op, t);
        let [fx, _fy] = cam.sprite_logical_pos(floor_op, t);
        // Eye mob stays 100% locked at viewport center (7 * 32 = 224.0) — NEVER sliding backwards!
        assert!(
            (px - 224.0).abs() < 1e-3 && (py - 224.0).abs() < 1e-3,
            "player drifted at frac={frac}: ({px}, {py})"
        );
        // World floor glides smoothly & monotonically LEFT from 224.0 -> 192.0!
        assert!(
            fx <= prev_floor_x + 1e-3,
            "floor moved backwards at frac={frac}: {fx} > {prev_floor_x}"
        );
        prev_floor_x = fx;
    }
    assert!((cam.sprite_logical_pos(floor_op, 1050.0)[0] - 224.0).abs() < 1e-3);
    assert!((cam.sprite_logical_pos(floor_op, 1050.0 + dur)[0] - 192.0).abs() < 1e-3);

    // Scenario B: Ghost with `NO_STEPS == -1.0` and `view.eye_glide == None` stepping East 10 -> 11.
    // Previously `eye_glide` glided while `atom_glides[100]` snapped, causing backwards ghost sliding!
    let mut ghost_cam = CameraFollow::new(true);
    let g0 = make_view(10, 10, Some(-1.0), None);
    ghost_cam.on_view(&g0, 2000.0);
    let g1 = make_view(11, 10, Some(-1.0), None);
    ghost_cam.on_view(&g1, 2050.0);

    assert!(
        ghost_cam.eye_glide.is_none(),
        "NO_STEPS ghost eye must snap cleanly without camera glide mismatch"
    );
    for t in [2050.0, 2075.0, 2100.0, 2200.0] {
        let [px, py] = ghost_cam.sprite_logical_pos(player_op, t);
        let [fx, _] = ghost_cam.sprite_logical_pos(floor_op, t);
        assert!(
            (px - 224.0).abs() < 1e-3 && (py - 224.0).abs() < 1e-3,
            "ghost must stay locked at center without backwards drift at t={t}: ({px}, {py})"
        );
        assert!((fx - 192.0).abs() < 1e-3);
    }
}

#[test]
fn bug2_skin_macros_runtime_install_and_continuous_held_movement() {
    use dmrun_client::protocol::ClientPacket;
    use dmrun_client::ui::workspace::{WorkspaceAction, WorkspaceState};
    use serde_json::json;

    // Part A: TGstation / SPLURT-zh runtime macro workflow (winget default.*, erase, winset Any/Any+UP).
    let mut ws = WorkspaceState::new();
    let skin = json!({
        "windows": {
            "mainwindow": {
                "elems": [
                    { "id": "mainwindow", "type": "MAIN", "macro": "default", "is-default": "true" }
                ]
            }
        },
        "macros": {
            "default": {
                "elems": [
                    { "id": "legacy_w", "name": "W", "command": "North" }
                ]
            }
        }
    });
    ws.handle_skin_packet(&skin);

    assert_eq!(ws.skin_tree.winget_single("", "macros").as_deref(), Some("default"));
    assert_eq!(
        ws.skin_tree.winget_single("mainwindow", "macro").as_deref(),
        Some("default")
    );
    let list_str = ws
        .skin_tree
        .winget_single("default.*", "command")
        .expect("default.* query must return params2list string");
    assert!(
        list_str.contains("default.legacy_w.command=North"),
        "unexpected default.* output: {list_str}"
    );

    // Erase existing macros (`setup.dm::erase_all_macros`) and install runtime TG `Any` / `Any+UP` macros.
    ws.handle_winset("", ";default.legacy_w.parent=null");
    assert!(ws.skin_tree.active_macros().is_empty());

    ws.handle_winset(
        "default-any",
        r#"parent=default;name=Any;command="KeyDown [[*]] [[map.mouse-pos]] [[map.size]]""#,
    );
    ws.handle_winset(
        "default-any-up",
        r#"parent=default;name=Any+UP;command="KeyUp [[*]] [[map.mouse-pos]] [[map.size]]""#,
    );
    ws.handle_winset(
        "default-ctrl-w",
        r#"parent=default;name=Ctrl+W;command="SpecialPull""#,
    );
    // Must NOT pollute widget controls with bogus LABEL controls!
    assert!(ws.skin_tree.get("default-any").is_none());
    assert!(ws.skin_tree.has_any_macro());

    let mut actions = Vec::new();
    ws.on_authoritative_view(&make_simple_view(5, 5, Some(1), vec![]), 0.);
    // Press W -> KeyDown W ...; repeat press while held is ignored; release W -> KeyUp W ...
    assert!(ws.handle_key_down("W", false, false, false, 100.0, &mut actions));
    assert!(ws.handle_key_down("W", false, false, false, 150.0, &mut actions));
    assert_eq!(ws.prediction.pending_inputs().len(), 1);
    assert_eq!(ws.prediction.predicted_tile(), (5, 6));
    assert_eq!(actions.len(), 1);
    match &actions[0] {
        WorkspaceAction::SendPacket(ClientPacket::Command { text }) => {
            assert!(text.starts_with("KeyDown W "), "got {text}");
        }
        other => panic!("expected KeyDown command, got {other:?}"),
    }
    actions.clear();

    ws.handle_key_up("W", &mut actions);
    assert_eq!(actions.len(), 1);
    match &actions[0] {
        WorkspaceAction::SendPacket(ClientPacket::Command { text }) => {
            assert!(text.starts_with("KeyUp W "), "got {text}");
        }
        other => panic!("expected KeyUp command, got {other:?}"),
    }
    actions.clear();

    // Specificity check: `Ctrl+W` takes precedence over `Any`.
    assert!(ws.handle_key_down("W", false, true, false, 200.0, &mut actions));
    assert!(matches!(
        actions.first(),
        Some(WorkspaceAction::SendPacket(ClientPacket::Command { text })) if text == "SpecialPull"
    ));
    actions.clear();
    ws.handle_key_up("W", &mut actions);
    actions.clear();

    // Focus-loss / chat-input release sends pending `+UP` macros so keys never stick down.
    ws.handle_key_down("D", false, false, false, 300.0, &mut actions);
    ws.handle_key_down("Shift", false, false, true, 300.0, &mut actions);
    actions.clear();
    ws.release_all_keys(&mut actions);
    let ups: Vec<String> = actions
        .iter()
        .filter_map(|a| match a {
            WorkspaceAction::SendPacket(ClientPacket::Command { text }) => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert!(ups.iter().any(|s| s.starts_with("KeyUp D ")));
    assert!(ups.iter().any(|s| s.starts_with("KeyUp Shift ")));

    // Part B: Non-macro legacy / `hello` server continuous `HeldMovement` repeat without tapping.
    let mut legacy = WorkspaceState::new();
    legacy.server_tl = 0.5; // 50ms tick interval
    let mut moves = Vec::new();
    assert!(legacy.handle_key_down("D", false, false, false, 0.0, &mut moves));
    assert_eq!(moves.len(), 1);
    assert!(matches!(
        moves[0],
        WorkspaceAction::SendPacket(ClientPacket::Move { dir: 4, .. })
    ));

    // Holding D across multiple ticks emits continuous Move packets without re-tapping!
    legacy.tick_held_movement(25.0, &mut moves);
    assert_eq!(moves.len(), 1);
    legacy.tick_held_movement(50.0, &mut moves);
    assert_eq!(moves.len(), 2);
    legacy.tick_held_movement(100.0, &mut moves);
    assert_eq!(moves.len(), 3);
    legacy.tick_held_movement(150.0, &mut moves);
    assert_eq!(moves.len(), 4);

    // Add W while holding D -> diagonal NORTH | EAST (5), then release all -> stops repeating.
    legacy.handle_key_down("W", false, false, false, 160.0, &mut moves);
    assert!(matches!(
        moves.last(),
        Some(WorkspaceAction::SendPacket(ClientPacket::Move { dir: 5, .. }))
    ));
    let count_before_release = moves.len();
    legacy.release_all_keys(&mut moves);
    legacy.tick_held_movement(300.0, &mut moves);
    assert_eq!(moves.len(), count_before_release);
}

#[test]
fn bug3_hud_screen_click_hit_testing() {
    use dmrun_client::protocol::{App, AtomRow, DecodedView, ScreenObjRow};
    use dmrun_client::scene::{
        CameraFollow, DecodedSpriteSheet, DmiMetadata, LogicalVec2, PLANE_MASTER,
        camera::build_hit_test_ops, hit_test,
    };
    use std::sync::Arc;

    // 15x15 viewport (`rx = 7, ry = 7`, logical size 480x480).
    let view = DecodedView {
        is_delta: false,
        mob_id: Some(10),
        eye_id: Some(10),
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
        rx: 7,
        ry: 7,
        wt: Some(1.0),
        tl: 0.5,
        pipeline: true,
        atoms: vec![
            // World turf directly under the bottom HUD slot (tx=8, ty=3 -> screen tile 6,1 -> pixel 160,0)
            AtomRow {
                id: 100,
                x: 8,
                y: 3,
                rank: 0,
                name: "floor_under_hud".into(),
                app: Arc::new(App {
                    i: Some("floor.dmi".into()),
                    p: Some(0),
                    m: Some(2),
                    ..Default::default()
                }),
                glide: None,
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
            },
            // World turf at viewport center (tx=10, ty=10 -> pixel 224,224)
            AtomRow {
                id: 101,
                x: 10,
                y: 10,
                rank: 0,
                name: "center_floor".into(),
                app: Arc::new(App {
                    i: Some("floor.dmi".into()),
                    p: Some(0),
                    m: Some(2),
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
        screen: vec![
            // Plane master covering CENTER — must be skipped in hit testing!
            ScreenObjRow {
                id: 9999,
                name: "plane_master".into(),
                screen_loc: "CENTER".into(),
                app: Arc::new(App {
                    p: Some(50),
                    f: Some(PLANE_MASTER),
                    m: Some(2),
                    ..Default::default()
                }),
            },
            // Icon-less render_source relay at CENTER with mouse_opacity = 1 — must NOT swallow clicks!
            ScreenObjRow {
                id: 9998,
                name: "lighting_relay".into(),
                screen_loc: "CENTER".into(),
                app: Arc::new(App {
                    p: Some(18),
                    rs: Some("*lighting".into()),
                    m: Some(1),
                    ..Default::default()
                }),
            },
            // Bottom HUD button (`CENTER-2:0,SOUTH:0` -> tile x = 8 - 2 = 6 -> px 160, y = 0)
            ScreenObjRow {
                id: 9001,
                name: "hud_intent_btn".into(),
                screen_loc: "CENTER-2:0,SOUTH:0".into(),
                app: Arc::new(App {
                    i: Some("hud.dmi".into()),
                    m: Some(2),
                    ..Default::default()
                }),
            },
            // Bottom-left HUD button (`1,1` -> px 0..32, 0..32) with pixel-alpha `mouse_opacity = 1`
            ScreenObjRow {
                id: 9002,
                name: "hud_hands_btn".into(),
                screen_loc: "1,1".into(),
                app: Arc::new(App {
                    i: Some("hud.dmi".into()),
                    m: Some(1),
                    ..Default::default()
                }),
            },
        ],
    };

    let mut cam = CameraFollow::new(false);
    cam.on_view(&view, 0.0);
    let ordered = build_hit_test_ops(&view);

    let opaque_sheet = Arc::new(DecodedSpriteSheet {
        path: "hud.dmi".into(),
        width: 32,
        height: 32,
        rgba: vec![255u8; 32 * 32 * 4],
        meta: DmiMetadata {
            width: 32,
            height: 32,
            ..Default::default()
        },
    });

    // 1. Clicking bottom HUD button (`CENTER-2:0,SOUTH:0` -> px 160..192, 0..32) hits HUD 9001 above floor 100!
    let hud_hit = hit_test(
        &ordered,
        &cam,
        LogicalVec2::new(176.0, 16.0),
        0.0,
        0.0,
        |_| Some(Arc::clone(&opaque_sheet)),
    )
    .expect("HUD button at CENTER-2:0,SOUTH:0 must be clickable");
    assert_eq!(hud_hit.id, 9001);
    assert!(hud_hit.screen);
    assert_eq!(hud_hit.plane, 0);
    assert_eq!((hud_hit.ix, hud_hit.iy), (16, 16));

    // 2. Clicking bottom-left HUD button (`1,1` -> px 0..32, 0..32) hits HUD 9002!
    let bl_hit = hit_test(
        &ordered,
        &cam,
        LogicalVec2::new(10.0, 12.0),
        0.0,
        0.0,
        |_| Some(Arc::clone(&opaque_sheet)),
    )
    .expect("HUD button at 1,1 must be clickable");
    assert_eq!(bl_hit.id, 9002);
    assert!(bl_hit.screen);
    assert_eq!((bl_hit.ix, bl_hit.iy), (10, 12));

    // 3. Clicking viewport center hits world turf 101 (NOT swallowed by plane master 9999 or relay 9998)!
    let world_hit = hit_test(
        &ordered,
        &cam,
        LogicalVec2::new(240.0, 240.0),
        0.0,
        0.0,
        |_| Some(Arc::clone(&opaque_sheet)),
    )
    .expect("center floor must be clickable");
    assert_eq!(world_hit.id, 101);
    assert!(!world_hit.screen);
}

#[test]
fn bug4_utility_browser_suppression_handshakes_and_clean_chat_stat_decoding() {
    use dmrun_client::ui::workspace::WorkspaceState;
    use dmrun_client::webview::{WebViewAction, WebViewHost};
    use serde_json::json;

    // Realistic TGstation / SPLURT-zh `.dmf` skin structure with split panes & utility browsers.
    let tg_skin = json!({
        "windows": {
            "mainwindow": {
                "elems": [
                    { "id": "mainwindow", "type": "MAIN", "is-default": "true" },
                    { "id": "split", "type": "CHILD", "left": "mapwindow", "right": "info_and_buttons" },
                    { "id": "asset_cache_browser", "type": "BROWSER", "is-visible": "false", "size": "1x1" },
                    { "id": "tooltip", "type": "BROWSER", "is-visible": "false", "size": "1x1" }
                ]
            },
            "mapwindow": {
                "elems": [
                    { "id": "mapwindow", "type": "MAIN", "is-pane": "true" },
                    { "id": "map", "type": "MAP" },
                    { "id": "escape_menu", "type": "BROWSER", "is-visible": "false" }
                ]
            },
            "info_and_buttons": {
                "elems": [
                    { "id": "info_and_buttons", "type": "MAIN", "is-pane": "true" },
                    { "id": "info_child", "type": "CHILD", "left": "statwindow", "right": "outputwindow" }
                ]
            },
            "statwindow": {
                "elems": [
                    { "id": "statwindow", "type": "MAIN", "is-pane": "true" },
                    { "id": "statbrowser", "type": "BROWSER" }
                ]
            },
            "outputwindow": {
                "elems": [
                    { "id": "outputwindow", "type": "MAIN", "is-pane": "true" },
                    { "id": "browseroutput", "type": "BROWSER" },
                    { "id": "input", "type": "INPUT" }
                ]
            },
            "tgui_say": {
                "elems": [
                    { "id": "tgui_say", "type": "MAIN", "is-visible": "false" },
                    { "id": "browser", "type": "BROWSER" }
                ]
            }
        }
    });

    let mut ws = WorkspaceState::new();
    ws.handle_skin_packet(&tg_skin);
    // None of TG's internal CHILD-mounted panes or hidden windows should float as extra panels!
    assert!(
        ws.skin_tree.visible_renderable_windows().is_empty(),
        "unexpected floating TG skin panes: {:?}",
        ws.skin_tree.visible_renderable_windows()
    );

    let mut wv = WebViewHost::new();
    wv.apply_skin_defaults(&tg_skin);

    // 1. Utility & docked browsers opened on login must stay hidden AND emit protocol handshakes!
    wv.open_or_update(
        "window=asset_cache_browser&file=asset_cache_send_verify.htm",
        "<script>window.location.href='byond://?asset_cache_confirm_arrival=42'</script>",
    );
    wv.open_or_update(
        "window=browseroutput;file=browseroutput.html;titlebar=0",
        "<html><head><script>Byond.sendMessage('ready');</script></head><body><div id='react-root'></div></body></html>",
    );
    wv.open_or_update(
        "window=statbrowser;file=statbrowser.html;titlebar=0",
        "<html><head><script>/* tgui statbrowser */</script></head><body><p>状态面板加载失败</p></body></html>",
    );
    // Pre-warmed empty TGUI pool window + hidden overlays + tiny 1x1 window
    wv.open_or_update(
        "window=tgui-window-1;file=tgui-window-1.html;titlebar=0",
        "<html><head><script src='tgui.bundle.js'></script></head><body><div id='react-root'></div></body></html>",
    );
    wv.open_or_update(
        "window=tgui_say.browser;size=231x30",
        "<html><head><script src='tgui-say.js'></script></head><body></body></html>",
    );
    wv.open_or_update(
        "window=escape_menu;size=640x480",
        "<html><head><script src='tgui.bundle.js'></script></head><body>Menu</body></html>",
    );
    wv.open_or_update("window=hidden_probe;size=1x1", "<html><body>probe</body></html>");

    assert!(
        wv.visible_window_ids().is_empty(),
        "zero utility/docked/pre-warmed popups should appear on login, got: {:?}",
        wv.visible_window_ids()
    );
    assert!(wv.is_docked_browser_ready("browseroutput"));
    assert!(wv.is_docked_browser_ready("statbrowser"));

    let handshakes = wv.drain_actions();
    assert!(handshakes.contains(&WebViewAction::Topic("?asset_cache_confirm_arrival=42".into())));
    assert!(handshakes.contains(&WebViewAction::Topic(
        "?tgui=1&window_id=browseroutput&type=ready".into()
    )));
    assert!(handshakes.contains(&WebViewAction::Topic(
        "?tgui=1&window_id=statbrowser&type=ready".into()
    )));

    // Docked statbrowser must NEVER float even if server sends `winset("statwindow.statbrowser", "is-visible=true")`.
    wv.apply_winset("statwindow.statbrowser", "is-visible=true");
    assert!(wv.visible_window_ids().is_empty());

    // `parent.child` leaf alias resolution works for real user-opened windows (`mapwindow.escape_menu`).
    wv.apply_winset("mapwindow.escape_menu", "is-visible=true");
    assert_eq!(wv.visible_window_ids(), vec!["escape_menu"]);
    wv.apply_winset("escape_menu", "is-visible=false");
    assert!(wv.visible_window_ids().is_empty());

    // 2. Clean `browseroutput:update` & `statbrowser:update` decoding + deduplication + noise suppression.
    let chat_json = r#"{"type":"chat/message","payload":"{\"sequence\":,\"content\":{\"html\":\"<b>Captain</b> says, Hello station!\"}}"}"#;
    ws.handle_chat_output(Some("output_browser.browseroutput:update"), chat_json);
    assert_eq!(ws.chat.len(), 1);
    let combined: String = ws.chat[0].runs.iter().map(|r| r.text.as_str()).collect();
    assert!(combined.contains("Captain") && combined.contains("Hello station!"));

    // Duplicate legacy `SEND_TEXT` from TG's `SSchat` on the same tick is deduplicated!
    ws.handle_chat_output(None, "<b>Captain</b> says, Hello station!");
    assert_eq!(ws.chat.len(), 1);

    // TG's 5s dummy fancy-chat warning, telemetry control messages, tooltip callbacks & bare asset filenames are suppressed!
    ws.handle_chat_output(
        None,
        "<span class='userdanger'>Failed to load fancy chat, click <a href='byond://?reload_tguipanel=1'>HERE</a> to attempt to reload it.</span>",
    );
    ws.handle_chat_output(
        Some("browseroutput:update"),
        r#"{"type":"testTelemetryCommand","payload":{}}"#,
    );
    ws.handle_chat_output(Some("tooltip:show"), r#"{"text":"Steel Floor"}"#);
    ws.handle_chat_output(None, "html/typing_indicator.html");
    assert_eq!(ws.chat.len(), 1, "no noise should leak into Chat");

    // `statbrowser:update` populates native Status & Verbs tabs cleanly without leaking into Chat.
    ws.handle_chat_output(
        Some("statwindow.statbrowser:update"),
        r#"{"type":"update_stat","payload":{"global_data":["Round ID: 42",["Map: Box Station"," (Feedback)","action=openLink"],["same_line"," | (WebMap)","action=openWebMap"]],"other_str":["Health: 100%"]}}"#,
    );
    ws.handle_chat_output(
        Some("statbrowser:update"),
        r#"{"type":"init_verbs","payload":{"verblist":[["OOC","Observe"],["IC","Me"]]}}"#,
    );
    assert_eq!(ws.chat.len(), 1);
    assert_eq!(ws.stat_panels.len(), 1);
    assert_eq!(ws.stat_panels[0].name, "Status");
    assert!(ws.stat_panels[0].lines.iter().any(|(k, v, _)| k == "Round ID:" && v == "42"));
    assert!(ws.stat_panels[0].lines.iter().any(|(_, v, _)| v.contains("Box Station") && v.contains("(WebMap)")));
    assert!(ws.verbs.iter().any(|v| v == "Observe"));
    assert!(ws.verbs.iter().any(|v| v == "Me"));
}

#[test]
fn bug6_audio_loopback_http_fetch_cache_and_byond_status_flags() {
    use dmrun_client::audio::{
        AudioEngine, AudioHost, AudioMixerConfig, SOUND_MUTE, SOUND_PAUSED, SOUND_STREAM,
        SOUND_UPDATE, playback_rate_of,
    };
    use dmrun_client::protocol::{ParsedAddress, SoundCue, parse_address};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    // Verify BYOND 516 sound flags & playback rate conversion.
    assert_eq!(SOUND_MUTE, 1);
    assert_eq!(SOUND_PAUSED, 2);
    assert_eq!(SOUND_STREAM, 4);
    assert_eq!(SOUND_UPDATE, 16);
    assert!((playback_rate_of(0.0, 44100) - 1.0).abs() < 1e-6);
    assert!((playback_rate_of(1.5, 44100) - 1.5).abs() < 1e-6);
    assert!((playback_rate_of(22050.0, 44100) - 0.5).abs() < 1e-3);

    // Minimal valid 1-sample 16-bit mono 44100 Hz WAV payload (46 bytes).
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&38u32.to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&44100u32.to_le_bytes());
    wav.extend_from_slice(&88200u32.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&2u32.to_le_bytes());
    wav.extend_from_slice(&0i16.to_le_bytes());

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback audio server");
    let addr = listener.local_addr().unwrap();
    let req_count = Arc::new(AtomicUsize::new(0));
    let req_count_srv = Arc::clone(&req_count);
    let wav_srv = wav.clone();
    std::thread::spawn(move || {
        listener.set_nonblocking(false).ok();
        for stream in listener.incoming().flatten() {
            let mut stream = stream;
            let mut buf = [0u8; 1024];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            if req.contains("GET /rsc/sound/effects/beep.wav ") {
                req_count_srv.fetch_add(1, Ordering::SeqCst);
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    wav_srv.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(&wav_srv);
                let _ = stream.flush();
                break;
            }
        }
    });

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()
        .unwrap();
    let ParsedAddress::Dmrun(endpoint) = parse_address(&format!("http://{addr}")).unwrap() else {
        panic!("expected Dmrun endpoint");
    };

    let mut audio = AudioHost::new();
    audio.attach_endpoint(rt.handle(), endpoint);
    let mixer = AudioMixerConfig::default();

    // 1. Streaming sound cue (`SOUND_STREAM = 4`) MUST play (never misclassified as SOUND_UPDATE!).
    let cue = SoundCue {
        file: Some("sound/effects/beep.wav".into()),
        channel: 1,
        volume: 80.0,
        status: SOUND_STREAM,
        ..Default::default()
    };
    audio.handle_cue(&cue, &mixer);
    assert_eq!(audio.active_channels(), 1);

    let deadline = Instant::now() + Duration::from_secs(3);
    while audio.fetched_cues_played() == 0 && Instant::now() < deadline {
        audio.poll_playback(&mixer);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(req_count.load(Ordering::SeqCst), 1);
    assert_eq!(audio.cached_sound_count(), 1);
    #[cfg(feature = "audio")]
    assert_eq!(audio.cached_sound_bytes(), std::mem::size_of::<f32>());
    #[cfg(not(feature = "audio"))]
    assert_eq!(audio.cached_sound_bytes(), wav.len());
    assert_eq!(audio.fetched_cues_played(), 1);

    // 2. Replaying the same file hits the bounded RAM cache (zero extra HTTP requests!).
    audio.handle_cue(&cue, &mixer);
    assert_eq!(audio.cache_hits(), 1);
    assert_eq!(audio.fetched_cues_played(), 2);
    assert_eq!(req_count.load(Ordering::SeqCst), 1);

    // 3. `SOUND_UPDATE` (16) updates volume in place without dropping or refetching.
    audio.handle_cue(
        &SoundCue {
            channel: 1,
            volume: 25.0,
            status: SOUND_UPDATE,
            ..Default::default()
        },
        &mixer,
    );
    assert_eq!(audio.active_channels(), 1);
    assert!((audio.active_channel_list()[0].base_volume - 25.0).abs() < 1e-3);

    // 4. Stop cue removes channel cleanly.
    audio.handle_cue(
        &SoundCue {
            file: None,
            channel: 1,
            status: 0,
            ..Default::default()
        },
        &mixer,
    );
    assert_eq!(audio.active_channels(), 0);
}

#[test]
fn bug2_sight_turf_opaque_wire_and_smoke_prediction_walkability() {
    // 1. JSON view & view_delta parse optional `sightTurfOpaque` cleanly (and None on legacy servers).
    let mut apps = ViewAppearances::new();
    let full_json = serde_json::json!({
        "t": "view",
        "cx": 10,
        "cy": 10,
        "cz": 1,
        "rx": 1,
        "ry": 1,
        "wt": 12.0,
        "tl": 0.5,
        "pipeline": true,
        "sightShade": "000",
        "sightOpaque": "600",
        "sightTurfOpaque": "400",
        "atoms": [],
        "screen": []
    });
    let v_full = apps.decode_view_json(&full_json).expect("decode JSON view");
    assert_eq!(v_full.sight_opaque.as_deref(), Some("600"));
    assert_eq!(v_full.sight_turf_opaque.as_deref(), Some("400"));

    // Delta frame carrying updated sightTurfOpaque
    let delta_json = serde_json::json!({
        "t": "view_delta",
        "cx": 10,
        "cy": 10,
        "cz": 1,
        "rx": 1,
        "ry": 1,
        "wt": 12.5,
        "tl": 0.5,
        "pipeline": true,
        "sightShade": "000",
        "sightOpaque": "700",
        "sightTurfOpaque": "400",
        "atoms": [],
        "screen": [],
        "atom_runs": [],
        "screen_runs": []
    });
    let v_delta = apps.decode_view_json(&delta_json).expect("decode JSON view_delta");
    assert_eq!(v_delta.sight_opaque.as_deref(), Some("700"));
    assert_eq!(v_delta.sight_turf_opaque.as_deref(), Some("400"));

    // Legacy JSON frame without sightTurfOpaque decodes cleanly as None
    let legacy_json = serde_json::json!({
        "t": "view",
        "cx": 10,
        "cy": 10,
        "rx": 1,
        "ry": 1,
        "sightOpaque": "600",
        "atoms": [],
        "screen": []
    });
    let v_legacy = apps.decode_view_json(&legacy_json).expect("decode legacy JSON view");
    assert_eq!(v_legacy.sight_opaque.as_deref(), Some("600"));
    assert_eq!(v_legacy.sight_turf_opaque, None);

    // 2. Prediction walkability:
    //    3x3 grid centered at (10,10) -> coords (9..=11, 9..=11), bottom-up index:
    //    bit 5 = (11,10) east of player = smoke (sight_opaque=1, sight_turf_opaque=0)
    //    bit 3 = (9,10)  west of player = solid wall (sight_opaque=1, sight_turf_opaque=1)
    //    nibble 0 = bits 0..3 -> bit 3 = 0x8; nibble 1 = bits 4..7 -> bit 5 = 0x2; nibble 2 = 0
    let mut smoke_and_wall_view = make_simple_view(10, 10, Some(1), Vec::new());
    smoke_and_wall_view.rx = 1;
    smoke_and_wall_view.ry = 1;
    smoke_and_wall_view.sight_opaque = Some("820".into());
    smoke_and_wall_view.sight_turf_opaque = Some("800".into());

    let oracle = TileWalkability::from_view(&smoke_and_wall_view);
    // Smoke at (11,10) MUST be walkable!
    assert!(oracle.is_walkable(11, 10), "opaque smoke tile must stay walkable in prediction");
    assert!(oracle.can_step(10, 10, 1, 0), "player must be able to step east into smoke");
    // Solid wall at (9,10) MUST remain blocked!
    assert!(oracle.is_blocked(9, 10), "solid opaque turf wall must remain blocked");
    assert!(!oracle.can_step(10, 10, -1, 0), "player must NOT step west into solid wall");

    // 3. Legacy fallback (sight_turf_opaque == None) falls back to sight_opaque cleanly:
    smoke_and_wall_view.sight_turf_opaque = None;
    let legacy_oracle = TileWalkability::from_view(&smoke_and_wall_view);
    assert!(legacy_oracle.is_blocked(9, 10));
    assert!(legacy_oracle.is_blocked(11, 10));
}

#[test]
fn wired_sequences_pixel_steps_density_and_glide() {
    use dmrun_client::{
        scene::CameraFollow,
        ui::{WorkspaceAction, WorkspaceState},
    };
    let mut w = WorkspaceState::new();
    w.prediction.set_rtt_ms(1000.);
    assert_eq!(w.prediction.ack_timeout_ms(), 1500.);
    let mut apps = ViewAppearances::new();
    let mut view=apps.decode_view_json(&json!({"t":"view","cx":10,"cy":10,"rx":2,"ry":2,"eyeId":1,"mobId":1,"eyeStepFrac":[0,0],"screen":[],
        "atoms":[[2,9,10,1,"custom",{"density":1}],[3,11,10,1,"airlock",{"density":0,"l":3}],[1,10,10,2,"eye",{}]]})).unwrap();
    w.on_authoritative_view(&view, 0.);
    assert!(w.prediction.walkability().is_blocked(9, 10));
    assert!(!w.prediction.walkability().is_blocked(11, 10));
    let mut acts = Vec::new();
    w.handle_key_down("A", false, false, false, 1., &mut acts);
    w.handle_key_up("A", &mut acts);
    w.handle_key_down("D", false, false, false, 3., &mut acts);
    w.handle_key_up("D", &mut acts);
    for (i, a) in acts.iter().enumerate() {
        let WorkspaceAction::SendPacket(p) = a else {
            panic!()
        };
        let packet = serde_json::to_value(p).unwrap();
        assert_eq!(packet["seq"], i + 1);
    }
    view.ack_seq = Some(1);
    w.on_authoritative_view(&view, 1000.);
    assert_eq!(w.prediction.pending_inputs().len(), 1);
    view.ack_seq = Some(2);
    view.eye_step_frac = Some([3.5, 0.]);
    w.on_authoritative_view(&view, 1100.);
    assert_eq!(w.prediction.pending_inputs().len(), 0);
    let mut cam = CameraFollow::new(true);
    cam.on_view(&view, 1100.);
    w.handle_key_down("D", false, false, false, 1110., &mut acts);
    w.prediction.tick_smoothing(0.05);
    let px = w.prediction_offset_px();
    assert!(px[0] > 0. && px[0] < 3.5);
    cam.prediction_px = px;
    assert_eq!(cam.eye_movement_offset(1111.).raw(), [3.5 + px[0], 0.]);
    assert_eq!(cam.atom_offset(1, 1111.), px);
    view.ack_seq = Some(3);
    view.eye_step_frac = Some([7., 0.]);
    cam.on_view(&view, 1200.);
    let g = cam.eye_glide.unwrap();
    assert_eq!(
        cam.eye_movement_offset(1200.).raw()[0],
        g.sample(1200.)[0] + 7. + px[0]
    );
    w.on_authoritative_view(&view, 1200.);
    w.prediction.tick_smoothing(0.05);
    assert!(w.prediction_offset_px()[0] < px[0]);
    let ParsedAddress::Dmrun(ep) = parse_address("localhost:8080").unwrap() else {
        panic!()
    };
    assert!(
        build_ws_url(&ep, &WsConnectOptions::default(), true)
            .unwrap()
            .query_pairs()
            .any(|(k, v)| k == "ext2" && v == "1")
    );
}

#[test]
fn fractional_eye_keeps_authored_pixel_offsets_and_dictionary_intact() {
    let mut apps = ViewAppearances::new();
    let v = apps
        .decode_view_json(&json!({
            "t":"view","eyeId":5,"eyeStepFrac":[55,-13],"atoms":[
                [5,1,1,2,"eye",{"step":[3,-1],"x":8,"y":-5}]
            ], "screen":[]
        }))
        .unwrap();
    let sprite = &v.atoms[0].app;
    assert_eq!(sprite.step, Some([3.4375, -0.8125]));
    assert_eq!(sprite.x, Some(8.4375));
    assert_eq!(sprite.y, Some(-4.8125));
    assert_eq!(apps.current_atoms()[0].app.step, Some([3., -1.]));
}

#[test]
fn pixel_prediction_tests_the_physical_footprint_during_bursts() {
    let mut apps = ViewAppearances::new();
    let mut v=apps.decode_view_json(&json!({"t":"view","cx":10,"cy":10,"eyeStepFrac":[0,0],"atoms":[[5,12,10,1,"wall",{"density":true}]],"screen":[]})).unwrap();
    let mut pred = PredictionEngine::new();
    pred.on_authoritative_view(&v, 0.);
    v.eye_step_frac = Some([4., 0.]);
    pred.on_authoritative_view(&v, 50.);
    for n in 1..=7 {
        assert!(pred.predict_move(4, 50. + n as f64).is_some());
    }
    // The next four pixels would put the right edge inside x=12.
    assert!(pred.predict_move(4, 59.).is_none());
    pred.tick_smoothing(0.25);
    assert!((26.0..=28.0).contains(&pred.visual_delta_from_auth_px()[0]));
}
