use dmrun_client_core::replay_player::*;
use serde_json::{json, Value};

fn header(flags: u32) -> Vec<u8> {
    let json = serde_json::to_vec(&json!({
        "round_id":"A-42","world_name":"World","map_name":"Station",
        "max_x":64,"max_y":64,"max_z":2,"icon_size":32,"tick_lag":0.5,
        "record_hz":20,"started_unix_ms":1700000000123u64,"ended_unix_ms":1700000000323u64,
        "asset_base_url":"/icons","asset_hash":"abc"
    }))
    .unwrap();
    let mut bytes = b"DMRREC1\0".to_vec();
    for n in [1, flags, json.len() as u32] {
        bytes.extend(n.to_le_bytes());
    }
    bytes.extend(json);
    bytes
}

fn body(keyframe: bool, ticks: Value) -> ReplaySegmentBody {
    serde_json::from_value(json!({"keyframe":keyframe,"world_time_start":2.5,"ticks":ticks}))
        .unwrap()
}

fn entry(id: u32, start: u32, end: u32, key: bool, offset: usize, len: usize) -> Value {
    json!({"id":id,"start_tick":start,"end_tick":end,"start_wt":start,"end_wt":end,
        "offset":offset,"byte_len":len,"keyframe":key})
}

fn index(segments: Vec<Value>) -> Vec<u8> {
    serde_json::to_vec(&json!({"segments":segments,"markers":[],"mobs":[],
        "total_ticks":4,"duration_ms":200}))
    .unwrap()
}

#[test]
fn header_and_footer_reject_truncation_wrong_magic_version_and_overflow() {
    let mut bytes = header(FLAG_POV_SINGLE_VIEW | FLAG_HAS_ADMIN_TRACK);
    let (h, flags, start) = parse_header(&bytes).unwrap();
    assert_eq!(start, bytes.len());
    assert_eq!(h.started_unix_ms, 1700000000123);
    assert_eq!(flags, 6);
    for i in 0..bytes.len() {
        assert!(parse_header(&bytes[..i]).is_err());
    }
    for i in [0, 8, 12, 16, 20] {
        bytes[i] ^= 1;
        assert!(parse_header(&bytes).is_err());
        bytes[i] ^= 1;
    }
    let mut tail = [0u8; 52];
    tail[12..20].copy_from_slice(b"DMRIDX1\0");
    tail[0..8].copy_from_slice(&0x1234_5678_9abc_def0u64.to_le_bytes());
    tail[8..12].copy_from_slice(&1234u32.to_le_bytes());
    tail[20..].fill(0xa5);
    assert_eq!(
        parse_footer_locator(&tail).unwrap(),
        (0x1234_5678_9abc_def0, 1234, [0xa5; 32])
    );
    assert!(parse_footer_locator(&tail[..51]).is_err());
    tail[..8].fill(255);
    assert!(parse_footer_locator(&tail).is_err());
    tail.fill(0);
    assert!(parse_footer_locator(&tail).is_err());
}

