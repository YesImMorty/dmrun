use super::{archive::*, player::Player, recorder::Recorder};
use crate::protocol::{
    DmrbFrameSpec, FlickMsg, SessionEvent, SoundCue, ViewAppearances, encode_dmrb_frame,
};
use serde_json::json;
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
};

fn header() -> ReplayArchiveHeader {
    ReplayArchiveHeader {
        round_id: json!(1),
        world_name: "Test".into(),
        map_name: "Station".into(),
        max_x: 32,
        max_y: 32,
        max_z: 2,
        icon_size: 32,
        tick_lag: 0.5,
        record_hz: 20.,
        started_unix_ms: 10,
        ended_unix_ms: Some(160),
        asset_base_url: None,
        asset_hash: None,
        z_levels: Vec::new(),
    }
}
fn world() -> Vec<u8> {
    encode(&header(),FULL_WORLD|HAS_ADMIN_TRACK,[
        json!({"keyframe":true,"world_time_start":1.0,"ticks":[{"tick":0,"wt":1.0,
            "chunks":[{"z":1,"cx":0,"cy":0,"rows":[[1,16,16,0,"floor",{}],[2,1,1,0,"outside",{}]]},{"z":1,"cx":1,"cy":0,"rows":[[3,17,16,1,"door",{}]]}],
            "chat":[{"text":"hello"},{"text":"private","vis":"admin"},{"text":"hidden","admin":true}]}]}),
        json!({"keyframe":false,"world_time_start":1.5,"ticks":[{"tick":1,"wt":1.5,"chunks":[{"z":1,"cx":0,"cy":0,"rows":[]},{"z":2,"cx":1,"cy":1,"rows":[[4,24,24,2,"mob",{}]]}],"mobs":[{"id":4,"name":"Ada","x":24,"y":24,"z":2}]}]}),
        json!({"keyframe":true,"world_time_start":2.0,"ticks":[{"tick":2,"wt":2.0,"chunks":[]}]}),
    ]).unwrap()
}
fn with_file(bytes: &[u8], run: impl FnOnce(&str)) {
    let p = std::env::temp_dir().join(format!(
        "dmrun-replay-{}-{}.dmrec",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let mut f = std::fs::File::create_new(&p).unwrap();
    f.write_all(bytes).unwrap();
    drop(f);
    run(p.to_str().unwrap());
    std::fs::remove_file(p).unwrap();
}
fn view(e: &[SessionEvent]) -> &crate::protocol::DecodedView {
    e.iter()
        .find_map(|ev| {
            if let SessionEvent::View(v) = ev {
                Some(v.as_ref())
            } else {
                None
            }
        })
        .unwrap()
}
#[test]
fn archive_integrity_and_seek_slicer() {
    let mut bytes = world();
    assert_eq!(&bytes[..8], b"DMRREC1\0");
    with_file(&bytes, |path| {
        let mut p = Player::open(path).unwrap();
        assert_eq!(p.archive.keyframe(1), 0);
        assert_eq!(p.archive.keyframe(2), 2);
        let first = p.seek(0).unwrap();
        assert_eq!(first.len(), 3);
        assert_eq!(view(&first).atoms.len(), 2);
        assert_eq!(view(&p.advance(0.05).unwrap()).atoms.len(), 1);
        let follow = p.control(&json!({"action":"follow","id":4})).unwrap();
        assert_eq!(view(&follow).cz, Some(2));
        assert_eq!(view(&follow).atoms[0].id, 4);
        assert!(view(&p.seek(2).unwrap()).atoms.is_empty());
        p.control(&json!({"action":"step","delta":-1})).unwrap();
        assert_eq!(p.tick, 1);
        assert!(!p.playing);
        p.control(&json!({"action":"speed","speed":0.25})).unwrap();
        p.control(&json!({"action":"play"})).unwrap();
        assert!(p.advance(0.15).unwrap().is_empty());
        assert!(!p.advance(0.05).unwrap().is_empty());
    });
    bytes[40] ^= 1;
    with_file(&bytes, |path| assert!(Archive::open(path).is_err()));
}
#[test]
fn http_fetches_only_metadata_and_target_keyframe() {
    let bytes = world();
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let path = format!(
        "http://{}/api/replays/test/file",
        server.local_addr().unwrap()
    );
    let task = std::thread::spawn(move || {
        let mut spans = vec![];
        for _ in 0..5 {
            let (mut stream, _) = server.accept().unwrap();
            let headers = BufReader::new(&stream)
                .lines()
                .map(|v| v.unwrap())
                .take_while(|s| !s.is_empty())
                .collect::<Vec<_>>();
            let range = headers
                .iter()
                .find(|v| v.to_ascii_lowercase().starts_with("range:"))
                .unwrap()
                .split_once('=')
                .unwrap()
                .1;
            let (l, r) = range.split_once('-').unwrap();
            let (a, b) = if l.is_empty() {
                (bytes.len() - r.parse::<usize>().unwrap(), bytes.len() - 1)
            } else {
                (l.parse().unwrap(), r.parse().unwrap())
            };
            spans.push((a, b));
            write!(stream,"HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {a}-{b}/{}\r\nConnection: close\r\n\r\n",b+1-a,bytes.len()).unwrap();
            stream.write_all(&bytes[a..=b]).unwrap();
        }
        spans
    });
    let mut p = Player::open(&path).unwrap();
    p.seek(2).unwrap();
    let spans = task.join().unwrap();
    assert_eq!(spans[0].1 - spans[0].0 + 1, 52);
    assert_eq!(
        spans.last().unwrap().0 as u64,
        p.archive.index.segments[2].offset
    );
}
#[test]
fn pov_clip_ring_eviction_and_media_roundtrip() {
    let mut rec = Recorder::default();
    let mut apps = ViewAppearances::new();
    for ms in [0, 180001] {
        let v=apps.decode_view_json(&json!({"t":"view","wt":2.5,"cx":5,"cy":6,"atoms":[[9,5,6,2,"Test",{"i":"a.dmi","density":1}]],"screen":[],"eyeStepFrac":[3,9],"sightSolidOpaque":"010"})).unwrap();
        rec.push(ms, &SessionEvent::View(std::sync::Arc::new(v))).unwrap();
    }
    rec.push(180010, &SessionEvent::Sound(SoundCue::default()))
        .unwrap();
    rec.push(
        180012,
        &SessionEvent::Flick(FlickMsg {
            id: 9,
            kind: "state".into(),
            value: "wave".into(),
            icon: None,
        }),
    )
    .unwrap();
    rec.push(
        180015,
        &SessionEvent::ChatOutput {
            control: None,
            text: "hi".into(),
        },
    )
    .unwrap();
    with_file(&rec.encode(180020, None).unwrap(), |path| {
        let mut p = Player::open(path).unwrap();
        assert_eq!(p.archive.flags, POV_SINGLE_VIEW);
        assert_eq!(p.last(), 0);
        let e = p.seek(0).unwrap();
        assert_eq!(view(&e).atoms[0].app.density, Some(true));
        assert_eq!(view(&e).eye_step, Some([3. / 16., 9. / 16.]));
        assert_eq!(view(&e).eye_step_frac, view(&e).eye_step);
        assert_eq!(view(&e).sight_solid_opaque.as_deref(), Some("010"));
        assert!(e.iter().any(|e| matches!(e, SessionEvent::Flick(_))));
        assert!(
            e.iter()
                .any(|e| matches!(e,SessionEvent::ChatOutput{text,..} if text=="hi"))
        );
        assert!(e.iter().any(|e| matches!(e, SessionEvent::Sound(_))));
    });
    assert!(rec.encode(400000, None).is_err());
}
#[test]
fn binary_only_pov() {
    let raw = encode_dmrb_frame(
        &DmrbFrameSpec {
            cx: 18,
            ..Default::default()
        },
        true,
    )
    .unwrap();
    let mut rec = Recorder::default();
    rec.push(100, &SessionEvent::PovKeyframe(raw.clone().into()))
        .unwrap();
    with_file(&rec.encode(200, None).unwrap(), |path| {
        let mut p = Player::open(path).unwrap();
        assert_eq!(view(&p.advance(0.).unwrap()).cx, 18);
    });
    let tick = json!({"tick":7,"wt":3.,"pov_dmrb_b64":crate::webview_ipc::encode_base64(&raw)});
    let bytes = encode(
        &header(),
        POV_SINGLE_VIEW,
        [json!({"keyframe":true,"ticks":[tick]})],
    )
    .unwrap();
    with_file(&bytes, |path| {
        let mut p = Player::open(path).unwrap();
        assert_eq!(view(&p.seek(7).unwrap()).cx, 18);
    });
}
#[test]
fn full_world_replay_synthesizes_valid_u64_plane_masters_and_composite_overlay_lighting() {
    let lit_tile = json!([
        101, 16, 16, 0, "floor",
        {
            "i": "icons/turf/floors.dmi",
            "s": "plating",
            "p": -6,
            "o": [
                {"i": "icons/effects/lighting_object.dmi", "p": 10, "l": 0.02},
                {"i": "icons/effects/light_overlays/light_160.dmi", "p": 11, "b": 2, "c": "#f56275", "a": 180},
                {"i": "icons/turf/floors/lava_mask.dmi", "s": "lava-255", "p": -46, "c": "#000000"},
                {"i": "icons/turf/floors/lava_mask.dmi", "s": "lava-255", "p": -153, "c": "#000000"},
                {"i": "icons/turf/floors.dmi", "s": "plating", "p": -113},
                {"i": "icons/turf/walls/wall.dmi", "s": "wall", "p": -112},
                {"i": "icons/obj/structures.dmi", "s": "chair", "p": -111},
                {"i": "icons/effects/specular_mask.dmi", "s": "mask", "p": -60},
                {"i": "icons/obj/doors/airlocks/station/overlays.dmi", "s": "unres_1", "p": 25}
            ]
        }
    ]);
    let bytes = encode(
        &header(),
        FULL_WORLD,
        [json!({
            "keyframe": true,
            "world_time_start": 1.0,
            "ticks": [{
                "tick": 0,
                "wt": 1.0,
                "chunks": [{"z": 1, "cx": 0, "cy": 0, "rows": [lit_tile]}]
            }]
        })],
    )
    .unwrap();
    with_file(&bytes, |path| {
        let mut p = Player::open(path).unwrap();
        let evs = p.seek(0).unwrap();
        let v = view(&evs);
        assert!(
            v.screen.iter().all(|s| s.id >= 0x7FFF_0000),
            "all synthesized screen rows must have positive non-colliding u64 IDs"
        );
        let lp_master = v
            .screen
            .iter()
            .find(|s| s.app.p == Some(10) && (s.app.f.unwrap_or(0) & 128) != 0)
            .expect("missing lighting plane master for plane 10");
        assert_eq!(lp_master.app.rt.as_deref(), Some("*replay_light_10"));

        let op_master = v
            .screen
            .iter()
            .find(|s| s.app.p == Some(11) && (s.app.f.unwrap_or(0) & 128) != 0)
            .expect("missing overlay lighting plane master for plane 11");
        assert_eq!(op_master.app.rt.as_deref(), Some("*replay_olight_11"));

        let plate_master = v
            .screen
            .iter()
            .find(|s| s.app.b == Some(4) && (s.app.f.unwrap_or(0) & 128) != 0)
            .expect("missing composite multiply lighting plate");
        let plate_plane = plate_master.app.p.unwrap();
        assert!(
            plate_plane > 11 && plate_plane < 25,
            "composite plate plane {plate_plane} must sit between overlay lighting (11) and above-lighting (25)"
        );

        let light_relay = v
            .screen
            .iter()
            .find(|s| s.app.rs.as_deref() == Some("*replay_light_10"))
            .expect("missing turf lighting relay");
        assert_eq!(light_relay.screen_loc.as_ref(), "1,1");
        assert_eq!(light_relay.app.p, Some(plate_plane));
        assert_eq!(light_relay.app.b, Some(1));
        assert_eq!(light_relay.app.l, Some(1.0));

        let olight_relay = v
            .screen
            .iter()
            .find(|s| s.app.rs.as_deref() == Some("*replay_olight_11"))
            .expect("missing overlay lighting relay");
        assert_eq!(olight_relay.screen_loc.as_ref(), "1,1");
        assert_eq!(olight_relay.app.p, Some(plate_plane));
        assert_eq!(olight_relay.app.b, Some(2));
        assert_eq!(olight_relay.app.l, Some(2.0));

        let plate_filters = plate_master
            .app
            .filters
            .as_ref()
            .expect("composite lighting plate must carry TG cutoff + emissive alpha mask filters");
        assert_eq!(plate_filters.len(), 3);
        assert_eq!(plate_filters[0].filter_type.as_deref(), Some("color"));
        assert_eq!(plate_filters[1].filter_type.as_deref(), Some("color"));
        assert_eq!(plate_filters[2].filter_type.as_deref(), Some("alpha"));
        assert_eq!(
            plate_filters[2].render_source.as_deref(),
            Some("*RENDER_PLANE_EMISSIVE")
        );
        assert_eq!(plate_filters[2].flags, Some(1));

        let em_plate = v
            .screen
            .iter()
            .find(|s| s.app.rt.as_deref() == Some("*RENDER_PLANE_EMISSIVE"))
            .expect("missing composite *RENDER_PLANE_EMISSIVE plane master");
        assert!((em_plate.app.f.unwrap_or(0) & 128) != 0);
        assert!(em_plate.app.c.is_some(), "emissive plate must carry EM_MASK_MATRIX");

        for em_plane in [-46, -153] {
            let expected_rt = format!("*replay_emissive_src_{em_plane}");
            let em_src = v
                .screen
                .iter()
                .find(|s| s.app.p == Some(em_plane) && (s.app.f.unwrap_or(0) & 128) != 0)
                .unwrap_or_else(|| panic!("missing emissive src master for plane {em_plane}"));
            assert_eq!(em_src.app.rt.as_deref(), Some(expected_rt.as_str()));
            let em_relay = v
                .screen
                .iter()
                .find(|s| s.app.rs.as_deref() == Some(expected_rt.as_str()))
                .unwrap_or_else(|| panic!("missing emissive relay for plane {em_plane}"));
            assert_eq!(em_relay.app.p, em_plate.app.p);
            assert!(em_relay.app.c.is_some(), "emissive relay must carry relay_color matrix");
        }

        // Multi-Z offset world planes (-113, -112, -111) MUST NOT be dumped into hidden masks!
        for world_plane in [-113, -112, -111] {
            assert!(
                !v.screen.iter().any(|s| s.app.p == Some(world_plane)),
                "multi-Z world plane {world_plane} must not be hidden as a mask"
            );
        }

        // Genuine negative mask plane (-60 with specular_mask icon) remains safely hidden offscreen.
        let hidden_mask = v
            .screen
            .iter()
            .find(|s| s.app.p == Some(-60) && (s.app.f.unwrap_or(0) & 128) != 0)
            .expect("missing hidden mask master for genuine mask plane -60");
        assert_eq!(hidden_mask.app.rt.as_deref(), Some("*replay_hidden_-60"));

        assert!(
            !v.screen.iter().any(|s| s.app.p == Some(25)),
            "above-lighting plane 25 must not be hidden or hijacked"
        );
    });
}
#[test]
fn unpaired_overlay_lighting_is_hidden_and_normal_plane_11_is_untouched() {
    // 1. Overlay lighting without any turf lighting plane must stay hidden offscreen.
    let solo_olight = json!([
        201, 16, 16, 0, "lamp",
        {"i": "icons/effects/light_overlays/light_64.dmi", "p": 11, "b": 2, "c": "#ff00ff"}
    ]);
    let bytes = encode(
        &header(),
        FULL_WORLD,
        [json!({
            "keyframe": true,
            "world_time_start": 1.0,
            "ticks": [{"tick": 0, "wt": 1.0, "chunks": [{"z": 1, "cx": 0, "cy": 0, "rows": [solo_olight]}]}]
        })],
    )
    .unwrap();
    with_file(&bytes, |path| {
        let mut p = Player::open(path).unwrap();
        let evs = p.seek(0).unwrap();
        let v = view(&evs);
        let hidden = v
            .screen
            .iter()
            .find(|s| s.app.p == Some(11) && (s.app.f.unwrap_or(0) & 128) != 0)
            .expect("unpaired overlay lighting plane must have hidden offscreen master");
        assert_eq!(hidden.app.rt.as_deref(), Some("*replay_hidden_olight_11"));
        assert!(!v.screen.iter().any(|s| s.app.rs.is_some()));
    });

    // 2. Non-additive normal icon on plane 11 alongside lighting plane 10 must NOT be misclassified.
    let normal_p11 = json!([
        202, 16, 16, 0, "tile",
        {
            "i": "icons/turf/floors.dmi",
            "o": [
                {"i": "icons/effects/lighting_object.dmi", "p": 10},
                {"i": "icons/obj/poster.dmi", "p": 11, "b": 0}
            ]
        }
    ]);
    let bytes2 = encode(
        &header(),
        FULL_WORLD,
        [json!({
            "keyframe": true,
            "world_time_start": 1.0,
            "ticks": [{"tick": 0, "wt": 1.0, "chunks": [{"z": 1, "cx": 0, "cy": 0, "rows": [normal_p11]}]}]
        })],
    )
    .unwrap();
    with_file(&bytes2, |path| {
        let mut p = Player::open(path).unwrap();
        let evs = p.seek(0).unwrap();
        let v = view(&evs);
        let lp = v
            .screen
            .iter()
            .find(|s| s.app.p == Some(10) && (s.app.f.unwrap_or(0) & 128) != 0)
            .expect("missing simple lighting master for plane 10");
        assert_eq!(lp.app.b, Some(4));
        assert!(lp.app.rt.is_none());
        assert!(!v.screen.iter().any(|s| s.app.p == Some(11)));
    });
}
#[test]
fn replay_jump_chat_coords_markers_and_mob_metadata() {
    let bytes = encode(
        &header(),
        FULL_WORLD,
        [
            json!({
                "keyframe": true,
                "world_time_start": 1.0,
                "ticks": [{
                    "tick": 0,
                    "wt": 1.0,
                    "chunks": [{"z": 1, "cx": 0, "cy": 0, "rows": [[1, 10, 12, 0, "floor", {}]]}],
                    "mobs": [
                        {"id": 10, "name": "lightgeist", "x": 4, "y": 5, "z": 1},
                        {"id": 20, "name": "Alice", "key": "alice_ckey", "player": true, "area": "Bridge", "x": 10, "y": 12, "z": 1}
                    ],
                    "chat": [{"text": "Alice says, Hi", "x": 10, "y": 12, "z": 1}],
                    "markers": [{"kind": "explosion", "label": "Boom", "x": 18, "y": 22, "z": 2, "mob_id": 20, "vis": "public"}]
                }]
            }),
            json!({
                "keyframe": false,
                "world_time_start": 1.5,
                "ticks": [{
                    "tick": 1,
                    "wt": 1.5,
                    "chunks": [{"z": 2, "cx": 1, "cy": 1, "rows": [[2, 18, 22, 1, "debris", {}]]}],
                    "mobs": [
                        {"id": 20, "name": "Alice", "key": "alice_ckey", "player": true, "area": "Engineering", "x": 18, "y": 22, "z": 2}
                    ],
                    "chat": [{"text": "Engineering boom!", "x": 18, "y": 22, "z": 2}]
                }]
            }),
        ],
    )
    .unwrap();
    with_file(&bytes, |path| {
        let mut p = Player::open(path).unwrap();
        p.seek(1).unwrap();
        let st = p.status();
        assert_eq!(st["chat"].as_array().unwrap().len(), 2);
        assert_eq!(st["chat"][0]["x"], 10);
        assert_eq!(st["chat"][1]["z"], 2);
        assert_eq!(st["mobs"][0]["id"], 20);
        assert_eq!(st["mobs"][0]["key"], "alice_ckey");
        assert_eq!(st["mobs"][0]["player"], true);
        assert_eq!(st["mobs"][0]["area"], "Engineering");
        let markers = p.public_markers();
        assert_eq!(markers[0]["x"], 18);
        assert_eq!(markers[0]["y"], 22);
        assert_eq!(markers[0]["z"], 2);
        assert_eq!(markers[0]["mob_id"], 20);

        // Follow then jump clears follow, moves camera, and seeks when tick is given.
        p.control(&json!({"action": "follow", "id": 20})).unwrap();
        assert_eq!(p.follow, Some(20));
        let jumped = p
            .control(&json!({"action": "jump", "x": 10, "y": 12, "z": 1, "tick": 0}))
            .unwrap();
        assert_eq!(p.follow, None);
        assert_eq!(p.tick, 0);
        assert_eq!(p.camera, [10, 12, 1]);
        assert_eq!(view(&jumped).cx, 10);
        assert_eq!(view(&jumped).cy, 12);
        assert_eq!(view(&jumped).cz, Some(1));
        assert_eq!(p.status()["x"], 10);
        assert_eq!(p.status()["y"], 12);
        assert_eq!(p.status()["mobs"][0]["id"], 20); // player sorted first before NPC!

        // Seek with optional coords also repositions camera cleanly.
        let sought = p
            .control(&json!({"action": "seek", "tick": 1, "x": 18, "y": 22, "z": 2}))
            .unwrap();
        assert_eq!(p.tick, 1);
        assert_eq!(p.camera, [18, 22, 2]);
        assert_eq!(view(&sought).cz, Some(2));
    });
}

#[test]
fn from_base_keyframe_and_row_level_patches_roundtrip() {
    let bytes = encode(
        &header(),
        FULL_WORLD,
        [
            json!({
                "keyframe": true,
                "world_time_start": 0.0,
                "ticks": [{
                    "tick": 0, "wt": 0.0,
                    "chunks": [{"z":1,"cx":0,"cy":0,"base":true,"rows":[[1,10,10,1,"floor",{}],[2,11,10,1,"mob",{}]]}]
                }]
            }),
            json!({
                "keyframe": false,
                "world_time_start": 1.0,
                "ticks": [
                    {"tick": 1, "wt": 1.0, "chunks": [{"z":1,"cx":0,"cy":0,"put":[[2,12,10,1,"mob",{}]]}]},
                    {"tick": 2, "wt": 2.0, "chunks": [{"z":1,"cx":0,"cy":0,"del":[2]}]}
                ]
            }),
            json!({
                "keyframe": true,
                "from_base": true,
                "world_time_start": 3.0,
                "ticks": [{
                    "tick": 3, "wt": 3.0,
                    "chunks": [{"z":1,"cx":0,"cy":0,"put":[[3,13,10,1,"box",{}]],"del":[2]}]
                }]
            }),
        ],
    )
    .unwrap();
    with_file(&bytes, |path| {
        let mut p = Player::open(path).unwrap();
        p.camera = [10, 10, 1];
        let at3 = p.seek(3).unwrap();
        let mut ids: Vec<u64> = view(&at3).atoms.iter().map(|a| a.id).collect();
        ids.sort();
        assert_eq!(ids, vec![1, 3]);

        let at1 = p.seek(1).unwrap();
        let mob = view(&at1).atoms.iter().find(|a| a.id == 2).unwrap();
        assert_eq!((mob.x, mob.y), (12, 10));
    });
}

#[test]
fn lighting_modes_switch_cutoffs_nightvision_and_fullbright() {
    use crate::protocol::{WireColor, WireColorEntry};
    let lit_tile = json!([
        301, 16, 16, 0, "floor",
        {
            "i": "icons/turf/floors.dmi",
            "s": "floor",
            "o": [
                {"i": "icons/effects/lighting_object.dmi", "p": 10},
                {"i": "icons/effects/light_overlays/light_160.dmi", "p": 11, "b": 2},
                {"i": "icons/effects/emissive.dmi", "p": -46, "c": [0,0,0,0, 0,0,0,0, 0,0,0,0, 0,0,0,1, 1,1,1,0]}
            ]
        }
    ]);
    let bytes = encode(
        &header(),
        FULL_WORLD,
        [json!({
            "keyframe": true,
            "world_time_start": 1.0,
            "ticks": [{"tick": 0, "wt": 1.0, "chunks": [{"z": 1, "cx": 0, "cy": 0, "rows": [lit_tile]}]}]
        })],
    )
    .unwrap();
    with_file(&bytes, |path| {
        let mut p = Player::open(path).unwrap();
        let check_cutoff = |v: &crate::protocol::DecodedView, expected_r: f32| {
            let plate = v
                .screen
                .iter()
                .find(|s| s.app.b == Some(4) && (s.app.f.unwrap_or(0) & 128) != 0)
                .expect("missing lighting plate");
            assert_ne!(plate.app.a, Some(0.0));
            let filters = plate.app.filters.as_ref().expect("expected cutoff filters");
            assert_eq!(filters.len(), 3);
            let Some(WireColor::Matrix(cutdown)) = &filters[0].color else {
                panic!("expected color matrix on light_cutdown");
            };
            let Some(WireColor::Matrix(cutup)) = &filters[1].color else {
                panic!("expected color matrix on light_cutup");
            };
            assert!(matches!(cutdown[16], WireColorEntry::Num(n) if (n + expected_r).abs() < 1e-4));
            assert!(matches!(cutup[16], WireColorEntry::Num(n) if (n - expected_r).abs() < 1e-4));
            assert_eq!(filters[2].filter_type.as_deref(), Some("alpha"));
            assert_eq!(filters[2].render_source.as_deref(), Some("*RENDER_PLANE_EMISSIVE"));
            assert_eq!(filters[2].flags, Some(1));
        };

        // Default Standard mode -> r = 0.28
        let ev_std = p.seek(0).unwrap();
        assert_eq!(p.status()["lighting_mode"], "standard");
        check_cutoff(view(&ev_std), 0.28);

        // Nightvision mode -> r = 0.48
        let ev_nvg = p
            .control(&json!({"action": "lighting", "mode": "nightvision"}))
            .unwrap();
        assert_eq!(p.status()["lighting_mode"], "nightvision");
        check_cutoff(view(&ev_nvg), 0.48);

        // Fullbright mode -> lighting plate alpha = 0 (no darkening) and *RENDER_PLANE_EMISSIVE skipped
        let ev_full = p
            .control(&json!({"action": "lighting", "mode": "fullbright"}))
            .unwrap();
        assert_eq!(p.status()["lighting_mode"], "fullbright");
        let full_view = view(&ev_full);
        let full_plate = full_view
            .screen
            .iter()
            .find(|s| s.app.b == Some(4) && (s.app.f.unwrap_or(0) & 128) != 0)
            .expect("missing lighting plate in fullbright");
        assert_eq!(full_plate.app.a, Some(0.0));
        assert!(
            !full_view
                .screen
                .iter()
                .any(|s| s.app.rt.as_deref() == Some("*RENDER_PLANE_EMISSIVE")),
            "fullbright must skip *RENDER_PLANE_EMISSIVE"
        );
        assert!(
            full_view
                .screen
                .iter()
                .any(|s| s.app.p == Some(-46) && s.app.rt.as_deref() == Some("*replay_emissive_src_-46")),
            "fullbright must keep emissive capture plane -46 offscreen"
        );
    });
}

#[test]
fn tianguan13_obj_lighting_overlay_does_not_hijack_world_or_emissive_planes() {
    use crate::protocol::{WireColor, WireColorEntry};
    let emissive_color = json!([
        0, 0, 0, 0,
        0, 0, 0, 0,
        0, 0, 0, 0,
        0, 0, 0, 1,
        1, 1, 1, 0
    ]);
    let rows = json!([
        [
            401, 16, 16, 0, "floor",
            {
                "i": "icons/turf/floors.dmi",
                "s": "floor",
                "p": -6,
                "o": [
                    {"i": "icons/effects/lighting_object.dmi", "p": 10, "l": 0.02}
                ]
            }
        ],
        [
            402, 16, 16, 1, "light tube",
            {
                "i": "icons/obj/lighting.dmi",
                "s": "tube1",
                "p": -4,
                "o": [
                    {"i": "icons/obj/lighting_overlay.dmi", "s": "tube", "p": -46, "c": emissive_color},
                    {"i": "icons/obj/lighting_overlay.dmi", "s": "tube", "p": -32767},
                    {"i": "icons/effects/lighting_overlay.dmi", "s": "float", "p": -32767}
                ]
            }
        ],
        [
            403, 17, 16, 1, "floor light",
            {
                "i": "icons/obj/lighting.dmi",
                "s": "floor1",
                "p": -6,
                "o": [
                    {"i": "icons/obj/lighting_overlay.dmi", "s": "floor", "p": -46, "c": emissive_color},
                    {"i": "icons/obj/lighting_overlay.dmi", "s": "floor", "p": -32767}
                ]
            }
        ],
        [
            404, 18, 16, 1, "spark",
            {
                "i": "icons/effects/effects.dmi",
                "s": "spark",
                "p": -5,
                "b": 2
            }
        ]
    ]);
    let bytes = encode(
        &header(),
        FULL_WORLD,
        [json!({
            "keyframe": true,
            "world_time_start": 1.0,
            "ticks": [{
                "tick": 0,
                "wt": 1.0,
                "chunks": [{"z": 1, "cx": 0, "cy": 0, "rows": rows}]
            }]
        })],
    )
    .unwrap();
    with_file(&bytes, |path| {
        let mut p = Player::open(path).unwrap();
        let assert_invariants = |v: &crate::protocol::DecodedView, mode: &str| {
            let lighting_planes: Vec<i32> = v
                .screen
                .iter()
                .filter(|s| {
                    (s.app.f.unwrap_or(0) & 128) != 0
                        && (s.app.b == Some(4)
                            || s.name.as_ref() == "replay_lighting_master"
                            || s.name.as_ref() == "replay_lighting_plate")
                })
                .filter_map(|s| s.app.p)
                .collect();
            assert_eq!(
                lighting_planes,
                vec![10],
                "mode={mode}: lightingPlanes must contain ONLY plane 10"
            );

            for world_plane in [-6, -4] {
                assert!(
                    !v.screen
                        .iter()
                        .any(|s| s.app.p == Some(world_plane) && (s.app.f.unwrap_or(0) & 128) != 0),
                    "mode={mode}: world plane {world_plane} must receive NO PLANE_MASTER"
                );
            }

            assert!(
                v.screen
                    .iter()
                    .any(|s| s.app.p == Some(-46) && s.app.rt.as_deref() == Some("*replay_emissive_src_-46")),
                "mode={mode}: plane -46 must be captured as offscreen emissive source"
            );

            let em_plate = v
                .screen
                .iter()
                .find(|s| s.app.rt.as_deref() == Some("*RENDER_PLANE_EMISSIVE"));
            let light10 = v
                .screen
                .iter()
                .find(|s| s.app.p == Some(10) && (s.app.f.unwrap_or(0) & 128) != 0)
                .expect("missing lighting master for plane 10");

            if mode == "fullbright" {
                assert!(
                    em_plate.is_none(),
                    "fullbright mode must skip *RENDER_PLANE_EMISSIVE"
                );
                assert!(
                    !v.screen.iter().any(|s| s.name.as_ref() == "replay_emissive_relay"),
                    "fullbright mode must skip emissive relays"
                );
                assert_eq!(light10.app.a, Some(0.0));
                assert!(light10.app.filters.is_none());
            } else {
                let plate = em_plate.expect("expected *RENDER_PLANE_EMISSIVE plane master");
                assert_eq!(plate.app.p, Some(-47));
                let relay = v
                    .screen
                    .iter()
                    .find(|s| s.app.rs.as_deref() == Some("*replay_emissive_src_-46"))
                    .expect("missing emissive relay from -46");
                assert_eq!(relay.app.p, Some(-47));
                let expected_r: f32 = if mode == "standard" { 0.28 } else { 0.48 };
                let filters = light10.app.filters.as_ref().expect("expected lighting filters");
                assert_eq!(filters.len(), 3);
                let Some(WireColor::Matrix(cutdown)) = &filters[0].color else {
                    panic!("expected cutdown color matrix");
                };
                let Some(WireColor::Matrix(cutup)) = &filters[1].color else {
                    panic!("expected cutup color matrix");
                };
                assert!(matches!(cutdown[16], WireColorEntry::Num(n) if (n + expected_r).abs() < 1e-4));
                assert!(matches!(cutup[16], WireColorEntry::Num(n) if (n - expected_r).abs() < 1e-4));
                assert_eq!(filters[2].filter_type.as_deref(), Some("alpha"));
                assert_eq!(filters[2].render_source.as_deref(), Some("*RENDER_PLANE_EMISSIVE"));
                assert_eq!(filters[2].flags, Some(1));
            }
        };

        let ev_std = p.seek(0).unwrap();
        assert_invariants(view(&ev_std), "standard");

        let ev_nv = p
            .control(&json!({"action": "lighting", "mode": "nightvision"}))
            .unwrap();
        assert_invariants(view(&ev_nv), "nightvision");

        let ev_fb = p
            .control(&json!({"action": "lighting", "mode": "fullbright"}))
            .unwrap();
        assert_invariants(view(&ev_fb), "fullbright");
    });
}

#[test]
fn recorded_screen_masters_support_nightvision_and_fullbright_parity() {
    use crate::protocol::{WireColor, WireColorEntry};
    let screen_masters = json!([
        [
            501, "CENTER,CENTER", "lighting_master",
            {
                "p": 10, "f": 128, "b": 4, "m": 0, "l": 0,
                "filters": [
                    {"type": "alpha", "render_source": "*RENDER_PLANE_EMISSIVE", "flags": 1}
                ]
            }
        ],
        [
            502, "CENTER,CENTER", "game_master",
            {"p": -4, "f": 128, "m": 0, "l": 0}
        ]
    ]);
    let bytes = encode(
        &header(),
        FULL_WORLD,
        [json!({
            "keyframe": true,
            "world_time_start": 1.0,
            "ticks": [{
                "tick": 0,
                "wt": 1.0,
                "screen_masters": screen_masters,
                "chunks": [{"z": 1, "cx": 0, "cy": 0, "rows": [[1, 16, 16, 0, "floor", {}]]}]
            }]
        })],
    )
    .unwrap();
    with_file(&bytes, |path| {
        let mut p = Player::open(path).unwrap();

        // Standard: recorded masters unchanged
        let ev_std = p.seek(0).unwrap();
        let lm_std = view(&ev_std).screen.iter().find(|s| s.id == 501).unwrap();
        assert_eq!(lm_std.app.filters.as_ref().unwrap().len(), 1);

        // Nightvision: inserts 0.48 cutoff color filters before the alpha filter
        let ev_nv = p
            .control(&json!({"action": "lighting", "mode": "nightvision"}))
            .unwrap();
        let lm_nv = view(&ev_nv).screen.iter().find(|s| s.id == 501).unwrap();
        let filters = lm_nv.app.filters.as_ref().unwrap();
        assert_eq!(filters.len(), 3);
        let Some(WireColor::Matrix(cutdown)) = &filters[0].color else {
            panic!("expected cutdown color matrix");
        };
        let Some(WireColor::Matrix(cutup)) = &filters[1].color else {
            panic!("expected cutup color matrix");
        };
        assert!(matches!(cutdown[16], WireColorEntry::Num(n) if (n + 0.48).abs() < 1e-4));
        assert!(matches!(cutup[16], WireColorEntry::Num(n) if (n - 0.48).abs() < 1e-4));
        assert_eq!(filters[2].filter_type.as_deref(), Some("alpha"));
        assert_eq!(filters[2].render_source.as_deref(), Some("*RENDER_PLANE_EMISSIVE"));
        // Non-lighting master untouched
        let gm_nv = view(&ev_nv).screen.iter().find(|s| s.id == 502).unwrap();
        assert!(gm_nv.app.filters.is_none());

        // Fullbright: sets lighting master alpha to 0, non-lighting master untouched
        let ev_fb = p
            .control(&json!({"action": "lighting", "mode": "fullbright"}))
            .unwrap();
        let lm_fb = view(&ev_fb).screen.iter().find(|s| s.id == 501).unwrap();
        assert_eq!(lm_fb.app.a, Some(0.0));
        let gm_fb = view(&ev_fb).screen.iter().find(|s| s.id == 502).unwrap();
        assert_ne!(gm_fb.app.a, Some(0.0));
    });
}

#[test]
fn minimap_grid_classifies_all_terrain_bytes_and_previews_other_z() {
    let mut hdr = header();
    hdr.max_x = 16;
    hdr.max_y = 16;
    hdr.max_z = 2;
    let z1_rows = json!([
        [1,  1, 1, 0, "space", {"i": "icons/turf/space.dmi"}],
        [2,  2, 1, 0, "floor", {"i": "icons/turf/floors.dmi", "s": "floor"}],
        [3,  3, 1, 0, "plating", {"i": "icons/turf/floors.dmi", "s": "plating"}],
        [4,  4, 1, 0, "basalt", {"i": "icons/turf/mining.dmi", "s": "basalt"}],
        [5,  5, 1, 0, "wall", {"i": "icons/turf/walls/wall.dmi", "density": 1, "opacity": 1}],
        [6,  6, 1, 0, "reinforced wall", {"i": "icons/turf/walls/reinforced_wall.dmi", "density": 1, "opacity": 1}],
        [7,  7, 1, 0, "asteroid rock", {"i": "icons/turf/walls/mineral_walls.dmi", "density": 1, "opacity": 1}],
        [8,  8, 1, 0, "floor", {"i": "icons/turf/floors.dmi"}],
        [9,  8, 1, 1, "airlock", {"i": "icons/obj/doors/airlocks/station/public.dmi", "density": 1}],
        [10, 9, 1, 0, "plating", {"i": "icons/turf/floors.dmi", "s": "plating"}],
        [11, 9, 1, 1, "reinforced window", {"i": "icons/obj/smooth_structures/window.dmi", "density": 1}],
        [12, 10, 1, 0, "lava", {"i": "icons/turf/floors/lava.dmi", "s": "lava"}],
        [13, 11, 1, 0, "chasm", {"i": "icons/turf/floors/chasm.dmi", "s": "chasm"}],
        [14, 12, 1, 0, "floor", {"i": "icons/turf/floors.dmi"}],
        [15, 12, 1, 1, "vending machine", {"i": "icons/obj/vending.dmi", "density": 1, "surface": true}],
        // Wallmount structure on wall at (5,1) must NOT overwrite standard wall (4).
        [16, 5, 1, 1, "wall apc", {"i": "icons/obj/power.dmi", "surface": true}],
        // Mob at (2,1) must NOT overwrite interior floor (1).
        [17, 2, 1, 2, "Assistant", {"i": "icons/mob/human.dmi"}]
    ]);
    let z2_rows = json!([
        [20, 4, 5, 0, "basalt", {"i": "icons/turf/mining.dmi", "s": "basalt"}],
        [21, 5, 5, 0, "lava", {"i": "icons/turf/floors/lava.dmi", "s": "lava"}]
    ]);
    let bytes = encode(
        &hdr,
        FULL_WORLD,
        [
            json!({
                "keyframe": true,
                "world_time_start": 0.0,
                "ticks": [{
                    "tick": 0, "wt": 0.0,
                    "chunks": [
                        {"z": 1, "cx": 0, "cy": 0, "base": true, "rows": z1_rows},
                        {"z": 2, "cx": 0, "cy": 0, "base": true, "rows": z2_rows}
                    ]
                }]
            }),
            json!({
                "keyframe": true,
                "from_base": true,
                "world_time_start": 1.0,
                "ticks": [{"tick": 1, "wt": 1.0, "chunks": []}]
            }),
        ],
    )
    .unwrap();
    with_file(&bytes, |path| {
        let mut p = Player::open(path).unwrap();
        p.seek(0).unwrap();
        let st = p.status();
        let mm = &st["minimap"];
        assert_eq!(mm["z"], 1);
        assert_eq!(mm["max_x"], 16);
        assert_eq!(mm["max_y"], 16);
        assert_eq!(mm["recorded"], true);
        let grid = crate::webview_ipc::decode_base64(mm["grid_b64"].as_str().unwrap()).unwrap();
        assert_eq!(grid.len(), 16 * 16);
        // Row y=1 => indices 0..12 correspond to x=1..=12!
        assert_eq!(&grid[0..12], &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
        let rev1 = mm["rev"].as_u64().unwrap();
        // Repeat status uses cached rev.
        assert_eq!(p.status()["minimap"]["rev"].as_u64().unwrap(), rev1);

        // Preview Z2 minimap without moving playback camera off Z1.
        p.control(&json!({"action": "minimap", "z": 2})).unwrap();
        assert_eq!(p.camera[2], 1);
        let st2 = p.status();
        assert_eq!(st2["minimap"]["z"], 2);
        assert_eq!(st2["minimap"]["recorded"], true);
        let grid2 =
            crate::webview_ipc::decode_base64(st2["minimap"]["grid_b64"].as_str().unwrap())
                .unwrap();
        assert_eq!(grid2[((5 - 1) * 16 + (4 - 1)) as usize], 3); // basalt at (4,5)
        assert_eq!(grid2[((5 - 1) * 16 + (5 - 1)) as usize], 9); // lava at (5,5)
    });
}

#[test]
fn z_level_decoder_metadata_legacy_inference_and_z_auto_jump() {
    // 1. Legacy archive without header/index z_levels: inferred from mobs[].area, map_name & chunks.
    let mut legacy_hdr = header();
    legacy_hdr.map_name = "MetaStation".into();
    legacy_hdr.max_x = 48;
    legacy_hdr.max_y = 48;
    legacy_hdr.max_z = 3;
    let legacy_bytes = encode(
        &legacy_hdr,
        FULL_WORLD,
        [json!({
            "keyframe": true,
            "world_time_start": 0.0,
            "ticks": [{
                "tick": 0, "wt": 0.0,
                "chunks": [
                    {"z": 1, "cx": 0, "cy": 0, "rows": [[1, 8, 8, 0, "floor", {"i": "icons/turf/floors.dmi"}]]},
                    // Z2 has a dense cluster around (40, 40) while (24, 24) is empty space!
                    {"z": 2, "cx": 2, "cy": 2, "rows": [
                        [10, 40, 40, 0, "floor", {"i": "icons/turf/floors.dmi"}],
                        [11, 41, 40, 0, "wall", {"i": "icons/turf/walls/wall.dmi", "density": 1, "opacity": 1}],
                        [12, 40, 41, 0, "floor", {"i": "icons/turf/floors.dmi"}],
                        [13, 41, 41, 1, "airlock", {"i": "icons/obj/doors/airlocks/station/public.dmi", "density": 1}]
                    ]}
                ],
                "mobs": [
                    {"id": 50, "name": "Cap", "player": true, "area": "Bridge", "x": 40, "y": 40, "z": 2},
                    {"id": 51, "name": "Miner", "player": true, "area": "Lavaland Surface", "x": 10, "y": 10, "z": 3}
                ]
            }]
        })],
    )
    .unwrap();
    with_file(&legacy_bytes, |path| {
        let mut p = Player::open(path).unwrap();
        p.seek(0).unwrap();
        let st = p.status();
        let zls = st["z_levels"].as_array().expect("z_levels array");
        assert_eq!(zls.len(), 3);
        assert_eq!(zls[1]["z"], 2);
        assert_eq!(zls[1]["name"], "MetaStation");
        assert_eq!(zls[1]["is_station"], true);
        assert_eq!(zls[1]["recorded"], true);
        assert_eq!(zls[1]["areas"][0]["name"], "Bridge");
        assert_eq!(zls[2]["z"], 3);
        assert_eq!(zls[2]["name"], "Lavaland");
        assert_eq!(zls[2]["recorded"], false);

        // First frame auto-lands on the primary station Z=2 near the dense cluster (40, 40)
        // instead of outer space at (24, 24, 1).
        assert_eq!(p.camera[2], 2);
        assert!(
            p.camera[0] >= 39 && p.camera[0] <= 42 && p.camera[1] >= 39 && p.camera[1] <= 42,
            "expected first frame to land on station center near (40,40), got {:?}",
            p.camera
        );

        // Explicitly moving to empty space (24, 24, 1) then switching back to Z=2 via `"z"`
        // action MUST auto-jump to the dense cluster around (40, 40)!
        p.control(&json!({"action": "z", "z": 1, "x": 24, "y": 24})).unwrap();
        assert_eq!(p.camera, [24, 24, 1]);
        p.control(&json!({"action": "z", "z": 2})).unwrap();
        assert_eq!(p.camera[2], 2);
        assert!(
            p.camera[0] >= 39 && p.camera[0] <= 42 && p.camera[1] >= 39 && p.camera[1] <= 42,
            "expected auto-jump to dense cluster near (40,40), got {:?}",
            p.camera
        );

        // Passing explicit x/y with `"z"` action MUST NOT override the caller's coordinates!
        p.control(&json!({"action": "z", "z": 1, "x": 5, "y": 6})).unwrap();
        assert_eq!(p.camera, [5, 6, 1]);
    });

    // 2. Archive WITH explicit z_levels metadata uses it verbatim while syncing `recorded`.
    let mut rich_hdr = header();
    rich_hdr.z_levels = vec![
        ReplayZLevelMeta {
            z: 1,
            name: "CentCom".into(),
            traits: vec!["Centcom".into()],
            is_station: false,
            recorded: Some(false),
            areas: vec![],
        },
        ReplayZLevelMeta {
            z: 2,
            name: "BoxStation".into(),
            traits: vec!["Station".into()],
            is_station: true,
            recorded: Some(true),
            areas: vec![ReplayAreaMeta {
                name: "Arrivals".into(),
                min_x: 10,
                min_y: 10,
                max_x: 14,
                max_y: 14,
                cx: 12,
                cy: 12,
                tiles: 25,
                is_ruin: false,
            }],
        },
    ];
    let rich_bytes = encode(
        &rich_hdr,
        FULL_WORLD,
        [json!({
            "keyframe": true,
            "world_time_start": 0.0,
            "ticks": [{"tick": 0, "wt": 0.0, "chunks": [{"z": 1, "cx": 0, "cy": 0, "rows": [[1, 4, 4, 0, "floor", {}]]}]}]
        })],
    )
    .unwrap();
    with_file(&rich_bytes, |path| {
        let mut p = Player::open(path).unwrap();
        p.seek(0).unwrap();
        let st = p.status();
        let zls = st["z_levels"].as_array().unwrap();
        assert_eq!(zls[0]["name"], "CentCom");
        // Z1 has live chunks, so recorded upgrades to true!
        assert_eq!(zls[0]["recorded"], true);
        assert_eq!(zls[1]["name"], "BoxStation");
        assert_eq!(zls[1]["is_station"], true);
        assert_eq!(zls[1]["areas"][0]["name"], "Arrivals");
    });
}

#[test]
fn replay_hides_legacy_underfloor_pipes_reconciles_mobs_and_pans_smoothly() {
    let mut hdr = header();
    hdr.round_id = "r-native-reconcile".into();
    hdr.max_x = 64;
    hdr.max_y = 64;
    hdr.max_z = 2;
    let bytes = encode(
        &hdr,
        FULL_WORLD,
        [
            json!({
                "keyframe": true,
                "world_time_start": 0.0,
                "ticks": [{
                    "tick": 0,
                    "wt": 0.0,
                    "chunks": [{
                        "z": 1, "cx": 0, "cy": 1,
                        "rows": [
                            [101, 15, 20, 1, "power cable", {"i": "icons/obj/pipes_n_cables/layer_cable.dmi", "s": "l2", "p": -6, "a": 128}],
                            [102, 15, 20, 1, "exposed pipe", {"i": "icons/obj/pipes_n_cables/!pipes_bitmask.dmi", "s": "6_2", "p": -6}],
                            [500, 15, 20, 2, "Lyra Q", {"i": "icons/mob/human/human.dmi", "s": "body", "p": -4, "step": [6, -4]}],
                            [501, 12, 20, 2, "Hider", {"i": "icons/mob/human/human.dmi", "s": "body", "p": -4}]
                        ]
                    }],
                    "mobs": [
                        {"id": 500, "name": "Lyra Q", "player": true, "x": 15, "y": 20, "z": 1},
                        {"id": 501, "name": "Hider", "player": true, "x": 12, "y": 20, "z": 1}
                    ]
                }]
            }),
            json!({
                "keyframe": false,
                "world_time_start": 5.0,
                "ticks": [
                    {
                        "tick": 1,
                        "wt": 5.0,
                        "mobs": [
                            {"id": 500, "name": "Lyra Q", "player": true, "x": 18, "y": 20, "z": 1},
                            {"id": 501, "name": "Hider", "player": true, "x": 12, "y": 20, "z": 1}
                        ]
                    },
                    {
                        "tick": 2,
                        "wt": 10.0,
                        "chunks": [{"z": 1, "cx": 0, "cy": 1, "del": [500, 501]}],
                        "mobs": [
                            {"id": 500, "name": "Lyra Q", "player": true, "x": 19, "y": 20, "z": 1},
                            {"id": 501, "name": "Hider", "player": true, "x": 12, "y": 20, "z": 1}
                        ]
                    }
                ]
            }),
        ],
    )
    .unwrap();
    with_file(&bytes, |path| {
        let mut p = Player::open(path).unwrap();
        p.seek(0).unwrap();
        let ev0 = p.control(&json!({"action": "follow", "id": 500})).unwrap();
        let v0 = view(&ev0);
        assert!(!v0.atoms.iter().any(|a| a.id == 101), "hidden underfloor cable must be filtered");
        assert!(v0.atoms.iter().any(|a| a.id == 102), "exposed pipe must stay visible");

        let ev1 = p.seek(1).unwrap();
        let v1 = view(&ev1);
        let hero1 = v1.atoms.iter().find(|a| a.id == 500).expect("hero reconciled on tick 1");
        assert_eq!((hero1.x, hero1.y), (18, 20));

        let ev2 = p.seek(2).unwrap();
        let v2 = view(&ev2);
        let hero2 = v2.atoms.iter().find(|a| a.id == 500).expect("boundary-deleted hero projected");
        assert_eq!((hero2.x, hero2.y), (19, 20));
        assert!(!v2.atoms.iter().any(|a| a.id == 501), "same-chunk deleted mob must not be projected");

        let ev_pan = p.control(&json!({"action": "pan", "dx": 0.25, "dy": -0.25})).unwrap();
        let v_pan = view(&ev_pan);
        assert_eq!((v_pan.cx, v_pan.cy), (19, 20));
        assert_eq!(v_pan.eye_step, Some([8.0, -8.0]));
    });
}

#[test]
fn replay_initial_camera_lands_on_station_center_and_status_exposes_statpanels() {
    let mut hdr = header();
    hdr.round_id = "r-station-center".into();
    hdr.map_name = "MetaStation".into();
    hdr.max_x = 128;
    hdr.max_y = 128;
    hdr.max_z = 3;
    hdr.z_levels = vec![
        ReplayZLevelMeta {
            z: 1,
            name: "CentCom".into(),
            traits: vec!["Centcom".into()],
            is_station: false,
            recorded: Some(true),
            areas: vec![],
        },
        ReplayZLevelMeta {
            z: 2,
            name: "MetaStation".into(),
            traits: vec!["Station".into()],
            is_station: true,
            recorded: Some(true),
            areas: vec![],
        },
        ReplayZLevelMeta {
            z: 3,
            name: "Space".into(),
            traits: vec!["Space".into()],
            is_station: false,
            recorded: Some(false),
            areas: vec![],
        },
    ];
    let mut rows = Vec::new();
    let mut id = 100u64;
    for y in 40..=60 {
        for x in 30..=50 {
            rows.push(json!([id, x, y, 0, "floor", {"i": "icons/turf/floors.dmi", "s": "floor", "p": -20}]));
            id += 1;
        }
    }
    let bytes = encode(
        &hdr,
        FULL_WORLD,
        [json!({
            "keyframe": true,
            "world_time_start": 0.0,
            "ticks": [{
                "tick": 0,
                "wt": 0.0,
                "chunks": [{"z": 2, "cx": 2, "cy": 3, "rows": rows}],
                "mobs": [],
                "statpanels": {
                    "active": "Status",
                    "panels": [{"name": "Status", "lines": [["Round", "#99"], ["Time", "00:10"]]}]
                }
            }]
        })],
    )
    .unwrap();
    with_file(&bytes, |path| {
        let mut p = Player::open(path).unwrap();
        let ev = p.seek(0).unwrap();
        let v = view(&ev);
        assert_eq!(v.cz, Some(2), "first frame must open on primary station Z2 instead of CentCom Z1");
        assert!((v.cx - 40).abs() <= 2, "expected station center x~40, got {}", v.cx);
        assert!((v.cy - 50).abs() <= 2, "expected station center y~50, got {}", v.cy);

        let st = p.status();
        assert_eq!(st["z"], 2);
        assert_eq!(st["statpanels"]["active"], "Status");
        assert_eq!(st["statpanels"]["panels"][0]["lines"][0][0], "Round");
        assert_eq!(st["statpanels"]["panels"][0]["lines"][0][1], "#99");

        // Minimap request on unrecorded Z3 must succeed immediately and cache negative result.
        p.control(&json!({"action": "minimap", "z": 3})).unwrap();
        let st_mm = p.status();
        assert_eq!(st_mm["minimap"]["z"], 3);
        assert_eq!(st_mm["minimap"]["recorded"], false);
    });
}

#[test]
fn replay_backfill_fills_missing_station_chunks_and_status_delta_skips_redundant_payloads() {
    let mut hdr = header();
    hdr.max_x = 64;
    hdr.max_y = 64;
    hdr.max_z = 2;
    hdr.z_levels = vec![
        ReplayZLevelMeta {
            z: 1,
            name: "CentCom".into(),
            traits: vec!["Centcom".into()],
            is_station: false,
            recorded: Some(true),
            areas: vec![],
        },
        ReplayZLevelMeta {
            z: 2,
            name: "MetaStation".into(),
            traits: vec!["Station".into()],
            is_station: true,
            recorded: Some(true),
            areas: vec![ReplayAreaMeta {
                name: "Bridge".into(),
                min_x: 17,
                min_y: 17,
                max_x: 32,
                max_y: 32,
                cx: 24,
                cy: 24,
                tiles: 256,
                is_ruin: false,
            }],
        },
    ];
    // Segment 0 has only Z1 CentCom + chat with category; Z2 station base chunk is swept late in Segment 1!
    let mut z2_rows = vec![
        json!([1001, 24, 24, 0, "floor", {"i": "icons/turf/floors.dmi", "s": "floor", "p": -113}]),
        json!([1002, 25, 24, 0, "wall", {"i": "icons/turf/walls.dmi", "s": "wall", "p": -112, "density": 1, "opacity": 1}]),
        // Future mob in seg 1 must NOT leak into tick 0 backfill!
        json!([9999, 24, 24, 2, "Future Captain", {"i": "icons/mob/human.dmi", "s": "human", "p": -111}]),
    ];
    z2_rows.push(json!([1003, 24, 25, 0, "floor", {"i": "icons/turf/floors.dmi", "s": "floor", "p": -113}]));
    let bytes = encode(
        &hdr,
        FULL_WORLD,
        [
            json!({
                "keyframe": true,
                "world_time_start": 0.0,
                "ticks": [{
                    "tick": 0,
                    "wt": 0.0,
                    "chunks": [{"z": 1, "cx": 0, "cy": 0, "base": true, "rows": [
                        [10, 5, 5, 0, "floor", {"i": "icons/turf/floors.dmi", "s": "floor", "p": -6}]
                    ]}],
                    "mobs": [],
                    "chat": [{"text": "Captain says, \"Hello!\"", "cat": "say", "x": 24, "y": 24, "z": 2}]
                }]
            }),
            json!({
                "keyframe": false,
                "world_time_start": 10.0,
                "ticks": [{
                    "tick": 10,
                    "wt": 10.0,
                    "chunks": [{"z": 2, "cx": 1, "cy": 1, "base": true, "rows": z2_rows}],
                    "mobs": [{"id": 9999, "name": "Future Captain", "player": true, "x": 24, "y": 24, "z": 2}]
                }]
            }),
        ],
    )
    .unwrap();
    with_file(&bytes, |path| {
        let mut p = Player::open(path).unwrap();
        let ev = p.seek(0).unwrap();
        let v = view(&ev);
        assert_eq!(v.cz, Some(2), "must land on station Z2");
        assert!(
            v.atoms.iter().any(|a| a.id == 1001 && a.x == 24 && a.y == 24),
            "static Z2 floor from late base segment must backfill tick 0 (no black hole)"
        );
        assert!(
            !v.atoms.iter().any(|a| a.id == 9999),
            "future mob (rank 2) must be stripped from static base backfill"
        );

        let mut tracker = super::player::StatusDeltaTracker::default();
        let first_delta = p.status_delta(&mut tracker, true);
        assert!(first_delta.get("markers").is_some(), "initial delta includes markers");
        assert!(first_delta.get("z_levels").is_some(), "initial delta includes z_levels");
        assert!(first_delta.get("minimap").is_none(), "minimap omitted while closed");
        assert_eq!(first_delta["chat"][0]["cat"], "say", "chat category preserved");

        // Panning camera must NOT resend markers, z_levels, chat, or minimap!
        p.control(&json!({"action": "camera", "dx": 1.0, "dy": 0.0})).unwrap();
        let pan_delta = p.status_delta(&mut tracker, false);
        assert!(pan_delta.get("markers").is_none());
        assert!(pan_delta.get("export_formats").is_none());
        assert!(pan_delta.get("z_levels").is_none());
        assert!(pan_delta.get("chat").is_none());
        assert!(pan_delta.get("minimap").is_none());

        // Explicitly opening minimap includes it once, then omits on unchanged ticks.
        p.control(&json!({"action": "minimap", "z": 2})).unwrap();
        let mm_delta = p.status_delta(&mut tracker, true);
        assert_eq!(mm_delta["minimap"]["z"], 2);
        assert_eq!(mm_delta["minimap"]["recorded"], true);
        let after_mm_delta = p.status_delta(&mut tracker, false);
        assert!(after_mm_delta.get("minimap").is_none(), "unchanged minimap must not be resent");
    });

    // Camera command coalescing sums consecutive relative pan deltas.
    let mut base = json!({"action": "camera", "dx": 0.5, "dy": -0.25});
    super::coalesce_camera_command(&mut base, &json!({"action": "camera", "dx": 0.5, "dy": -0.75}));
    assert_eq!(base["dx"], 1.0);
    assert_eq!(base["dy"], -1.0);
}

#[test]
fn playback_worker_pauses_immediately_and_follows_with_fallback_coords() {
    let mut hdr = header();
    hdr.max_x = 64;
    hdr.max_y = 64;
    hdr.max_z = 2;
    let bytes = encode(
        &hdr,
        FULL_WORLD,
        [json!({
            "keyframe": true,
            "world_time_start": 0.0,
            "ticks": [
                {
                    "tick": 0,
                    "wt": 0.0,
                    "chunks": [{"z": 1, "cx": 0, "cy": 0, "base": true, "rows": [
                        [10, 5, 5, 0, "floor", {"i": "icons/turf/floors.dmi", "s": "floor", "p": -6}]
                    ]}],
                    "mobs": [{"id": 77, "name": "Alice", "player": true, "x": 5, "y": 5, "z": 1}]
                },
                {
                    "tick": 50,
                    "wt": 25.0,
                    "chunks": [],
                    "mobs": [{"id": 77, "name": "Alice", "player": true, "x": 12, "y": 14, "z": 1}]
                }
            ]
        })],
    )
    .unwrap();
    with_file(&bytes, |path| {
        let woke = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let woke_cb = std::sync::Arc::clone(&woke);
        let pb = super::Playback::open_with_wake(
            path.to_owned(),
            None,
            Some(std::sync::Arc::new(move || {
                woke_cb.fetch_add(1, std::sync::atomic::Ordering::Release);
            })),
        );
        // Drain Ready + initial Frame
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut got_frame = false;
        while !got_frame && std::time::Instant::now() < deadline {
            if let Ok(super::Update::Frame(_, _)) =
                pb.rx.recv_timeout(std::time::Duration::from_millis(50))
            {
                got_frame = true;
            }
        }
        assert!(got_frame, "expected initial replay frame");
        // Worker calls `notify()` right after `frames.send(...)`, so wait briefly for
        // the second wake increment instead of racing the worker thread scheduler.
        let wake_deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while woke.load(std::sync::atomic::Ordering::Acquire) < 2
            && std::time::Instant::now() < wake_deadline
        {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(
            woke.load(std::sync::atomic::Ordering::Acquire) >= 2,
            "expected at least 2 wake notifications for Ready + initial Frame"
        );

        // Sending pause sets paused_hint immediately and worker emits playing:false without hanging.
        pb.control(json!({"action": "pause"}));
        assert!(pb.is_paused_hint());
        let mut saw_paused = false;
        let p_deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !saw_paused && std::time::Instant::now() < p_deadline {
            if let Ok(super::Update::Frame(st, _)) =
                pb.rx.recv_timeout(std::time::Duration::from_millis(50))
            {
                if st["playing"] == false {
                    saw_paused = true;
                }
            }
        }
        assert!(saw_paused, "pause must promptly yield playing:false");

        // Following a mob with fallback coordinates jumps immediately even if mob isn't in current world.mobs.
        pb.control(json!({"action": "follow", "id": 999, "x": 30, "y": 40, "z": 2}));
        let mut saw_follow = false;
        let f_deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !saw_follow && std::time::Instant::now() < f_deadline {
            if let Ok(super::Update::Frame(st, _)) =
                pb.rx.recv_timeout(std::time::Duration::from_millis(50))
            {
                if st["follow"] == 999 && st["x"] == 30 && st["y"] == 40 && st["z"] == 2 {
                    saw_follow = true;
                }
            }
        }
        assert!(saw_follow, "follow with fallback coords must jump camera immediately");
    });
}

#[test]
fn lazy_z_scoped_hydration_evicts_cold_z_levels_and_bounds_decoded_lru() {
    let mut hdr = header();
    hdr.round_id = "r-lazy-z-bounded".into();
    hdr.max_x = 128;
    hdr.max_y = 128;
    hdr.max_z = 6;
    hdr.z_levels = (1..=6)
        .map(|z| ReplayZLevelMeta {
            z,
            name: if z == 2 {
                "MetaStation".into()
            } else {
                format!("Z{z}")
            },
            traits: if z == 2 {
                vec!["Station".into()]
            } else {
                vec![]
            },
            is_station: z == 2,
            recorded: Some(true),
            areas: vec![],
        })
        .collect();

    // Build 6 Z-levels spread across late `has_base` segments (segments 1..=6),
    // plus a `from_base: true` keyframe (segment 7) patching Z=5 while camera is on Z=2!
    let mut bodies = vec![json!({
        "keyframe": true,
        "world_time_start": 0.0,
        "ticks": [{
            "tick": 0,
            "wt": 0.0,
            "chunks": [],
            "mobs": []
        }]
    })];
    for z in 1..=6i32 {
        let base_id = (z as u64) * 10_000;
        let mut rows = Vec::new();
        for dx in 0..4 {
            rows.push(json!([
                base_id + dx as u64,
                20 + dx,
                20,
                0,
                "floor",
                {"i": "icons/turf/floors.dmi", "s": "floor", "p": -6}
            ]));
        }
        // Include a rank-2 mob on Z=5 so we also verify `from_base` preserves base mobs while
        // backfill strips them.
        rows.push(json!([
            base_id + 999,
            21,
            20,
            2,
            "Future Mob",
            {"i": "icons/mob/human.dmi", "s": "body", "p": -4}
        ]));
        bodies.push(json!({
            "keyframe": false,
            "world_time_start": z as f64,
            "ticks": [{
                "tick": z as u32,
                "wt": z as f64,
                "chunks": [{"z": z, "cx": 1, "cy": 1, "base": true, "rows": rows}]
            }]
        }));
    }
    bodies.push(json!({
        "keyframe": true,
        "from_base": true,
        "world_time_start": 10.0,
        "ticks": [{
            "tick": 10,
            "wt": 10.0,
            "chunks": [{
                "z": 5, "cx": 1, "cy": 1,
                "put": [[55555, 22, 20, 1, "crate", {"i": "icons/obj/crates.dmi"}]],
                "del": [50_000]
            }]
        }]
    }));
    let bytes = encode(&hdr, FULL_WORLD, bodies).unwrap();

    with_file(&bytes, |path| {
        let mut p = Player::open(path).unwrap();
        let ev0 = p.seek(0).unwrap();
        let v0 = view(&ev0);
        assert_eq!(v0.cz, Some(2), "initial camera lands on station Z=2");
        assert!(
            v0.atoms.iter().any(|a| a.id == 20_000),
            "Z=2 base floor must be hydrated on open"
        );
        assert!(
            !v0.atoms.iter().any(|a| a.id == 20_999),
            "future mob must be stripped from Z=2 backfill"
        );

        // Background hydrator must ONLY hydrate active Z=2 — Z=1,3,4,5,6 stay unhydrated!
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let hrx = p
            .archive
            .spawn_base_hydrator(std::sync::Arc::clone(&cancel))
            .expect("hydrator should spawn for archive with has_base segments");
        std::thread::sleep(std::time::Duration::from_millis(40));
        while let Ok(batch) = hrx.try_recv() {
            p.ingest_hydrated_base_batch(batch);
        }
        assert_eq!(p.backfill_chunk_count_for_z(2), 1);
        for cold_z in [1, 3, 4, 5, 6] {
            assert_eq!(
                p.backfill_chunk_count_for_z(cold_z),
                0,
                "unvisited Z={cold_z} must NOT be hydrated upfront"
            );
            assert_eq!(
                p.archive.hydrated_segment_count_for_z(cold_z),
                0,
                "archive must not hydrate unvisited Z={cold_z}"
            );
        }

        // Cycle through Z=1, 3, 4, 5, 6 via `control("z")`: each Z hydrates on demand,
        // while cold Z-levels are evicted to keep `backfill_z_count() <= 3`!
        for z in [1, 3, 4, 5, 6] {
            let ev = p
                .control(&json!({"action": "z", "z": z, "x": 20, "y": 20}))
                .unwrap();
            // Also drain any async batch if background hydrator raced to hydrate it.
            let wait = std::time::Instant::now() + std::time::Duration::from_millis(150);
            while p.backfill_chunk_count_for_z(z) == 0 && std::time::Instant::now() < wait {
                if let Ok(batch) = hrx.recv_timeout(std::time::Duration::from_millis(10)) {
                    p.ingest_hydrated_base_batch(batch);
                }
            }
            let v = if p.backfill_chunk_count_for_z(z) > 0 {
                let ev_fresh = p.advance(0.).unwrap();
                if ev_fresh.is_empty() { ev } else { ev_fresh }
            } else {
                ev
            };
            assert!(
                view(&v).atoms.iter().any(|a| a.id == (z as u64) * 10_000),
                "switching to Z={z} must lazily hydrate Z={z}"
            );
            assert!(
                p.backfill_z_count() <= 3,
                "backfill Z-level count must stay bounded <= 3, got {}",
                p.backfill_z_count()
            );
            assert!(p.backfill_compressed_bytes() > 0);
        }

        // Z=2 was evicted while cycling through 1,3,4,5,6; switching BACK to Z=2 re-hydrates it!
        assert_eq!(p.backfill_chunk_count_for_z(2), 0, "cold Z=2 should have been evicted");
        p.control(&json!({"action": "z", "z": 2, "x": 20, "y": 20}))
            .unwrap();
        let wait = std::time::Instant::now() + std::time::Duration::from_millis(200);
        while p.backfill_chunk_count_for_z(2) == 0 && std::time::Instant::now() < wait {
            if let Ok(batch) = hrx.recv_timeout(std::time::Duration::from_millis(10)) {
                p.ingest_hydrated_base_batch(batch);
            }
        }
        assert_eq!(p.backfill_chunk_count_for_z(2), 1, "revisiting Z=2 must re-hydrate it");
        cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        drop(hrx);

        // Seeking to `from_base: true` keyframe (tick 10) while on Z=2 keeps Z=5's patch
        // deferred; switching to Z=5 lazily seeds Z=5 base underneath `put` [55555] & `del` [50000]!
        p.seek(10).unwrap();
        let ev_z5 = p
            .control(&json!({"action": "z", "z": 5, "x": 20, "y": 20}))
            .unwrap();
        let ids_z5: Vec<u64> = view(&ev_z5).atoms.iter().map(|a| a.id).collect();
        assert!(!ids_z5.contains(&50_000), "deleted base atom 50000 must stay deleted on Z=5");
        assert!(ids_z5.contains(&50_001), "surviving base atom 50001 must seed lazily on Z=5");
        assert!(ids_z5.contains(&55_555), "patched atom 55555 must overlay deferred base on Z=5");
        assert!(ids_z5.contains(&50_999), "from_base keyframe preserves base mob on Z=5");
    });

    // Verify `World::decoded_lru` stays bounded <= 32 even with 49 live chunks!
    let mut big_hdr = header();
    big_hdr.max_x = 128;
    big_hdr.max_y = 128;
    big_hdr.max_z = 1;
    let mut chunks = Vec::new();
    let mut id = 1u64;
    for cy in 0..7i32 {
        for cx in 0..7i32 {
            let x = cx * 16 + 8;
            let y = cy * 16 + 8;
            chunks.push(json!({
                "z": 1, "cx": cx, "cy": cy,
                "rows": [[id, x, y, 0, "floor", {"i": "icons/turf/floors.dmi", "s": "floor"}]]
            }));
            id += 1;
        }
    }
    let big_bytes = encode(
        &big_hdr,
        FULL_WORLD,
        [json!({
            "keyframe": true,
            "world_time_start": 0.0,
            "ticks": [{"tick": 0, "wt": 0.0, "chunks": chunks}]
        })],
    )
    .unwrap();
    with_file(&big_bytes, |path| {
        let mut p = Player::open(path).unwrap();
        p.seek(0).unwrap();
        for cy in 0..7i32 {
            for cx in 0..7i32 {
                let ev = p
                    .control(&json!({"action": "camera", "x": cx * 16 + 8, "y": cy * 16 + 8, "z": 1}))
                    .unwrap();
                assert!(!view(&ev).atoms.is_empty());
                assert!(
                    p.decoded_world_chunk_count() <= 32,
                    "decoded world LRU must stay <= 32, got {}",
                    p.decoded_world_chunk_count()
                );
            }
        }
    });
}