#[test]
fn archive_range_validation_and_host_inflation() {
    for flags in [0u32, SEGMENT_DEFLATE] {
        let mut file = header(FLAG_FULL_WORLD);
        let start = file.len();
        let raw = serde_json::to_vec(&body(true, json!([{"tick":1,"wt":2.5}]))).unwrap();
        // A single final DEFLATE stored block (LEN, NLEN, literal bytes).
        let mut compressed = vec![1];
        let len = raw.len() as u16;
        compressed.extend(len.to_le_bytes());
        compressed.extend((!len).to_le_bytes());
        compressed.extend(&raw);
        let wire = if flags == 0 { &raw } else { &compressed };
        for v in [99, flags, 1, 1, raw.len() as u32, wire.len() as u32] {
            file.extend(v.to_le_bytes());
        }
        file.extend(wire);
        let end = file.len();
        let data = index(vec![entry(99, 1, 1, true, start, end - start)]);
        file.extend(&data);
        file.extend((end as u64).to_le_bytes());
        file.extend((data.len() as u32).to_le_bytes());
        file.extend(b"DMRIDX1\0");
        file.extend([3; 32]);
        let (mut player, digest) = ReplayPlayer::open(&file).unwrap();
        assert_eq!(digest, [3; 32]);
        assert!(ReplayPlayer::open_verified(&file, |_| [0; 32]).is_err());
        ReplayPlayer::open_verified(&file, |prefix| {
            assert_eq!(&prefix[prefix.len() - 8..], b"DMRIDX1\0");
            [3; 32]
        })
        .unwrap();
        assert!(parse_segment(&file[start..end - 1]).is_err());
        if flags != 0 {
            assert!(player
                .load_segment_bytes(0, &file[start..end], |_, _| Ok(vec![]))
                .is_err());
        }
        player
            .load_segment_bytes(0, &file[start..end], |bytes, n| {
                assert_eq!(flags, SEGMENT_DEFLATE);
                assert_eq!(n, raw.len());
                assert_eq!(bytes, compressed);
                Ok(bytes[5..].to_vec())
            })
            .unwrap();
        player.seek_tick(1).unwrap();
        assert_eq!(player.world.wt, 2.5);
        file[end + data.len()] ^= 1;
        assert!(ReplayPlayer::open(&file).is_err());
    }
}

#[test]
fn sparse_keyframes_and_invalid_ranges() {
    let entries = (1..=4096)
        .map(|i| entry(i, i * 2, i * 2 + 1, i == 1 || i == 4095, 0, 24))
        .collect();
    let idx = parse_seek_index(&index(entries)).unwrap();
    assert_eq!(segment_for_tick(&idx, 1), None);
    assert_eq!(segment_for_tick(&idx, 2), Some(0));
    assert_eq!(segment_for_tick(&idx, 8189), Some(0));
    assert_eq!(segment_for_tick(&idx, 8190), Some(4094));
    assert_eq!(segment_for_tick(&idx, u32::MAX), Some(4094));
    assert!(parse_seek_index(&index(vec![
        entry(0, 2, 4, true, 0, 24),
        entry(1, 3, 7, false, 24, 24)
    ]))
    .is_err());
    assert!(parse_seek_index(&index(vec![entry(0, 8, 7, true, 0, 24)])).is_err());
}

#[test]
fn clock_preserves_fractions_clamps_and_stops() {
    let mut t = ReplayTimeline::new(20, 20.);
    assert!(t.advance_ms(1000.).is_empty());
    t.set_speed(-1.);
    assert_eq!(t.speed, 0.25);
    t.play();
    assert!(t.advance_ms(199.).is_empty());
    t.pause();
    assert!(t.advance_ms(100.).is_empty());
    t.play();
    assert_eq!(t.advance_ms(1.), [1]);
    t.set_speed(99.);
    assert_eq!(t.speed, 8.);
    assert_eq!(t.advance_ms(50.), [2, 3, 4, 5, 6, 7, 8, 9]);
    t.step_delta(-3);
    assert!(!t.playing);
    assert_eq!(t.current_tick, 6);
    t.step_delta(i32::MIN);
    assert_eq!(t.current_tick, 0);
    t.seek_tick(16);
    t.play();
    assert!(t.advance_ms(f64::NAN).is_empty());
    assert_eq!(t.advance_ms(200.), [17, 18, 19]);
    assert!(!t.playing);
    t.seek_tick(u32::MAX);
    assert_eq!(t.current_tick, 19);
}

#[test]
fn seek_and_linear_playback_agree_and_missing_segments_are_retryable() {
    let (header, flags, _) = parse_header(&header(FLAG_FULL_WORLD)).unwrap();
    let idx = parse_seek_index(&index(vec![
        entry(7, 1, 2, true, 0, 24),
        entry(8, 3, 3, false, 24, 24),
        entry(9, 4, 4, true, 48, 24),
    ]))
    .unwrap();
    let mut p = ReplayPlayer::new(header, flags, idx);
    p.load_segment(0,body(true,json!([
        {"tick":1,"wt":1,"chunks":[{"z":1,"cx":0,"cy":0,"rows":[[1,1,1]]}],"chat":[{"text":"old"}]},
        {"tick":2,"wt":2,"chunks":[{"z":1,"cx":1,"cy":0,"rows":[[2,17,1]]}]}
    ]))).unwrap();
    p.seek_tick(2).unwrap();
    assert_eq!(p.world.chunks.len(), 2);
    p.timeline.play();
    assert!(p.advance_ms(50.).is_err());
    assert_eq!(p.timeline.current_tick, 2);
    assert_eq!(p.world.current_tick, Some(2));
    p.load_segment(
        1,
        body(
            false,
            json!([{"tick":3,"wt":3,"chunks":[
                {"z":1,"cx":0,"cy":0,"rows":[]},{"z":1,"cx":1,"cy":0,"rows":[[2,18,1]]}
            ]}]),
        ),
    )
    .unwrap();
    assert_eq!(p.advance_ms(50.).unwrap(), [3]);
    let expected = p.world.chunks.clone();
    assert_eq!(expected.len(), 1);
    assert_eq!(expected[&(1, 1, 0)][0][1], 18);
    p.seek_tick(3).unwrap();
    assert_eq!(p.world.chunks, expected);
    assert_eq!(p.world.chat_log.len(), 1);
    p.step_delta(-2).unwrap();
    assert_eq!(p.world.current_tick, Some(1));
    p.load_segment(2, body(true, json!([{"tick":4,"wt":4}])))
        .unwrap();
    p.unload_segment(0);
    p.seek_tick(4).unwrap();
    assert!(p.world.chunks.is_empty() && p.world.chat_log.is_empty());
    assert!(p.seek_tick(3).is_err());
    assert_eq!(p.world.current_tick, Some(4));
}

#[test]
fn free_cam_follow_mob_event_scope_and_admin_filter() {
    let mut state = ReplayWorldState::new(FLAG_FULL_WORLD | FLAG_HAS_ADMIN_TRACK);
    let ticks = body(true,json!([
        {"tick":1,"wt":1,"chunks":[
            {"z":1,"cx":0,"cy":0,"rows":[[1,16,9,0,"floor",{}],[9,15,3]]},
            {"z":1,"cx":1,"cy":0,"rows":[[2,17,9],{"id":3,"x":18,"y":9}]},
            {"z":2,"cx":1,"cy":0,"rows":[[4,17,9]]}],
        "mobs":[{"id":9,"x":17,"y":9,"z":2,"name":"pilot"}],
        "chat":[{"text":"hello","vis":"public"},{"text":"secret","vis":"admin"}],
        "markers":[{"kind":"start","label":"go","vis":"public"},{"kind":"hidden","label":"secret","vis":"admin"}],
        "sounds":[{"x":16,"y":9,"z":1},{"vis":"admin"}],"flicks":[{"x":17,"y":9,"z":2}]},
        {"tick":2,"wt":2,"chat":[{"text":"new","vis":"public"}]},
        {"tick":3,"wt":3,"mobs":[]}
    ])).ticks;
    state.apply_tick(&ticks[0]);
    let view = state.slice_viewport(16, 9, 1, 1, 0, None, false);
    assert_eq!(view.atoms.len(), 2);
    assert_eq!(view.atoms[0][0], 1);
    assert_eq!(
        (
            view.chat.len(),
            view.markers.len(),
            view.sounds.len(),
            view.flicks.len()
        ),
        (1, 1, 1, 0)
    );
    let follow = state.slice_viewport(0, 0, 1, 1, 1, Some(9), true);
    assert_eq!((follow.cx, follow.cy, follow.cz), (17, 9, 2));
    assert_eq!(follow.atoms[0][0], 4);
    assert_eq!(
        (follow.chat.len(), follow.markers.len(), follow.flicks.len()),
        (2, 2, 1)
    );
    state.apply_tick(&ticks[1]);
    assert_eq!(state.mobs.len(), 1);
    assert_eq!(state.visible_chat(false).count(), 2);
    assert_eq!(state.visible_markers(false).count(), 1);
    state.set_chat_limit(Some(1));
    assert_eq!(state.chat_log[0]["text"], "new");
    let view = state.slice_viewport(16, 9, 1, i32::MAX, i32::MAX, None, true);
    assert_eq!(view.atoms.len(), 4);
    assert!(view.sounds.is_empty() && view.flicks.is_empty() && view.markers.is_empty());
    state.apply_tick(&ticks[2]);
    assert!(state.mobs.is_empty());
}

#[test]
fn pov_uses_recorded_view_and_host_decoded_binary_frames() {
    let mut state = ReplayWorldState::new(FLAG_POV_SINGLE_VIEW);
    let mut packet = body(
        true,
        json!([
            {"tick":1,"wt":0,"pov_view":{"cx":4,"cy":3,"cz":2,"rx":8,"ry":7,
                "atoms":[[5,4,3]],"screen":[[6,"CENTER"]]}},
            {"tick":2,"wt":1,"pov_dmrb_b64":"RE1SQg=="}
        ]),
    );
    state.apply_tick(&packet.ticks[0]);
    let view = state.slice_viewport(99, 99, 1, 0, 0, Some(88), false);
    assert_eq!(
        (view.cx, view.cy, view.cz, view.rx, view.ry),
        (4, 3, 2, 8, 7)
    );
    assert_eq!(view.atoms[0][0], 5);
    assert_eq!(view.screen.len(), 1);
    packet
        .decode_pov(|s| {
            assert_eq!(s, "RE1SQg==");
            Ok::<_, ()>(json!({"cx":5,"cy":3,"cz":2,"atoms":[[5,5,3]]}))
        })
        .unwrap();
    state.apply_tick(&packet.ticks[1]);
    let view = state.slice_viewport(1, 1, 1, 1, 1, None, false);
    assert_eq!(view.cx, 5);
    assert_eq!(view.atoms[0][1], 5);
    assert_eq!(view.pov_dmrb_b64.as_deref(), Some("RE1SQg=="));
}

#[test]
fn pov_delta_reorders_updates_poses_and_keeps_unchanged_screen() {
    let mut state = ReplayWorldState::new(FLAG_POV_SINGLE_VIEW);
    let frames = body(
        true,
        json!([
            {"tick":0,"wt":0,"pov_view":{"t":"view","cx":1,"cy":2,"cz":1,
                "atoms":[[1,1,2,1,"a",{"step":[1,0],"x":3}],[2,2,2,1,"b",{}]],
                "screen":[[8,"CENTER","menu",{}]]}},
            {"tick":1,"wt":1,"pov_view":{"t":"view_delta","cx":2,"atoms":[[3,3,2,1,"c",{}]],
                "atom_runs":[3,[0,1]],"screen_runs":null,"poses":[[1,2,2,4,0,4,8]]},
                "markers":[{"kind":"secret","admin":true}],"chat":[{"text":"secret","admin":true}]}
        ]),
    );
    for tick in &frames.ticks {
        state.apply_tick(tick);
    }
    let v = state.slice_viewport(0, 0, 0, 0, 0, None, false);
    assert_eq!((v.cx, v.cy, v.cz), (2, 2, 1));
    assert_eq!(v.atoms.len(), 2);
    assert_eq!(v.atoms[0][0], 3);
    assert_eq!(v.atoms[1][1], 2);
    assert_eq!(v.atoms[1][5]["x"], 6.);
    assert_eq!(v.screen[0][0], 8);
    assert!(v.chat.is_empty() && v.markers.is_empty());
}

#[test]
fn sparse_pov_holds_view_without_repeating_transients() {
    let (header, flags, _) = parse_header(&header(FLAG_POV_SINGLE_VIEW)).unwrap();
    let idx = parse_seek_index(&index(vec![entry(0, 0, 6, true, 0, 24)])).unwrap();
    let mut player = ReplayPlayer::new(header, flags, idx);
    player.load_segment(0,body(true,json!([
        {"tick":0,"wt":1,"pov_view":{"cx":3,"cy":3,"cz":1,"atoms":[[5,3,3]]},"sounds":[{"file":"a"}]},
        {"tick":4,"wt":3,"sounds":[{"file":"b"}]},
        {"tick":6,"wt":4,"sounds":[{"file":"c"}]}
    ]))).unwrap();
    player.seek_tick(2).unwrap();
    let view = player.world.slice_viewport(1, 1, 1, 1, 1, None, false);
    assert_eq!(view.tick, 2);
    assert_eq!(view.atoms.len(), 1);
    assert!(view.sounds.is_empty());
    player.timeline.set_speed(8.);
    player.timeline.play();
    let mut events = Vec::new();
    let ticks = player
        .advance_ms_with(25., |w| {
            let v = w.slice_viewport(1, 1, 1, 1, 1, None, false);
            events.push((v.tick, v.sounds[0]["file"].clone()));
        })
        .unwrap();
    assert_eq!(ticks, [3, 4, 5, 6]);
    assert_eq!(events, [(4, json!("b")), (6, json!("c"))]);
}

#[test]
fn from_base_keyframe_and_row_level_put_del_patches_roundtrip() {
    let (hdr, flags, _) = parse_header(&header(FLAG_FULL_WORLD)).unwrap();
    let idx = parse_seek_index(&index(vec![
        json!({"id":0,"start_tick":0,"end_tick":0,"start_wt":0,"end_wt":0,"offset":0,"byte_len":24,"keyframe":true,"has_base":true}),
        json!({"id":1,"start_tick":1,"end_tick":2,"start_wt":1,"end_wt":2,"offset":24,"byte_len":24,"keyframe":false,"has_base":true}),
        json!({"id":2,"start_tick":3,"end_tick":3,"start_wt":3,"end_wt":3,"offset":48,"byte_len":24,"keyframe":true}),
    ]))
    .unwrap();
    let mut player = ReplayPlayer::new(hdr, flags, idx);
    // Segment 0: initial baseline chunk (z=1, cx=0, cy=0) with static turf #1 + mob #2
    player
        .load_segment(
            0,
            serde_json::from_value(json!({
                "keyframe": true,
                "world_time_start": 0.0,
                "ticks": [{
                    "tick": 0, "wt": 0.0,
                    "chunks": [{"z":1,"cx":0,"cy":0,"base":true,"rows":[[1,2,2,1,"floor",{}],[2,3,3,1,"mob",{}]]}]
                }]
            }))
            .unwrap(),
        )
        .unwrap();
    // Segment 1: batched delta — tick 1 moves mob #2 via put & discovers new base chunk (z=2,0,0); tick 2 deletes mob #2
    player
        .load_segment(
            1,
            serde_json::from_value(json!({
                "keyframe": false,
                "world_time_start": 1.0,
                "ticks": [
                    {
                        "tick": 1, "wt": 1.0,
                        "chunks": [
                            {"z":1,"cx":0,"cy":0,"put":[[2,4,3,1,"mob",{}]]},
                            {"z":2,"cx":0,"cy":0,"base":true,"rows":[[10,2,2,1,"space",{}]]}
                        ]
                    },
                    {
                        "tick": 2, "wt": 2.0,
                        "chunks": [{"z":1,"cx":0,"cy":0,"del":[2]}]
                    }
                ]
            }))
            .unwrap(),
        )
        .unwrap();
    // Segment 2: from_base keyframe — omits unchanged turf #1 and z=2 chunk, only encodes diff vs baseline!
    player
        .load_segment(
            2,
            serde_json::from_value(json!({
                "keyframe": true,
                "from_base": true,
                "world_time_start": 3.0,
                "ticks": [{
                    "tick": 3, "wt": 3.0,
                    "chunks": [{"z":1,"cx":0,"cy":0,"put":[[3,5,5,1,"box",{}]],"del":[2]}]
                }]
            }))
            .unwrap(),
        )
        .unwrap();

    // Direct random seek to tick 3 (from_base keyframe): must reconstruct baseline turf #1 + box #3 (no mob #2) AND z=2 atom #10!
    player.seek_tick(3).unwrap();
    let v1 = player.world.slice_viewport(3, 3, 1, 5, 5, None, false);
    let mut ids1: Vec<u64> = v1.atoms.iter().map(|r| r[0].as_u64().unwrap()).collect();
    ids1.sort();
    assert_eq!(ids1, vec![1, 3]);
    let v2 = player.world.slice_viewport(2, 2, 2, 5, 5, None, false);
    assert_eq!(v2.atoms.len(), 1);
    assert_eq!(v2.atoms[0][0], 10);

    // Seek backwards to tick 1: mob #2 should be at (4,3) along with turf #1
    player.seek_tick(1).unwrap();
    let v_mid = player.world.slice_viewport(3, 3, 1, 5, 5, None, false);
    let mob = v_mid.atoms.iter().find(|r| r[0] == 2).unwrap();
    assert_eq!((mob[1].as_i64(), mob[2].as_i64()), (Some(4), Some(3)));
}

#[test]
fn header_and_seek_index_roundtrip_optional_z_levels_backwards_compat() {
    let legacy_hdr_bytes = header(FLAG_FULL_WORLD);
    let (legacy_hdr, _, _) = parse_header(&legacy_hdr_bytes).unwrap();
    assert!(legacy_hdr.z_levels.is_empty());
    assert!(serde_json::to_value(&legacy_hdr).unwrap().get("z_levels").is_none());

    let legacy_idx = parse_seek_index(&index(vec![entry(0, 0, 1, true, 0, 40)])).unwrap();
    assert!(legacy_idx.z_levels.is_empty());
    assert!(serde_json::to_value(&legacy_idx).unwrap().get("z_levels").is_none());

    let z_levels = vec![ReplayZLevelMeta {
        z: 2,
        name: "BoxStation".into(),
        traits: vec!["Station".into()],
        is_station: true,
        recorded: Some(true),
        areas: vec![ReplayAreaMeta {
            name: "Bridge".into(),
            min_x: 10,
            min_y: 12,
            max_x: 20,
            max_y: 22,
            cx: 15,
            cy: 17,
            tiles: 100,
            is_ruin: false,
        }],
    }];
    let rich_hdr_json = serde_json::to_vec(&json!({
        "round_id":"A-43","world_name":"World","map_name":"BoxStation",
        "max_x":64,"max_y":64,"max_z":2,"icon_size":32,"tick_lag":0.5,
        "record_hz":20,"started_unix_ms":1700000000123u64,"ended_unix_ms":1700000000323u64,
        "z_levels": z_levels
    }))
    .unwrap();
    let mut raw_hdr = b"DMRREC1\0".to_vec();
    for n in [1u32, FLAG_FULL_WORLD, rich_hdr_json.len() as u32] {
        raw_hdr.extend(n.to_le_bytes());
    }
    raw_hdr.extend(rich_hdr_json);
    let (parsed_hdr, _, _) = parse_header(&raw_hdr).unwrap();
    assert_eq!(parsed_hdr.z_levels, z_levels);

    let rich_idx_bytes = serde_json::to_vec(&json!({
        "segments":[entry(0, 0, 1, true, 0, 40)],
        "markers":[],
        "mobs":[],
        "total_ticks":1,
        "duration_ms":200,
        "z_levels": z_levels
    }))
    .unwrap();
    let parsed_idx = parse_seek_index(&rich_idx_bytes).unwrap();
    assert_eq!(parsed_idx.z_levels, z_levels);
}

#[test]
fn replay_player_ignores_include_inputs_header_and_tick_inputs_harmlessly() {
    let hdr_json = serde_json::to_vec(&json!({
        "round_id": "inputs-compat-1",
        "world_name": "World",
        "map_name": "Station",
        "max_x": 64,
        "max_y": 64,
        "max_z": 1,
        "icon_size": 32,
        "tick_lag": 0.5,
        "record_hz": 2,
        "started_unix_ms": 1700000000000u64,
        "ended_unix_ms": 1700000002000u64,
        "asset_base_url": "/icons",
        "asset_hash": "abc",
        "include_inputs": true
    }))
    .unwrap();
    let mut file = b"DMRREC1\0".to_vec();
    for n in [1u32, FLAG_FULL_WORLD, hdr_json.len() as u32] {
        file.extend(n.to_le_bytes());
    }
    file.extend(&hdr_json);

    let seg_start = file.len();
    let raw_seg = serde_json::to_vec(&json!({
        "keyframe": true,
        "world_time_start": 0.0,
        "ticks": [
            {
                "tick": 0,
                "wt": 0.0,
                "chunks": [{"z": 1, "cx": 0, "cy": 0, "base": true, "rows": [[10, 4, 5, 1, "wrench", {}]]}],
                "mobs": [{"id": 101, "name": "Alice", "key": "alice", "x": 4, "y": 5, "z": 1}],
                "inputs": [
                    {"t": 100, "kind": "click", "mob_id": 101, "target_id": 10, "button": "left", "shift": false, "ctrl": false, "alt": false, "is_hud": false, "hud_name": "", "target_name": "wrench"},
                    {"t": 200, "kind": "drag", "mob_id": 101, "from_id": 101, "to_id": 10},
                    {"t": 300, "kind": "tgui", "mob_id": 101, "window_id": "tgui-window-1", "interface": "CargoConsole", "action": "order"},
                    {"t": 400, "kind": "verb", "mob_id": 101, "verb": "drop"}
                ]
            },
            {
                "tick": 1,
                "wt": 5.0,
                "inputs": [
                    {"t": 500, "kind": "click", "mob_id": 101, "target_id": 77001, "button": "left", "shift": false, "ctrl": false, "alt": false, "is_hud": true, "hud_name": "Fireball Spell", "target_name": "Fireball Spell"}
                ]
            }
        ]
    }))
    .unwrap();
    for v in [0u32, 0u32, 0u32, 1u32, raw_seg.len() as u32, raw_seg.len() as u32] {
        file.extend(v.to_le_bytes());
    }
    file.extend(&raw_seg);
    let seg_end = file.len();

    let idx_bytes = serde_json::to_vec(&json!({
        "segments": [entry(0, 0, 1, true, seg_start, seg_end - seg_start)],
        "markers": [],
        "mobs": [{"id": 101, "name": "Alice", "key": "alice", "x": 4, "y": 5, "z": 1}],
        "total_ticks": 1,
        "duration_ms": 2000
    }))
    .unwrap();
    file.extend(&idx_bytes);
    file.extend((seg_end as u64).to_le_bytes());
    file.extend((idx_bytes.len() as u32).to_le_bytes());
    file.extend(b"DMRIDX1\0");
    file.extend([7u8; 32]);

    let mut player = ReplayPlayer::open_verified(&file, |_| [7u8; 32]).unwrap();
    assert_eq!(player.header.round_id, "inputs-compat-1");
    player
        .load_segment_bytes(0, &file[seg_start..seg_end], |_, _| unreachable!())
        .unwrap();
    player.seek_tick(1).unwrap();
    let vp = player.world.slice_viewport(4, 5, 1, 7, 7, Some(101), false);
    assert_eq!(vp.tick, 1);
    assert_eq!(vp.atoms.len(), 1);
    assert_eq!(vp.atoms[0][0], 10);
}

#[test]
fn replay_tick_roundtrips_mob_states_and_player_hud_and_legacy_omits_empty() {
    // 1. Legacy tick without mob_states or player_hud deserializes cleanly and omits empty fields on re-serialize.
    let legacy_tick: ReplayTick = serde_json::from_value(json!({
        "tick": 0,
        "wt": 0.0,
        "mobs": [{"id": 101, "name": "Alice", "key": "alice", "x": 4, "y": 5, "z": 1}]
    }))
    .unwrap();
    assert!(legacy_tick.mob_states.is_empty());
    assert!(legacy_tick.player_hud.is_empty());
    let re_ser = serde_json::to_value(&legacy_tick).unwrap();
    assert!(re_ser.get("mob_states").is_none());
    assert!(re_ser.get("player_hud").is_none());

    // 2. Rich tick with mob_states, player_hud, and TGUI params in inputs deserializes cleanly.
    let rich_seg = body(
        true,
        json!([
            {
                "tick": 0,
                "wt": 0.0,
                "chunks": [{"z": 1, "cx": 0, "cy": 0, "base": true, "rows": [[10, 4, 5, 1, "wrench", {}]]}],
                "mobs": [{"id": 101, "name": "Alice", "key": "alice", "x": 4, "y": 5, "z": 1}],
                "mob_states": [{
                    "mob_id": 101,
                    "health": 88.5,
                    "stat": 0,
                    "combat_mode": true,
                    "active_hand": "right",
                    "held_items": [{"id": 10, "name": "wrench", "slot": "right"}],
                    "pulling": 500,
                    "buckled": 501
                }],
                "player_hud": [{
                    "mob_id": 101,
                    "items": [
                        {"id": 77001, "name": "Fireball Spell", "screen_loc": "NORTH-1,WEST+1", "icon_state": "fireball"}
                    ]
                }],
                "inputs": [{
                    "t": 100,
                    "kind": "tgui",
                    "mob_id": 101,
                    "window_id": "tgui-window-1",
                    "interface": "ShuttleConsole",
                    "action": "launch",
                    "params": {"shuttle_id": "mining", "destination": "lavaland", "enabled": true}
                }]
            }
        ]),
    );
    assert_eq!(rich_seg.ticks[0].mob_states.len(), 1);
    let ms = &rich_seg.ticks[0].mob_states[0];
    assert_eq!(ms.mob_id, 101);
    assert_eq!(ms.health, Some(88.5));
    assert_eq!(ms.stat, Some(0));
    assert_eq!(ms.combat_mode, Some(true));
    assert_eq!(ms.active_hand.as_deref(), Some("right"));
    assert_eq!(ms.held_items.len(), 1);
    assert_eq!(ms.held_items[0].name, "wrench");
    assert_eq!(ms.pulling, Some(500));
    assert_eq!(ms.buckled, Some(501));
    assert_eq!(rich_seg.ticks[0].player_hud.len(), 1);
    assert_eq!(rich_seg.ticks[0].player_hud[0].items[0].name, "Fireball Spell");
    assert_eq!(
        rich_seg.ticks[0].player_hud[0].items[0].icon_state.as_deref(),
        Some("fireball")
    );

    let mut state = ReplayWorldState::new(FLAG_FULL_WORLD);
    state.apply_tick(&rich_seg.ticks[0]);
    let vp = state.slice_viewport(4, 5, 1, 7, 7, Some(101), false);
    assert_eq!(vp.atoms.len(), 1);
    assert_eq!(vp.atoms[0][0], 10);
}
