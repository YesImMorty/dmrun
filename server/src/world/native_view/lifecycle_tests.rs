//! Exercise the same per-client sender as the game tick.
use super::*;
use crate::byond_media::{decode_animate, AnimatePacket, ANIMATE};
use crate::natives::{AnimStep, AnimTrack};
use crate::net::{Login, WsOut, WsPayload};
use serde_json::json;
use std::sync::mpsc::{channel, Receiver};

pub(super) fn view(vm: &mut Vm, client: ObjId, rx: &Receiver<WsPayload>) -> Vec<(u16, Vec<u8>)> {
    vm.send_native_view(client);
    rx.try_iter()
        .filter_map(|msg| match msg {
            WsPayload::Native(t, b) => Some((t, b)),
            _ => None,
        })
        .collect()
}
pub(super) fn connect(vm: &mut Vm, key: &str) -> (ObjId, Receiver<WsPayload>) {
    let (tx, rx) = channel();
    let client = vm.connect(
        &Login {
            key: key.into(),
            locale: "en".into(),
            token: String::new(),
            cid: String::new(),
            address: "127.0.0.1".into(),
            view_delta: false,
        },
        WsOut::from_native_channel(tx),
    );
    (client, rx)
}
pub(super) fn create(vm: &mut Vm, path: &str) -> ObjId {
    vm.create(vm.tree.find(path).unwrap().index(), Vec::new(), Value::Null)
        .unwrap()
}
fn wire(vm: &Vm, client: ObjId, id: ObjId) -> u32 {
    vm.clients[&client].native.as_ref().unwrap().wire_id(id).unwrap()
}
// Zero is never handed out, so an object that was not sent maps to nothing a frame carries.
fn on_wire(vm: &Vm, client: ObjId, id: ObjId) -> u32 {
    vm.clients[&client].native.as_ref().unwrap().wire_id(id).unwrap_or(0)
}
fn room() -> (tempfile::TempDir, Vm) {
    room_from(
        r#"
/var/global/obj/indicator/shared_hud = new
/client/authenticate = 0
/world
    maxx = 25
    maxy = 2
    maxz = 1
    view = 2
/turf/icon = 'equipment.dmi'
/obj/token
    icon = 'equipment.dmi'
    icon_state = "body"
/obj/indicator
    screen_loc = "preview:CENTER-1:4,SOUTH:2 to CENTER:4,NORTH-1"
    appearance_flags = 128
/mob/Login()
    ..()
    loc = locate(2,1,1)
"#,
    )
}
pub(super) fn packets(frames: &[(u16, Vec<u8>)]) -> Vec<AnimatePacket> {
    frames
        .iter()
        .filter(|(t, _)| *t == ANIMATE)
        .map(|(_, b)| decode_animate(b).unwrap())
        .collect()
}

#[test]
fn animations_follow_native_bindings_and_resume_at_original_phase() {
    let (_root, mut vm) = room();
    let (client, rx) = connect(&mut vm, "owner");
    let turf = *vm.grid.get(&(2, 1, 1)).unwrap();
    let far = *vm.grid.get(&(25, 1, 1)).unwrap();
    let area = vm.obj(turf).unwrap().loc.unwrap();
    let obj = create(&mut vm, "/obj/token");
    vm.relocate(obj, Some(turf));
    let hud = create(&mut vm, "/obj/indicator");
    vm.set_var(
        &Value::Ref(client),
        "screen",
        Value::list(vec![Value::Ref(hud)]),
    )
    .unwrap();
    let image = create(&mut vm, "/image");
    vm.set_var(&Value::Ref(image), "loc", Value::Ref(turf))
        .unwrap();
    vm.set_var(&Value::Ref(image), "override", Value::Num(1.))
        .unwrap();
    vm.set_var(
        &Value::Ref(client),
        "images",
        Value::list(vec![Value::Ref(image)]),
    )
    .unwrap();
    let start = vm.time;
    let sequence = AnimTrack {
        parallel: false,
        start,
        loops: -1,
        steps: vec![AnimStep {
            time: 16.,
            easing: 1,
            vars: vec![("x", json!(0), json!(32))],
        }],
    };
    for id in [obj, turf, area, hud, image] {
        vm.ext.animations.insert(id, vec![sequence.clone()].into());
    }
    let mut parallel = sequence.clone();
    parallel.start += 2.;
    parallel.steps[0].vars = vec![("a", json!(255), json!(100))];
    vm.ext.animations.get_mut(&hud).unwrap().push(parallel);
    let added = view(&mut vm, client, &rx);
    let initial = packets(&added);
    assert_eq!(initial.len(), 5);
    let (obj_wire, hud_wire) = (wire(&vm, client, obj), wire(&vm, client, hud));
    for (k, id) in [(1, 1), (2, obj_wire), (4, area.0), (2, hud_wire), (13, 0)] {
        let p = initial
            .iter()
            .find(|p| (p.atom_kind, p.atom_id) == (k, id))
            .unwrap();
        assert_eq!(p.steps[0].loops, -1);
    }
    let second = &initial
        .iter()
        .find(|p| p.atom_id == hud_wire && p.atom_kind == 2)
        .unwrap()
        .steps[1];
    assert_eq!((second.flags, second.start_offset_ds), (4, Some(2.)));
    assert!(added
        .iter()
        .any(|(t, b)| *t == 38 && b.windows(8).any(|w| w == b"preview:")));
    assert!(view(&mut vm, client, &rx).is_empty());

    // Force a palette sweep, then change a second appearance. Active
    // animation steps must still refer to their original palette entries.
    let name = |vm: &mut Vm, s| vm.set_var(&Value::Ref(obj), "name", Value::str(s)).unwrap();
    name(&mut vm, "renamed");
    let changed = packets(&view(&mut vm, client, &rx));
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].atom_id, obj_wire);
    name(&mut vm, "changed again");
    assert_eq!(packets(&view(&mut vm, client, &rx)).len(), 1);
    vm.ext.animations.remove(&image);
    vm.ext.animations.get_mut(&hud).unwrap().pop();
    let updated = packets(&view(&mut vm, client, &rx));
    assert!(updated
        .iter()
        .any(|p| p.atom_kind == 13 && p.steps.is_empty()));
    assert!(updated
        .iter()
        .any(|p| p.atom_id == hud_wire && p.steps.len() == 1));
    let mob = vm.client_mob(client).unwrap();
    vm.relocate(mob, Some(far));
    view(&mut vm, client, &rx);
    vm.time += 7.;
    vm.relocate(mob, Some(turf));
    let reentry = packets(&view(&mut vm, client, &rx));
    for (kind, id) in [(2, wire(&vm, client, obj)), (1, 1)] {
        assert!(reentry
            .iter()
            .any(|p| (p.atom_kind, p.atom_id, p.elapsed_ds) == (kind, id, -7.)));
    }
}

#[test]
fn objects_and_mobs_keep_small_wire_ids_however_large_their_object_ids() {
    let (_root, mut vm) = room();
    for _ in 0..5000 {
        create(&mut vm, "/obj/token");
    }
    let (client, rx) = connect(&mut vm, "owner");
    let mob = vm.client_mob(client).unwrap();
    let token = create(&mut vm, "/obj/token");
    let tile = *vm.grid.get(&(3, 1, 1)).unwrap();
    vm.relocate(token, Some(tile));
    let frames = view(&mut vm, client, &rx);
    assert!(mob.0 > 5000 && token.0 > 5000);
    let (_, single) = frames.iter().find(|(kind, _)| *kind == T_SINGLE_ID).unwrap();
    assert_eq!(single[..], wire(&vm, client, mob).to_le_bytes());
    let placed = positioned_ids(&frames);
    let token_wire = wire(&vm, client, token);
    assert!(placed.contains(&token_wire));
    assert!(placed.iter().all(|&id| id < 16), "{placed:?}");
    let native = vm.clients[&client].native.as_ref().unwrap();
    assert_eq!(native.wire_object(token_wire), Some(token));
    assert_eq!(native.wire_object(token.0), None);
}

#[test]
fn a_reused_wire_id_comes_with_a_new_serial() {
    let (_root, mut vm) = room();
    let (client, rx) = connect(&mut vm, "owner");
    let near = *vm.grid.get(&(3, 1, 1)).unwrap();
    let far = *vm.grid.get(&(25, 1, 1)).unwrap();
    let first = create(&mut vm, "/obj/token");
    vm.relocate(first, Some(near));
    view(&mut vm, client, &rx);
    let reused = wire(&vm, client, first);
    vm.relocate(first, Some(far));
    let removal = view(&mut vm, client, &rx);
    assert_eq!(section(&removal, T_OBJ_POSITION, 0), [(reused, 1, vec![])]);
    // Advance past the ABA cooldown using a marker toggled between two visible tiles.
    let marker = create(&mut vm, "/obj/token");
    let alt = *vm.grid.get(&(4, 1, 1)).unwrap();
    for step in 0..=wire_ids::COOLDOWN_VIEWS {
        vm.relocate(marker, Some(if step % 2 == 0 { near } else { alt }));
        view(&mut vm, client, &rx);
    }
    let second = create(&mut vm, "/obj/token");
    vm.relocate(second, Some(near));
    let frames = view(&mut vm, client, &rx);
    assert_eq!(wire(&vm, client, second), reused);
    assert!(section(&frames, T_OBJ_POSITION, 1).iter().any(|r| (r.0, r.1) == (reused, 2)));
}

// DreamSeeker deletes an object named with a serial other than the one it was placed with.
#[test]
fn messages_about_a_movable_carry_its_serial_whichever_way_it_faces() {
    use crate::byond_media::{decode_flick, FlickTarget, FLICK};
    let (_root, mut vm) = room();
    let (client, rx) = connect(&mut vm, "owner");
    let mob = vm.client_mob(client).unwrap();
    let near = *vm.grid.get(&(3, 1, 1)).unwrap();
    let alt = *vm.grid.get(&(4, 1, 1)).unwrap();
    let old = create(&mut vm, "/obj/token");
    vm.relocate(old, Some(near));
    view(&mut vm, client, &rx);
    let reused = wire(&vm, client, old);
    vm.relocate(old, None);
    for step in 0..=wire_ids::COOLDOWN_VIEWS + 1 {
        vm.relocate(mob, Some(if step % 2 == 0 { near } else { alt }));
        view(&mut vm, client, &rx);
    }
    let token = create(&mut vm, "/obj/token");
    vm.relocate(token, Some(near));
    view(&mut vm, client, &rx);
    assert_eq!(wire(&vm, client, token), reused);

    let expected = [(token, 2, reused, 2), (mob, 3, wire(&vm, client, mob), 1)];
    for dir in [2., 4., 8., 1.] {
        for (id, kind, reference, serial) in expected {
            vm.set_var(&Value::Ref(id), "dir", Value::Num(dir)).unwrap();
            vm.ext.animations.insert(id, vec![pulse(vm.time)].into());
            vm.set_var(&Value::Ref(id), "name", Value::str("moving")).unwrap();
            let started = packets(&view(&mut vm, client, &rx));
            assert_eq!(started.iter().map(|p| (p.atom_kind, p.atom_id, p.serial)).collect::<Vec<_>>(), [(kind, reference, serial)]);
            vm.ext.animations.remove(&id);
            vm.set_var(&Value::Ref(id), "name", Value::str("still")).unwrap();
            let cleared = packets(&view(&mut vm, client, &rx));
            assert_eq!(cleared.iter().map(|p| (p.atom_kind, p.atom_id, p.serial, p.steps.len())).collect::<Vec<_>>(), [(kind, reference, serial, 0)]);

            let mut frame = Frame::new(Value::Null, Value::Null);
            vm.call_global_pub(&mut frame, "flick", vec![(None, Value::str("body")), (None, Value::Ref(id))]).unwrap();
            vm.tick();
            let flick = rx.try_iter().find_map(|p| match p {
                WsPayload::Native(FLICK, body) => decode_flick(&body),
                _ => None,
            });
            let FlickTarget::State { atom_kind, atom_id, serial: sent, .. } = flick.unwrap() else { panic!() };
            assert_eq!((atom_kind, atom_id, sent), (if kind == 3 { 0 } else { 2 }, reference, serial));
            let native = vm.clients[&client].native.as_ref().unwrap();
            let (stat_kind, stat_id, stat_serial, _) = native.movable_stat_info(id).unwrap();
            assert_eq!((stat_kind, stat_id, stat_serial), (kind, reference, serial));
        }
    }
}

// DreamDaemon sends no type 240 for what it just removed, and a clear would bring back an empty object.
#[test]
fn an_animated_movable_that_leaves_is_only_removed() {
    let (_root, mut vm) = room();
    let (client, rx) = connect(&mut vm, "owner");
    let near = *vm.grid.get(&(3, 1, 1)).unwrap();
    let far = *vm.grid.get(&(25, 1, 1)).unwrap();
    let token = create(&mut vm, "/obj/token");
    vm.relocate(token, Some(near));
    vm.ext.animations.insert(token, vec![pulse(vm.time)].into());
    assert_eq!(packets(&view(&mut vm, client, &rx)).len(), 1);
    let reference = wire(&vm, client, token);
    vm.relocate(token, Some(far));
    let left = view(&mut vm, client, &rx);
    assert_eq!(section(&left, T_OBJ_POSITION, 0), [(reference, 1, vec![])]);
    assert!(packets(&left).is_empty());
    vm.relocate(token, Some(near));
    assert_eq!(packets(&view(&mut vm, client, &rx)).len(), 1);
}

fn pulse(start: f32) -> AnimTrack {
    AnimTrack {
        parallel: false,
        start,
        loops: -1,
        steps: vec![AnimStep { time: 5., easing: 0, vars: vec![("y", json!(0), json!(8))] }],
    }
}

#[test]
fn a_glide_size_change_alone_reaches_the_client() {
    let (_root, mut vm) = room();
    let (client, rx) = connect(&mut vm, "owner");
    let token = create(&mut vm, "/obj/token");
    vm.relocate(token, Some(*vm.grid.get(&(3, 1, 1)).unwrap()));
    view(&mut vm, client, &rx);
    vm.set_var(&Value::Ref(token), "glide_size", Value::Num(4.)).unwrap();
    let frames = view(&mut vm, client, &rx);
    let glide = [0x10, 0, 0, 0x80, 0x40];
    assert!(frames.iter().any(|(kind, b)| *kind == T_APPEARANCE && b.windows(5).any(|w| w == glide)));
    assert!(frames.iter().any(|(kind, _)| *kind == T_OBJ_POSITION));
}

// DreamDaemon 516.1689 with world.fps = 20: the value set, the type 55 body and what fps reads back.
#[test]
fn client_fps_reaches_the_client_as_whole_milliseconds() {
    let (_root, mut vm) = room_from(r#"
/client/authenticate = 0
/client/proc/frames(v)
    fps = v
/client/proc/lag(v)
    tick_lag = v
/world
    fps = 20
    maxx = 5
    maxy = 5
/mob/Login()
    ..()
    loc = locate(3,3,1)
"#);
    let (client, rx) = connect(&mut vm, "owner");
    let ticks = |vm: &mut Vm| -> Vec<String> {
        view(vm, client, &rx).iter().filter(|f| f.0 == 55).map(|f| f.1.iter().map(|b| format!("{b:02x}")).collect()).collect()
    };
    assert_eq!(ticks(&mut vm), ["3200000032000000"]);
    let read = |vm: &mut Vm, name: &str| vm.get_var(&Value::Ref(client), name).unwrap().as_num().unwrap();
    assert_eq!((read(&mut vm, "fps"), read(&mut vm, "tick_lag")), (0., 0.));

    let null = || Value::Null;
    for (setter, value, body, fps, lag) in [
        ("frames", Value::Num(100.), "320000000a000000", 100., 0.1),
        ("frames", Value::Num(60.), "3200000010000000", 63., 0.16),
        ("frames", Value::Num(30.), "3200000021000000", 30., 0.33),
        ("frames", Value::Num(144.), "3200000006000000", 167., 0.06),
        ("frames", Value::Num(501.), "3200000001000000", 1000., 0.01),
        ("frames", Value::Num(1001.), "3200000032000000", 0., 0.),
        ("frames", Value::Num(7.), "320000008e000000", 7., 1.42),
        ("frames", Value::Num(0.5), "32000000d0070000", 1., 20.),
        ("frames", Value::Num(-5.), "3200000032000000", 0., 0.),
        ("frames", Value::Num(59.9), "3200000010000000", 63., 0.16),
        ("frames", Value::str("abc"), "3200000032000000", 0., 0.),
        ("lag", Value::Num(0.25), "3200000019000000", 40., 0.25),
        ("lag", null(), "3200000032000000", 0., 0.),
        ("lag", Value::Num(0.29), "320000001d000000", 34., 0.29),
        ("lag", Value::Num(0.259), "3200000019000000", 40., 0.25),
        ("lag", Value::Num(0.001), "3200000032000000", 0., 0.),
        ("lag", Value::Num(1000.), "32000000a0860100", 0., 1000.),
        ("frames", Value::Num(0.0000001), "3200000032000000", 0., 0.),
        ("frames", Value::Num(100.), "320000000a000000", 100., 0.1),
    ] {
        vm.call_proc(Value::Ref(client), setter, vec![(None, value.clone())], Value::Null).unwrap();
        assert_eq!(ticks(&mut vm), [body], "{setter} {value:?}");
        assert_eq!((read(&mut vm, "fps"), read(&mut vm, "tick_lag")), (fps, lag), "{setter} {value:?}");
        assert!(ticks(&mut vm).is_empty());
    }

    let world = vm.world;
    let world_fps = |vm: &mut Vm, fps: f32| {
        vm.set_var(&Value::Ref(world), "fps", Value::Num(fps)).unwrap();
        ticks(vm)
    };
    assert_eq!(world_fps(&mut vm, 10.), ["640000000a000000"]);
    vm.set_var(&Value::Ref(client), "fps", Value::Num(0.)).unwrap();
    assert_eq!(world_fps(&mut vm, 60.), ["1000000010000000"]);
}

#[test]
fn a_frame_rate_declared_on_the_client_type_applies_from_the_first_view() {
    for (declared, body, fps) in [("fps = 60", [50, 0, 0, 0, 16, 0, 0, 0], 63.), ("tick_lag = 0.255", [50, 0, 0, 0, 25, 0, 0, 0], 40.)] {
        let (_root, mut vm) = room_from(&format!("/client/authenticate = 0\n/client/{declared}\n/world/fps = 20\n/world/maxx = 3\n/world/maxy = 3\n"));
        let (client, rx) = connect(&mut vm, "owner");
        let sent = view(&mut vm, client, &rx);
        assert_eq!(sent.iter().filter(|f| f.0 == 55).map(|f| f.1.clone()).collect::<Vec<_>>(), [body]);
        assert_eq!(vm.get_var(&Value::Ref(client), "fps").unwrap().as_num(), Some(fps));
    }
}

#[test]
fn visual_graph_keeps_atom_identity_and_private_image_membership() {
    let (_root, mut vm) = room();
    let (client, rx) = connect(&mut vm, "owner");
    let (peer, other) = connect(&mut vm, "peer");
    let turf = *vm.grid.get(&(2, 1, 1)).unwrap();
    let remote = *vm.grid.get(&(25, 1, 1)).unwrap();
    let child = create(&mut vm, "/obj/token");
    let image = create(&mut vm, "/image");
    vm.set_var(&Value::Ref(image), "loc", Value::Ref(turf))
        .unwrap();
    vm.set_var(
        &Value::Ref(client),
        "images",
        Value::list(vec![Value::Ref(image)]),
    )
    .unwrap();
    vm.set_var(
        &Value::Ref(image),
        "vis_contents",
        Value::list(vec![Value::Ref(remote)]),
    )
    .unwrap();
    vm.set_var(
        &Value::Ref(turf),
        "vis_contents",
        Value::list(vec![Value::Ref(child)]),
    )
    .unwrap();
    vm.set_var(
        &Value::Ref(child),
        "vis_contents",
        Value::list(vec![Value::Ref(turf)]),
    )
    .unwrap();
    vm.set_var(&Value::Ref(child), "vis_flags", Value::Num(3.))
        .unwrap();
    assert!(!visual::serialize(&mut vm, turf).unwrap().contains("\"o\""));
    let added = view(&mut vm, client, &rx);
    let own = added.iter().find(|(t, _)| *t == 51).unwrap();
    assert_eq!(&own.1[8..], &[7, 1, 0, 0, 0, 1, 0, 1, 24, 0, 0, 0]);
    let entry = turf_visuals(&added).into_iter().find(|(pos, _)| *pos == [1, 0, 0]).unwrap();
    assert_eq!(entry.1, [(2, wire(&vm, client, child))]);
    assert!(section(&added, 8, 8).iter().any(|r| r.2 == [1, 0, 1, 1, 0, 0, 0]));
    assert!(!view(&mut vm, peer, &other).iter().any(|(t, _)| *t == 51));
    assert!(view(&mut vm, client, &rx).is_empty());
    vm.set_var(&Value::Ref(image), "loc", Value::Null).unwrap();
    vm.set_var(&Value::Ref(turf), "vis_contents", Value::list(vec![]))
        .unwrap();
    let removed = view(&mut vm, client, &rx);
    assert!(removed
        .iter()
        .any(|(t, b)| *t == 53 && b[8..13] == [0, 255, 255, 0, 0]));
    assert!(removed.contains(&(216, vec![1, 0, 1, 1, 0, 0, 0, 0, 0, 255, 255, 0, 0, 0, 0])));
}

#[test]
fn an_unchanged_screen_is_not_gone_over_again_and_every_change_still_arrives() {
    let (_root, mut vm) = room();
    let (client, rx) = connect(&mut vm, "owner");
    let huds: Vec<ObjId> = (0..3).map(|_| create(&mut vm, "/obj/indicator")).collect();
    let show = |vm: &mut Vm, ids: &[ObjId]| {
        let list = Value::list(ids.iter().copied().map(Value::Ref).collect());
        vm.set_var(&Value::Ref(client), "screen", list).unwrap();
    };
    let settled = |vm: &Vm| vm.clients[&client].native.as_ref().unwrap().screen_cache.settled;
    show(&mut vm, &huds[..2]);
    assert!(!view(&mut vm, client, &rx).is_empty());
    for _ in 0..3 { assert!(view(&mut vm, client, &rx).is_empty()); }
    assert!(settled(&vm));

    vm.set_var(&Value::Ref(huds[1]), "name", Value::str("renamed")).unwrap();
    assert!(view(&mut vm, client, &rx).iter().any(|(t, b)| *t == 38 && b.windows(7).any(|w| w == b"renamed")));
    vm.set_var(&Value::Ref(huds[0]), "screen_loc", Value::str("3,1")).unwrap();
    assert!(!view(&mut vm, client, &rx).is_empty());

    let Some(Value::List(list)) = vm.obj(client).and_then(|c| c.vars.get_sym(sym::SCREEN)).cloned() else { panic!() };
    list.borrow_mut().items.push(Value::Ref(huds[2]));
    assert!(view(&mut vm, client, &rx).iter().any(|(t, _)| *t == 118));
    list.borrow_mut().items.swap(0, 2);
    assert!(view(&mut vm, client, &rx).iter().any(|(t, _)| *t == 118));
    for _ in 0..3 { assert!(view(&mut vm, client, &rx).is_empty()); }
    assert!(settled(&vm));

    // An item that also lies on a tile in view is changed and taken from there.
    let turf = *vm.grid.get(&(2, 1, 1)).unwrap();
    vm.relocate(huds[2], Some(turf));
    view(&mut vm, client, &rx);
    vm.relocate(huds[2], None);
    view(&mut vm, client, &rx);
    assert!(view(&mut vm, client, &rx).is_empty());
    vm.delete(huds[1]);
    assert!(view(&mut vm, client, &rx).iter().any(|(t, _)| *t == 118));
    show(&mut vm, &[]);
    assert!(view(&mut vm, client, &rx).iter().any(|(t, _)| *t == 118));
}

#[test]
fn private_screen_replays_after_reconnect() {
    let (_root, mut vm) = room();
    let shared = vm.intern("shared_hud");
    let hud = vm
        .get_global_sym(shared)
        .unwrap()
        .unwrap()
        .as_ref()
        .unwrap();
    vm.set_var(&Value::Ref(hud), "screen_loc", Value::Null)
        .unwrap();
    let (first, rx) = connect(&mut vm, "owner");
    vm.set_var(
        &Value::Ref(first),
        "screen",
        Value::list(vec![Value::Ref(hud)]),
    )
    .unwrap();
    assert!(view(&mut vm, first, &rx).iter().any(|(t, _)| *t == 118));
    vm.disconnect(first);
    let (again, rx) = connect(&mut vm, "owner");
    vm.set_var(
        &Value::Ref(again),
        "screen",
        Value::list(vec![Value::Ref(hud)]),
    )
    .unwrap();
    let replay = view(&mut vm, again, &rx);
    assert!(replay
        .iter()
        .any(|(t, b)| *t == 118 && b[4..8] == wire(&vm, again, hud).to_le_bytes()));
}

#[test]
fn shared_particle_datum_reaches_map_and_secondary_hud_owners() {
    let (_root, mut vm) = room();
    let (client, rx) = connect(&mut vm, "owner");
    let tile = *vm.grid.get(&(2, 1, 1)).unwrap();
    let token = create(&mut vm, "/obj/token");
    vm.relocate(token, Some(tile));
    let indicator = create(&mut vm, "/obj/indicator");
    vm.set_var(
        &Value::Ref(client),
        "screen",
        Value::list(vec![Value::Ref(indicator)]),
    )
    .unwrap();
    let set = create(&mut vm, "/particles");
    let gradient = Value::list(vec![Value::str("#ff0000"), Value::str("#0000ff")]);
    vm.set_var(&Value::Ref(set), "gradient", gradient).unwrap();
    for owner in [token, indicator] {
        vm.set_var(&Value::Ref(owner), "particles", Value::Ref(set))
            .unwrap();
    }
    fn definitions(frames: Vec<(u16, Vec<u8>)>) -> std::collections::BTreeMap<u32, Vec<u8>> {
        section(&frames, T_OBJ_POSITION, 9).into_iter().map(|(id, _, definition)| (id, definition)).collect()
    }
    let initial = definitions(view(&mut vm, client, &rx));
    let first = &initial[&wire(&vm, client, token)];
    assert_eq!(first, &initial[&wire(&vm, client, indicator)]);
    assert_eq!(first[..4], set.0.to_le_bytes());
    let n = usize::from(u16::from_le_bytes(first[4..6].try_into().unwrap()));
    assert_eq!(
        &first[6 + n - 20..6 + n],
        &[2, 0, 0, 0, 0, 0, 255, 0, 0, 255, 0, 0, 128, 63, 0, 0, 255, 255, 0, 0]
    );
    assert!(definitions(view(&mut vm, client, &rx)).is_empty());
    vm.set_var(&Value::Ref(set), "spawning", Value::Num(3.25))
        .unwrap();
    let changes = definitions(view(&mut vm, client, &rx));
    assert_eq!(changes.len(), 2);
    for body in changes.values() {
        assert_eq!(body[12..16], 3.25f32.to_le_bytes());
    }
    vm.set_var(&Value::Ref(token), "particles", Value::Null)
        .unwrap();
    let detached = definitions(view(&mut vm, client, &rx));
    assert_eq!(detached.len(), 1);
    assert_eq!(detached[&wire(&vm, client, token)], 0xffffu32.to_le_bytes());
}

#[test]
fn unchanged_atoms_keep_their_appearance_until_any_input_changes() {
    let root = tempfile::tempdir().unwrap();
    let dme = root.path().join("room.dme");
    std::fs::write(root.path().join("equipment.dmi"), include_bytes!("../../../../tests/native/equipment.dmi")).unwrap();
    std::fs::write(&dme, r#"
/world
    maxx = 3
    maxy = 3
    maxz = 1
/turf/icon = 'equipment.dmi'
/world/New()
    ..()
    new /obj/step(locate(1,1,1))
/obj
    icon = 'equipment.dmi'
/obj/step
    var/obj/held
    var/image/badge
    var/list/kept
    New()
        ..()
        held = new
        badge = image('equipment.dmi', "body")
        kept = overlays
        overlays += badge
    proc/change(n)
        switch(n)
            if(1) icon_state = "body"
            if(2) kept += image('equipment.dmi', "other")
            if(3) vis_contents += held
            if(4) held.icon_state = "deep"
            if(5) held.overlays += badge
            if(6) color = list(0,1,0, 1,0,0, 0,0,1)
            if(7) color[1] = 0.5
            if(8) transform = matrix(2, 0, 0, 0, 2, 0)
            if(9) filters += filter(type="blur", size=2)
            if(10) filters[1].size = 4
            if(11)
                var/area/a = loc.loc
                a.overlays += badge
            if(12) invisibility = 101
"#).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, root.path().into(), Default::default());
    vm.boot(&[]).unwrap();
    let turf = *vm.grid.get(&(1, 1, 1)).unwrap();
    let step = vm.obj(turf).unwrap().contents.iter().next().unwrap();
    let held = vm.obj(step).unwrap().vars.get(&vm.syms, "held").and_then(Value::as_ref).unwrap();
    let looks = |vm: &mut Vm| [step, held, turf].map(|id| look(vm, id));
    let mut previous = looks(&mut vm);
    for n in 1..=12 {
        for (again, before) in looks(&mut vm).iter().zip(&previous) {
            assert!(Rc::ptr_eq(again, before), "serialized again before change {n}");
        }
        vm.call_proc(Value::Ref(step), "change", vec![(None, Value::Num(n as f32))], Value::Null).unwrap();
        let next = looks(&mut vm);
        // Visual children and areas reach DreamSeeker on their own.
        assert_eq!(next == previous, matches!(n, 3 | 11), "change {n}");
        previous = next;
    }
}

#[test]
fn a_pose_change_reaches_the_mirror_and_keeps_the_browser_pose_chain() {
    let (_root, mut vm) = room();
    let place = *vm.grid.get(&(2, 1, 1)).unwrap();
    let token = create(&mut vm, "/obj/token");
    vm.relocate(token, Some(place));
    let chained = |vm: &Vm| vm.obj(token).unwrap().vars.pose_chain_intact();
    vm.obj_mut(token).unwrap().vars.set_pose_chain();
    for (name, value, chain) in [("dir", 4.0, true), ("step_x", 5.0, true), ("alpha", 90.0, false)] {
        look(&mut vm, token);
        assert!(with_mirror(&mut vm, |mirror, _| mirror.is_fresh(token)));
        vm.set_var(&Value::Ref(token), name, Value::Num(value)).unwrap();
        assert!(!with_mirror(&mut vm, |mirror, _| mirror.is_fresh(token)), "{name} went unnoticed");
        assert_eq!(chained(&vm), chain, "{name}");
    }
}

/// The look of `id` as the shared mirror has it in the next pass.
fn look(vm: &mut Vm, id: ObjId) -> Rc<str> {
    with_mirror(vm, |mirror, vm| mirror.record(vm, id).unwrap().shared_json())
}

fn with_mirror<T>(vm: &mut Vm, ask: impl FnOnce(&mut Mirror, &mut Vm) -> T) -> T {
    let mut mirror = std::mem::take(&mut vm.caches.native_mirror);
    mirror.open(vm);
    let answer = ask(&mut mirror, vm);
    mirror.close();
    vm.caches.native_mirror = mirror;
    answer
}

#[test]
fn the_mirror_forgets_idle_and_deleted_atoms_and_ends_with_the_last_client() {
    let (_root, mut vm) = room();
    let place = *vm.grid.get(&(2, 1, 1)).unwrap();
    let [kept, doomed] = [0; 2].map(|_| create(&mut vm, "/obj/token"));
    for id in [kept, doomed] {
        vm.relocate(id, Some(place));
        look(&mut vm, id);
    }
    vm.delete(doomed).unwrap();
    assert!(with_mirror(&mut vm, |mirror, vm| mirror.record(vm, doomed).is_none()));
    assert!(Rc::ptr_eq(&look(&mut vm, kept), &look(&mut vm, kept)));
    vm.tick_count += 5000;
    assert_eq!(with_mirror(&mut vm, |mirror, _| mirror.len()), 0, "nobody has looked at it for minutes");

    let ((c1, rx1), (c2, _rx2)) = (connect(&mut vm, "native1"), connect(&mut vm, "native2"));
    view(&mut vm, c1, &rx1);
    assert!(vm.caches.native_mirror.len() > 0);
    vm.detach_client(c1);
    assert!(vm.caches.native_mirror.len() > 0, "another DreamSeeker is still there");
    vm.detach_client(c2);
    assert_eq!(vm.caches.native_mirror.len(), 0);
}

#[test]
fn turf_membership_matches_the_stock_516_1689_bridge_capture() {
    // Same hello-room attach/detach records read by bridge::view's
    // stock_visual_contents_attach_and_detach_from_turf test.
    let empty = visual::Membership::default();
    let entries: visual::Membership = [(visual::Owner::Turf([7, 8, 0]), (0, smallvec::smallvec![(2, 0)]))].into_iter().collect();
    let sent = |old, new| {
        let stream = || streams::Stream::new(T_OBJ_POSITION, None);
        let (mut turfs, mut frames) = (visual::TurfVisuals::default(), Vec::new());
        visual::update(old, new, |_| true, &mut stream(), &mut stream(), &mut turfs);
        turfs.finish(&mut frames);
        frames
    };
    assert_eq!(
        [sent(&empty, &entries), sent(&entries, &entries), sent(&entries, &empty)].concat(),
        [
            (
                216,
                vec![1, 0, 1, 7, 0, 8, 0, 0, 0, 0, 0, 0, 0, 1, 0, 2, 0, 0, 0, 0]
            ),
            (216, vec![1, 0, 1, 7, 0, 8, 0, 0, 0, 255, 255, 0, 0, 0, 0]),
        ]
    );
    // DreamDaemon 516.1689, three turfs changed in one tick.
    let three: visual::Membership = [(18, 0x335, 0x640), (19, 0x334, 0x641), (20, 0x333, 0x642)]
        .into_iter()
        .map(|(x, a, b)| (visual::Owner::Turf([x, 19, 0]), (0, smallvec::smallvec![(2, a), (2, b)])))
        .collect();
    let stock = "0300011200130000000000000002000235030000024006000001130013000000000000000200023403000002410600000114\
                 001300000000000000020002330300000242060000";
    assert_eq!(sent(&empty, &three), [(216, streams::tests::bytes(stock))]);
}

#[test]
fn generated_flick_is_announced_in_each_recipients_slot_space() {
    use crate::byond_media::{decode_flick, encode_flick, FlickTarget};
    use crate::byond_native::browser_resource::{Catalog, Event};
    use std::sync::{Arc, Mutex};

    let dir = tempfile::tempdir().unwrap();
    let bytes = include_bytes!("../../../../tests/native/equipment.dmi");
    let md5 = crate::natives::hash("md5", bytes).unwrap();
    let path = format!("data/dmrun-rsc/icon-{md5}.dmi");
    std::fs::create_dir_all(dir.path().join("data/dmrun-rsc")).unwrap();
    std::fs::write(dir.path().join(&path), bytes).unwrap();
    for first in [7, 21] {
        let (tx, rx) = channel();
        let out = WsOut::with_native_catalog(tx, Arc::new(Mutex::new(Catalog::new(first))));
        for _ in 0..2 {
            let slot = native_flick_icon_slot(None, &out, dir.path(), &path).unwrap();
            out.send_native(
                crate::byond_media::FLICK,
                encode_flick(&FlickTarget::Icon {
                    icon_slot: slot,
                    atom_kind: 2,
                    atom_id: 50,
                    serial: 2,
                }),
            );
        }
        let WsPayload::BrowserResource(Event::Announced(frames)) = rx.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(frames.len(), 1);
        assert_eq!((frames[0].0, frames[0].1[4]), (14, 3));
        for _ in 0..2 {
            let WsPayload::Native(crate::byond_media::FLICK, body) = rx.try_recv().unwrap() else {
                panic!()
            };
            assert_eq!(
                decode_flick(&body),
                Some(FlickTarget::Icon {
                    icon_slot: first,
                    atom_kind: 2,
                    atom_id: 50,
                    serial: 2
                })
            );
        }
        assert!(rx.try_recv().is_err());
        assert!(native_flick_icon_slot(None, &out, dir.path(), "runtime.wav").is_none());
    }
}

#[test]
fn crowded_tiles_and_large_layer_lists_survive_a_single_view() {
    let (_root, mut vm) = room();
    let (client, rx) = connect(&mut vm, "owner");
    let turf = *vm.grid.get(&(2, 1, 1)).unwrap();
    let ty = vm.find_type("/obj/token").unwrap();
    let mut objects = Vec::new();
    for _ in 0..4097 {
        let id = vm.instantiate(ty).unwrap();
        vm.relocate(id, Some(turf));
        objects.push(id);
    }
    let layer = create(&mut vm, "/image");
    vm.set_var(
        &Value::Ref(layer),
        "icon",
        Value::Resource("equipment.dmi".into()),
    )
    .unwrap();
    let count = 16_385u16;
    vm.set_var(
        &Value::Ref(objects[0]),
        "overlays",
        Value::list(vec![Value::Ref(layer); count.into()]),
    )
    .unwrap();
    let frames = view(&mut vm, client, &rx);
    assert!(objects
        .iter()
        .all(|&id| vm.view_contains(client, id)));
    assert!(section(&frames, T_OBJ_POSITION, 1).len() >= objects.len());
    let b = &frames
        .iter()
        .find(|(kind, b)| *kind == T_APPEARANCE && b.len() > usize::from(count) * 4)
        .unwrap()
        .1;
    // The table is followed by zero underlays, layer, empty screen_loc and
    // extension mask. Verify every repeated palette ID and its definition.
    let table = b.windows(2).position(|w| w == count.to_le_bytes()).unwrap() + 2;
    let child = &b[table..table + 4];
    assert!(b[table..table + usize::from(count) * 4]
        .chunks_exact(4)
        .all(|id| id == child));
    assert!(frames
        .iter()
        .any(|(kind, b)| *kind == T_APPEARANCE && &b[..4] == child));
}

/// The parts of a type 38 body the layer and cursor tests look at.
struct Drawn {
    name: String,
    icon_state: String,
    flags: u8,
    drop_zone: bool,
    pointers: [(u8, u32); 3],
    layers: [Vec<u32>; 2],
    layer: f32,
}

fn drawn(frames: &[(u16, Vec<u8>)]) -> std::collections::BTreeMap<u32, Drawn> {
    fn take<'a>(b: &mut &'a [u8], n: usize) -> &'a [u8] {
        let (head, tail) = b.split_at(n);
        *b = tail;
        head
    }
    fn text(b: &mut &[u8]) -> String {
        let end = b.iter().position(|&c| c == 0).unwrap();
        let text = String::from_utf8_lossy(take(b, end)).into_owned();
        take(b, 1);
        text
    }
    let word = |b: &mut &[u8]| usize::from(u16::from_le_bytes(take(b, 2).try_into().unwrap()));
    let long = |b: &mut &[u8]| u32::from_le_bytes(take(b, 4).try_into().unwrap());
    frames.iter().filter(|f| f.0 == T_APPEARANCE).map(|(_, body)| {
        let b = &mut &body[..];
        let id = long(b);
        let name = text(b);
        take(b, 5);
        let icon_state = text(b);
        take(b, 1 + usize::from(!name.is_empty()));
        text(b);
        let flags = take(b, 10)[9];
        let drop_zone = take(b, 3)[0] & 1 != 0;
        let pointers = std::array::from_fn(|_| match take(b, 1)[0] {
            2 => (2, long(b)),
            shape => (shape, 0),
        });
        take(b, 4);
        let verbs = word(b);
        take(b, 2 * verbs);
        let layers = std::array::from_fn(|_| (0..word(b)).map(|_| long(b)).collect());
        let layer = f32::from_le_bytes(take(b, 4).try_into().unwrap());
        (id, Drawn { name, icon_state, flags, drop_zone, pointers, layers, layer })
    }).collect()
}

#[test]
fn overlays_go_out_sorted_by_layer_however_they_were_added() {
    // DD 516.1689: ascending at every depth, ties keep their order, planes do not count, negative layers become -1.
    let (_root, mut vm) = room_from(r#"
/client/authenticate = 0
/world
    maxx = 5
    maxy = 5
    view = 2
/turf/icon = 'equipment.dmi'
/obj/icon = 'equipment.dmi'
/proc/lay(l, s, p = 0)
    var/image/I = image('equipment.dmi', null, s, l)
    I.plane = p
    return I
/obj/worn/New()
    ..()
    for(var/l in list(-14, -19, -1, -23, 4, -16, 3.5))
        overlays += lay(l, "[l]")
    overlays += lay(-19, "again")
    underlays += lay(-14, "over")
    underlays += lay(-19, "under")
/obj/nested/New()
    ..()
    var/image/I = lay(-7, "outer")
    I.overlays += lay(-2, "in2")
    I.overlays += lay(-9, "in9")
    I.overlays += lay(4, "in4")
    overlays += I
    overlays += lay(-8, "first")
/obj/planes/New()
    ..()
    overlays = list(lay(-2, "a", 5), lay(-3, "b", -5), lay(-0.5, "c"), lay(-0.2, "d"), lay(6, "e", -3), lay(5, "f", 9), lay(0, "g"))
/obj/sunk/layer = -5
/world/New()
    ..()
    for(var/T in list(/obj/worn, /obj/nested, /obj/planes, /obj/sunk))
        new T(locate(2, 2, 1))
/mob/Login()
    ..()
    loc = locate(2, 2, 1)
"#);
    let (client, rx) = connect(&mut vm, "owner");
    let seen = drawn(&view(&mut vm, client, &rx));
    let states = |ids: &[u32]| ids.iter().map(|id| seen[id].icon_state.as_str()).collect::<Vec<_>>().join(" ");
    let named = |name: &str| seen.values().find(|a| a.name == name).unwrap();
    let worn = named("worn");
    assert_eq!(states(&worn.layers[0]), "-23 -19 again -16 -14 -1 3.5 4");
    assert_eq!(states(&worn.layers[1]), "under over");
    assert_eq!(worn.layers[0].iter().map(|id| seen[id].layer).collect::<Vec<_>>(), [-1., -1., -1., -1., -1., -1., 3.5, 4.]);
    let nested = named("nested");
    assert_eq!(states(&nested.layers[0]), "first outer");
    assert_eq!(states(&seen[&nested.layers[0][1]].layers[0]), "in9 in2 in4");
    assert_eq!(states(&named("planes").layers[0]), "b a c d g f e");
    assert_eq!(named("sunk").layer, -1.);
}

#[test]
fn mouse_cursors_of_an_atom_reach_the_client() {
    // DD 516.1689 rooms lay and lay2, pointers in the order over, drag, drop.
    let (_root, mut vm) = room_from(r#"
/client/authenticate = 0
/world
    maxx = 5
    maxy = 5
    view = 2
/turf/icon = 'equipment.dmi'
/obj/icon = 'equipment.dmi'
/obj/none
/obj/drag/mouse_drag_pointer = MOUSE_ACTIVE_POINTER
/obj/hand/mouse_over_pointer = MOUSE_HAND_POINTER
/obj/drop/mouse_drop_pointer = MOUSE_DROP_POINTER
/obj/nodrop/mouse_drop_pointer = MOUSE_INACTIVE_POINTER
/obj/zone/mouse_drop_zone = 1
/obj/file/mouse_drag_pointer = 'equipment.dmi'
/obj/state/mouse_drag_pointer = "body"
/world/New()
    ..()
    for(var/T in typesof(/obj) - list(/obj, /obj/none))
        new T(locate(2, 2, 1))
/mob/Login()
    ..()
    loc = locate(2, 2, 1)
"#);
    let none = create(&mut vm, "/obj/none");
    vm.relocate(none, Some(*vm.grid.get(&(2, 2, 1)).unwrap()));
    let (client, rx) = connect(&mut vm, "owner");
    let seen = drawn(&view(&mut vm, client, &rx));
    let named = |name: &str| seen.values().find(|a| a.name == name).unwrap();
    for (name, shapes) in [
        ("none", [0, 0, 1]), ("drag", [0, 1, 1]), ("hand", [7, 0, 1]), ("drop", [0, 0, 4]), ("nodrop", [0, 0, 0]),
        ("zone", [0, 0, 1]), ("file", [0, 2, 1]), ("state", [0, 2, 1]),
    ] {
        assert_eq!(named(name).pointers.map(|p| p.0), shapes, "{name}");
        assert_eq!(named(name).drop_zone, name == "zone", "{name}");
    }
    for (name, state, flags) in [("file", "", 4), ("state", "body", 0)] {
        let picture = &seen[&named(name).pointers[1].1];
        assert_eq!((picture.icon_state.as_str(), picture.flags, picture.layer, picture.pointers), (state, flags, -1., [(0, 0); 3]), "{name}");
    }

    vm.set_var(&Value::Ref(none), "mouse_drag_pointer", Value::Num(1.)).unwrap();
    let changed = drawn(&view(&mut vm, client, &rx));
    assert_eq!(changed.values().map(|a| a.pointers.map(|p| p.0)).collect::<Vec<_>>(), [[0, 1, 1]]);
}

#[test]
fn the_pointer_of_a_client_reaches_dreamseeker() {
    // DD 516.1689 room ptr: the client's own appearance (38) carries the pointer, 56 binds it.
    let (_root, mut vm) = room();
    let (client, rx) = connect(&mut vm, "owner");
    let mob = vm.client_mob(client).unwrap();
    let bound = |frames: &[(u16, Vec<u8>)]| frames.iter().filter(|f| f.0 == 56)
        .map(|f| u32::from_le_bytes(f.1[..4].try_into().unwrap())).collect::<Vec<_>>();
    let set = |vm: &mut Vm, value| {
        vm.set_var(&Value::Ref(client), "mouse_pointer_icon", value).unwrap();
        view(vm, client, &rx)
    };
    let shape = |frames: &[(u16, Vec<u8>)]| {
        let [id] = bound(frames)[..] else { panic!("one binding") };
        drawn(frames)[&id].pointers[0].0
    };
    assert_eq!(shape(&set(&mut vm, Value::Null)), 0);

    let picture = Value::Resource("equipment.dmi".into());
    let datum = vm.native_icon(&[picture.clone()]).unwrap();
    for value in [picture, datum] {
        let frames = set(&mut vm, value.clone());
        let seen = drawn(&frames);
        let aimed = bound(&frames)[0];
        assert_eq!((seen[&aimed].name.as_str(), seen[&aimed].pointers.map(|p| p.0)), ("client", [2, 0, 1]));
        let shown = &seen[&seen[&aimed].pointers[0].1];
        assert_eq!((shown.icon_state.as_str(), shown.flags, shown.layer, shown.pointers), ("", 4, -1., [(0, 0); 3]));

        assert!(set(&mut vm, value).is_empty());
        let dir = vm.get_var(&Value::Ref(mob), "dir").unwrap().as_num().unwrap();
        vm.set_var(&Value::Ref(mob), "dir", Value::Num(if dir == 4. { 8. } else { 4. })).unwrap();
        let turned = view(&mut vm, client, &rx);
        assert!(!turned.is_empty() && bound(&turned).is_empty());
        assert_eq!(shape(&set(&mut vm, Value::Null)), 0);
    }
    assert_eq!(shape(&set(&mut vm, Value::Num(5.))), 5);
}

#[test]
fn icons_inside_text_reach_dreamseeker_as_resources() {
    // DD 516.1689 sends <IMG CLASS=icon SRC=[0xc000000] ICONSTATE='body'>, the low bits are the resource slot.
    use crate::icons::{INLINE_ICON_HEAD, INLINE_ICON_TAIL};
    let (root, mut vm) = room();
    let path = "data/dmrun-rsc/icon-0123456789abcdef0123456789abcdef.png";
    std::fs::create_dir_all(root.path().join("data/dmrun-rsc")).unwrap();
    std::fs::write(root.path().join(path), lodepng::encode32(&[lodepng::RGBA::new(1, 2, 3, 255)], 1, 1).unwrap()).unwrap();
    let tag = format!("{INLINE_ICON_HEAD}{path}{INLINE_ICON_TAIL}");
    let (client, rx) = connect(&mut vm, "owner");
    let mob = vm.get_var(&Value::Ref(client), "mob").unwrap();
    vm.set_var(&mob, "maptext", Value::str(&format!("a {tag} b {tag} c"))).unwrap();
    view(&mut vm, client, &rx);
    vm.set_var(&mob, "maptext", Value::str(&format!("d {tag} e {tag} f"))).unwrap();
    vm.send_native_view(client);
    let text = Value::str(&format!("{tag} <b>g</b>"));
    vm.run_task(move |vm| vm.call_proc(Value::Ref(client), "MeasureText", vec![(None, text)], Value::Null));
    let sent: Vec<_> = rx.try_iter().collect();
    let slot = native_flick_icon_slot(None, &vm.clients[&client].out, root.path(), path).unwrap();
    let icon = format!("<IMG CLASS=icon SRC=[{:#x}]>", 0x0c00_0000 | slot);
    let in_view = format!("d {icon} e {icon} f\0");
    assert!(sent.iter().any(|m| matches!(m, WsPayload::Native(T_APPEARANCE, b) if b.windows(in_view.len()).any(|w| w == in_view.as_bytes()))));
    assert!(sent.iter().any(|m| matches!(m, WsPayload::Json(text) if text.contains(&format!("{icon} <b>g</b>")))));

    assert_eq!(native_inline_icons("<b>plain</b>", |_| None), "<b>plain</b>");
    let foreign = format!("x{INLINE_ICON_HEAD}config/key.png{INLINE_ICON_TAIL}y");
    assert_eq!(native_inline_icons(&foreign, |_| Some(1)), "xy");
}

#[test]
fn native_inline_icons_validates_paths_preserves_unclosed_dedups_and_caps() {
    use crate::icons::{INLINE_ICON_HEAD, INLINE_ICON_TAIL};

    // (1) Non-generated PNG paths under data/dmrun-rsc/ are rejected without calling slot().
    let mut lookups = 0usize;
    for bad in [
        "data/dmrun-rsc/render-0123456789abcdef0123456789abcdef.png",
        "data/dmrun-rsc/sub/icon-0123456789abcdef0123456789abcdef.png",
        "data/dmrun-rsc/arbitrary.png",
        "data/dmrun-rsc/../config/key.png",
        "config/key.png",
    ] {
        let input = format!("a{INLINE_ICON_HEAD}{bad}{INLINE_ICON_TAIL}b");
        let out = native_inline_icons(&input, |_| {
            lookups += 1;
            Some(9)
        });
        assert_eq!(out, "ab", "must reject {bad}");
    }
    assert_eq!(lookups, 0);

    // (2) Repeated inline icon path deduplicates slot lookups within a string.
    let valid = "data/dmrun-rsc/icon-0123456789abcdef0123456789abcdef.png";
    let tag = format!("{INLINE_ICON_HEAD}{valid}{INLINE_ICON_TAIL}");
    let mut calls = 0usize;
    let repeated = format!("1 {tag} 2 {tag} 3 {tag}");
    let out = native_inline_icons(&repeated, |p| {
        assert_eq!(p, valid);
        calls += 1;
        Some(7)
    });
    assert_eq!(calls, 1);
    assert_eq!(
        out,
        "1 <IMG CLASS=icon SRC=[0xc000007]> 2 <IMG CLASS=icon SRC=[0xc000007]> 3 <IMG CLASS=icon SRC=[0xc000007]>"
    );

    // (3) Unclosed INLINE_ICON_HEAD preserves trailing literal text.
    let unclosed = format!("before {INLINE_ICON_HEAD}{valid} trailing");
    assert_eq!(native_inline_icons(&unclosed, |_| Some(7)), unclosed);
    let mixed = format!("a {INLINE_ICON_HEAD}unclosed {tag} z");
    assert_eq!(
        native_inline_icons(&mixed, |_| Some(7)),
        format!("a {INLINE_ICON_HEAD}unclosed <IMG CLASS=icon SRC=[0xc000007]> z")
    );

    // (4) Replacement cap prevents tag spam (both repeated and distinct paths).
    let mut spam_calls = 0usize;
    let repeated_spam = vec![tag.as_str(); 80].join(".");
    let capped_repeated = native_inline_icons(&repeated_spam, |_| {
        spam_calls += 1;
        Some(5)
    });
    assert_eq!(spam_calls, 1);
    assert_eq!(capped_repeated.matches("<IMG CLASS=icon SRC=[0xc000005]>").count(), 64);
    assert_eq!(capped_repeated.matches('.').count(), 79);

    let mut distinct_calls = 0usize;
    let distinct_spam = (0..80usize)
        .map(|i| format!("{INLINE_ICON_HEAD}data/dmrun-rsc/icon-{i:032x}.png{INLINE_ICON_TAIL}"))
        .collect::<Vec<_>>()
        .join(",");
    let capped_distinct = native_inline_icons(&distinct_spam, |_| {
        distinct_calls += 1;
        Some(distinct_calls as u32)
    });
    assert_eq!(distinct_calls, 64);
    assert_eq!(capped_distinct.matches("<IMG CLASS=icon SRC=").count(), 64);
    assert_eq!(capped_distinct.matches(',').count(), 79);
}

#[test]
fn nullspace_eye_still_receives_private_screen_edits_and_map_removals() {
    let (_root, mut vm) = room();
    let (client, rx) = connect(&mut vm, "owner");
    let mob = vm.client_mob(client).unwrap();
    let tile = *vm.grid.get(&(2, 1, 1)).unwrap();
    let token = create(&mut vm, "/obj/token");
    vm.relocate(token, Some(tile));
    view(&mut vm, client, &rx);
    assert!(vm.view_contains(client, token));
    vm.relocate(mob, None);
    let hud = create(&mut vm, "/obj/indicator");
    vm.set_var(
        &Value::Ref(client),
        "screen",
        Value::list(vec![Value::Ref(hud)]),
    )
    .unwrap();
    let frames = view(&mut vm, client, &rx);
    assert!(frames.iter().any(|(kind, b)| *kind == 118 && b[0] == 2));
    assert!(frames
        .iter()
        .any(|(kind, b)| *kind == 8 && b.starts_with(&[1, 1]) && b[2..6] == wire(&vm, client, token).to_le_bytes()));
    assert!(vm.view_contains(client, hud));
    vm.set_var(&Value::Ref(client), "screen", Value::Null)
        .unwrap();
    assert!(view(&mut vm, client, &rx).contains(&(118, vec![1, 9, 0, 0, 0, 0, 0, 1, 0])));
}

#[test]
fn private_image_retargets_between_area_contained_item_and_mob() {
    let (_root, mut vm) = room();
    let (client, rx) = connect(&mut vm, "owner");
    let turf = *vm.grid.get(&(2, 1, 1)).unwrap();
    let area = vm.obj(turf).unwrap().loc.unwrap();
    let mob = vm.client_mob(client).unwrap();
    let item = create(&mut vm, "/obj/token");
    vm.relocate(item, Some(mob));
    let image = create(&mut vm, "/image");
    vm.set_var(
        &Value::Ref(client),
        "images",
        Value::list(vec![Value::Ref(image)]),
    )
    .unwrap();
    for (index, (host, kind)) in [(area, 4), (item, 1), (mob, 2)].into_iter().enumerate() {
        vm.set_var(&Value::Ref(image), "loc", Value::Ref(host))
            .unwrap();
        let frames = view(&mut vm, client, &rx);
        let opcode = if index == 0 { 51 } else { 53 };
        let body = &frames.iter().find(|(t, _)| *t == opcode).unwrap().1;
        assert_eq!(&body[..4], &[0; 4]);
        assert_eq!(body[8], kind);
        let reference = if kind == 4 { host.0 } else { wire(&vm, client, host) };
        assert_eq!(body[9..13], reference.to_le_bytes());
        assert_eq!(&body[13..], &[0, 0]);
    }
}

#[test]
fn invisible_screen_members_remain_bound_and_use_the_viewers_sight_threshold() {
    let (_root, mut vm) = room();
    let (client, rx) = connect(&mut vm, "owner");
    let mob = vm.client_mob(client).unwrap();
    let hud = create(&mut vm, "/obj/token");
    vm.set_var(&Value::Ref(hud), "screen_loc", Value::str("1,1"))
        .unwrap();
    vm.set_var(&Value::Ref(hud), "invisibility", Value::Num(10.))
        .unwrap();
    vm.set_var(
        &Value::Ref(client),
        "screen",
        Value::list(vec![Value::Ref(hud)]),
    )
    .unwrap();
    let added = view(&mut vm, client, &rx);
    let record = &added.iter().find(|(t, _)| *t == 118).unwrap().1;
    let app = &record[10..14];
    assert_eq!(record[0], 2);
    assert!(added
        .iter()
        .any(|(t, b)| *t == 38 && &b[..4] == app && b.ends_with(b"1,1\0\x04\x0a")));
    assert!(!vm.view_contains(client, hud));
    vm.set_var(&Value::Ref(mob), "see_invisible", Value::Num(15.))
        .unwrap();
    let visible = view(&mut vm, client, &rx);
    assert!(visible.contains(&(7, vec![0x81, 2, 15, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])));
    assert!(!visible.iter().any(|(t, _)| *t == 118));
    assert!(vm.view_contains(client, hud));
    vm.set_var(&Value::Ref(hud), "invisibility", Value::Num(101.))
        .unwrap();
    let hidden = view(&mut vm, client, &rx);
    let refresh = &hidden.iter().find(|(t, _)| *t == 118).unwrap().1;
    assert_eq!(refresh.len(), 14);
    assert_eq!(refresh[0], 3);
    assert_eq!(&refresh[1..10], &record[1..10]);
    assert!(!vm.view_contains(client, hud));
}

#[test]
fn stock_png_icon_slot_is_announced_before_its_screen_appearance() {
    use crate::byond_native::browser_resource::{Catalog, Event};
    use std::sync::{Arc, Mutex};
    let (root, mut vm) = room();
    let (tx, rx) = channel();
    let client = vm.connect(
        &Login {
            key: "owner".into(),
            locale: "en".into(),
            token: String::new(),
            cid: String::new(),
            address: "127.0.0.1".into(),
            view_delta: false,
        },
        WsOut::with_native_catalog(tx, Arc::new(Mutex::new(Catalog::new(1)))),
    );
    let hud = create(&mut vm, "/obj/indicator");
    let name = "lobby.png";
    std::fs::copy(root.path().join("equipment.dmi"), root.path().join(name)).unwrap();
    vm.set_var(&Value::Ref(hud), "name", Value::str("PNG panel"))
        .unwrap();
    vm.set_var(&Value::Ref(hud), "icon", Value::cached_resource(name))
        .unwrap();
    vm.set_var(
        &Value::Ref(client),
        "screen",
        Value::list(vec![Value::Ref(hud)]),
    )
    .unwrap();
    vm.send_native_view(client);
    let mut announced = false;
    let mut definition = None;
    for msg in rx.try_iter() {
        match msg {
            WsPayload::BrowserResource(Event::Announced(frames)) => {
                if frames
                    .iter()
                    .any(|(t, b)| *t == 14 && b.len() == 5 && b[4] == 6)
                {
                    announced = true;
                }
            }
            WsPayload::Native(38, b) if b[4..].starts_with(b"PNG panel\0\0") => {
                assert!(announced);
                assert_eq!(b[15..19], 1u32.to_le_bytes());
                definition = Some(b[..4].to_owned());
            }
            WsPayload::Native(118, b) => assert_eq!(Some(&b[10..14]), definition.as_deref()),
            _ => {}
        }
    }
    assert!(definition.is_some());
}

#[test]
fn an_area_overlay_stays_out_of_the_tiles_under_it() {
    let (_root, mut vm) = open_room("/client/proc/rain()\n    var/area/A = mob.loc.loc\n    A.overlays += image('equipment.dmi', \"badge\")");
    let (client, rx) = connect(&mut vm, "wet");
    view(&mut vm, client, &rx);
    vm.call_proc(Value::Ref(client), "rain", vec![], Value::Null).unwrap();
    let frames = view(&mut vm, client, &rx);
    assert_eq!(kinds(&frames), [241]);
    let looks = drawn(&frames);
    assert_eq!((looks.len(), looks.values().filter(|look| look.layers[0].len() == 1).count()), (2, 1));
}

#[test]
fn invisible_areas_stay_in_area_table_with_lighting_without_leaking_clicks() {
    let root = tempfile::tempdir().unwrap();
    let dme = root.path().join("areas.dme");
    std::fs::write(
        root.path().join("equipment.dmi"),
        include_bytes!("../../../../tests/native/equipment.dmi"),
    )
    .unwrap();
    std::fs::write(
        &dme,
        r#"
/client/authenticate = 0
/world
    maxx = 5
    maxy = 5
    maxz = 1
    view = 2
/turf/icon = 'equipment.dmi'
/area/dim_invis
    name = "Dim Invis"
    invisibility = 20
    luminosity = 1
/area/hidden_invis
    name = "Hidden Invis"
    invisibility = 101
    luminosity = 1
/area/ghost_turf_area
    name = "Ghost Turf Area"
    invisibility = 20
    luminosity = 1
/mob/Login()
    ..()
    loc = locate(3,3,1)
"#,
    )
    .unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, root.path().into(), Default::default());
    vm.ext.native_resources = Some(
        crate::byond_resources::Resources::load(
            root.path(),
            vec!["equipment.dmi".into()],
            &root.path().join("areas.rsc"),
            false,
        )
        .unwrap()
        .into(),
    );
    vm.boot(&[]).unwrap();

    let dim_area = create(&mut vm, "/area/dim_invis");
    let hidden_area = create(&mut vm, "/area/hidden_invis");
    let ghost_area = create(&mut vm, "/area/ghost_turf_area");

    let t_dim = *vm.grid.get(&(2, 3, 1)).unwrap();
    let t_hidden = *vm.grid.get(&(4, 3, 1)).unwrap();
    let t_ghost = *vm.grid.get(&(3, 4, 1)).unwrap();
    vm.relocate(t_dim, Some(dim_area));
    vm.relocate(t_hidden, Some(hidden_area));
    vm.relocate(t_ghost, Some(ghost_area));
    vm.set_var(&Value::Ref(t_ghost), "invisibility", Value::Num(20.))
        .unwrap();

    let (client, rx) = connect(&mut vm, "viewer");
    let mob = vm.client_mob(client).unwrap();

    // Decode type-32: RLE area grid (size_w * size_h cells) followed by
    // u16 count and (area_id: u32, app_id: u32) table pairs.
    fn decode_type_32(body: &[u8], cell_count: usize) -> (Vec<u32>, std::collections::BTreeMap<u32, u32>) {
        let mut cursor = body;
        let mut grid = Vec::with_capacity(cell_count);
        while grid.len() < cell_count {
            let token = u32::from_le_bytes(cursor[..4].try_into().unwrap());
            cursor = &cursor[4..];
            if token == TURF_GRID_SENTINEL {
                let run = usize::from(cursor[0]) + 1;
                cursor = &cursor[1..];
                let prev = *grid.last().unwrap();
                grid.extend(std::iter::repeat_n(prev, run));
            } else {
                grid.push(token);
            }
        }
        assert_eq!(grid.len(), cell_count);
        let count = usize::from(u16::from_le_bytes(cursor[..2].try_into().unwrap()));
        cursor = &cursor[2..];
        let mut table = std::collections::BTreeMap::new();
        for _ in 0..count {
            let slot = u32::from_le_bytes(cursor[..4].try_into().unwrap());
            let app = u32::from_le_bytes(cursor[4..8].try_into().unwrap());
            cursor = &cursor[8..];
            table.insert(slot, app);
        }
        assert!(cursor.is_empty());
        (grid, table)
    }

    // Parse type-38 appearance body enough to inspect (app_id, flags, luminosity, invisibility).
    fn decode_type_38_area_fields(body: &[u8]) -> (u32, u8, u8, u8) {
        fn take_cstr<'a>(s: &mut &'a [u8]) -> &'a [u8] {
            let end = s.iter().position(|&b| b == 0).unwrap();
            let out = &s[..end];
            *s = &s[end + 1..];
            out
        }
        let mut s = body;
        let app_id = u32::from_le_bytes(s[..4].try_into().unwrap());
        s = &s[4..];
        let _name = take_cstr(&mut s);
        assert_eq!(s[0], 0);
        s = &s[1..];
        s = &s[4..]; // icon slot
        let _state = take_cstr(&mut s);
        let _initial = take_cstr(&mut s);
        let _maptext = take_cstr(&mut s);
        s = &s[8..]; // maptext w/h/x/y
        let _dir = s[0];
        let flags = s[1];
        s = &s[2..];
        s = &s[10..]; // fixed0, fixed12, [0,0], [1,255,255,0,0]
        let verbs = usize::from(u16::from_le_bytes(s[..2].try_into().unwrap()));
        s = &s[2 + verbs * 2..];
        let overlays = usize::from(u16::from_le_bytes(s[..2].try_into().unwrap()));
        s = &s[2 + overlays * 4..];
        let underlays = usize::from(u16::from_le_bytes(s[..2].try_into().unwrap()));
        s = &s[2 + underlays * 4..];
        s = &s[4..]; // layer f32
        let _screen_loc = take_cstr(&mut s);
        let ext = if s[0] & 0x80 != 0 {
            let v = u32::from_le_bytes(s[..4].try_into().unwrap());
            s = &s[4..];
            v
        } else {
            let v = u32::from(s[0]);
            s = &s[1..];
            v
        };
        let luminosity = if ext & 2 != 0 {
            let v = s[0];
            s = &s[1..];
            v
        } else {
            0
        };
        let invisibility = if ext & 4 != 0 { s[0] } else { 0 };
        (app_id, flags, luminosity, invisibility)
    }

    let frames = view(&mut vm, client, &rx);
    let resize = &frames.iter().find(|(t, _)| *t == T_VIEW_RESIZE).unwrap().1;
    let max_x = usize::from(u16::from_le_bytes(resize[0..2].try_into().unwrap()));
    let max_y = usize::from(u16::from_le_bytes(resize[2..4].try_into().unwrap()));
    let outer_w = usize::from(u16::from_le_bytes(resize[4..6].try_into().unwrap()));
    let outer_h = usize::from(u16::from_le_bytes(resize[6..8].try_into().unwrap()));
    let cell_count = max_x.min(outer_w) * max_y.min(outer_h);
    let type32 = &frames.iter().find(|(t, _)| *t == 32).unwrap().1;
    let (area_grid, area_table) = decode_type_32(type32, cell_count);

    // Every area referenced by a turf cell in type 32 must be defined in the area table.
    for &cell_area in &area_grid {
        assert!(area_table.contains_key(&cell_area), "missing area {cell_area} in type 32 table");
    }
    let dim_app = *area_table.get(&dim_area.0).expect("dim_invis area missing from table");
    let hidden_app = *area_table.get(&hidden_area.0).expect("hidden_invis area missing from table");
    assert!(area_grid.contains(&dim_area.0));
    assert!(area_grid.contains(&hidden_area.0));
    // Turf t_ghost is invisible at see_invisible == 0, so its area must not be emitted.
    assert!(!area_grid.contains(&ghost_area.0));
    assert!(!area_table.contains_key(&ghost_area.0));

    let apps: std::collections::BTreeMap<u32, (u8, u8, u8)> = frames
        .iter()
        .filter(|(t, _)| *t == T_APPEARANCE)
        .map(|(_, b)| {
            let (id, flags, lum, inv) = decode_type_38_area_fields(b);
            (id, (flags, lum, inv))
        })
        .collect();
    assert_eq!(apps.get(&dim_app), Some(&(8, 1, 20)));
    assert_eq!(apps.get(&hidden_app), Some(&(8, 1, 101)));

    // Neither invisible area leaks into view_ids when mob.see_invisible == 0.
    assert!(!vm.view_contains(client, dim_area));
    assert!(!vm.view_contains(client, hidden_area));
    assert!(!vm.view_contains(client, ghost_area));

    // Raising see_invisible to 20 exposes dim_area (and t_ghost + ghost_area),
    // while invisibility = 101 stays excluded from clickable view_ids.
    vm.set_var(&Value::Ref(mob), "see_invisible", Value::Num(20.))
        .unwrap();
    let updated = view(&mut vm, client, &rx);
    // The newly seen turf arrives as a type-241 patch with its area and the new table entry.
    let patch = &updated.iter().find(|(t, _)| *t == 241).unwrap().1;
    let n = usize::from(u16::from_le_bytes([patch[0], patch[1]]));
    let after_ids = &patch[2 + 4 * n..];
    fn skip_runs(mut b: &[u8], len: usize) -> (Vec<u32>, &[u8]) {
        let mut values = Vec::new();
        while values.len() < len {
            let v = u32::from_le_bytes(b[..4].try_into().unwrap());
            b = &b[4..];
            if v == TURF_GRID_SENTINEL {
                values.extend(std::iter::repeat_n(*values.last().unwrap(), usize::from(b[0]) + 1));
                b = &b[1..];
            } else {
                values.push(v);
            }
        }
        (values, b)
    }
    let (_, rest) = skip_runs(after_ids, n);
    let (updated_grid, rest) = skip_runs(rest, n);
    let (_, updated_table) = decode_type_32(rest, 0);
    assert!(updated_grid.contains(&ghost_area.0));
    assert!(updated_table.contains_key(&ghost_area.0));
    assert!(vm.view_contains(client, dim_area));
    assert!(vm.view_contains(client, ghost_area));
    assert!(!vm.view_contains(client, hidden_area));
}

fn bump_obj_ids(vm: &mut Vm, min_id: u32) {
    while (vm.objs.len() as u32) < min_id {
        vm.objs.push(None);
    }
}

#[test]
fn native_flick_uses_compact_wire_ids_for_movables_and_skips_turfs_and_areas() {
    use crate::byond_media::{decode_flick, FlickTarget, FLICK};

    let root = tempfile::tempdir().unwrap();
    let dme = root.path().join("flick_wire.dme");
    std::fs::write(
        root.path().join("equipment.dmi"),
        include_bytes!("../../../../tests/native/equipment.dmi"),
    )
    .unwrap();
    std::fs::write(
        &dme,
        r#"
/client/authenticate = 0
/world
    maxx = 5
    maxy = 5
    maxz = 1
    view = 2
/area/high_area
    icon = 'equipment.dmi'
    icon_state = "body"
/turf
    icon = 'equipment.dmi'
    icon_state = "body"
/obj/token
    icon = 'equipment.dmi'
    icon_state = "body"
/mob
    icon = 'equipment.dmi'
    icon_state = "body"
    Login()
        ..()
        loc = locate(2, 2, 1)
"#,
    )
    .unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, root.path().into(), Default::default());
    vm.ext.native_resources = Some(
        crate::byond_resources::Resources::load(
            root.path(),
            vec!["equipment.dmi".into()],
            &root.path().join("flick_wire.rsc"),
            false,
        )
        .unwrap()
        .into(),
    );
    vm.boot(&[]).unwrap();

    // Low-ID turf created during boot would collide with compact movable wire IDs if leaked.
    let low_turf = *vm.grid.get(&(2, 2, 1)).unwrap();
    let other_turf = *vm.grid.get(&(3, 2, 1)).unwrap();

    // High-ID (> 100k) area, mob, and obj test raw ObjId leak prevention and compact translation.
    bump_obj_ids(&mut vm, 120_000);
    let high_area = create(&mut vm, "/area/high_area");
    vm.relocate(other_turf, Some(high_area));
    let token = create(&mut vm, "/obj/token");
    vm.relocate(token, Some(low_turf));

    let (native_client, native_rx) = connect(&mut vm, "native_viewer");
    let mob = vm.client_mob(native_client).unwrap();
    assert!(high_area.0 >= 120_000 && token.0 >= 120_000 && mob.0 >= 120_000);

    let (web_tx, web_rx) = channel();
    let _web_client = vm.connect(
        &Login {
            key: "web_viewer".into(),
            locale: "en".into(),
            token: String::new(),
            cid: String::new(),
            address: "127.0.0.1".into(),
            view_delta: false,
        },
        WsOut::from_channel(web_tx),
    );

    vm.tick();
    assert!(vm.view_contains(native_client, low_turf));
    assert!(vm.view_contains(native_client, high_area));
    assert!(vm.view_contains(native_client, token));
    assert!(vm.view_contains(native_client, mob));
    native_rx.try_iter().for_each(drop);
    web_rx.try_iter().for_each(drop);

    // Flicking a visible turf (low ObjId) and a visible area (high ObjId) must NOT send
    // any native FLICK frames, while web clients still receive JSON flick events.
    let mut frame = Frame::new(Value::Null, Value::Null);
    vm.call_global_pub(&mut frame, "flick", vec![(None, Value::str("body")), (None, Value::Ref(low_turf))]).unwrap();
    vm.call_global_pub(&mut frame, "flick", vec![(None, Value::str("body")), (None, Value::Ref(high_area))]).unwrap();
    vm.tick();

    let native_non_movable_flicks: Vec<_> = native_rx
        .try_iter()
        .filter_map(|p| match p {
            WsPayload::Native(FLICK, body) => Some(decode_flick(&body)),
            _ => None,
        })
        .collect();
    assert!(
        native_non_movable_flicks.is_empty(),
        "turf/area flick must not emit native FLICK frames: {native_non_movable_flicks:?}"
    );
    let web_flick_ids: Vec<u32> = web_rx
        .try_iter()
        .filter_map(|t| {
            let v: serde_json::Value = serde_json::from_str(&t).ok()?;
            (v["t"] == "flick").then(|| v["id"].as_u64().unwrap() as u32)
        })
        .collect();
    assert!(web_flick_ids.contains(&low_turf.0));

    // Flicking visible movables emits compact wire IDs (never raw >100k ObjIds).
    let token_wire = wire(&vm, native_client, token);
    let mob_wire = wire(&vm, native_client, mob);
    assert!(token_wire < 16 && mob_wire < 16);

    vm.call_global_pub(&mut frame, "flick", vec![(None, Value::str("body")), (None, Value::Ref(token))]).unwrap();
    vm.call_global_pub(&mut frame, "flick", vec![(None, Value::str("body")), (None, Value::Ref(mob))]).unwrap();
    vm.tick();

    let movable_flicks: Vec<_> = native_rx
        .try_iter()
        .filter_map(|p| match p {
            WsPayload::Native(FLICK, body) => Some(decode_flick(&body).unwrap()),
            _ => None,
        })
        .collect();
    assert_eq!(movable_flicks.len(), 2);
    assert!(matches!(
        &movable_flicks[0],
        FlickTarget::State { state, atom_kind: 2, atom_id, .. }
            if state == "body" && *atom_id == token_wire
    ));
    assert!(matches!(
        &movable_flicks[1],
        FlickTarget::State { state, atom_kind: 0, atom_id, .. }
            if state == "body" && *atom_id == mob_wire
    ));
}

#[test]
fn native_input_translates_compact_wire_ids_to_large_object_ids() {
    let root = tempfile::tempdir().unwrap();
    let dme = root.path().join("native_input_wire.dme");
    std::fs::write(
        root.path().join("equipment.dmi"),
        include_bytes!("../../../../tests/native/equipment.dmi"),
    )
    .unwrap();
    std::fs::write(
        &dme,
        r#"
/var/global/clicked_obj
/var/global/dropped_src
/var/global/dropped_over
/var/global/verb_target
/var/global/verb_calls = 0
/client/authenticate = 0
/world
    maxx = 5
    maxy = 5
    maxz = 1
    view = 2
/turf/icon = 'equipment.dmi'
/obj/token
    icon = 'equipment.dmi'
    icon_state = "body"
/client/Click(object, location, control, params)
    clicked_obj = object
/client/MouseDrop(src_object, over_object, src_location, over_location, src_control, over_control, params)
    dropped_src = src_object
    dropped_over = over_object
/mob
    Login()
        ..()
        loc = locate(2, 2, 1)
    verb/inspect_item(obj/O as obj in view())
        verb_target = O
        verb_calls += 1
"#,
    )
    .unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, root.path().into(), Default::default());
    vm.ext.native_resources = Some(
        crate::byond_resources::Resources::load(
            root.path(),
            vec!["equipment.dmi".into()],
            &root.path().join("native_input_wire.rsc"),
            false,
        )
        .unwrap()
        .into(),
    );
    vm.boot(&[]).unwrap();

    bump_obj_ids(&mut vm, 150_000);
    let (client, rx) = connect(&mut vm, "actor");
    let mob = vm.client_mob(client).unwrap();
    let tile_a = *vm.grid.get(&(2, 2, 1)).unwrap();
    let tile_b = *vm.grid.get(&(3, 2, 1)).unwrap();
    let item_a = create(&mut vm, "/obj/token");
    let item_b = create(&mut vm, "/obj/token");
    vm.relocate(item_a, Some(tile_a));
    vm.relocate(item_b, Some(tile_b));
    assert!(mob.0 >= 150_000 && item_a.0 >= 150_000 && item_b.0 >= 150_000);

    view(&mut vm, client, &rx);
    let mob_wire = wire(&vm, client, mob);
    let a_wire = wire(&vm, client, item_a);
    let b_wire = wire(&vm, client, item_b);
    assert!(mob_wire < 16 && a_wire < 16 && b_wire < 16);

    let global = |vm: &mut Vm, name: &str| {
        let sym = vm.intern(name);
        vm.get_global_sym(sym).unwrap().unwrap()
    };

    // 1. native_click translates compact wire ID -> large ObjId, and rejects raw ObjId.
    vm.handle_input(
        client,
        &json!({
            "t": "native_click",
            "target": {"kind": "ref", "id": item_a.0},
            "loc": {"kind": "turf", "x": 2, "y": 2},
            "control": "mapwindow.map",
            "raw_params": "left=1"
        })
        .to_string(),
    );
    assert_eq!(global(&mut vm, "clicked_obj").as_ref(), None);

    vm.handle_input(
        client,
        &json!({
            "t": "native_click",
            "target": {"kind": "ref", "id": a_wire},
            "loc": {"kind": "turf", "x": 2, "y": 2},
            "control": "mapwindow.map",
            "raw_params": "left=1"
        })
        .to_string(),
    );
    assert_eq!(global(&mut vm, "clicked_obj").as_ref(), Some(item_a));

    // 2. native_mouse_drop translates both src and over compact wire IDs -> large ObjIds.
    vm.handle_input(
        client,
        &json!({
            "t": "native_mouse_drop",
            "src": {"kind": "ref", "id": a_wire},
            "over": {"kind": "ref", "id": b_wire},
            "src_loc": {"kind": "turf", "x": 2, "y": 2},
            "over_loc": {"kind": "turf", "x": 3, "y": 2},
            "src_control": "mapwindow.map",
            "over_control": "mapwindow.map",
            "raw_params": "left=1"
        })
        .to_string(),
    );
    assert_eq!(global(&mut vm, "dropped_src").as_ref(), Some(item_a));
    assert_eq!(global(&mut vm, "dropped_over").as_ref(), Some(item_b));

    // 3. native_verb translates src mob wire ID and "ref" argument wire ID -> large ObjId.
    let inspect_id = {
        let native = vm.clients[&client].native.as_ref().unwrap();
        native
            .mob_verb_ids
            .iter()
            .copied()
            .find(|&id| native.verbs[usize::from(id - FIRST_VERB)].proc == "inspect_item")
            .expect("missing inspect_item native verb")
    };
    vm.handle_input(
        client,
        &json!({
            "t": "native_verb",
            "src_kind": 2,
            "src": mob_wire,
            "id": inspect_id,
            "args": [{"kind": "ref", "id": b_wire}]
        })
        .to_string(),
    );
    assert_eq!(global(&mut vm, "verb_target").as_ref(), Some(item_b));
    assert_eq!(global(&mut vm, "verb_calls").as_num(), Some(1.0));

    // 4. native_verb rejects raw mob.0 and rejects missing src even if mob has no wire ID
    //    (guards against Option::None == Option::None).
    vm.handle_input(
        client,
        &json!({
            "t": "native_verb",
            "src_kind": 2,
            "src": mob.0,
            "id": inspect_id,
            "args": [{"kind": "ref", "id": a_wire}]
        })
        .to_string(),
    );
    assert_eq!(global(&mut vm, "verb_calls").as_num(), Some(1.0));

    // Clear wire mapping so wire_id(mob) == None while mob_verb_ids still holds inspect_id.
    vm.clients.get_mut(&client).unwrap().native.as_mut().unwrap().wire = wire_ids::WireIds::default();
    assert_eq!(vm.clients[&client].native.as_ref().unwrap().wire_id(mob), None);
    vm.handle_input(
        client,
        &json!({
            "t": "native_verb",
            "src_kind": 2,
            "src": null,
            "id": inspect_id,
            "args": [{"kind": "null"}]
        })
        .to_string(),
    );
    assert_eq!(global(&mut vm, "verb_calls").as_num(), Some(1.0));
}

#[test]
fn native_statpanels_and_missile_emit_compact_wire_ids() {
    use crate::byond_media::{
        decode_missile, encode_statpanels, StatRow, StatValue, MISSILE, STATPANELS,
    };

    let root = tempfile::tempdir().unwrap();
    let dme = root.path().join("stat_missile_wire.dme");
    std::fs::write(
        root.path().join("equipment.dmi"),
        include_bytes!("../../../../tests/native/equipment.dmi"),
    )
    .unwrap();
    std::fs::write(
        &dme,
        r#"
/client
    authenticate = 0
    var/obj/stat_target
    Stat()
        if(stat_target)
            stat("Held", stat_target)
/world
    maxx = 5
    maxy = 5
    maxz = 1
    view = 2
/turf/icon = 'equipment.dmi'
/obj/token
    icon = 'equipment.dmi'
    icon_state = "body"
/mob
    icon = 'equipment.dmi'
    icon_state = "body"
    Login()
        ..()
        loc = locate(2, 2, 1)
"#,
    )
    .unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, root.path().into(), Default::default());
    vm.ext.native_resources = Some(
        crate::byond_resources::Resources::load(
            root.path(),
            vec!["equipment.dmi".into()],
            &root.path().join("stat_missile_wire.rsc"),
            false,
        )
        .unwrap()
        .into(),
    );
    vm.boot(&[]).unwrap();

    bump_obj_ids(&mut vm, 180_000);
    let (client, rx) = connect(&mut vm, "shooter");
    let mob = vm.client_mob(client).unwrap();
    let start_turf = *vm.grid.get(&(2, 2, 1)).unwrap();
    let end_turf = *vm.grid.get(&(4, 2, 1)).unwrap();
    let token = create(&mut vm, "/obj/token");
    vm.relocate(token, Some(start_turf));
    vm.set_var(&Value::Ref(client), "stat_target", Value::Ref(token)).unwrap();
    assert!(mob.0 >= 180_000 && token.0 >= 180_000);

    view(&mut vm, client, &rx);
    let mob_wire = wire(&vm, client, mob);
    let token_wire = wire(&vm, client, token);
    assert!(mob_wire < 16 && token_wire < 16);

    // 1. Native STATPANELS StatValue::Atom must carry compact wire ID.
    let (kind, stat_wire, serial, app_id) = vm.clients[&client]
        .native
        .as_ref()
        .unwrap()
        .movable_stat_info(token)
        .unwrap();
    assert_eq!((kind, stat_wire), (2, token_wire));
    vm.refresh_stat(client);
    let stat_packet = rx
        .try_iter()
        .find_map(|p| match p {
            WsPayload::Native(STATPANELS, bytes) => Some(bytes),
            _ => None,
        })
        .expect("expected native STATPANELS packet");
    assert_eq!(
        stat_packet,
        encode_statpanels(
            &[String::new()],
            0,
            &[StatRow {
                label: "Held".into(),
                value: StatValue::Atom {
                    kind: 2,
                    id: token_wire,
                    serial,
                    app_id,
                },
                index: 0,
            }],
        )
    );

    // 2. emit_missile end_atom must carry compact wire IDs for both mob and obj targets.
    let mut frame = Frame::new(Value::Null, Value::Null);
    vm.call_global_pub(
        &mut frame,
        "missile",
        vec![
            (None, Value::Ref(token)),
            (None, Value::Ref(end_turf)),
            (None, Value::Ref(mob)),
        ],
    )
    .unwrap();
    vm.call_global_pub(
        &mut frame,
        "missile",
        vec![
            (None, Value::Ref(token)),
            (None, Value::Ref(end_turf)),
            (None, Value::Ref(token)),
        ],
    )
    .unwrap();
    let missiles: Vec<_> = rx
        .try_iter()
        .filter_map(|p| match p {
            WsPayload::Native(MISSILE, body) => Some(decode_missile(&body).unwrap()),
            _ => None,
        })
        .collect();
    assert_eq!(missiles.len(), 2);
    assert_eq!(missiles[0].end_atom, Some((1, mob_wire)));
    assert_eq!(missiles[1].end_atom, Some((2, token_wire)));
}

#[test]
fn native_view_cooldown_prevents_immediate_aba_and_stays_compact_across_churn() {
    let (_root, mut vm) = room();
    bump_obj_ids(&mut vm, 200_000);
    let (client, rx) = connect(&mut vm, "watcher");
    let tile = *vm.grid.get(&(3, 1, 1)).unwrap();

    let first = create(&mut vm, "/obj/token");
    vm.relocate(first, Some(tile));
    view(&mut vm, client, &rx);
    let first_wire = wire(&vm, client, first);
    assert!(first_wire < 16);

    // Remove `first` (view sends its removal frame while keeping its wire ID).
    vm.relocate(first, None);
    view(&mut vm, client, &rx);

    // Next update does not mention `first`, moving `first_wire` into cooldown.
    let second = create(&mut vm, "/obj/token");
    vm.relocate(second, Some(tile));
    view(&mut vm, client, &rx);
    let second_wire = wire(&vm, client, second);
    assert_ne!(second_wire, first_wire);

    // Even on the following update (after `first` has been unmapped), a new object must
    // NOT immediately steal `first_wire`, so any late click referencing `first_wire` is dropped.
    let third = create(&mut vm, "/obj/token");
    vm.relocate(third, Some(tile));
    view(&mut vm, client, &rx);
    let third_wire = wire(&vm, client, third);
    assert_ne!(third_wire, first_wire);
    assert_eq!(
        vm.clients[&client].native.as_ref().unwrap().wire_object(first_wire),
        None
    );

    // Clean up temporary tokens and churn across many spawn/despawn cycles past COOLDOWN_VIEWS.
    vm.relocate(second, None);
    vm.relocate(third, None);
    view(&mut vm, client, &rx);

    let mut max_wire = 0u32;
    let mut reused_first_wire = false;
    for _ in 0..(wire_ids::COOLDOWN_VIEWS as usize + 12) {
        let ephemeral = create(&mut vm, "/obj/token");
        vm.relocate(ephemeral, Some(tile));
        view(&mut vm, client, &rx);
        let w = wire(&vm, client, ephemeral);
        max_wire = max_wire.max(w);
        if w == first_wire {
            reused_first_wire = true;
        }
        vm.relocate(ephemeral, None);
        view(&mut vm, client, &rx);
    }
    assert!(reused_first_wire, "expected freed wire ID {first_wire} to be recycled after cooldown");
    assert!(max_wire < 64, "expected churn wire IDs to remain compact, got {max_wire}");
}

#[test]
fn ring_beyond_the_view_carries_real_turfs_and_near_movables() {
    let (_root, mut vm) = open_room("");
    let place = |vm: &mut Vm, x| {
        let token = create(vm, "/obj/token");
        let turf = *vm.grid.get(&(x, 20, 1)).unwrap();
        vm.relocate(token, Some(turf));
        token
    };
    let near = place(&mut vm, 22);
    let ring = [place(&mut vm, 24), place(&mut vm, 25)];
    let beyond = place(&mut vm, 26);
    let (client, rx) = connect(&mut vm, "viewer");
    let frames = view(&mut vm, client, &rx);
    assert_eq!(kinds(&frames), [97, 32]);
    let mut grid = CachedGrid::default();
    grid.apply(&frames);
    // DD 516 fills its whole buffer: view 3 centred on 20,20 caches x and y 11..29.
    assert_eq!(grid.origin, [10, 10, 0]);
    assert!(grid.cells.iter().all(|&id| id != 0));
    assert_ne!(grid.turf(29, 29), grid.turf(28, 29));

    // DD 516 sends movables out to the view radius plus two.
    let sent = positioned_ids(&frames);
    for token in [near, ring[0], ring[1]] { assert!(sent.contains(&on_wire(&vm, client, token))); }
    assert!(!sent.contains(&on_wire(&vm, client, beyond)));

    // The view still decides what a verb can be used on.
    let mob = vm.client_mob(client).unwrap();
    let map = vm.client_map(client).unwrap();
    let mut expected: crate::fast::HashSet<ObjId> = map.atoms.iter().copied().filter(|&id| vm.visible_to(mob, id)).collect();
    expected.extend(map.atoms.iter().filter_map(|&id| vm.obj(id).filter(|o| o.kind == Kind::Turf).and_then(|o| o.loc)));
    assert_eq!(*vm.native_view_ids(client), expected);
    let ring_turf = *vm.grid.get(&(24, 20, 1)).unwrap();
    assert!(!vm.view_contains(client, ring_turf));
    assert_eq!(native_click(&mut vm, client, near, (22, 20)), 1.);
    assert_eq!(native_click(&mut vm, client, ring[0], (24, 20)), 2.);
    assert_eq!(native_click(&mut vm, client, ring_turf, (24, 20)), 3.);
}

#[test]
fn steps_inside_the_buffer_send_no_grid_and_leaving_it_scrolls() {
    let (_root, mut vm) = open_room("");
    let (client, rx) = connect(&mut vm, "walker");
    let mob = vm.client_mob(client).unwrap();
    let mut grid = CachedGrid::default();
    grid.apply(&view(&mut vm, client, &rx));
    for _ in 0..4 {
        step(&mut vm, mob, 1, 0);
        let frames = view(&mut vm, client, &rx);
        assert_eq!(kinds(&frames), Vec::<u16>::new());
        assert!(frames.iter().any(|f| f.0 == T_MOB_POSITION));
    }
    step(&mut vm, mob, 1, 0);
    let frames = view(&mut vm, client, &rx);
    assert_eq!(kinds(&frames), [20, 32]);
    grid.apply(&frames);
    assert_eq!(grid.origin, [15, 10, 0]);
    assert!(grid.cells.iter().all(|&id| id != 0));
    let names: HashMap<u32, String> = frames.iter().filter(|f| f.0 == T_APPEARANCE).map(|(_, b)| {
        let end = b[4..].iter().position(|&c| c == 0).unwrap();
        (u32::from_le_bytes(b[..4].try_into().unwrap()), String::from_utf8_lossy(&b[4..4 + end]).into_owned())
    }).collect();
    assert_eq!(names.get(&grid.turf(34, 20).unwrap()).map(String::as_str), Some("T34_20"));

    // A jump past the buffer replaces it in one scroll frame, as DD 516 does.
    let far = *vm.grid.get(&(5, 35, 1)).unwrap();
    vm.relocate(mob, Some(far));
    let frames = view(&mut vm, client, &rx);
    assert_eq!(kinds(&frames), [20, 32]);
    grid.apply(&frames);
    assert_eq!(grid.origin, [0, 21, 0]);
}

#[test]
fn hidden_tiles_reach_the_client_and_can_be_clicked_there() {
    let (_root, mut vm) = open_room(r#"
    for(var/yy in 18 to 22)
        new /turf/wall(locate(22, yy, 1))
"#);
    let place = |vm: &mut Vm, x| {
        let token = create(vm, "/obj/token");
        vm.relocate(token, Some(*vm.grid.get(&(x, 20, 1)).unwrap()));
        token
    };
    let hidden = place(&mut vm, 23);
    let unseen = place(&mut vm, 18);
    vm.set_var(&Value::Ref(unseen), "invisibility", Value::Num(30.)).unwrap();
    let (client, rx) = connect(&mut vm, "sight");
    let mob = vm.client_mob(client).unwrap();
    let frames = view(&mut vm, client, &rx);
    let mut grid = CachedGrid::default();
    grid.apply(&frames);
    assert!(grid.cells.iter().all(|&turf| turf != 0));
    let ids = positioned_ids(&frames);
    assert!(ids.contains(&on_wire(&vm, client, hidden)) && !ids.contains(&on_wire(&vm, client, unseen)));
    assert!(!vm.view_contains(client, hidden));
    assert!(!vm.view_contains(client, *vm.grid.get(&(23, 20, 1)).unwrap()));
    // DreamDaemon runs Click() for whatever the client names. Here it has to be something the client was sent.
    let wall = *vm.grid.get(&(22, 20, 1)).unwrap();
    let behind = *vm.grid.get(&(23, 20, 1)).unwrap();
    let far = *vm.grid.get(&(38, 20, 1)).unwrap();
    for (clicks, target, place) in [(1., hidden, (23, 20)), (2., behind, (23, 20)), (3., wall, (22, 20)), (3., far, (38, 20))] {
        assert_eq!(native_click(&mut vm, client, target, place), clicks);
    }

    // What the mob sees changes, the grid does not.
    step(&mut vm, mob, 0, 1);
    assert!(kinds(&view(&mut vm, client, &rx)).is_empty());

    vm.set_var(&Value::Ref(mob), "sight", Value::Num(28.)).unwrap();
    let frames = view(&mut vm, client, &rx);
    assert_eq!(frames.iter().map(|f| f.0).collect::<Vec<_>>(), [T_MOB_POSITION]);
    assert_eq!(frames[0].1[..2], [0x21, 28]);
    assert!(vm.view_contains(client, hidden));

    // Going pure BLIND (EyeSight::None) clears hidden turfs and movables while sending sight=BLIND.
    vm.set_var(&Value::Ref(mob), "sight", Value::Num(1.)).unwrap();
    let blind_frames = view(&mut vm, client, &rx);
    let mob_frame = blind_frames.iter().find(|f| f.0 == T_MOB_POSITION).unwrap();
    assert_eq!(mob_frame.1[..2], [0x21, 1]);
    grid.apply(&blind_frames);
    assert!(grid.cells.iter().all(|&turf| turf == 0));
    assert!(!vm.view_contains(client, hidden));
    assert!(vm.clients[&client].native.as_ref().unwrap().known.atoms().all(|(_, atom)| atom.placed.is_none()));
}

// DreamDaemon 516.1689 names the next object on the tile, and names it anew for the neighbours of what came or went.
#[test]
fn objects_on_one_tile_are_chained_in_the_order_they_came() {
    let (_root, mut vm) = open_room("");
    let turf = |vm: &Vm, x| *vm.grid.get(&(x, 20, 1)).unwrap();
    let pile: Vec<ObjId> = (0..3).map(|_| {
        let token = create(&mut vm, "/obj/token");
        let at = turf(&vm, 22);
        vm.relocate(token, Some(at));
        token
    }).collect();
    let (client, rx) = connect(&mut vm, "pile");
    let mut told = HashMap::default();
    let mut chain = |vm: &mut Vm| {
        let frames = view(vm, client, &rx);
        let links = section(&frames, T_OBJ_POSITION, 2);
        for (id, _, next) in &links { told.insert(*id, u32::from_le_bytes(next[..].try_into().unwrap())); }
        let next = pile.iter().map(|&id| {
            let next = told[&on_wire(vm, client, id)];
            pile.iter().position(|&other| on_wire(vm, client, other) == next)
        }).collect::<Vec<_>>();
        (links.len(), next)
    };
    assert_eq!(chain(&mut vm).1, [Some(1), Some(2), None]);

    let away = turf(&vm, 18);
    vm.relocate(pile[1], Some(away));
    assert_eq!(chain(&mut vm), (2, vec![Some(2), None, None]));

    let back = turf(&vm, 22);
    vm.relocate(pile[1], Some(back));
    assert_eq!(chain(&mut vm), (2, vec![Some(2), None, Some(1)]));
    assert_eq!(chain(&mut vm).0, 0);
}

#[test]
fn a_pile_seen_through_another_tile_is_chained_too() {
    let (_root, mut vm) = open_room("");
    let far = *vm.grid.get(&(35, 35, 1)).unwrap();
    let pile: Vec<ObjId> = (0..3).map(|_| {
        let token = create(&mut vm, "/obj/token");
        vm.relocate(token, Some(far));
        token
    }).collect();
    let hole = *vm.grid.get(&(21, 20, 1)).unwrap();
    vm.set_var(&Value::Ref(hole), "vis_contents", Value::list(vec![Value::Ref(far)])).unwrap();
    let (client, rx) = connect(&mut vm, "hole");
    let links = section(&view(&mut vm, client, &rx), T_OBJ_POSITION, 2);
    let next = pile.iter().map(|&id| {
        let own = on_wire(&vm, client, id);
        let next = links.iter().find(|(id, _, _)| *id == own).unwrap().2[..].try_into().map(u32::from_le_bytes).unwrap();
        pile.iter().position(|&other| on_wire(&vm, client, other) == next)
    }).collect::<Vec<_>>();
    assert_eq!(next, [Some(1), Some(2), None]);
}

#[test]
fn an_invisible_door_still_blocks_the_view() {
    let (_root, mut vm) = open_room("");
    let place = |vm: &mut Vm, x, opacity| {
        let token = create(vm, "/obj/token");
        vm.set_var(&Value::Ref(token), "invisibility", Value::Num(100.)).unwrap();
        vm.set_var(&Value::Ref(token), "opacity", Value::Num(opacity)).unwrap();
        vm.relocate(token, Some(*vm.grid.get(&(x, 20, 1)).unwrap()));
        token
    };
    let (door, ghost) = (place(&mut vm, 22, 1.), place(&mut vm, 23, 0.));
    let (client, rx) = connect(&mut vm, "door");
    let frames = view(&mut vm, client, &rx);
    // The client works out what is behind it, so it has to know. DreamDaemon 516.1689 sends both.
    let ids = positioned_ids(&frames);
    assert!(ids.contains(&on_wire(&vm, client, door)) && !ids.contains(&on_wire(&vm, client, ghost)));

    vm.set_var(&Value::Ref(door), "opacity", Value::Num(0.)).unwrap();
    view(&mut vm, client, &rx);
    assert!(!vm.clients[&client].native.as_ref().unwrap().has_movable(door));
}

#[test]
fn blind_mob_streams_zero_hidden_turfs_or_movables_even_in_default_mode() {
    let (_root, mut vm) = open_room(r#"
    for(var/yy in 18 to 22)
        new /turf/wall(locate(22, yy, 1))
"#);
    let hidden = create(&mut vm, "/obj/token");
    vm.relocate(hidden, Some(*vm.grid.get(&(23, 20, 1)).unwrap()));
    let (client, rx) = connect(&mut vm, "blind");
    let mob = vm.client_mob(client).unwrap();
    vm.set_var(&Value::Ref(mob), "sight", Value::Num(1.)).unwrap();
    vm.send_native_view_with_strict_los(client, false);
    let frames: Vec<_> = rx.try_iter().filter_map(|p| match p {
        WsPayload::Native(kind, body) => Some((kind, body)),
        _ => None,
    }).collect();
    let mut grid = CachedGrid::default();
    grid.apply(&frames);
    assert!(grid.cells.iter().all(|&turf| turf == 0), "blind client must receive no hidden turfs");
    assert!(positioned_ids(&frames).is_empty(), "blind client must receive no hidden movables");
    assert!(!vm.view_contains(client, hidden));
}

#[test]
fn strict_los_mode_prefetches_outer_turfs_without_leaking_wall_occluded_movables() {
    let (_root, mut vm) = open_room(r#"
    for(var/yy in 17 to 23)
        new /turf/wall(locate(22, yy, 1))
"#);
    let place = |vm: &mut Vm, kind: &str, x, y| {
        let id = create(vm, kind);
        vm.relocate(id, Some(*vm.grid.get(&(x, y, 1)).unwrap()));
        id
    };
    let hidden_obj = place(&mut vm, "/obj/token", 23, 20);
    let hidden_mob = place(&mut vm, "/mob", 23, 21);
    let visible_obj = place(&mut vm, "/obj/token", 19, 20);
    let (client, rx) = connect(&mut vm, "strict");
    let mob = vm.client_mob(client).unwrap();
    let send_strict = |vm: &mut Vm| {
        vm.send_native_view_with_strict_los(client, true);
        rx.try_iter().filter_map(|p| match p {
            WsPayload::Native(kind, body) => Some((kind, body)),
            _ => None,
        }).collect::<Vec<_>>()
    };

    let frames = send_strict(&mut vm);
    let mut grid = CachedGrid::default();
    grid.apply(&frames);
    // Outer buffer turfs are prefetched (0 blank tiles while scrolling).
    assert!(grid.cells.iter().all(|&turf| turf != 0));
    let ids = positioned_ids(&frames);
    assert!(ids.contains(&on_wire(&vm, client, visible_obj)));
    assert!(!ids.contains(&on_wire(&vm, client, hidden_obj)), "wall-occluded obj leaked in strict mode");
    assert!(!ids.contains(&on_wire(&vm, client, hidden_mob)), "wall-occluded mob leaked in strict mode");

    // SEE_MOBS (4) reveals mobs behind walls in strict mode while keeping occluded objs hidden.
    vm.set_var(&Value::Ref(mob), "sight", Value::Num(4.)).unwrap();
    let frames = send_strict(&mut vm);
    let ids = positioned_ids(&frames);
    assert!(ids.contains(&on_wire(&vm, client, hidden_mob)));
    assert!(!ids.contains(&on_wire(&vm, client, hidden_obj)));
}

#[test]
fn hud_object_in_ring_keeps_itself_and_vis_contents_clickable() {
    let (_root, mut vm) = open_room("");
    let hud_obj = create(&mut vm, "/obj/token");
    let child = create(&mut vm, "/obj/token");
    let ring_turf = *vm.grid.get(&(24, 20, 1)).unwrap();
    vm.relocate(hud_obj, Some(ring_turf));
    vm.set_var(&Value::Ref(hud_obj), "screen_loc", Value::str("1,1")).unwrap();
    vm.set_var(
        &Value::Ref(hud_obj),
        "vis_contents",
        Value::list(vec![Value::Ref(child)]),
    )
    .unwrap();
    let (client, rx) = connect(&mut vm, "hudring");
    vm.set_var(
        &Value::Ref(client),
        "screen",
        Value::list(vec![Value::Ref(hud_obj)]),
    )
    .unwrap();
    view(&mut vm, client, &rx);
    assert!(vm.view_contains(client, hud_obj));
    assert!(vm.view_contains(client, child));
    for (expected, target) in [(1., hud_obj), (2., child)] {
        let wire = vm.clients[&client].native.as_ref().unwrap().wire_id(target).unwrap();
        vm.handle_input(client, &json!({
            "t": "native_click", "control": "mapwindow.map", "params": "left=1",
            "target": {"kind": "ref", "id": wire}, "loc": {"kind": "null"},
        }).to_string());
        assert_eq!(vm.get_var(&Value::Ref(client), "clicks").unwrap().as_num().unwrap(), expected);
    }
}

#[test]
fn a_movable_over_several_tiles_is_sent_once() {
    let (_root, mut vm) = open_room("");
    let wide = create(&mut vm, "/obj/token");
    vm.set_var(&Value::Ref(wide), "bound_width", Value::Num(64.)).unwrap();
    let ring_anchor = *vm.grid.get(&(16, 20, 1)).unwrap();
    vm.relocate(wide, Some(ring_anchor));
    assert!(vm.ext.bound_locs.contains_key(&wide));
    let (client, rx) = connect(&mut vm, "multitile");
    let mob = vm.client_mob(client).unwrap();
    // SEE_THRU (512) keeps multi-tile movables anchored outside the view in `client_map`.
    vm.set_var(&Value::Ref(mob), "sight", Value::Num(512.)).unwrap();
    assert!(vm.client_map(client).unwrap().atoms.contains(&wide));

    let frames = view(&mut vm, client, &rx);
    let wide_wire = on_wire(&vm, client, wide);
    assert_eq!(positioned_ids(&frames).into_iter().filter(|&w| w == wide_wire).count(), 1);
    assert!(vm.view_contains(client, wide));
}

#[test]
fn luminosity_above_six_preserves_full_extended_byte_and_compact_flags() {
    let (_root, mut vm) = room();
    let (client, rx) = connect(&mut vm, "lumtest");
    let lamp = create(&mut vm, "/obj/token");
    vm.relocate(lamp, Some(*vm.grid.get(&(2, 1, 1)).unwrap()));
    vm.set_var(&Value::Ref(lamp), "name", Value::str("bright_lamp")).unwrap();
    vm.set_var(&Value::Ref(lamp), "luminosity", Value::Num(10.)).unwrap();
    vm.set_var(&Value::Ref(lamp), "opacity", Value::Num(1.)).unwrap();
    vm.set_var(&Value::Ref(lamp), "density", Value::Num(1.)).unwrap();

    let parse_flags_and_lum = |body: &[u8]| -> Option<(String, u8, u8)> {
        let mut s = &body[4..];
        let name_end = s.iter().position(|&b| b == 0)?;
        let name = String::from_utf8_lossy(&s[..name_end]).into_owned();
        s = &s[name_end + 2 + 4..]; // NUL + desc NUL + icon slot
        let state_end = s.iter().position(|&b| b == 0)?;
        s = &s[state_end + 1..];
        let init_end = s.iter().position(|&b| b == 0)?;
        s = &s[init_end + 1..];
        let mt_end = s.iter().position(|&b| b == 0)?;
        s = &s[mt_end + 1 + 8..]; // maptext + w/h/x/y
        let flags = s[1];
        s = &s[12..]; // dir, flags, fixed0..2, [0,0], [1,255,255,0,0]
        let verbs = usize::from(u16::from_le_bytes(s[..2].try_into().ok()?));
        s = &s[2 + verbs * 2..];
        let ov = usize::from(u16::from_le_bytes(s[..2].try_into().ok()?));
        s = &s[2 + ov * 4..];
        let uv = usize::from(u16::from_le_bytes(s[..2].try_into().ok()?));
        s = &s[2 + uv * 4 + 4..]; // underlays + layer f32
        let sl_end = s.iter().position(|&b| b == 0)?;
        s = &s[sl_end + 1..];
        let ext = if s[0] & 0x80 != 0 {
            let v = u32::from_le_bytes(s[..4].try_into().ok()?);
            s = &s[4..];
            v
        } else {
            let v = u32::from(s[0]);
            s = &s[1..];
            v
        };
        let lum = if ext & 2 != 0 { s[0] } else { 0 };
        Some((name, flags, lum))
    };

    let frames = view(&mut vm, client, &rx);
    let (_, flags, lum) = frames.iter()
        .filter(|(k, _)| *k == T_APPEARANCE)
        .filter_map(|(_, b)| parse_flags_and_lum(b))
        .find(|(n, _, _)| n == "bright_lamp")
        .expect("bright_lamp appearance");
    // 3-bit compact luminosity clamped to 7 (0x38) | drawn (0x04) | dense (0x02) | opaque (0x01) = 0x3f.
    assert_eq!(flags, (7 << 3) | 4 | 2 | 1);
    assert_eq!(lum, 10, "extended luminosity must not be truncated to compact 3-bit range");

    // Changing luminosity from 10 to 15 (same compact flags 0x3f) must still emit a new appearance.
    vm.set_var(&Value::Ref(lamp), "luminosity", Value::Num(15.)).unwrap();
    let frames = view(&mut vm, client, &rx);
    let (_, flags2, lum2) = frames.iter()
        .filter(|(k, _)| *k == T_APPEARANCE)
        .filter_map(|(_, b)| parse_flags_and_lum(b))
        .find(|(n, _, _)| n == "bright_lamp")
        .expect("updated bright_lamp appearance");
    assert_eq!(flags2, (7 << 3) | 4 | 2 | 1);
    assert_eq!(lum2, 15);
}

fn open_room(extra: &str) -> (tempfile::TempDir, Vm) {
    room_from(&format!(r#"
/client/authenticate = 0
/client/var/clicks = 0
/world
    maxx = 40
    maxy = 40
    maxz = 1
    view = 3
/turf/icon = 'equipment.dmi'
/turf/New()
    name = "T[x]_[y]"
/turf/wall
    opacity = 1
/obj/token
    icon = 'equipment.dmi'
    icon_state = "body"
/atom/Click()
    usr.client.clicks += 1
/mob/icon = 'equipment.dmi'
/mob/Login()
    ..()
    loc = locate(20,20,1)
{extra}
"#))
}

pub(super) fn room_from(source: &str) -> (tempfile::TempDir, Vm) {
    let root = tempfile::tempdir().unwrap();
    let dme = root.path().join("room.dme");
    std::fs::write(
        root.path().join("equipment.dmi"),
        include_bytes!("../../../../tests/native/equipment.dmi"),
    )
    .unwrap();
    std::fs::write(&dme, source).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, root.path().into(), Default::default());
    vm.ext.native_resources = Some(
        crate::byond_resources::Resources::load(
            root.path(),
            vec!["equipment.dmi".into()],
            &root.path().join("room.rsc"),
            false,
        )
        .unwrap()
        .into(),
    );
    vm.boot(&[]).unwrap();
    (root, vm)
}

// What a stock client holds after the turf frames: buffer origin and one id per cell.
#[derive(Default)]
struct CachedGrid {
    origin: [u16; 3],
    cells: Vec<u32>,
}

impl CachedGrid {
    const SIDE: u16 = 19;
    const WORLD: u32 = 40;

    fn apply(&mut self, frames: &[(u16, Vec<u8>)]) {
        for (kind, body) in frames {
            match kind {
                97 | 20 => {
                    let origin = [0, 2, 4].map(|i| u16::from_le_bytes([body[i], body[i + 1]]));
                    let old = std::mem::replace(self, Self { origin, cells: vec![0; usize::from(Self::SIDE).pow(2)] });
                    let missing: Vec<usize> = (0..self.cells.len())
                        .filter(|&i| *kind == 97 || old.at(self.world(i)).is_none())
                        .collect();
                    let mut values = runs(&body[6..], missing.len()).into_iter();
                    for i in 0..self.cells.len() {
                        self.cells[i] = match old.at(self.world(i)) {
                            Some(v) if *kind == 20 => v,
                            _ => values.next().unwrap(),
                        };
                    }
                    assert!(values.next().is_none());
                }
                241 => {
                    let n = usize::from(u16::from_le_bytes([body[0], body[1]]));
                    let apps = runs(&body[2 + 4 * n..], n);
                    for (k, app) in apps.into_iter().enumerate() {
                        let id = u32::from_le_bytes(body[2 + 4 * k..6 + 4 * k].try_into().unwrap());
                        let pos = ((id % Self::WORLD) as u16, (id / Self::WORLD) as u16);
                        if let Some(i) = self.index(pos) { self.cells[i] = app; }
                    }
                }
                _ => {}
            }
        }
    }

    fn world(&self, i: usize) -> (u16, u16) {
        let side = usize::from(Self::SIDE);
        (self.origin[0] + (i % side) as u16, self.origin[1] + (i / side) as u16)
    }

    fn index(&self, (x, y): (u16, u16)) -> Option<usize> {
        let (dx, dy) = (x.checked_sub(self.origin[0])?, y.checked_sub(self.origin[1])?);
        (dx < Self::SIDE && dy < Self::SIDE && !self.cells.is_empty())
            .then(|| usize::from(dy) * usize::from(Self::SIDE) + usize::from(dx))
    }

    fn at(&self, pos: (u16, u16)) -> Option<u32> {
        self.index(pos).map(|i| self.cells[i])
    }

    // One-based world coordinates, like locate()
    fn turf(&self, x: u16, y: u16) -> Option<u32> {
        self.at((x - 1, y - 1))
    }
}

fn runs(mut b: &[u8], len: usize) -> Vec<u32> {
    let mut out = Vec::new();
    while out.len() < len {
        let v = u32::from_le_bytes(b[..4].try_into().unwrap());
        b = &b[4..];
        if v == TURF_GRID_SENTINEL {
            let last = *out.last().unwrap();
            out.extend(std::iter::repeat_n(last, usize::from(b[0]) + 1));
            b = &b[1..];
        } else {
            out.push(v);
        }
    }
    out
}

fn positioned_ids(frames: &[(u16, Vec<u8>)]) -> Vec<u32> {
    [T_OBJ_POSITION, T_MOB_POSITION].into_iter().flat_map(|kind| section(frames, kind, 1)).map(|r| r.0).collect()
}

fn turf_visuals(frames: &[(u16, Vec<u8>)]) -> Vec<([u16; 3], Vec<(u8, u32)>)> {
    let mut out = Vec::new();
    for (_, b) in frames.iter().filter(|f| f.0 == 216) {
        let word = |at: usize| u16::from_le_bytes([b[at], b[at + 1]]);
        let mut at = 2;
        for _ in 0..word(0) {
            let pos = [word(at + 1), word(at + 3), word(at + 5)];
            let members = usize::from(word(at + 11));
            at += 13;
            out.push((pos, b[at..at + 5 * members].chunks_exact(5)
                .map(|m| (m[0], u32::from_le_bytes(m[1..].try_into().unwrap()))).collect()));
            at += 5 * members;
        }
        assert_eq!(at, b.len());
    }
    out
}

fn section(frames: &[(u16, Vec<u8>)], kind: u16, n: usize) -> Vec<(u32, u16, Vec<u8>)> {
    frames.iter().filter(|f| f.0 == kind).flat_map(|(kind, body)| streams::tests::decode(*kind, body).1[n].clone()).collect()
}

fn kinds(frames: &[(u16, Vec<u8>)]) -> Vec<u16> {
    frames.iter().map(|f| f.0).filter(|k| matches!(k, 97 | 20 | 32 | 241)).collect()
}

fn step(vm: &mut Vm, mob: ObjId, dx: i32, dy: i32) {
    let (x, y, z) = vm.coords(mob).unwrap();
    let turf = *vm.grid.get(&(x + dx, y + dy, z)).unwrap();
    vm.relocate(mob, Some(turf));
}

fn native_click(vm: &mut Vm, client: ObjId, target: ObjId, (x, y): (i32, i32)) -> f32 {
    let target = match vm.clients[&client].native.as_ref().unwrap().wire_id(target) {
        Some(wire) => json!({"kind": "ref", "id": wire}),
        None => json!({"kind": "turf", "x": x, "y": y}),
    };
    vm.handle_input(client, &json!({
        "t": "native_click", "control": "mapwindow.map", "params": "left=1",
        "target": target, "loc": {"kind": "turf", "x": x, "y": y},
    }).to_string());
    vm.get_var(&Value::Ref(client), "clicks").unwrap().as_num().unwrap()
}

#[test]
fn the_mouse_leaving_the_map_ends_the_hover() {
    let (_root, mut vm) = open_room(r#"
/client/var/log = ""
/client/MouseEntered(object, location, control, params)
    log += "in [object] [params];"
/client/MouseExited(object, location, control, params)
    log += "out [object] [location] [control] [params];"
"#);
    let (client, rx) = connect(&mut vm, "pointer");
    view(&mut vm, client, &rx);
    let over = [&[8, 0, 255, 255, 3, 20, 0, 19, 0, 3, 0, 3, 20, 0, 19, 0, 2][..], b"mapwindow.map\0\x02icon-x=5;icon-y=6\0"].concat();
    // Recorded from DreamSeeker 516.1694.
    let left = [8, 0, 255, 255, 0, 255, 255, 0, 0, 3, 0, 0, 255, 255, 0, 0, 0, 0, 255, 255, 0, 0, 2, 0];
    for body in [&over[..], &left, &left] {
        let msg = crate::byond_native::client_input(2, body).unwrap();
        vm.handle_input(client, &msg.to_string());
    }
    let log = vm.get_var(&Value::Ref(client), "log").unwrap();
    let Value::Text(log) = log else { panic!("no log") };
    assert_eq!(&*log.flat(), "in T21_20 icon-x=5;icon-y=6;out T21_20 T21_20 mapwindow.map icon-x=5;icon-y=6;");
}

#[test]
fn a_screen_button_takes_the_click_dreamseeker_sends_for_it() {
    let (_root, mut vm) = open_room("");
    let (client, rx) = connect(&mut vm, "owner");
    let mob = vm.client_mob(client).unwrap();
    let button = create(&mut vm, "/obj/token");
    vm.set_var(&Value::Ref(button), "screen_loc", Value::str("1,1")).unwrap();
    vm.set_var(&Value::Ref(client), "screen", Value::list(vec![Value::Ref(button)])).unwrap();
    view(&mut vm, client, &rx);
    let number = wire(&vm, client, button);
    // Recorded from the 516.1689 client engine: a click on a screen object has no location.
    let click = |number: u32| [
        &[3, 0, 255, 255, 1][..], &number.to_le_bytes(), &[3, 0, 0, 255, 255, 0, 0, 2],
        b"mapwindow.map\0\x02icon-x=5;icon-y=14;left=1;screen-loc=7:29,1:20\0",
    ].concat();
    let press = |vm: &mut Vm, number| {
        let msg = crate::byond_native::client_input(2, &click(number)).unwrap();
        vm.handle_input(client, &msg.to_string());
        (vm.get_var(&Value::Ref(client), "clicks").unwrap().as_num().unwrap(), msg)
    };
    let (clicks, msg) = press(&mut vm, number);
    assert_eq!(clicks, 1.);
    assert_eq!(vm.describe_native_click(client, mob, &msg, None), format!(
        r#"native_click passed on: {{"kind":"ref","id":{number}}} is /obj/token own=false screen=true view=true visible=true"#
    ));
    vm.set_var(&Value::Ref(client), "screen", Value::Null).unwrap();
    view(&mut vm, client, &rx);
    let (clicks, msg) = press(&mut vm, number);
    assert_eq!(clicks, 1.);
    let line = vm.describe_native_click(client, mob, &msg, Some("target"));
    assert!(line.starts_with("native_click REFUSED for its target"), "{line}");
}

#[test]
fn client_settings_report_the_mouse_hooks_and_command_the_world_defines() {
    // DD 516.1689 records for ddcap rooms v1, v2, v4, x1, x3 and an empty-bodied client pair.
    for (hooks, head) in [
        ("", "00000101000100000100000000210000"),
        ("/atom/DblClick()\n    return\n/atom/Click()\n    return", "0101010100010000010000000c210000"),
        ("/client/DblClick(o,l,c,p)\n    ..()", "00010101000100000100000008210000"),
        ("/turf/DblClick()\n    return", "00010101000100000100000008210000"),
        ("/client/Click()\n/client/DblClick()", "0101010100010000010000000c210000"),
        ("/client/Command(t)\n    ..()", "00000101000100000100000000610000"),
        ("/client/foo\n/client/foo/Command(t)\n    ..()", "00000101000100000100000000610000"),
        ("/atom/MouseEntered()\n    ..()\n/atom/MouseWheel()\n    ..()\n/atom/MouseMove()\n    ..()", "00000101000100000100000000210000"),
        (
            "/atom/MouseEntered()\n    ..()\n/atom/Click()\n    ..()\n/atom/MouseWheel()\n    ..()\n/atom/MouseDrop()\n    ..()\n\
             /client/MouseDown()\n    ..()\n/client/MouseUp()\n    ..()\n/client/MouseDrag()\n    ..()\n/client/MouseDrop()\n    ..()\n\
             /client/Click()\n    ..()",
            "0100010100010000010000000421e001",
        ),
        ("/client/show_popup_menus = 0", "00000101000100000100000000210010"),
        ("/client/preload_rsc = 0", "00000101000101000100000000290000"),
        ("/client/preload_rsc = null", "00000101000101000100000000290000"),
        ("/client/preload_rsc = 1", "00000101000100000100000000210000"),
        ("/client/preload_rsc = 2", "00000101000100010100000000310000"),
        ("/client/preload_rsc = \"http://127.0.0.1:9/a.zip\"", "00000101000101000100000000290000"),
    ] {
        let (_root, vm) = hook_room(hooks);
        let settings = crate::byond_native::client_settings(1, 0, vm.native_client_caps(), "");
        assert_eq!(hex(&settings[..16]), head, "{hooks}");
    }
}

#[test]
fn runtime_show_popup_menus_resends_client_settings() {
    // DD 516.1689 room c_popup_rt, resource count 0 here
    let (_root, mut vm) = hook_room("/atom/DblClick()\n    return");
    let (client, rx) = connect(&mut vm, "popup");
    let settings = |frames: Vec<(u16, Vec<u8>)>| -> Vec<String> {
        frames.into_iter().filter(|(t, _)| *t == crate::byond_native::T_CLIENT_SETTINGS).map(|(_, b)| hex(&b[..16])).collect()
    };
    assert!(settings(view(&mut vm, client, &rx)).is_empty());
    vm.set_var(&Value::Ref(client), "show_popup_menus", Value::Num(0.)).unwrap();
    assert_eq!(settings(view(&mut vm, client, &rx)), ["00010101000100000000000008210010"]);
    assert!(settings(view(&mut vm, client, &rx)).is_empty());
    vm.set_var(&Value::Ref(client), "show_popup_menus", Value::Num(1.)).unwrap();
    assert_eq!(settings(view(&mut vm, client, &rx)), ["00010101000100000000000008210000"]);
}

#[test]
fn a_resource_package_url_set_at_runtime_reaches_the_client() {
    // DD 516.1689: a new URL or its removal resends the record, the same URL does not.
    let (_root, mut vm) = hook_room("/client/New()\n    preload_rsc = \"http://127.0.0.1:9/a.zip\"\n    return ..()");
    let (client, rx) = connect(&mut vm, "package");
    let packages = |frames: Vec<(u16, Vec<u8>)>| -> Vec<String> {
        frames.into_iter().filter(|(t, _)| *t == crate::byond_native::T_CLIENT_SETTINGS).map(|(_, b)| {
            assert_eq!(hex(&b[..16]), "00000101000100000000000000210000");
            String::from_utf8(b[22..].split(|&c| c == 0).next().unwrap().to_vec()).unwrap()
        }).collect()
    };
    assert_eq!(packages(view(&mut vm, client, &rx)), ["http://127.0.0.1:9/a.zip"]);
    for (value, sent) in [
        (Value::str("http://127.0.0.1:9/a.zip"), &[][..]),
        (Value::str("http://127.0.0.1:9/b.zip"), &["http://127.0.0.1:9/b.zip"][..]),
        (Value::Num(0.), &[""][..]),
    ] {
        vm.set_var(&Value::Ref(client), "preload_rsc", value).unwrap();
        assert_eq!(packages(view(&mut vm, client, &rx)), sent);
    }
}

#[test]
fn compiled_show_popup_menus_is_not_resent_after_login() {
    let (_root, mut vm) = hook_room("/client/show_popup_menus = 0");
    let (client, rx) = connect(&mut vm, "popup");
    let frames = view(&mut vm, client, &rx);
    assert!(!frames.iter().any(|(t, _)| *t == crate::byond_native::T_CLIENT_SETTINGS));
}

#[test]
fn preload_rsc_url_validation_sanitizes_invalid_urls_and_keeps_https() {
    assert_eq!(validate_preload_rsc_url("file:///etc/passwd"), "");
    assert_eq!(validate_preload_rsc_url(r"\\host\share\pkg.zip"), "");
    assert_eq!(validate_preload_rsc_url("https://cdn.example.com/a.zip\r\nX-Injected: 1"), "");
    assert_eq!(validate_preload_rsc_url(&format!("https://cdn.example.com/{}", "a".repeat(4096))), "");
    assert_eq!(
        validate_preload_rsc_url("https://cdn.example.com/pkg.zip"),
        "https://cdn.example.com/pkg.zip"
    );

    let (_root, mut vm) = hook_room("");
    let (client, rx) = connect(&mut vm, "validate");
    let packages = |frames: Vec<(u16, Vec<u8>)>| -> Vec<String> {
        frames
            .into_iter()
            .filter(|(t, _)| *t == crate::byond_native::T_CLIENT_SETTINGS)
            .map(|(_, b)| String::from_utf8(b[22..].split(|&c| c == 0).next().unwrap().to_vec()).unwrap())
            .collect()
    };
    assert!(packages(view(&mut vm, client, &rx)).is_empty());

    for invalid in [
        "file:///etc/passwd",
        r"\\host\share\pkg.zip",
        "https://cdn.example.com/a.zip\r\nX-Bad: 1",
    ] {
        vm.set_var(&Value::Ref(client), "preload_rsc", Value::str(invalid)).unwrap();
        assert!(packages(view(&mut vm, client, &rx)).is_empty(), "invalid URL should stay empty: {invalid:?}");
    }

    vm.set_var(&Value::Ref(client), "preload_rsc", Value::str("https://cdn.example.com/pkg.zip")).unwrap();
    assert_eq!(packages(view(&mut vm, client, &rx)), ["https://cdn.example.com/pkg.zip"]);

    // Replacing a valid URL with an invalid URL clears it to "".
    vm.set_var(&Value::Ref(client), "preload_rsc", Value::str("file:///etc/passwd")).unwrap();
    assert_eq!(packages(view(&mut vm, client, &rx)), [""]);
}

#[test]
fn compiled_preload_rsc_url_is_not_resent_redundantly_post_ready() {
    let (_root, mut vm) = hook_room("/client/preload_rsc = \"https://cdn.example.com/pkg.zip\"");
    assert_eq!(vm.native_client_caps().resources, crate::byond_native::ResourceLoading::OnDemand);
    assert_eq!(vm.native_compiled_resource_package(), "https://cdn.example.com/pkg.zip");

    let (client, rx) = connect(&mut vm, "compiled");
    let packages = |frames: Vec<(u16, Vec<u8>)>| -> Vec<String> {
        frames
            .into_iter()
            .filter(|(t, _)| *t == crate::byond_native::T_CLIENT_SETTINGS)
            .map(|(_, b)| String::from_utf8(b[22..].split(|&c| c == 0).next().unwrap().to_vec()).unwrap())
            .collect()
    };
    // Already advertised in initial pre-READY Msg 59; must not be resent post-READY.
    assert!(packages(view(&mut vm, client, &rx)).is_empty());

    // Changing at runtime resends only when the validated URL actually changes.
    vm.set_var(&Value::Ref(client), "preload_rsc", Value::str("https://cdn.example.com/v2.zip")).unwrap();
    assert_eq!(packages(view(&mut vm, client, &rx)), ["https://cdn.example.com/v2.zip"]);
    vm.set_var(&Value::Ref(client), "preload_rsc", Value::Num(0.)).unwrap();
    assert_eq!(packages(view(&mut vm, client, &rx)), [""]);

    // If /client/New() clears a compiled preload_rsc URL, the first post-READY view clears it.
    let (_root, mut vm) = hook_room(
        "/client/preload_rsc = \"https://cdn.example.com/pkg.zip\"\n/client/New()\n    preload_rsc = 0\n    return ..()",
    );
    let (client, rx) = connect(&mut vm, "cleared");
    assert_eq!(packages(view(&mut vm, client, &rx)), [""]);
}

fn hook_room(hooks: &str) -> (tempfile::TempDir, Vm) {
    let root = tempfile::tempdir().unwrap();
    let dme = root.path().join("room.dme");
    std::fs::write(
        &dme,
        format!("/client/authenticate = 0\n/world\n    maxx = 5\n    maxy = 5\n    view = 2\n/mob/Login()\n    ..()\n    loc = locate(2,2,1)\n{hooks}\n"),
    )
    .unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, root.path().into(), Default::default());
    vm.boot(&[]).unwrap();
    (root, vm)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

const VERB_ROOM: &str = r#"
/client/authenticate = 0
/world
    maxx = 20
    maxy = 20
    view = 5
/turf/icon = 'equipment.dmi'
/obj/thing/icon = 'equipment.dmi'
/mob/icon = 'equipment.dmi'
/mob/other
/mob/var/hits = ""
/atom/verb/examine_ctx()
    set name = "Examine"
    set src in world
    var/mob/M = usr
    M.hits += "examine [name];"
/atom/verb/secret()
    set hidden = 1
    set src in world
    var/mob/M = usr
    M.hits += "secret;"
/obj/thing/verb/poke()
    set src in view()
    var/mob/M = usr
    M.hits += "poke;"
/mob/other/verb/hug()
    set src in oview(1)
    var/mob/M = usr
    M.hits += "hug;"
/mob/verb/greet(mob/A in oview(3))
    hits += "greet [A.name];"
/mob/Login()
    ..()
    loc = locate(10, 10, 1)
    name = "ME"
"#;

fn verb_names(frames: &[(u16, Vec<u8>)]) -> HashMap<u16, String> {
    frames.iter().filter(|(t, _)| *t == 17).map(|(_, b)| {
        let end = 2 + b[2..].iter().position(|&c| c == 0).unwrap();
        (u16::from_le_bytes([b[0], b[1]]), String::from_utf8(b[2..end].to_vec()).unwrap())
    }).collect()
}

fn appearance_verbs(frames: &[(u16, Vec<u8>)], names: &HashMap<u16, String>) -> Vec<(String, Vec<String>)> {
    fn take_cstr(s: &mut &[u8]) -> String {
        let end = s.iter().position(|&b| b == 0).unwrap();
        let out = String::from_utf8_lossy(&s[..end]).into_owned();
        *s = &s[end + 1..];
        out
    }
    frames.iter().filter(|(t, _)| *t == T_APPEARANCE).map(|(_, body)| {
        let mut s = &body[4..];
        let name = take_cstr(&mut s);
        s = &s[5..];
        for _ in 0..3 { take_cstr(&mut s); }
        s = &s[20..];
        let count = usize::from(u16::from_le_bytes([s[0], s[1]]));
        let verbs = (0..count).map(|i| names[&u16::from_le_bytes([s[2 + 2 * i], s[3 + 2 * i]])].clone()).collect();
        (name, verbs)
    }).collect()
}

fn invoke(vm: &mut Vm, client: ObjId, wire: &[u8]) {
    let msg = crate::byond_native::verb_invocation(wire).unwrap();
    vm.handle_input(client, &msg.to_string());
}

fn verb_call(id: u16, src_kind: u8, src: [u8; 4], args: &[u8]) -> Vec<u8> {
    let mut wire = vec![2, 0];
    wire.extend(id.to_le_bytes());
    wire.push(src_kind);
    wire.extend(src);
    wire.push(u8::from(!args.is_empty()));
    wire.extend(args);
    wire
}

#[test]
fn verb_definitions_match_dreamdaemon_masks_ranges_and_sources() {
    let (_root, vm) = room_from(r#"
/obj/thing
/mob/other
/mob/verb/a_view(atom/A as mob|obj|turf in view())
/mob/verb/b_plain(atom/A as mob|obj|turf)
/mob/verb/c_world(atom/A as mob|obj|turf in world)
/mob/verb/d_oview(atom/A as mob|obj|turf in oview())
/mob/verb/e_view1(atom/A as mob|obj|turf in view(1))
/mob/verb/f_range(atom/A as mob|obj|turf in range(7))
/mob/verb/g_obj(A as obj)
/mob/verb/h_list(A in list(1,2))
/mob/verb/i_text(A as text)
/mob/verb/j_typed(obj/A in view())
/mob/verb/k_oview3(mob/A in oview(3))
/obj/thing/verb/l_poke()
    set src in view()
/obj/thing/verb/m_poke1()
    set src in oview(1)
/mob/verb/n_hidden(atom/A as mob|obj|turf in view())
    set popup_menu = 0
/mob/verb/a_atom_world(var/atom/T in world)
/mob/verb/b_mob_view(var/mob/T in view(3))
/mob/verb/c_untyped_world(T in world)
/mob/verb/d_noarg_type(var/atom/T)
/mob/verb/f_obj_world(var/obj/T in world)
/mob/verb/g_turf_world(var/turf/T in world)
/mob/verb/h_movable_world(var/atom/movable/T in world)
/atom/verb/examine_ctx()
    set name = "Examine"
    set src in world
/obj/thing/verb/poke()
    set src in view()
/mob/other/verb/hug()
    set src in oview(1)
/turf/verb/t_default()
"#);
    // Type-17 bodies from DreamDaemon 516.1689 (ddcap rooms v6, y1, x5).
    for (owner, verb, dd) in [
        ("/mob", "n_hidden", "0f006e2068696464656e000000ff004401230000007d01"),
        ("/mob", "k_oview3", "0e006b206f7669657733000000ff000401010000000302"),
        ("/mob", "j_typed", "0d006a207479706564000000ff000401020000007d01"),
        ("/mob", "i_text", "0c00692074657874000000ff000401040000007d01"),
        ("/mob", "h_list", "0b0068206c697374000000ff000401000000000040"),
        ("/mob", "g_obj", "090067206f626a000000ff000401020000007d01"),
        ("/mob", "f_range", "0800662072616e6765000000ff000401230000000705"),
        ("/mob", "e_view1", "070065207669657731000000ff000401230000000101"),
        ("/mob", "d_oview", "060064206f76696577000000ff000401230000007d02"),
        ("/mob", "c_world", "05006320776f726c64000000ff000401230000007f10"),
        ("/mob", "b_plain", "04006220706c61696e000000ff000401230000007d01"),
        ("/mob", "a_view", "0300612076696577000000ff000401230000007d01"),
        ("/obj/thing", "m_poke1", "01006d20706f6b653100000001020400"),
        ("/obj/thing", "l_poke", "00006c20706f6b650000007d010400"),
        ("/mob", "h_movable_world", "060068206d6f7661626c6520776f726c64000000ff000401030000007f10"),
        ("/mob", "g_turf_world", "050067207475726620776f726c64000000ff000401200000007f10"),
        ("/mob", "f_obj_world", "040066206f626a20776f726c64000000ff000401020000007f10"),
        ("/mob", "d_noarg_type", "030064206e6f6172672074797065000000ff000401230100007d01"),
        ("/mob", "c_untyped_world", "02006320756e747970656420776f726c64000000ff000401230100007f10"),
        ("/mob", "b_mob_view", "010062206d6f622076696577000000ff000401010000000301"),
        ("/mob", "a_atom_world", "0000612061746f6d20776f726c64000000ff000401230100007f10"),
        ("/atom", "examine_ctx", "03004578616d696e650000007f100400"),
        ("/obj/thing", "poke", "0000706f6b650000007d010400"),
        ("/mob/other", "hug", "010068756700000001020400"),
    ] {
        let dd: Vec<u8> = (0..dd.len()).step_by(2).map(|i| u8::from_str_radix(&dd[i..i + 2], 16).unwrap()).collect();
        let owner = vm.find_type(owner).unwrap();
        let native = vm.native_verb(verb.into(), owner, vm.kind_of_type(owner)).unwrap();
        assert_eq!(native.definition(u16::from_le_bytes([dd[0], dd[1]]), 0), dd, "{verb}");
    }
    let turf = vm.find_type("/turf").unwrap();
    let default_turf = vm.native_verb("t_default".into(), turf, Kind::Turf).unwrap();
    assert_eq!(default_turf.src, [0, 1]);
}

#[test]
fn atoms_carry_their_usable_verbs_like_dreamdaemon() {
    let (_root, mut vm) = room_from(VERB_ROOM);
    let (client, rx) = connect(&mut vm, "viewer");
    let thing = create(&mut vm, "/obj/thing");
    vm.relocate(thing, vm.grid.get(&(11, 10, 1)).copied());
    let other = create(&mut vm, "/mob/other");
    vm.relocate(other, vm.grid.get(&(9, 10, 1)).copied());
    let frames = view(&mut vm, client, &rx);
    let names = verb_names(&frames);
    let apps = appearance_verbs(&frames, &names);
    let verbs_of = |name: &str| apps.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone()).unwrap();
    // DD x5: thing 0,3 (poke, Examine), other 1,3 (hug, Examine), turf and area 3.
    assert_eq!(verbs_of("thing"), ["poke", "Examine"]);
    assert_eq!(verbs_of("other"), ["hug", "Examine"]);
    assert_eq!(verbs_of("turf"), ["Examine"]);
    assert_eq!(verbs_of("area"), ["Examine"]);
    assert!(verbs_of("ME").contains(&"Examine".to_string()));

    // DD 516.1689 also lists hug (oview(1)) from four tiles away and sends nothing new as it comes near.
    vm.relocate(other, vm.grid.get(&(7, 10, 1)).copied());
    assert!(!view(&mut vm, client, &rx).iter().any(|(t, _)| *t == T_APPEARANCE));
}

#[test]
fn object_verb_calls_are_checked_against_source_range_hidden_and_argument_type() {
    let (_root, mut vm) = room_from(VERB_ROOM);
    let (client, rx) = connect(&mut vm, "viewer");
    let mob = vm.client_mob(client).unwrap();
    let thing = create(&mut vm, "/obj/thing");
    vm.relocate(thing, vm.grid.get(&(11, 10, 1)).copied());
    let other = create(&mut vm, "/mob/other");
    vm.relocate(other, vm.grid.get(&(9, 10, 1)).copied());
    let names = verb_names(&view(&mut vm, client, &rx));
    let id = |name: &str| *names.iter().find(|(_, n)| n.as_str() == name).unwrap().0;
    let hits = |vm: &mut Vm| {
        let v = vm.get_var(&Value::Ref(mob), "hits").unwrap();
        let text = vm.flat(&v).to_string();
        vm.set_var(&Value::Ref(mob), "hits", Value::str("")).unwrap();
        text
    };
    let wires = [mob, thing, other].map(|id| (id, wire(&vm, client, id).to_le_bytes()));
    let obj_ref = |id: ObjId| wires.iter().find(|(o, _)| *o == id).unwrap().1;
    let mob_arg = |id: ObjId| { let mut a = vec![0, 2]; a.extend(obj_ref(id)); a };
    let obj_arg = |id: ObjId| { let mut a = vec![0, 1]; a.extend(obj_ref(id)); a };
    let area = vm.grid.get(&(10, 10, 1)).and_then(|&t| vm.obj(t)).and_then(|t| t.loc).unwrap();

    invoke(&mut vm, client, &verb_call(id("poke"), 1, obj_ref(thing), &[]));
    invoke(&mut vm, client, &verb_call(id("hug"), 2, obj_ref(other), &[]));
    invoke(&mut vm, client, &verb_call(id("Examine"), 3, [11, 0, 9, 0], &[]));
    invoke(&mut vm, client, &verb_call(id("greet"), 2, obj_ref(mob), &mob_arg(other)));
    invoke(&mut vm, client, &verb_call(id("Examine"), 4, area.0.to_le_bytes(), &[]));
    assert_eq!(hits(&mut vm), "poke;hug;examine turf;greet other;examine area;");

    invoke(&mut vm, client, &verb_call(id("secret"), 1, obj_ref(thing), &[]));
    invoke(&mut vm, client, &verb_call(id("poke"), 2, obj_ref(other), &[]));
    invoke(&mut vm, client, &verb_call(id("greet"), 2, obj_ref(other), &mob_arg(other)));
    invoke(&mut vm, client, &verb_call(id("greet"), 2, obj_ref(mob), &obj_arg(thing)));
    assert_eq!(hits(&mut vm), "", "hidden, foreign or usr-only verbs and wrong argument types are refused");

    vm.relocate(other, vm.grid.get(&(7, 10, 1)).copied());
    view(&mut vm, client, &rx);
    invoke(&mut vm, client, &verb_call(id("hug"), 2, obj_ref(other), &[]));
    invoke(&mut vm, client, &verb_call(id("greet"), 2, obj_ref(mob), &mob_arg(other)));
    assert_eq!(hits(&mut vm), "greet other;");

    vm.relocate(other, vm.grid.get(&(6, 10, 1)).copied());
    view(&mut vm, client, &rx);
    invoke(&mut vm, client, &verb_call(id("greet"), 2, obj_ref(mob), &mob_arg(other)));
    invoke(&mut vm, client, &verb_call(id("Examine"), 2, obj_ref(other), &[]));
    assert_eq!(hits(&mut vm), "examine other;", "greet needs oview(3)");
}

#[test]
fn native_verb_enforces_in_list_nullability_typed_anything_and_subtype_overrides() {
    let (_root, mut vm) = room_from(r#"
/client/authenticate = 0
/world
    maxx = 20
    maxy = 20
    view = 5
/turf/icon = 'equipment.dmi'
/obj/base
    name = "base"
    icon = 'equipment.dmi'
/obj/base/verb/poke(atom/A in view())
    set src in view()
    var/mob/M = usr
    M.hits += "base [A.name];"
/obj/base/secret_sub
    name = "secret_sub"
/obj/base/secret_sub/poke(atom/A in view())
    set hidden = 1
    var/mob/M = usr
    M.hits += "secret_sub [A.name];"
/obj/base/tight_sub
    name = "tight_sub"
/obj/base/tight_sub/poke(mob/M in view())
    var/mob/U = usr
    U.hits += "tight [M.name];"
/atom/verb/examine_area()
    set src in world
    var/mob/M = usr
    M.hits += "area [name];"
/mob/icon = 'equipment.dmi'
/mob/other
    name = "other"
/mob/var/hits = ""
/mob/verb/pick(choice in list("a", "b"))
    hits += "pick [choice];"
/mob/verb/pick_num(n in list(1, 2))
    hits += "pick_num [n];"
/mob/verb/say_text(t as text)
    hits += "say [t];"
/mob/verb/opt_text(t as null|text)
    hits += "opt [isnull(t) ? "null" : t];"
/mob/verb/touch_mob(mob/M as anything)
    hits += "touch [isnull(M) ? "null" : M.name];"
/mob/Login()
    ..()
    loc = locate(10, 10, 1)
    name = "ME"
"#);
    let (client, rx) = connect(&mut vm, "sec");
    let mob = vm.client_mob(client).unwrap();
    let base = create(&mut vm, "/obj/base");
    let secret_sub = create(&mut vm, "/obj/base/secret_sub");
    let tight_sub = create(&mut vm, "/obj/base/tight_sub");
    let other = create(&mut vm, "/mob/other");
    vm.relocate(base, vm.grid.get(&(11, 10, 1)).copied());
    vm.relocate(secret_sub, vm.grid.get(&(12, 10, 1)).copied());
    vm.relocate(tight_sub, vm.grid.get(&(9, 10, 1)).copied());
    vm.relocate(other, vm.grid.get(&(10, 11, 1)).copied());

    let frames = view(&mut vm, client, &rx);
    let names = verb_names(&frames);
    let apps = appearance_verbs(&frames, &names);
    let verbs_of = |name: &str| apps.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone()).unwrap();
    assert!(verbs_of("base").contains(&"poke".to_string()));
    assert!(!verbs_of("secret_sub").contains(&"poke".to_string()), "subtype set hidden = 1 must not be advertised");
    assert!(verbs_of("tight_sub").contains(&"poke".to_string()));

    let verb_id_for = |vm: &Vm, owner_path: &str, proc_name: &str| -> u16 {
        let owner = vm.find_type(owner_path).unwrap();
        let native = vm.clients[&client].native.as_ref().unwrap();
        native
            .verbs
            .iter()
            .enumerate()
            .find(|(_, v)| v.proc == proc_name && v.owner == owner)
            .map(|(i, _)| FIRST_VERB + i as u16)
            .unwrap()
    };
    let hits = |vm: &mut Vm| {
        let v = vm.get_var(&Value::Ref(mob), "hits").unwrap();
        let text = vm.flat(&v).to_string();
        vm.set_var(&Value::Ref(mob), "hits", Value::str("")).unwrap();
        text
    };
    let wires = [mob, base, secret_sub, tight_sub, other].map(|id| (id, wire(&vm, client, id).to_le_bytes()));
    let obj_ref = |id: ObjId| wires.iter().find(|(o, _)| *o == id).unwrap().1;
    let text_arg = |s: &str| { let mut a = vec![2]; a.extend(s.as_bytes()); a.push(0); a };
    let num_arg = |n: f32| { let mut a = vec![1]; a.extend(n.to_le_bytes()); a };
    let null_arg = || vec![0, 0, 0, 0, 0, 0];
    let mob_arg = |id: ObjId| { let mut a = vec![0, 2]; a.extend(obj_ref(id)); a };
    let obj_arg = |id: ObjId| { let mut a = vec![0, 1]; a.extend(obj_ref(id)); a };
    let turf_arg = || vec![0, 3, 10, 0, 9, 0];

    let pick_id = verb_id_for(&vm, "/mob", "pick");
    let pick_num_id = verb_id_for(&vm, "/mob", "pick_num");
    let say_id = verb_id_for(&vm, "/mob", "say_text");
    let opt_id = verb_id_for(&vm, "/mob", "opt_text");
    let touch_id = verb_id_for(&vm, "/mob", "touch_mob");
    let base_poke_id = verb_id_for(&vm, "/obj/base", "poke");
    let tight_poke_id = verb_id_for(&vm, "/obj/base/tight_sub", "poke");
    let examine_area_id = verb_id_for(&vm, "/atom", "examine_area");
    assert_ne!(base_poke_id, tight_poke_id);

    // (a) Unlisted string/number rejected on in list(...), listed accepted.
    invoke(&mut vm, client, &verb_call(pick_id, 2, obj_ref(mob), &text_arg("evil")));
    invoke(&mut vm, client, &verb_call(pick_id, 2, obj_ref(mob), &num_arg(1.)));
    invoke(&mut vm, client, &verb_call(pick_id, 2, obj_ref(mob), &null_arg()));
    assert_eq!(hits(&mut vm), "");
    invoke(&mut vm, client, &verb_call(pick_id, 2, obj_ref(mob), &text_arg("a")));
    assert_eq!(hits(&mut vm), "pick a;");

    invoke(&mut vm, client, &verb_call(pick_num_id, 2, obj_ref(mob), &num_arg(99.)));
    invoke(&mut vm, client, &verb_call(pick_num_id, 2, obj_ref(mob), &text_arg("1")));
    invoke(&mut vm, client, &verb_call(pick_num_id, 2, obj_ref(mob), &null_arg()));
    assert_eq!(hits(&mut vm), "");
    invoke(&mut vm, client, &verb_call(pick_num_id, 2, obj_ref(mob), &num_arg(2.)));
    assert_eq!(hits(&mut vm), "pick_num 2;");

    // (b) null rejected on non-nullable param, accepted on nullable param.
    invoke(&mut vm, client, &verb_call(say_id, 2, obj_ref(mob), &null_arg()));
    assert_eq!(hits(&mut vm), "");
    invoke(&mut vm, client, &verb_call(opt_id, 2, obj_ref(mob), &null_arg()));
    assert_eq!(hits(&mut vm), "opt null;");

    // (c) Typed `mob/M as anything` rejects non-mob refs, turfs, text, and nums; accepts mob and null.
    invoke(&mut vm, client, &verb_call(touch_id, 2, obj_ref(mob), &obj_arg(base)));
    invoke(&mut vm, client, &verb_call(touch_id, 2, obj_ref(mob), &turf_arg()));
    invoke(&mut vm, client, &verb_call(touch_id, 2, obj_ref(mob), &text_arg("ME")));
    invoke(&mut vm, client, &verb_call(touch_id, 2, obj_ref(mob), &num_arg(1.)));
    assert_eq!(hits(&mut vm), "");
    invoke(&mut vm, client, &verb_call(touch_id, 2, obj_ref(mob), &mob_arg(other)));
    invoke(&mut vm, client, &verb_call(touch_id, 2, obj_ref(mob), &null_arg()));
    assert_eq!(hits(&mut vm), "touch other;touch null;");

    // (d) Subtype hidden override refuses spoofed base verb ID; subtype tighter param enforces mob/M.
    invoke(&mut vm, client, &verb_call(base_poke_id, 1, obj_ref(secret_sub), &mob_arg(other)));
    invoke(&mut vm, client, &verb_call(tight_poke_id, 1, obj_ref(tight_sub), &obj_arg(base)));
    invoke(&mut vm, client, &verb_call(base_poke_id, 1, obj_ref(tight_sub), &obj_arg(base)));
    assert_eq!(hits(&mut vm), "");
    invoke(&mut vm, client, &verb_call(tight_poke_id, 1, obj_ref(tight_sub), &mob_arg(other)));
    assert_eq!(hits(&mut vm), "tight other;");

    // Invisible area is rejected by resolve_native_ref("area").
    let area = vm.grid.get(&(10, 10, 1)).and_then(|&t| vm.obj(t)).and_then(|t| t.loc).unwrap();
    vm.set_var(&Value::Ref(area), "invisibility", Value::Num(50.)).unwrap();
    view(&mut vm, client, &rx);
    invoke(&mut vm, client, &verb_call(examine_area_id, 4, area.0.to_le_bytes(), &[]));
    assert_eq!(hits(&mut vm), "");
}

#[test]
fn a_step_sends_one_object_and_one_mob_message() {
    let (_root, mut vm) = room();
    let (client, rx) = connect(&mut vm, "owner");
    let mob = vm.client_mob(client).unwrap();
    vm.relocate(mob, Some(*vm.grid.get(&(10, 1, 1)).unwrap()));
    let npc = create(&mut vm, "/mob");
    for id in [mob, npc] { vm.set_var(&Value::Ref(id), "icon", Value::Resource("equipment.dmi".into())).unwrap(); }
    vm.relocate(npc, Some(*vm.grid.get(&(12, 1, 1)).unwrap()));
    for x in 1..=25 {
        let token = create(&mut vm, "/obj/token");
        vm.relocate(token, Some(*vm.grid.get(&(x, 1, 1)).unwrap()));
    }
    let entry = view(&mut vm, client, &rx);
    assert_eq!(entry.iter().filter(|f| f.0 == 9).count(), 1);
    step(&mut vm, mob, 1, 0);
    step(&mut vm, npc, 1, 0);
    let frames = view(&mut vm, client, &rx);
    let count = |kind| frames.iter().filter(|f| f.0 == kind).count();
    assert_eq!((count(T_OBJ_POSITION), count(T_MOB_POSITION), count(9)), (1, 1, 0));
    assert_eq!((section(&frames, T_OBJ_POSITION, 0).len(), section(&frames, T_OBJ_POSITION, 1).len()), (1, 1));
    // The camera shares the message with the body it follows, which comes first.
    let mobs: Vec<u32> = section(&frames, T_MOB_POSITION, 1).iter().map(|r| r.0).collect();
    assert_eq!(mobs, [wire(&vm, client, mob), wire(&vm, client, npc)]);
    let body = &frames.iter().find(|f| f.0 == T_MOB_POSITION).unwrap().1;
    assert_eq!(body[..5], [0x0b, 10, 0, 10, 0]);
    // Only the position changed.
    assert!([3, 4, 5].iter().all(|&n| section(&frames, T_MOB_POSITION, n).is_empty()));
}

#[test]
fn nullspace_login_mob_receives_type_9_binding_upon_entering_map() {
    let (_root, mut vm) = room_from(r#"
/client/authenticate = 0
/world
    maxx = 20
    maxy = 20
    view = 5
/turf/icon = 'equipment.dmi'
/mob/icon = 'equipment.dmi'
/mob/Login()
    ..()
    loc = null
"#);
    let (client, rx) = connect(&mut vm, "lobby");
    let mob = vm.client_mob(client).unwrap();
    assert_eq!(vm.coords(mob), None);

    // First view update in nullspace cannot bind a map mob yet.
    let initial = view(&mut vm, client, &rx);
    assert_eq!(initial.iter().filter(|f| f.0 == 9).count(), 0);

    // Relocating onto the map must emit Type 9 mob binding immediately on arrival.
    vm.relocate(mob, Some(*vm.grid.get(&(10, 10, 1)).unwrap()));
    let arrived = view(&mut vm, client, &rx);
    let bindings: Vec<&Vec<u8>> = arrived.iter().filter(|f| f.0 == 9).map(|(_, b)| b).collect();
    assert_eq!(bindings.len(), 1);
    let mob_wire = wire(&vm, client, mob);
    assert_eq!(&bindings[0][..4], &mob_wire.to_le_bytes());

    // Subsequent movement does not re-emit Type 9 for the already-bound mob.
    step(&mut vm, mob, 1, 0);
    let stepped = view(&mut vm, client, &rx);
    assert_eq!(stepped.iter().filter(|f| f.0 == 9).count(), 0);
}

#[test]
fn turf_visuals_flushes_before_exceeding_frame_byte_cap() {
    let empty = visual::Membership::default();
    let big_members: visual::MemberList = (0..4000u32).map(|i| (2, i)).collect();
    let entries: visual::Membership = [
        (visual::Owner::Turf([1, 1, 0]), (1, big_members.clone())),
        (visual::Owner::Turf([2, 1, 0]), (2, big_members)),
    ].into_iter().collect();
    let mut objects = streams::Stream::new(T_OBJ_POSITION, None);
    let mut mobs = streams::Stream::new(T_MOB_POSITION, None);
    let mut turfs = visual::TurfVisuals::default();
    visual::update(&empty, &entries, |_| true, &mut objects, &mut mobs, &mut turfs);
    let mut frames = Vec::new();
    turfs.finish(&mut frames);
    assert_eq!(frames.len(), 2);
    assert!(frames.iter().all(|(kind, body)| *kind == 216 && body.len() <= 2 + 32 * 1024));
}

#[test]
fn a_movables_pixel_offsets_leave_its_appearance() {
    let (_root, mut vm) = room();
    let (client, rx) = connect(&mut vm, "owner");
    let token = create(&mut vm, "/obj/token");
    vm.relocate(token, Some(*vm.grid.get(&(3, 1, 1)).unwrap()));
    let tile = *vm.grid.get(&(2, 1, 1)).unwrap();
    vm.set_var(&Value::Ref(token), "pixel_x", Value::Num(5.)).unwrap();
    vm.set_var(&Value::Ref(token), "pixel_z", Value::Num(-3.)).unwrap();
    let frames = view(&mut vm, client, &rx);
    let id = wire(&vm, client, token);
    let sent = |frames: &[_], n| section(frames, T_OBJ_POSITION, n).into_iter().find(|r| r.0 == id).map(|r| r.2);
    assert_eq!(sent(&frames, 5), Some(vec![5, 0, 0, 0, 0, 0, 0xfd, 0xff]));

    vm.set_var(&Value::Ref(token), "pixel_x", Value::Num(9.)).unwrap();
    let frames = view(&mut vm, client, &rx);
    assert_eq!(frames.iter().map(|f| f.0).collect::<Vec<_>>(), [T_OBJ_POSITION]);
    assert_eq!((sent(&frames, 4), sent(&frames, 5)), (None, Some(vec![9, 0, 0, 0, 0, 0, 0xfd, 0xff])));

    // A turf has no position record, its offset stays in the appearance.
    vm.set_var(&Value::Ref(tile), "pixel_x", Value::Num(5.)).unwrap();
    assert!(view(&mut vm, client, &rx).iter().any(|(kind, b)| *kind == T_APPEARANCE && b.ends_with(&[8, 5, 0, 0, 0, 0, 0, 0, 0])));
}

#[test]
fn step_offsets_and_animations_keep_raw_pixel_offsets_without_folding_or_snapping() {
    let (_root, mut vm) = room();
    let (client, rx) = connect(&mut vm, "animstep");
    let parse_ext_offsets_and_alpha = |body: &[u8]| -> (u32, Option<[i16; 4]>, Option<u8>) {
        let app_id = u32::from_le_bytes(body[..4].try_into().unwrap());
        let mut s = &body[4..];
        let skip_cstr = |s: &mut &[u8]| {
            let end = s.iter().position(|&b| b == 0).unwrap();
            *s = &s[end + 1..];
        };
        skip_cstr(&mut s); // name
        assert_eq!(s[0], 0);
        s = &s[5..]; // desc NUL + icon slot
        skip_cstr(&mut s); // icon_state
        skip_cstr(&mut s); // initial glyph
        skip_cstr(&mut s); // maptext
        s = &s[8 + 12..]; // maptext w/h/x/y + dir/flags/fixed/etc.
        let verbs = usize::from(u16::from_le_bytes(s[..2].try_into().unwrap()));
        s = &s[2 + verbs * 2..];
        let ov = usize::from(u16::from_le_bytes(s[..2].try_into().unwrap()));
        s = &s[2 + ov * 4..];
        let uv = usize::from(u16::from_le_bytes(s[..2].try_into().unwrap()));
        s = &s[2 + uv * 4 + 4..]; // underlays + layer f32
        skip_cstr(&mut s); // screen_loc
        let ext = if s[0] & 0x80 != 0 {
            let v = u32::from_le_bytes(s[..4].try_into().unwrap());
            s = &s[4..];
            v
        } else {
            let v = u32::from(s[0]);
            s = &s[1..];
            v
        };
        if ext & 2 != 0 { s = &s[1..]; }
        if ext & 4 != 0 { s = &s[1..]; }
        let offsets = if ext & 8 != 0 {
            let o = [0, 2, 4, 6].map(|i| i16::from_le_bytes(s[i..i + 2].try_into().unwrap()));
            s = &s[8..];
            Some(o)
        } else {
            None
        };
        if ext & 0x10 != 0 { s = &s[4..]; }
        if ext & 0x20 != 0 { s = &s[24..]; }
        let alpha = if ext & 0x40 != 0 { Some(s[3]) } else { None };
        (app_id, offsets, alpha)
    };

    // 1. Movable with both pixel_* and step_*: Section 5 carries raw pixel_*, Section 7 carries step_*.
    let stepped = create(&mut vm, "/obj/token");
    vm.relocate(stepped, Some(*vm.grid.get(&(3, 1, 1)).unwrap()));
    vm.set_var(&Value::Ref(stepped), "pixel_x", Value::Num(5.)).unwrap();
    vm.set_var(&Value::Ref(stepped), "pixel_y", Value::Num(-3.)).unwrap();
    vm.set_var(&Value::Ref(stepped), "step_x", Value::Num(7.)).unwrap();
    vm.set_var(&Value::Ref(stepped), "step_y", Value::Num(4.)).unwrap();

    let frames = view(&mut vm, client, &rx);
    let sid = wire(&vm, client, stepped);
    let sec = |frames: &[_], id, n| section(frames, T_OBJ_POSITION, n).into_iter().find(|r| r.0 == id).map(|r| r.2);
    assert_eq!(sec(&frames, sid, 5), Some(streams::tests::bytes("0500fdff00000000")));
    assert_eq!(sec(&frames, sid, 7), Some(streams::tests::bytes("0700040000000042")));
    let base_app_id = u32::from_le_bytes(sec(&frames, sid, 4).unwrap().try_into().unwrap());
    let apps: HashMap<u32, (Option<[i16; 4]>, Option<u8>)> = frames.iter()
        .filter(|(k, _)| *k == T_APPEARANCE)
        .map(|(_, b)| { let (id, off, a) = parse_ext_offsets_and_alpha(b); (id, (off, a)) })
        .collect();
    assert_eq!(apps[&base_app_id].0, None, "base movable type-38 must strip pixel offsets");

    // 2. animate(pixel_x = 20) on stepped movable: endpoints use raw pixel_x (5 -> 20) with no step_x jump.
    let start = vm.time;
    vm.set_var(&Value::Ref(stepped), "pixel_x", Value::Num(20.)).unwrap();
    vm.ext.animations.insert(stepped, vec![AnimTrack {
        parallel: false,
        start,
        loops: 1,
        steps: vec![AnimStep { time: 10., easing: 1, vars: vec![("x", json!(5), json!(20))] }],
    }].into());
    let frames = view(&mut vm, client, &rx);
    assert_eq!(sec(&frames, sid, 5), Some(streams::tests::bytes("1400fdff00000000")));
    assert_eq!(sec(&frames, sid, 7), None, "unchanged step_x/step_y must not resend");
    let anim = packets(&frames).into_iter().find(|p| (p.atom_kind, p.atom_id) == (2, sid)).unwrap();
    let apps: HashMap<u32, (Option<[i16; 4]>, Option<u8>)> = frames.iter()
        .filter(|(k, _)| *k == T_APPEARANCE)
        .map(|(_, b)| { let (id, off, a) = parse_ext_offsets_and_alpha(b); (id, (off, a)) })
        .collect();
    assert_eq!(apps[&anim.steps[0].from_app].0, Some([5, -3, 0, 0]));
    assert_eq!(apps[&anim.steps[0].to_app].0, Some([20, -3, 0, 0]));

    // 3. animate(alpha = 100) on an offset+stepped movable keeps raw pixel_x=6 in animation step appearances (no snap to 0 or 15).
    let faded = create(&mut vm, "/obj/token");
    vm.relocate(faded, Some(*vm.grid.get(&(2, 1, 1)).unwrap()));
    vm.set_var(&Value::Ref(faded), "pixel_x", Value::Num(6.)).unwrap();
    vm.set_var(&Value::Ref(faded), "step_x", Value::Num(9.)).unwrap();
    let _ = view(&mut vm, client, &rx);
    let fid = wire(&vm, client, faded);
    vm.set_var(&Value::Ref(faded), "alpha", Value::Num(100.)).unwrap();
    vm.ext.animations.insert(faded, vec![AnimTrack {
        parallel: false,
        start: vm.time,
        loops: 1,
        steps: vec![AnimStep { time: 10., easing: 1, vars: vec![("a", json!(255), json!(100))] }],
    }].into());
    let frames = view(&mut vm, client, &rx);
    let base_faded_app = u32::from_le_bytes(sec(&frames, fid, 4).unwrap().try_into().unwrap());
    let anim = packets(&frames).into_iter().find(|p| (p.atom_kind, p.atom_id) == (2, fid)).unwrap();
    let apps: HashMap<u32, (Option<[i16; 4]>, Option<u8>)> = frames.iter()
        .filter(|(k, _)| *k == T_APPEARANCE)
        .map(|(_, b)| { let (id, off, a) = parse_ext_offsets_and_alpha(b); (id, (off, a)) })
        .collect();
    assert_eq!(apps[&base_faded_app], (None, Some(100)));
    assert_eq!(apps[&anim.steps[0].from_app], (Some([6, 0, 0, 0]), None));
    assert_eq!(apps[&anim.steps[0].to_app], (Some([6, 0, 0, 0]), Some(100)));

    // 4. Clearing step_x/step_y back to 0 emits Section 7 with [0, 0, 32.0].
    vm.set_var(&Value::Ref(stepped), "step_x", Value::Num(0.)).unwrap();
    vm.set_var(&Value::Ref(stepped), "step_y", Value::Num(0.)).unwrap();
    let frames = view(&mut vm, client, &rx);
    assert_eq!(sec(&frames, sid, 7), Some(streams::tests::bytes("0000000000000042")));
}

struct Eye {
    _root: tempfile::TempDir,
    vm: Vm,
    client: ObjId,
    rx: Receiver<WsPayload>,
}

impl Eye {
    /// The room DreamDaemon 516.1689 was recorded in.
    fn new() -> Self {
        let (_root, mut vm) = room_from(r#"
/client/authenticate = 0
/world
    maxx = 40
    maxy = 40
    view = 4
/turf/icon = 'equipment.dmi'
/mob/icon = 'equipment.dmi'
/obj/car/icon = 'equipment.dmi'
/mob/Login()
    ..()
    loc = locate(15, 11, 1)
/client/proc/hide()
    mob.invisibility = 61
/client/proc/enter()
    mob.loc = new /obj/car(mob.loc)
/client/proc/trailer()
    var/obj/car/C = mob.loc
    C.loc = new /obj/car(C.loc)
/client/proc/look(x)
    pixel_x = x
/client/proc/slide()
    pixel_x = 12
    pixel_y = 3
    animate(src, pixel_x = 20, pixel_y = 5, time = 0.5, flags = ANIMATION_PARALLEL | ANIMATION_CONTINUE)
/client/proc/blink()
    animate(mob, pixel_x = 6, time = 0.5)
"#);
        let (client, rx) = connect(&mut vm, "driver");
        let mut eye = Self { _root, vm, client, rx };
        eye.see();
        eye
    }

    fn see(&mut self) -> Vec<(u16, Vec<u8>)> {
        view(&mut self.vm, self.client, &self.rx)
    }

    fn after(&mut self, name: &str, args: &[f32]) -> Vec<(u16, Vec<u8>)> {
        let args = args.iter().map(|&n| (None, Value::Num(n))).collect();
        self.vm.call_proc(Value::Ref(self.client), name, args, Value::Null).unwrap();
        self.see()
    }

    fn mob(&self) -> ObjId {
        self.vm.client_mob(self.client).unwrap()
    }
}

fn body(frames: &[(u16, Vec<u8>)], kind: u16) -> String {
    hex(&frames.iter().find(|f| f.0 == kind).unwrap_or_else(|| panic!("no {kind}")).1)
}

#[test]
fn the_camera_follows_a_player_who_cannot_see_themselves() {
    let mut eye = Eye::new();
    let mob = eye.mob();
    let me = wire(&eye.vm, eye.client, mob);
    let hidden = eye.after("hide", &[]);
    assert!(body(&hidden, 7).starts_with(&format!("010000000001{}", hex(&me.to_le_bytes()))));
    assert!(hidden.iter().any(|(kind, look)| *kind == T_APPEARANCE && hex(look).ends_with("00043d")));
    step(&mut eye.vm, mob, 1, 0);
    let walked = eye.see();
    assert!(body(&walked, 7).starts_with("0b0f000f00"));
    assert_eq!(positioned_ids(&walked), [me]);
}

#[test]
fn the_camera_sits_in_the_outermost_thing_a_player_is_inside() {
    let mut eye = Eye::new();
    let mob = eye.mob();
    let frames = eye.after("enter", &[]);
    let car = eye.vm.obj(mob).unwrap().loc.unwrap();
    let seat = |eye: &Eye, id| format!("070e000e000a000a000002{}03", hex(&wire(&eye.vm, eye.client, id).to_le_bytes()));
    assert!(body(&frames, 7).starts_with(&seat(&eye, car)));
    let frames = eye.after("trailer", &[]);
    let trailer = eye.vm.obj(car).unwrap().loc.unwrap();
    assert!(body(&frames, 7).starts_with(&seat(&eye, trailer)));
}

#[test]
fn a_client_pixel_offset_moves_the_camera_and_widens_the_view() {
    let mut eye = Eye::new();
    let frames = eye.after("look", &[10.]);
    assert_eq!(body(&frames, 62), "28002800160015000e000d00090009000200020003000200");
    let camera = body(&frames, 7);
    assert!(camera.starts_with("870e000e000a000a00"), "{camera}");
    assert!(camera.ends_with("300a0000000a000000000000000000000000000000000000"));
    // One tile too wide stays, more than that goes back.
    assert!(!eye.after("look", &[0.]).iter().any(|f| f.0 == 62));
    eye.after("look", &[70.]);
    let frames = eye.after("look", &[0.]);
    assert_eq!(body(&frames, 62), "28002800150015000d000d00090009000200020002000200");
}

#[test]
fn a_client_offset_animates_from_the_moment_it_is_set() {
    let mut eye = Eye::new();
    let frames = eye.after("slide", &[]);
    assert_eq!(body(&frames, 62), "28002800160016000e000e00090009000200020003000300");
    let camera = body(&frames, 7);
    assert!(camera.contains("301400050014000500"), "{camera}");
    let sent = body(&frames, 240);
    assert!(sent.starts_with("05000000000000000000000101"));
    assert!(sent.ends_with("0000003f010000000000010000000000"), "{sent}");
    let mut offsets: Vec<_> = frames.iter().filter(|(kind, look)| *kind == T_APPEARANCE && look[4..].starts_with(b"client\0"))
        .map(|(_, look)| hex(&look[look.len() - 9..])).collect();
    offsets.sort();
    assert_eq!(offsets, ["080c00030000000000", "081400050000000000"]);
}

#[test]
fn a_one_tick_animation_reaches_the_client_before_it_is_over() {
    let mut eye = Eye::new();
    let packets = packets(&eye.after("blink", &[]));
    assert_eq!((packets.len(), packets[0].elapsed_ds), (1, 0.));
}

#[test]
fn camera_glides_with_eye_and_encodes_all_animate_movement_and_perspective_modes() {
    let (_root, mut vm) = open_room("");
    let (client, rx) = connect(&mut vm, "camglide");
    let mob = vm.client_mob(client).unwrap();
    let _ = view(&mut vm, client, &rx);

    let eye_record = |frames: &[(u16, Vec<u8>)]| -> Option<(u8, [u8; 17])> {
        let body = &frames.iter().find(|(k, _)| *k == T_MOB_POSITION)?.1;
        let (header, _) = streams::tests::decode(T_MOB_POSITION, body);
        let flags = header[0];
        if flags & 6 == 0 {
            return None;
        }
        let mut at = 1 + 4 * (flags & 6).count_ones() as usize;
        at += if header[at] == 0 { 6 } else { 1 };
        Some((flags, header[at..at + 17].try_into().unwrap()))
    };

    // 1. Stationary glide_size change emits a type-7 camera record matching DreamDaemon 516.1689.
    vm.set_var(&Value::Ref(mob), "glide_size", Value::Num(8.)).unwrap();
    let frames = view(&mut vm, client, &rx);
    let (flags, rec) = eye_record(&frames).expect("stationary glide_size must emit camera record");
    assert_eq!(flags, 0x03);
    assert_eq!(&rec[..5], &[0x03, 0x06, 0x00, 0x00, 0x00]);
    assert_eq!(&rec[9..13], &8f32.to_le_bytes());
    assert_eq!(&rec[13..17], &32f32.to_le_bytes());

    // 2. All animate_movement values (0, 1, 2, 3) flow through native_motion -> encode_camera.
    for (i, (am, expected_byte)) in [(0., 0xc4u8), (1., 0x00), (2., 0x40), (3., 0x80)].into_iter().enumerate() {
        vm.set_var(&Value::Ref(mob), "animate_movement", Value::Num(am)).unwrap();
        let target = *vm.grid.get(&(21 + i as i32, 20, 1)).unwrap();
        vm.relocate(mob, Some(target));
        let frames = view(&mut vm, client, &rx);
        let (_, rec) = eye_record(&frames).expect("step must emit camera record");
        assert_eq!(rec[0], 0x03);
        assert_eq!(rec[1], 0x06);
        assert_eq!(rec[2], expected_byte, "animate_movement={am} wire byte mismatch");
        assert_eq!(&rec[9..13], &8f32.to_le_bytes());
    }

    // 3. Toggling EDGE_PERSPECTIVE (2) while stationary must emit a camera record with updated mode.
    vm.set_var(&Value::Ref(mob), "animate_movement", Value::Num(1.)).unwrap();
    vm.set_var(&Value::Ref(client), "perspective", Value::Num(2.)).unwrap();
    let frames = view(&mut vm, client, &rx);
    let (flags, rec) = eye_record(&frames).expect("enabling EDGE_PERSPECTIVE while stationary must resend camera");
    assert_eq!(flags, 0x03);
    assert_eq!(rec[0], 0x21);

    vm.set_var(&Value::Ref(client), "perspective", Value::Num(0.)).unwrap();
    let frames = view(&mut vm, client, &rx);
    let (flags, rec) = eye_record(&frames).expect("disabling EDGE_PERSPECTIVE while stationary must resend camera");
    assert_eq!(flags, 0x03);
    assert_eq!(rec[0], 0x03);

    // 4. Changing density alone while stationary does not resend the camera header.
    vm.set_var(&Value::Ref(mob), "density", Value::Num(0.)).unwrap();
    let frames = view(&mut vm, client, &rx);
    assert_eq!(eye_record(&frames), None);

    // 5. Pointing client.eye at a turf sets mode=4, flags=4, movement=0, glide=0.
    let turf = *vm.grid.get(&(24, 21, 1)).unwrap();
    vm.set_var(&Value::Ref(client), "eye", Value::Ref(turf)).unwrap();
    let frames = view(&mut vm, client, &rx);
    let (_, rec) = eye_record(&frames).expect("turf eye must emit camera record");
    assert_eq!(&rec[..5], &[0x04, 0x04, 0x00, 0x00, 0x00]);
    assert_eq!(&rec[9..13], &0f32.to_le_bytes());
}

const QUESTION_ROOM: &str = r#"
/client/authenticate = 0
/world
    maxx = 60
    maxy = 40
    view = 7
/var/log = ""
/var/list/dyn = list("alpha","beta","gamma ray")
/turf/icon = 'equipment.dmi'
/obj/marker/icon = 'equipment.dmi'
/mob/icon = 'equipment.dmi'
/mob/npc/name = "Bob Smith"
/obj/marker/verb/olist(x in list("o1","o2"))
    set name = "Obj Pick"
    set src in view()
    log = "OBJPICK [x] [src.name]"
/mob/player/verb/examine_it(atom/A as mob|obj|turf in view())
    set name = "Examine"
    log = "EXAMINE [A.name] [A.x],[A.y]"
/client/verb/vv(datum/D in world)
    set name = "View Variables"
    log = "VV [D:name]"
/client/verb/jump(mob/M in world)
    set name = "Jump To Mob"
    log = "JUMP [M.name]"
/client/verb/list_a(x as anything in list("one","two"))
    set name = "Pick A"
    log = "PICKA [x]"
/client/verb/list_dyn(x in dyn)
    set name = "Pick Dyn"
    log = "PICKDYN [x]"
/client/verb/drop_beta()
    set name = "Drop Beta"
    dyn -= "beta"
/client/verb/list_types(x in typesof(/obj/marker))
    set name = "Pick Type"
    log = "PICKTYPE [x]"
/client/verb/slow(x in slow_list())
    set name = "Pick Slow"
    log = "PICKSLOW [x]"
/client/verb/broken(x in broken_list())
    set name = "Pick Broken"
/client/verb/two(a as text, b in list("five","six"))
    set name = "Two"
    log = "TWO [a] [b]"
/client/verb/three(a in list("p","q"), b in list("r","s"))
    set name = "Three"
    log = "THREE [a] [b]"
/client/verb/mobs(mob/M in every_mob())
    set name = "Pick Mob"
    log = "PICKMOB [M.name]"
/client/verb/keyDown(k as text)
    log = "KEY [k]"
/proc/slow_list()
    sleep(1)
    return list("late")
/proc/broken_list()
    var/datum/D
    return D.vars
/proc/every_mob()
    . = list()
    for(var/mob/M in world)
        . += M
/world/mob = /mob/player
/mob/player/Login()
    ..()
    name = "Player"
    loc = locate(20, 20, 1)
"#;

struct Questions {
    _root: tempfile::TempDir,
    vm: Vm,
    client: ObjId,
    rx: Receiver<WsPayload>,
    verbs: HashMap<String, (u16, Vec<u8>)>,
}

impl Questions {
    fn new() -> Self {
        let (_root, mut vm) = room_from(QUESTION_ROOM);
        let (client, rx) = connect(&mut vm, "asker");
        let mut place = |path, name: &str, x, y| {
            let id = create(&mut vm, path);
            vm.set_var(&Value::Ref(id), "name", Value::str(name)).unwrap();
            vm.relocate(id, vm.grid.get(&(x, y, 1)).copied());
        };
        place("/obj/marker", "red door", 21, 20);
        place("/obj/marker", "far door", 50, 35);
        place("/mob/npc", "Bob Smith", 19, 20);
        place("/mob/npc", "far mob", 48, 35);
        let verbs = view(&mut vm, client, &rx).into_iter().filter(|f| f.0 == 17).map(|(_, body)| {
            let end = 2 + body[2..].iter().position(|&b| b == 0).unwrap();
            (String::from_utf8(body[2..end].to_vec()).unwrap(), (u16::from_le_bytes([body[0], body[1]]), body[end + 1..].to_vec()))
        }).collect();
        Self { _root, vm, client, rx, verbs }
    }

    fn find(&self, name: &str) -> ObjId {
        [Kind::Mob, Kind::Obj].into_iter().flat_map(|k| self.vm.world_by_kind[k as usize].iter().collect::<Vec<_>>())
            .find(|&id| &*self.vm.view_name(id, None) == name).unwrap()
    }

    fn wire(&self, name: &str) -> u32 {
        wire(&self.vm, self.client, self.find(name))
    }

    fn ask(&mut self, kind: u16, body: &[u8]) -> Vec<(u16, Vec<u8>)> {
        self.rx.try_iter().for_each(drop);
        match crate::byond_native::client_input(kind, body) {
            Some(msg) => self.vm.handle_input(self.client, &msg.to_string()),
            None => return crate::byond_native::unanswered(kind).into_iter().collect(),
        }
        self.rx.try_iter().filter_map(|m| match m { WsPayload::NativeBatch(f) => Some(f), WsPayload::Native(k, b) => Some(vec![(k, b)]), _ => None })
            .flatten().filter(|(k, _)| matches!(k, 57 | 63)).collect()
    }

    fn name(&mut self, mask: u32, text: &str) -> Vec<u8> {
        let mut replies = self.ask(45, &[&mask.to_le_bytes()[..], text.as_bytes(), &[0]].concat());
        assert_eq!(replies.len(), 1, "{text}");
        assert_eq!(replies[0].0, 57);
        replies.remove(0).1
    }

    fn list_body(&self, verb: &str, arg: usize, source: (u8, u32), args: &[u8], text: &str) -> Vec<u8> {
        let tail = &self.verbs[verb].1;
        let from = tail.len() - 6 * (usize::from(tail[tail.len() - 1] != 0x7d && verb == "Three") + 1) + 6 * arg;
        let number = u16::from_le_bytes([tail[from + 4], tail[from + 5]]);
        assert_eq!(number & 0xf000, 0x4000, "{verb}");
        [&(number & 0xfff).to_le_bytes()[..], &tail[from..from + 4], &[source.0], &source.1.to_le_bytes(), args, text.as_bytes(), &[0]].concat()
    }

    fn pick(&mut self, verb: &str, text: &str) -> Vec<u8> {
        let body = self.list_body(verb, 0, (8, 0x9d580c00), &[0], text);
        let mut replies = self.ask(57, &body);
        assert_eq!(replies.len(), 1, "{verb} {text}");
        replies.remove(0).1
    }

    /// The verb with the answer's first five bytes as its argument, as DreamSeeker sends it.
    fn call(&mut self, verb: &str, source: (u8, u32), args: &[&[u8]]) -> String {
        let log = self.vm.intern("log");
        self.vm.globals.insert(log, Value::str(""));
        let mut body = [&[2, 0][..], &self.verbs[verb].0.to_le_bytes(), &[source.0], &source.1.to_le_bytes(), &[args.len() as u8]].concat();
        for arg in args { body.extend(*arg); }
        assert!(self.ask(2, &body).is_empty());
        self.log()
    }

    fn log(&mut self) -> String {
        let log = self.vm.intern("log");
        let said = self.vm.get_global_sym(log).unwrap().unwrap();
        self.vm.flat(&said).to_string()
    }
}

fn argument(answer: &[u8]) -> Vec<u8> {
    [&[0][..], &answer[..5]].concat()
}

const CLIENT: (u8, u32) = (8, 0);
const NOTHING: [u8; 9] = [0, 0xff, 0xff, 0, 0, 0, 0, 0, 0];

fn answered(kind: u8, id: u32) -> Vec<u8> {
    [&[kind][..], &id.to_le_bytes(), &[0; 4]].concat()
}

fn refused(reference: u32) -> Vec<u8> {
    [&NOTHING[..5], &reference.to_le_bytes()].concat()
}

// Question and answer forms from DreamDaemon 516.1689, ids are the connection's own.
#[test]
fn a_menu_pick_is_answered_and_its_verb_runs() {
    let mut q = Questions::new();
    let (door, bob, me) = (q.wire("red door"), q.wire("Bob Smith"), q.wire("Player"));
    let door_ref = format!("red-door.{:#x}", 0x2000000 | door);
    assert_eq!(q.name(0x123, &door_ref), answered(1, door));
    assert_eq!(q.call("Examine", (2, me), &[&argument(&answered(1, door))]), "EXAMINE red door 21,20");
    assert_eq!(q.name(0x123, &format!("Bob-Smith.{:#x}", 0x3000000 | bob)), answered(2, bob));
    assert_eq!(q.call("View Variables", CLIENT, &[&argument(&answered(2, bob))]), "VV Bob Smith");
    assert_eq!(q.name(0x123, "turf.0x1000487"), answered(7, 0x487));
    assert_eq!(q.call("Examine", (2, me), &[&argument(&answered(7, 0x487))]), "EXAMINE turf 20,20");
    let area = q.vm.world_by_kind[Kind::Area as usize].iter().next().unwrap().0;
    assert_eq!(q.name(0x123, &format!("area.{:#x}", 0x4000000 | area)), answered(4, area));
    assert_eq!(q.call("View Variables", CLIENT, &[&argument(&answered(4, area))]), "VV area");

    assert_eq!(q.name(1, &door_ref), refused(0x2000000 | door));
    assert_eq!(q.name(0x123, &format!("nonsense.{:#x}", 0x2000000 | door)), refused(0x2000000 | door));
    for text in ["red-door.0x2000999", ".0xffffffff", "red-door.0x1ffffff", "red-door.0x0", "red-door.0xzz", "0x2000001", "red", "far", "zzz", ""] {
        assert_eq!(q.name(0x123, text), NOTHING, "{text}");
    }
}

#[test]
fn a_typed_name_finds_the_only_thing_called_that() {
    let mut q = Questions::new();
    let (door, me) = (q.wire("red door"), q.wire("Player"));
    for text in ["red-door", "red door"] {
        assert_eq!(q.name(0x123, text), answered(1, door));
    }
    let far = q.name(1, "far-mob");
    assert_eq!((far[0], &far[5..]), (2, &[0; 4][..]));
    assert_eq!(q.vm.clients[&q.client].native.as_ref().unwrap().wire_object(u32::from_le_bytes(far[1..5].try_into().unwrap())), None);
    view(&mut q.vm, q.client, &q.rx);
    // The answer does not reach past a verb's own range.
    assert_eq!(q.call("Examine", (2, me), &[&argument(&far)]), "");
    assert_eq!(q.call("Jump To Mob", CLIENT, &[&argument(&far)]), "JUMP far mob");
}

#[test]
fn a_stale_menu_pick_is_refused() {
    let mut q = Questions::new();
    let (id, door) = (q.find("red door"), q.wire("red door"));
    let far = q.vm.grid.get(&(55, 5, 1)).copied();
    q.vm.relocate(id, far);
    view(&mut q.vm, q.client, &q.rx);
    // The view that removes it still knows the number, and it is still the same door.
    assert_eq!(q.name(0x123, &format!("red-door.{:#x}", 0x2000000 | door)), answered(1, door));
    let near = q.vm.grid.get(&(21, 20, 1)).copied();
    for n in 0..wire_ids::COOLDOWN_VIEWS + 2 {
        let new = create(&mut q.vm, "/obj/marker");
        q.vm.set_var(&Value::Ref(new), "name", Value::str(&format!("new {n}"))).unwrap();
        q.vm.relocate(new, near);
        view(&mut q.vm, q.client, &q.rx);
        assert!(matches!(q.name(0x123, &format!("red-door.{:#x}", 0x2000000 | door))[..5], [0, 0xff, 0xff, 0, 0]), "view {n}");
    }
}

#[test]
fn a_late_verb_hits_the_asked_thing_or_nothing() {
    let mut q = Questions::new();
    let door = q.find("red door");
    let old = q.name(2, "red-door");
    let far = q.name(1, "far-mob");
    let numbers = [&old, &far].map(|a| u32::from_le_bytes(a[1..5].try_into().unwrap()));
    let place = q.vm.grid.get(&(55, 5, 1)).copied();
    q.vm.relocate(door, place);
    let near = q.vm.grid.get(&(21, 20, 1)).copied();
    for n in 0..40 {
        let new = create(&mut q.vm, "/obj/marker");
        q.vm.set_var(&Value::Ref(new), "name", Value::str(&format!("new {n}"))).unwrap();
        q.vm.relocate(new, near);
        view(&mut q.vm, q.client, &q.rx);
        assert!(!numbers.contains(&wire(&q.vm, q.client, new)), "view {n}");
        if n % 2 == 0 { q.vm.relocate(new, place); }
    }
    assert_eq!(q.call("View Variables", CLIENT, &[&argument(&old)]), "VV red door");
    assert_eq!(q.call("Jump To Mob", CLIENT, &[&argument(&far)]), "JUMP far mob");
    // One answer is good for one verb.
    assert_eq!(q.call("Jump To Mob", CLIENT, &[&argument(&far)]), "");
    let again = q.name(1, "far-mob");
    let mob = q.find("far mob");
    q.vm.delete(mob).unwrap();
    assert_eq!(q.call("Jump To Mob", CLIENT, &[&argument(&again)]), "");
}

#[test]
fn an_old_answer_does_not_replace_what_the_client_sees() {
    let mut q = Questions::new();
    let door = q.find("red door");
    let old = q.name(2, "red-door");
    let number = u32::from_le_bytes(old[1..5].try_into().unwrap());
    let place = q.vm.grid.get(&(55, 5, 1)).copied();
    q.vm.relocate(door, place);
    for _ in 0..64 { q.name(1, "Bob-Smith"); }
    let near = q.vm.grid.get(&(21, 20, 1)).copied();
    let mut seen = None;
    for n in 0..40 {
        let new = create(&mut q.vm, "/obj/marker");
        q.vm.set_var(&Value::Ref(new), "name", Value::str(&format!("new {n}"))).unwrap();
        q.vm.relocate(new, near);
        view(&mut q.vm, q.client, &q.rx);
        if wire(&q.vm, q.client, new) == number { seen = Some(format!("VV new {n}")); }
    }
    assert_eq!(q.call("View Variables", CLIENT, &[&argument(&old)]), seen.expect("the number is used again"));
}

#[test]
fn a_list_answer_is_good_for_one_verb_and_not_for_long() {
    let mut q = Questions::new();
    let one = q.pick("Pick A", "one");
    assert_eq!(q.call("Pick A", CLIENT, &[&argument(&one)]), "PICKA one");
    assert_eq!(q.call("Pick A", CLIENT, &[&argument(&one)]), "");
    let one = q.pick("Pick A", "one");
    q.vm.time += 299.;
    let two = q.pick("Pick A", "two");
    q.vm.time += 2.;
    assert_eq!(q.call("Pick A", CLIENT, &[&argument(&one)]), "");
    assert_eq!(q.call("Pick A", CLIENT, &[&argument(&two)]), "PICKA two");
}

#[test]
fn list_arguments_are_told_apart_and_answered() {
    let mut q = Questions::new();
    let me = q.wire("Player");
    let one = q.pick("Pick A", "one");
    assert_eq!((one[0], &one[5..]), (6, &[0; 4][..]));
    assert_eq!(q.call("Pick A", CLIENT, &[&argument(&one)]), "PICKA one");
    for text in ["gamma-ray", "GAMMA ray"] {
        let ray = q.pick("Pick Dyn", text);
        assert_eq!(q.call("Pick Dyn", CLIENT, &[&argument(&ray)]), "PICKDYN gamma ray");
        assert_eq!(q.call("Pick A", CLIENT, &[&argument(&ray)]), "");
    }
    for text in ["gam", "zz", ""] {
        assert_eq!(q.pick("Pick Dyn", text), NOTHING);
    }

    let kind = q.pick("Pick Type", "/obj/marker");
    assert_eq!(q.call("Pick Type", CLIENT, &[&argument(&kind)]), "PICKTYPE /obj/marker");
    let beta = q.pick("Pick Dyn", "beta");
    q.call("Drop Beta", CLIENT, &[]);
    assert_eq!(q.call("Pick Dyn", CLIENT, &[&argument(&beta)]), "", "the list lost the entry after the answer");

    let body = q.list_body("Two", 0, CLIENT, b"\x01\x02hello\0", "five");
    let five = q.ask(57, &body).remove(0).1;
    assert_eq!(q.call("Two", CLIENT, &[b"\x02hello\0", &argument(&five)]), "TWO hello five");
    let p = q.pick("Three", "p");
    let body = q.list_body("Three", 1, CLIENT, &[&[1][..], &argument(&p)].concat(), "r");
    let r = q.ask(57, &body).remove(0).1;
    assert_eq!(q.call("Three", CLIENT, &[&argument(&p), &argument(&r)]), "THREE p r");

    let bob = q.wire("Bob Smith");
    assert_eq!(q.pick("Pick Mob", "Bob-Smith"), answered(2, bob));
    assert_eq!(q.call("Pick Mob", CLIENT, &[&argument(&answered(2, bob))]), "PICKMOB Bob Smith");
    let far = q.pick("Pick Mob", "far-mob");
    assert_eq!(q.call("Pick Mob", CLIENT, &[&argument(&far)]), "PICKMOB far mob");

    let door = q.wire("red door");
    let body = q.list_body("Obj Pick", 0, (1, door), &[0], "o1");
    let o1 = q.ask(57, &body).remove(0).1;
    assert_eq!(q.call("Obj Pick", (1, door), &[&argument(&o1)]), "OBJPICK o1 red door");
    let body = q.list_body("Obj Pick", 0, (1, 0x7777), &[0], "o1");
    assert_eq!(q.ask(57, &body), [(57, NOTHING.to_vec())]);
    assert_eq!(q.call("keyDown", CLIENT, &[b"\x02W\0"]), "KEY W");
    assert_eq!(q.call("Examine", (2, me), &[b"\x02W\0"]), "");
}

#[test]
fn name_lists_are_filtered_by_their_start() {
    let mut q = Questions::new();
    let names = |q: &mut Questions, kind: u16, body: Vec<u8>| -> Vec<String> {
        let replies = q.ask(kind, &body);
        assert_eq!((replies.len(), replies[0].0), (1, 63));
        crate::byond_ui::list_choices(&replies[0].1).unwrap()
    };
    let of = |mask: u32, text: &str| [&mask.to_le_bytes()[..], text.as_bytes(), &[0]].concat();
    assert_eq!(names(&mut q, 124, of(1, "")).len(), 3);
    assert_eq!(names(&mut q, 124, of(1, "Bob-S")), ["Bob Smith"]);
    assert_eq!(names(&mut q, 124, of(0x123, "far")), ["far mob", "far door"]);
    assert!(names(&mut q, 124, of(1, "zzz")).is_empty());
    for (start, wanted) in [("", vec!["alpha", "beta", "gamma ray"]), ("g", vec!["gamma ray"]), ("zz", vec![])] {
        let body = q.list_body("Pick Dyn", 0, CLIENT, &[0], start);
        assert_eq!(names(&mut q, 63, body), wanted);
    }
}

#[test]
fn every_question_is_answered() {
    let mut q = Questions::new();
    for kind in [45, 57, 99] {
        for body in [&b""[..], b"\0", b"\x01\0\0\0no end", b"\x23\x01\0\0\xff\xfe\0", b"\xff\x0f\0\0\0\0\x08\0\0\0\0\0a\0", b"\0\0\0\0\0\0\x09\0\0\0\0\0a\0"] {
            assert_eq!(q.ask(kind, body), [(57, NOTHING.to_vec())], "{kind} {body:?}");
        }
    }
    for kind in [63, 100, 124] {
        for body in [&b""[..], b"\0", b"\xff\x0f\0\0\0\0\x08\0\0\0\0\0a\0"] {
            assert_eq!(q.ask(kind, body), [(63, vec![0, 0])], "{kind} {body:?}");
        }
    }
    assert_eq!(q.pick("Pick Broken", "a"), NOTHING);

    let body = q.list_body("Pick Slow", 0, CLIENT, &[0], "late");
    assert!(q.ask(57, &body).is_empty());
    let mut replies = Vec::new();
    for _ in 0..5 {
        q.vm.tick();
        replies.extend(q.rx.try_iter().filter_map(|m| match m { WsPayload::Native(57, b) => Some(b), _ => None }));
    }
    assert_eq!(replies.len(), 1);
    // The list is made again for the check, so the verb waits for it too.
    assert_eq!(q.call("Pick Slow", CLIENT, &[&argument(&replies[0])]), "");
    for _ in 0..5 { q.vm.tick(); }
    assert_eq!(q.log(), "PICKSLOW late");
}

#[test]
fn atom_questions_filter_invisibility_nullspace_include_areas_and_deduplicate_names() {
    let mut q = Questions::new();
    let mob = q.vm.client_mob(q.client).unwrap();
    let ghost = create(&mut q.vm, "/mob/npc");
    q.vm.set_var(&Value::Ref(ghost), "name", Value::str("Spooky Ghost")).unwrap();
    q.vm.set_var(&Value::Ref(ghost), "invisibility", Value::Num(101.)).unwrap();
    q.vm.relocate(ghost, q.vm.grid.get(&(21, 20, 1)).copied());

    let null_mob = create(&mut q.vm, "/mob/npc");
    q.vm.set_var(&Value::Ref(null_mob), "name", Value::str("Null Mob")).unwrap();
    q.vm.relocate(null_mob, None);

    let null_obj = create(&mut q.vm, "/obj/marker");
    q.vm.set_var(&Value::Ref(null_obj), "name", Value::str("Null Box")).unwrap();
    q.vm.relocate(null_obj, None);

    let names = |q: &mut Questions, mask: u32, text: &str| -> Vec<String> {
        let body = [&mask.to_le_bytes()[..], text.as_bytes(), &[0]].concat();
        let replies = q.ask(124, &body);
        assert_eq!((replies.len(), replies[0].0), (1, 63));
        crate::byond_ui::list_choices(&replies[0].1).unwrap()
    };

    // (a) Default see_invisible = 0: ghost and nullspace atoms are hidden in 124 and 45; Area is included.
    let mobs = names(&mut q, 1, "");
    assert!(!mobs.contains(&"Spooky Ghost".to_string()));
    assert!(!mobs.contains(&"Null Mob".to_string()));
    assert_eq!(q.name(1, "Spooky-Ghost"), NOTHING);
    assert_eq!(q.name(1, "Null-Mob"), NOTHING);
    assert!(!names(&mut q, 2, "").contains(&"Null Box".to_string()));
    assert_eq!(q.name(2, "Null-Box"), NOTHING);

    let areas = names(&mut q, 0x100, "");
    assert_eq!(areas, ["area"]);
    let area = q.vm.world_by_kind[Kind::Area as usize].iter().next().unwrap();
    assert_eq!(q.name(0x100, "area"), answered(4, area.0));

    // (b) Raising see_invisible = 101 reveals the ghost in 124 and 45, while nullspace stays hidden.
    q.vm.set_var(&Value::Ref(mob), "see_invisible", Value::Num(101.)).unwrap();
    assert!(names(&mut q, 1, "Spooky").contains(&"Spooky Ghost".to_string()));
    let ghost_ans = q.name(1, "Spooky-Ghost");
    assert_eq!(ghost_ans[0], 2);
    assert_eq!(q.name(1, "Null-Mob"), NOTHING);

    // (c) Stale menu pick (.0x...) on a now-invisible or nullspace atom is rejected with NOTHING (no existence oracle).
    let door = q.find("red door");
    let door_wire = q.wire("red door");
    let door_ref = format!("red-door.{:#x}", 0x2000000 | door_wire);
    q.vm.set_var(&Value::Ref(mob), "see_invisible", Value::Num(0.)).unwrap();
    q.vm.set_var(&Value::Ref(door), "invisibility", Value::Num(101.)).unwrap();
    assert_eq!(q.name(0x123, &door_ref), NOTHING);
    q.vm.set_var(&Value::Ref(door), "invisibility", Value::Num(0.)).unwrap();
    q.vm.relocate(door, None);
    assert_eq!(q.name(0x123, &door_ref), NOTHING);

    // (d) Packet 124 deduplicates repeated turf names (60*40 identical "turf" tiles -> 1 entry).
    let turfs = names(&mut q, 0x20, "");
    assert_eq!(turfs, ["turf"]);
}

#[test]
fn inventory_verb_rejects_dropped_item_and_given_answers_are_bound_to_mob() {
    let (_root, mut vm) = room_from(r#"
/client/authenticate = 0
/world
    maxx = 20
    maxy = 20
    view = 5
/var/log = ""
/turf/icon = 'equipment.dmi'
/obj/item/icon = 'equipment.dmi'
/mob/icon = 'equipment.dmi'
/mob/var/dummy = 0
/mob/verb/use_inv(obj/O in usr)
    set name = "Use Inv"
    log = "INV [O.name]"
/client/verb/pick_a(x as anything in list("one", "two"))
    set name = "Pick A"
    log = "PICKA [x]"
/client/verb/jump(mob/M in world)
    set name = "Jump"
    log = "JUMP [M.name]"
/mob/Login()
    ..()
    name = "Mob1"
    loc = locate(10, 10, 1)
"#);
    let (client, rx) = connect(&mut vm, "inv");
    let mob1 = vm.client_mob(client).unwrap();
    let item = create(&mut vm, "/obj/item");
    vm.set_var(&Value::Ref(item), "name", Value::str("keycard")).unwrap();
    vm.relocate(item, Some(mob1));
    let far_mob = create(&mut vm, "/mob");
    vm.set_var(&Value::Ref(far_mob), "name", Value::str("Far Target")).unwrap();
    vm.relocate(far_mob, vm.grid.get(&(19, 19, 1)).copied());

    let verbs: HashMap<String, (u16, Vec<u8>)> = view(&mut vm, client, &rx)
        .into_iter()
        .filter(|f| f.0 == 17)
        .map(|(_, body)| {
            let end = 2 + body[2..].iter().position(|&b| b == 0).unwrap();
            (
                String::from_utf8(body[2..end].to_vec()).unwrap(),
                (u16::from_le_bytes([body[0], body[1]]), body[end + 1..].to_vec()),
            )
        })
        .collect();
    let list_body = |verb: &str, source: (u8, u32), text: &str| -> Vec<u8> {
        let tail = &verbs[verb].1;
        let from = tail.len() - 6;
        let number = u16::from_le_bytes([tail[from + 4], tail[from + 5]]);
        assert_eq!(number & 0xf000, 0x4000, "{verb}");
        [&(number & 0xfff).to_le_bytes()[..], &tail[from..from + 4], &[source.0], &source.1.to_le_bytes(), &[0], text.as_bytes(), &[0]].concat()
    };
    let ask = |vm: &mut Vm, kind: u16, body: &[u8]| -> Vec<(u16, Vec<u8>)> {
        rx.try_iter().for_each(drop);
        let msg = crate::byond_native::client_input(kind, body).unwrap();
        vm.handle_input(client, &msg.to_string());
        rx.try_iter()
            .filter_map(|m| match m {
                WsPayload::NativeBatch(f) => Some(f),
                WsPayload::Native(k, b) => Some(vec![(k, b)]),
                _ => None,
            })
            .flatten()
            .filter(|(k, _)| matches!(k, 57 | 63))
            .collect()
    };
    let call_verb = |vm: &mut Vm, verb: &str, source: (u8, u32), arg: &[u8]| -> String {
        let log = vm.intern("log");
        vm.globals.insert(log, Value::str(""));
        let mut body = [&[2, 0][..], &verbs[verb].0.to_le_bytes(), &[source.0], &source.1.to_le_bytes(), &[1]].concat();
        body.extend_from_slice(arg);
        let msg = crate::byond_native::client_input(2, &body).unwrap();
        vm.handle_input(client, &msg.to_string());
        let val = vm.get_global_sym(log).unwrap().unwrap();
        vm.flat(&val).to_string()
    };

    let mob1_wire = wire(&vm, client, mob1);
    // (a) Valid in usr item succeeds while held.
    let ans = ask(&mut vm, 57, &list_body("Use Inv", (2, mob1_wire), "keycard")).remove(0).1;
    assert_eq!(ans[0], 1);
    assert_eq!(call_verb(&mut vm, "Use Inv", (2, mob1_wire), &argument(&ans)), "INV keycard");

    // (b) Dropping the item after packet 57 answered it causes Use Inv to reject it.
    let ans2 = ask(&mut vm, 57, &list_body("Use Inv", (2, mob1_wire), "keycard")).remove(0).1;
    vm.relocate(item, vm.grid.get(&(11, 10, 1)).copied());
    assert_eq!(call_verb(&mut vm, "Use Inv", (2, mob1_wire), &argument(&ans2)), "");

    // (c) Forging a "choice" argument for built-in atom scope (`in usr`) is rejected.
    let choice = ask(&mut vm, 57, &list_body("Pick A", CLIENT, "one")).remove(0).1;
    assert_eq!(choice[0], 6);
    assert_eq!(call_verb(&mut vm, "Use Inv", (2, mob1_wire), &argument(&choice)), "");

    // (d) Changing client.mob invalidates previously given answers (both choice and off-screen atom).
    let far_ans = ask(&mut vm, 45, &[&1u32.to_le_bytes()[..], b"Far-Target\0"].concat()).remove(0).1;
    assert_eq!(far_ans[0], 2);
    let mob2 = create(&mut vm, "/mob");
    vm.set_var(&Value::Ref(mob2), "name", Value::str("Mob2")).unwrap();
    vm.relocate(mob2, vm.grid.get(&(10, 10, 1)).copied());
    vm.set_var(&Value::Ref(client), "mob", Value::Ref(mob2)).unwrap();
    view(&mut vm, client, &rx);
    assert_eq!(call_verb(&mut vm, "Pick A", CLIENT, &argument(&choice)), "");
    assert_eq!(call_verb(&mut vm, "Jump", CLIENT, &argument(&far_ans)), "");
}

#[test]
fn async_list_questions_allow_one_in_flight_recheck_auth_and_validate_argc() {
    let (_root, mut vm) = room_from(r#"
/client/authenticate = 0
/world
    maxx = 20
    maxy = 20
    view = 5
/var/log = ""
/var/slow_runs = 0
/turf/icon = 'equipment.dmi'
/obj/box/icon = 'equipment.dmi'
/obj/box/verb/box_slow(x in slow_list())
    set name = "Box Slow"
    set src in view(1)
    log = "BOX [x]"
/mob/icon = 'equipment.dmi'
/client/verb/slow(x in slow_list())
    set name = "Pick Slow"
    log = "SLOW [x]"
/client/verb/two(a as text, b in list("five", "six"))
    set name = "Two"
    log = "TWO [a] [b]"
/proc/slow_list()
    slow_runs += 1
    sleep(2)
    return list("late")
/mob/Login()
    ..()
    loc = locate(10, 10, 1)
"#);
    let (client, rx) = connect(&mut vm, "async");
    let box_obj = create(&mut vm, "/obj/box");
    vm.relocate(box_obj, vm.grid.get(&(11, 10, 1)).copied());
    let verbs: HashMap<String, (u16, Vec<u8>)> = view(&mut vm, client, &rx)
        .into_iter()
        .filter(|f| f.0 == 17)
        .map(|(_, body)| {
            let end = 2 + body[2..].iter().position(|&b| b == 0).unwrap();
            (
                String::from_utf8(body[2..end].to_vec()).unwrap(),
                (u16::from_le_bytes([body[0], body[1]]), body[end + 1..].to_vec()),
            )
        })
        .collect();
    let list_body = |verb: &str, source: (u8, u32), args: &[u8], text: &str| -> Vec<u8> {
        let tail = &verbs[verb].1;
        let from = tail.len() - 6;
        let number = u16::from_le_bytes([tail[from + 4], tail[from + 5]]);
        [&(number & 0xfff).to_le_bytes()[..], &tail[from..from + 4], &[source.0], &source.1.to_le_bytes(), args, text.as_bytes(), &[0]].concat()
    };
    let drain_answers = || -> Vec<(u16, Vec<u8>)> {
        rx.try_iter()
            .filter_map(|m| match m {
                WsPayload::NativeBatch(f) => Some(f),
                WsPayload::Native(k, b) => Some(vec![(k, b)]),
                _ => None,
            })
            .flatten()
            .filter(|(k, _)| matches!(k, 57 | 63))
            .collect()
    };
    let ask = |vm: &mut Vm, kind: u16, body: &[u8]| -> Vec<(u16, Vec<u8>)> {
        rx.try_iter().for_each(drop);
        let msg = crate::byond_native::client_input(kind, body).unwrap();
        vm.handle_input(client, &msg.to_string());
        drain_answers()
    };
    let tick_answers = |vm: &mut Vm| -> Vec<(u16, Vec<u8>)> {
        let mut out = Vec::new();
        for _ in 0..5 {
            vm.tick();
            out.extend(drain_answers());
        }
        out
    };
    let slow_runs = |vm: &mut Vm| -> f32 {
        let sym = vm.intern("slow_runs");
        vm.get_global_sym(sym).unwrap().unwrap().as_num().unwrap()
    };

    // (a) asked_list rejects wrong prior argument counts (fewer or more than arg=1 for Two).
    assert_eq!(ask(&mut vm, 57, &list_body("Two", CLIENT, &[0], "five")), [(57, NOTHING.to_vec())]);
    assert_eq!(ask(&mut vm, 57, &list_body("Two", CLIENT, b"\x02\x02a\0\x02b\0", "five")), [(57, NOTHING.to_vec())]);
    let valid_two = ask(&mut vm, 57, &list_body("Two", CLIENT, b"\x01\x02ok\0", "five"));
    assert_eq!(valid_two.len(), 1);
    assert_eq!(valid_two[0].1[0], 6);

    // (b) Concurrent second 57/63 while slow_list() sleeps gets immediate unanswered without re-running slow_list().
    let slow_body = list_body("Pick Slow", CLIENT, &[0], "late");
    assert!(ask(&mut vm, 57, &slow_body).is_empty());
    assert_eq!(slow_runs(&mut vm), 1.);
    assert_eq!(ask(&mut vm, 57, &slow_body), [(57, NOTHING.to_vec())]);
    assert_eq!(ask(&mut vm, 63, &slow_body), [(63, vec![0, 0])]);
    assert_eq!(slow_runs(&mut vm), 1., "second concurrent question must not spawn a second slow_list() task");

    let replies = tick_answers(&mut vm);
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0].0, 57);
    assert_eq!(replies[0].1[0], 6);

    // (c) After the first finishes, a subsequent 57 runs slow_list() again and succeeds.
    assert!(ask(&mut vm, 57, &slow_body).is_empty());
    assert_eq!(slow_runs(&mut vm), 2.);
    let replies = tick_answers(&mut vm);
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0].1[0], 6);

    // (d) Post-sleep authorization check on atom target: moving out of set src in view(1) refuses the answer.
    let box_wire = wire(&vm, client, box_obj);
    let box_body = list_body("Box Slow", (1, box_wire), &[0], "late");
    assert!(ask(&mut vm, 57, &box_body).is_empty());
    vm.relocate(box_obj, vm.grid.get(&(15, 10, 1)).copied());
    assert_eq!(tick_answers(&mut vm), [(57, NOTHING.to_vec())]);

    // (e) Post-sleep authorization check on client verb: changing client.mob refuses the answer
    // and clears in_flight_list_question so a new question for the new mob can run cleanly afterwards.
    assert!(ask(&mut vm, 57, &slow_body).is_empty());
    let mob2 = create(&mut vm, "/mob");
    vm.relocate(mob2, vm.grid.get(&(10, 10, 1)).copied());
    vm.set_var(&Value::Ref(client), "mob", Value::Ref(mob2)).unwrap();
    assert_eq!(tick_answers(&mut vm), [(57, NOTHING.to_vec())]);
    view(&mut vm, client, &rx);
    assert!(ask(&mut vm, 57, &slow_body).is_empty());
    let replies = tick_answers(&mut vm);
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0].1[0], 6);
}

#[test]
fn strict_los_restricts_atom_questions_to_view_unless_world_verb_covers_kind() {
    let (_root, mut vm) = room_from(r#"
/client/authenticate = 0
/world
    maxx = 40
    maxy = 40
    view = 3
/turf/icon = 'equipment.dmi'
/turf/wall
    opacity = 1
/obj/marker/icon = 'equipment.dmi'
/mob/icon = 'equipment.dmi'
/mob/npc
/mob/verb/examine_it(atom/A as mob|obj|turf in view())
/mob/Login()
    ..()
    name = "Player"
    loc = locate(20, 20, 1)
/world/New()
    ..()
    for(var/yy in 17 to 23)
        new /turf/wall(locate(22, yy, 1))
"#);
    let place = |vm: &mut Vm, path: &str, name: &str, x, y| -> ObjId {
        let id = create(vm, path);
        vm.set_var(&Value::Ref(id), "name", Value::str(name)).unwrap();
        vm.relocate(id, vm.grid.get(&(x, y, 1)).copied());
        id
    };
    let near_obj = place(&mut vm, "/obj/marker", "near door", 19, 20);
    let occluded_obj = place(&mut vm, "/obj/marker", "hidden door", 23, 20);
    let far_mob = place(&mut vm, "/mob/npc", "far mob", 38, 38);
    let far_obj = place(&mut vm, "/obj/marker", "far box", 38, 38);
    let (client, rx) = connect(&mut vm, "strictq");
    vm.send_native_view_with_strict_los(client, true);
    rx.try_iter().for_each(drop);

    let ask_strict = |vm: &mut Vm, kind: u16, mask: u32, text: &str, strict: bool| -> Vec<(u16, Vec<u8>)> {
        rx.try_iter().for_each(drop);
        let body = [&mask.to_le_bytes()[..], text.as_bytes(), &[0]].concat();
        let msg = crate::byond_native::client_input(kind, &body).unwrap();
        vm.answer_native_question_with_strict_los(client, &msg, strict);
        rx.try_iter()
            .filter_map(|m| match m {
                WsPayload::NativeBatch(f) => Some(f),
                WsPayload::Native(k, b) => Some(vec![(k, b)]),
                _ => None,
            })
            .flatten()
            .collect()
    };

    // Under strict LOS with no `in world` verb: only in-view atoms are visible; occluded/far atoms are hidden.
    let list_strict = crate::byond_ui::list_choices(&ask_strict(&mut vm, 124, 0x123, "", true)[0].1).unwrap();
    assert!(list_strict.contains(&"near door".to_string()));
    assert!(!list_strict.contains(&"hidden door".to_string()));
    assert!(!list_strict.contains(&"far mob".to_string()));
    assert!(!list_strict.contains(&"far box".to_string()));
    assert_eq!(ask_strict(&mut vm, 45, 0x123, "near-door", true)[0].1, answered(1, wire(&vm, client, near_obj)));
    assert_eq!(ask_strict(&mut vm, 45, 0x123, "hidden-door", true)[0].1, NOTHING);
    assert_eq!(ask_strict(&mut vm, 45, 1, "far-mob", true)[0].1, NOTHING);
    assert_eq!(ask_strict(&mut vm, 45, 2, "far-box", true)[0].1, NOTHING);
    // In default mode (strict = false), stock BYOND 516 behavior answers across world for visible on-map atoms.
    assert_eq!(ask_strict(&mut vm, 45, 1, "far-mob", false)[0].1[0], 2);
    assert_eq!(ask_strict(&mut vm, 45, 2, "far-box", false)[0].1[0], 1);
    let _ = (occluded_obj, far_mob, far_obj);

    // With a `mob/M in world` verb (only MOB), strict LOS allows off-screen mobs while still hiding off-screen objs.
    let (_root2, mut vm2) = room_from(r#"
/client/authenticate = 0
/world
    maxx = 40
    maxy = 40
    view = 3
/turf/icon = 'equipment.dmi'
/obj/marker/icon = 'equipment.dmi'
/mob/icon = 'equipment.dmi'
/mob/npc
/client/verb/jump(mob/M in world)
/mob/Login()
    ..()
    name = "Admin"
    loc = locate(20, 20, 1)
"#);
    let far_m = create(&mut vm2, "/mob/npc");
    vm2.set_var(&Value::Ref(far_m), "name", Value::str("far mob")).unwrap();
    vm2.relocate(far_m, vm2.grid.get(&(38, 38, 1)).copied());
    let far_o = create(&mut vm2, "/obj/marker");
    vm2.set_var(&Value::Ref(far_o), "name", Value::str("far box")).unwrap();
    vm2.relocate(far_o, vm2.grid.get(&(38, 38, 1)).copied());
    let (client2, rx2) = connect(&mut vm2, "admin");
    vm2.send_native_view_with_strict_los(client2, true);
    rx2.try_iter().for_each(drop);

    let ask2 = |vm: &mut Vm, kind: u16, mask: u32, text: &str| -> Vec<u8> {
        rx2.try_iter().for_each(drop);
        let body = [&mask.to_le_bytes()[..], text.as_bytes(), &[0]].concat();
        let msg = crate::byond_native::client_input(kind, &body).unwrap();
        vm.answer_native_question_with_strict_los(client2, &msg, true);
        rx2.try_iter()
            .filter_map(|m| match m {
                WsPayload::NativeBatch(f) => Some(f),
                WsPayload::Native(k, b) => Some(vec![(k, b)]),
                _ => None,
            })
            .flatten()
            .next()
            .unwrap()
            .1
    };
    let names2 = crate::byond_ui::list_choices(&ask2(&mut vm2, 124, 0x123, "")).unwrap();
    assert!(names2.contains(&"far mob".to_string()));
    assert!(!names2.contains(&"far box".to_string()));
    assert_eq!(ask2(&mut vm2, 45, 1, "far-mob")[0], 2);
    assert_eq!(ask2(&mut vm2, 45, 2, "far-box"), NOTHING);
}

#[test]
fn native_map_layout_reads_world_format_and_icon_size_and_validates_format() {
    let (_root, mut vm) = room_from(
        r#"
/world
    maxx = 1
    maxy = 1
    map_format = SIDE_MAP
    icon_size = "48x32"
"#,
    );
    let layout = vm.native_map_layout();
    assert_eq!(layout.icon_size, (48, 32));
    assert_eq!(layout.format, 2);

    for (raw, expected) in [
        (0.0, 0u16),
        (1.0, 1u16),
        (2.0, 2u16),
        (0x8000 as f32, 0x8000u16),
        (0x8002 as f32, 0x8002u16),
        (-1.0, 0u16),
        (-32768.0, 0u16),
        (3.0, 0u16),
        (4.0, 0u16),
        (0x8003 as f32, 0u16),
        (0x10000 as f32, 0u16),
    ] {
        vm.gc_assign_own_sym(vm.world, sym::MAP_FORMAT, Value::Num(raw));
        let layout = vm.native_map_layout();
        assert_eq!(layout.icon_size, (48, 32), "raw={raw}");
        assert_eq!(layout.format, expected, "raw={raw}");
    }
}

#[test]
fn views_that_do_not_fit_a_tick_take_turns_and_players_who_act_go_first() {
    let (_root, mut vm) = room();
    let players: Vec<_> = (0..6).map(|i| connect(&mut vm, &format!("player{i}"))).collect();
    vm.send_views();
    let drain = |rx: &Receiver<WsPayload>| rx.try_iter().filter(|m| matches!(m, WsPayload::Native(..))).count();
    players.iter().for_each(|(_, rx)| assert!(drain(rx) > 0, "a first view never waits"));
    let mut served = vec![0; players.len()];
    let mut longest = vec![0; players.len()];
    let mut waiting = vec![0; players.len()];
    let area = vm.obj(*vm.grid.get(&(2, 1, 1)).unwrap()).unwrap().loc.unwrap();
    for step in 0..60 {
        vm.caches.native_pace = crate::world::view::NativePace::with_cost(1e9);
        let busy = players[0].0;
        vm.clients.get_mut(&busy).unwrap().native.as_mut().unwrap().note_action();
        vm.set_var(&Value::Ref(area), "name", Value::str(&format!("area {step}"))).unwrap();
        vm.send_views();
        for (i, (_, rx)) in players.iter().enumerate() {
            waiting[i] += 1;
            if drain(rx) > 0 { served[i] += 1; waiting[i] = 0; }
            longest[i] = longest[i].max(waiting[i]);
        }
    }
    assert!(served[1..].iter().all(|&n| served[0] > n), "{served:?}");
    assert!(longest.iter().all(|&n| n <= 9), "{longest:?}");
}

#[test]
fn a_changed_cursor_or_name_reaches_a_row_that_was_reused() {
    let (_root, mut vm) = room();
    let (client, rx) = connect(&mut vm, "owner");
    let turf = *vm.grid.get(&(2, 1, 1)).unwrap();
    let obj = create(&mut vm, "/obj/token");
    vm.relocate(obj, Some(turf));
    view(&mut vm, client, &rx);
    assert!(view(&mut vm, client, &rx).is_empty());
    for (var, value) in [("mouse_over_pointer", Value::Num(7.)), ("mouse_drop_zone", Value::Num(1.)), ("name", Value::str("renamed"))] {
        vm.set_var(&Value::Ref(obj), var, value).unwrap();
        let frames = view(&mut vm, client, &rx);
        assert!(frames.iter().any(|(t, _)| *t == T_APPEARANCE), "{var} {frames:?}");
        assert!(view(&mut vm, client, &rx).is_empty());
    }
}

#[test]
fn changed_owners_cleaned_on_delete_change_turf_and_mirror_clear() {
    let (_root, mut vm) = open_room("");
    let place = *vm.grid.get(&(21, 20, 1)).unwrap();
    let [tok1, tok2, kept] = [0; 3].map(|_| {
        let id = create(&mut vm, "/obj/token");
        vm.relocate(id, Some(place));
        id
    });
    for id in [place, tok1, tok2, kept] {
        look(&mut vm, id);
    }
    let before = Changed::owners_len();
    assert!(before >= 4, "expected watched atoms in CHANGED.owners, got {before}");

    vm.delete(tok1).unwrap();
    assert_eq!(Changed::owners_len(), before - 1, "del() must remove watched VarStore from CHANGED.owners");

    vm.destroy_without_del(tok2);
    assert_eq!(Changed::owners_len(), before - 2, "destroy_without_del must remove watched VarStore from CHANGED.owners");

    let wall_ty = vm.find_type("/turf/wall").unwrap();
    let fresh_wall = vm.instantiate(wall_ty).unwrap();
    vm.replace_turf(place, fresh_wall);
    assert_eq!(Changed::owners_len(), before - 3, "ChangeTurf must clear old turf watch before dropping old_obj");

    vm.caches.native_mirror.clear();
    assert_eq!(Changed::owners_len(), 0, "Mirror::clear must flush remaining CHANGED.owners");

    look(&mut vm, kept);
    assert!(Changed::owners_len() >= 1);
    let epoch_before = vm.caches.native_mirror.epoch;
    vm.invalidate_proc_settings(&Default::default());
    assert_eq!(vm.caches.native_mirror.epoch, epoch_before.wrapping_add(1));
    assert_eq!(Changed::owners_len(), 0, "invalidate_proc_settings must clear native_mirror and CHANGED.owners");
}

#[test]
fn invisible_shading_blocker_streams_to_map_but_cannot_be_clicked() {
    let (_root, mut vm) = open_room("");
    let make = |vm: &mut Vm, x, y, inv: f32, opacity: f32, lum: f32| {
        let id = create(vm, "/obj/token");
        vm.set_var(&Value::Ref(id), "invisibility", Value::Num(inv)).unwrap();
        vm.set_var(&Value::Ref(id), "opacity", Value::Num(opacity)).unwrap();
        vm.set_var(&Value::Ref(id), "luminosity", Value::Num(lum)).unwrap();
        vm.relocate(id, Some(*vm.grid.get(&(x, y, 1)).unwrap()));
        id
    };
    let visible = make(&mut vm, 19, 20, 0., 0., 0.);
    let abstract_wall = make(&mut vm, 22, 20, 101., 1., 0.);
    let abstract_light = make(&mut vm, 21, 20, 101., 0., 4.);
    let hidden_wall = make(&mut vm, 20, 21, 100., 1., 0.);

    let (client, rx) = connect(&mut vm, "blocker");
    let frames = view(&mut vm, client, &rx);
    let sent = positioned_ids(&frames);
    let native = vm.clients[&client].native.as_ref().unwrap();
    for id in [visible, abstract_wall, abstract_light, hidden_wall] {
        assert!(native.has_movable(id), "{id:?} must stay on_map for sight/lighting");
        assert!(sent.contains(&on_wire(&vm, client, id)), "{id:?} must be streamed");
    }

    assert_eq!(native_click(&mut vm, client, visible, (19, 20)), 1.);
    assert_eq!(native_click(&mut vm, client, abstract_wall, (22, 20)), 1., "invisibility=101 opaque blocker must not be clickable");
    assert_eq!(native_click(&mut vm, client, abstract_light, (21, 20)), 1., "invisibility=101 light blocker must not be clickable");
    assert_eq!(native_click(&mut vm, client, hidden_wall, (20, 21)), 1., "invisibility=100 blocker must not be clickable with see_invisible=0");

    let mob = vm.client_mob(client).unwrap();
    vm.set_var(&Value::Ref(mob), "see_invisible", Value::Num(255.)).unwrap();
    view(&mut vm, client, &rx);
    assert_eq!(native_click(&mut vm, client, abstract_wall, (22, 20)), 1., "invisibility=101 stays non-clickable even at see_invisible=255");
    assert_eq!(native_click(&mut vm, client, abstract_light, (21, 20)), 1., "invisibility=101 light stays non-clickable even at see_invisible=255");
    assert_eq!(native_click(&mut vm, client, hidden_wall, (20, 21)), 2., "invisibility=100 becomes clickable once mob can see it");
}

#[test]
fn intra_view_appearance_handoff_emits_fresh_appearance() {
    let (_root, mut vm) = open_room("");
    let (client, rx) = connect(&mut vm, "handoff");
    let spawn = |vm: &mut Vm, (x, y): (i32, i32), name: &str| {
        let id = create(vm, "/obj/token");
        vm.set_var(&Value::Ref(id), "name", Value::str(name)).unwrap();
        vm.set_var(&Value::Ref(id), "icon_state", Value::str("body")).unwrap();
        vm.relocate(id, Some(*vm.grid.get(&(x, y, 1)).unwrap()));
        id
    };
    let defined_ids = |frames: &[(u16, Vec<u8>)]| -> Vec<u32> {
        frames.iter().filter(|(kind, _)| *kind == T_APPEARANCE)
            .map(|(_, body)| u32::from_le_bytes(body[..4].try_into().unwrap()))
            .collect()
    };

    // Case 1: old atom removed and new atom adopts identical appearance on the same tile in one view.
    let old_a = spawn(&mut vm, (21, 20), "handoff_a");
    view(&mut vm, client, &rx);
    let old_app_a = vm.clients[&client].native.as_ref().unwrap().known.get(old_a).unwrap().placed.unwrap().appearance;

    vm.delete(old_a).unwrap();
    let new_a = spawn(&mut vm, (21, 20), "handoff_a");
    let frames = view(&mut vm, client, &rx);
    let new_app_a = vm.clients[&client].native.as_ref().unwrap().known.get(new_a).unwrap().placed.unwrap().appearance;
    assert_ne!(new_app_a, old_app_a, "intra-view handoff must allocate a fresh appearance ID");
    assert!(defined_ids(&frames).contains(&new_app_a), "fresh T_APPEARANCE must be emitted for {new_app_a}");

    // Case 2: new atom appears on an earlier grid cell than the old atom that changes appearance in the same view.
    let old_b = spawn(&mut vm, (21, 21), "handoff_b");
    view(&mut vm, client, &rx);
    let old_app_b = vm.clients[&client].native.as_ref().unwrap().known.get(old_b).unwrap().placed.unwrap().appearance;

    vm.set_var(&Value::Ref(old_b), "name", Value::str("changed_b")).unwrap();
    let new_b = spawn(&mut vm, (19, 19), "handoff_b");
    let frames = view(&mut vm, client, &rx);
    let new_app_b = vm.clients[&client].native.as_ref().unwrap().known.get(new_b).unwrap().placed.unwrap().appearance;
    assert_ne!(new_app_b, old_app_b, "reverse-order intra-view handoff must allocate a fresh appearance ID");
    assert!(defined_ids(&frames).contains(&new_app_b), "fresh T_APPEARANCE must be emitted for {new_app_b}");

    // Retired IDs are reclaimed after finish_view with no lingering superseded entries.
    assert!(vm.clients[&client].native.as_ref().unwrap().palette.superseded.is_empty());
}

#[test]
fn intra_view_handoff_covers_client_images_areas_and_child_pins() {
    let (_root, mut vm) = open_room(
        r#"
/area/zone_a
    name = "shared_zone"
    icon = 'equipment.dmi'
    icon_state = "floor"
/area/zone_b
    name = "shared_zone"
    icon = 'equipment.dmi'
    icon_state = "floor"
/obj/overlay_badge
    icon = 'equipment.dmi'
    icon_state = "badge"
"#,
    );
    let (client, rx) = connect(&mut vm, "held_handoff");
    let defined_ids = |frames: &[(u16, Vec<u8>)]| -> Vec<u32> {
        frames
            .iter()
            .filter(|(kind, _)| *kind == T_APPEARANCE)
            .map(|(_, body)| u32::from_le_bytes(body[..4].try_into().unwrap()))
            .collect()
    };
    let turf = *vm.grid.get(&(21, 20, 1)).unwrap();
    let badge = create(&mut vm, "/obj/overlay_badge");
    let make_image = |vm: &mut Vm| -> ObjId {
        let img = create(vm, "/image");
        vm.set_var(&Value::Ref(img), "icon", Value::Resource("equipment.dmi".into())).unwrap();
        vm.set_var(&Value::Ref(img), "icon_state", Value::str("jacket")).unwrap();
        vm.set_var(&Value::Ref(img), "loc", Value::Ref(turf)).unwrap();
        vm.set_var(&Value::Ref(img), "overlays", Value::list(vec![Value::Ref(badge)])).unwrap();
        img
    };

    // Case 1: client.images intra-view handoff must retire BOTH parent and child overlay pins.
    let img1 = make_image(&mut vm);
    vm.set_var(&Value::Ref(client), "images", Value::list(vec![Value::Ref(img1)])).unwrap();
    view(&mut vm, client, &rx);
    let img1_pins: Vec<u32> = vm.clients[&client]
        .native
        .as_ref()
        .unwrap()
        .held_images
        .get(&img1)
        .unwrap()
        .pins
        .iter()
        .copied()
        .collect();
    assert!(img1_pins.len() >= 2, "expected parent + child overlay pins, got {img1_pins:?}");

    let img2 = make_image(&mut vm);
    vm.set_var(&Value::Ref(client), "images", Value::list(vec![Value::Ref(img2)])).unwrap();
    let frames = view(&mut vm, client, &rx);
    let img2_pins: Vec<u32> = vm.clients[&client]
        .native
        .as_ref()
        .unwrap()
        .held_images
        .get(&img2)
        .unwrap()
        .pins
        .iter()
        .copied()
        .collect();
    let emitted = defined_ids(&frames);
    for &pin in &img2_pins {
        assert!(!img1_pins.contains(&pin), "image handoff reused retired pin {pin} from {img1_pins:?}");
        assert!(emitted.contains(&pin), "fresh T_APPEARANCE missing for image pin {pin}");
    }
    assert!(vm.clients[&client].native.as_ref().unwrap().palette.superseded.is_empty());
    // Clear client.images before Case 2 so `badge` is exclusively owned by `area_a`.
    vm.set_var(&Value::Ref(client), "images", Value::list(Vec::new())).unwrap();
    view(&mut vm, client, &rx);

    // Case 2: departing area -> entering area with identical appearance + child overlay in one tick.
    let area_a = create(&mut vm, "/area/zone_a");
    let area_b = create(&mut vm, "/area/zone_b");
    for a in [area_a, area_b] {
        vm.set_var(&Value::Ref(a), "overlays", Value::list(vec![Value::Ref(badge)])).unwrap();
    }
    vm.relocate(turf, Some(area_a));
    view(&mut vm, client, &rx);
    let area_a_pins: Vec<u32> = vm.clients[&client]
        .native
        .as_ref()
        .unwrap()
        .held_areas
        .get(&area_a)
        .unwrap()
        .pins
        .iter()
        .copied()
        .collect();
    assert!(area_a_pins.len() >= 2, "expected parent + child overlay pins on area, got {area_a_pins:?}");

    vm.relocate(turf, Some(area_b));
    let frames = view(&mut vm, client, &rx);
    let area_b_pins: Vec<u32> = vm.clients[&client]
        .native
        .as_ref()
        .unwrap()
        .held_areas
        .get(&area_b)
        .unwrap()
        .pins
        .iter()
        .copied()
        .collect();
    let emitted = defined_ids(&frames);
    for &pin in &area_b_pins {
        assert!(!area_a_pins.contains(&pin), "area handoff reused retired pin {pin} from {area_a_pins:?}");
        assert!(emitted.contains(&pin), "fresh T_APPEARANCE missing for area pin {pin}");
    }
    assert!(vm.clients[&client].native.as_ref().unwrap().palette.superseded.is_empty());

    // Clear area_b before Case 3 so `badge` is exclusively owned by `old_ov`.
    let default_area = vm.areas.values().copied().find(|&a| a != area_a && a != area_b).unwrap();
    vm.relocate(turf, Some(default_area));
    view(&mut vm, client, &rx);

    // Case 3: changing atom + reverse-order spawning atom with identical child overlay retires old.pins.
    let spawn_with_overlay = |vm: &mut Vm, (x, y): (i32, i32), name: &str| {
        let id = create(vm, "/obj/token");
        vm.set_var(&Value::Ref(id), "name", Value::str(name)).unwrap();
        vm.set_var(&Value::Ref(id), "icon_state", Value::str("body")).unwrap();
        vm.set_var(&Value::Ref(id), "overlays", Value::list(vec![Value::Ref(badge)])).unwrap();
        vm.relocate(id, Some(*vm.grid.get(&(x, y, 1)).unwrap()));
        id
    };
    let old_ov = spawn_with_overlay(&mut vm, (21, 21), "ov_handoff");
    view(&mut vm, client, &rx);
    let old_ov_pins: Vec<u32> = vm.clients[&client]
        .native
        .as_ref()
        .unwrap()
        .known
        .get(old_ov)
        .unwrap()
        .look
        .as_ref()
        .unwrap()
        .pins
        .iter()
        .copied()
        .collect();
    assert!(old_ov_pins.len() >= 2);

    vm.set_var(&Value::Ref(old_ov), "name", Value::str("ov_changed")).unwrap();
    let new_ov = spawn_with_overlay(&mut vm, (19, 19), "ov_handoff");
    let frames = view(&mut vm, client, &rx);
    let new_ov_pins: Vec<u32> = vm.clients[&client]
        .native
        .as_ref()
        .unwrap()
        .known
        .get(new_ov)
        .unwrap()
        .look
        .as_ref()
        .unwrap()
        .pins
        .iter()
        .copied()
        .collect();
    let emitted = defined_ids(&frames);
    for &pin in &new_ov_pins {
        assert!(!old_ov_pins.contains(&pin), "child overlay handoff reused retired pin {pin}");
        assert!(emitted.contains(&pin), "fresh T_APPEARANCE missing for child overlay pin {pin}");
    }
    assert!(vm.clients[&client].native.as_ref().unwrap().palette.superseded.is_empty());
}

#[test]
fn polled_atoms_stay_quiet_and_prune_on_delete() {
    let (_root, mut vm) = open_room("");
    let (client, rx) = connect(&mut vm, "poller");
    let tile = *vm.grid.get(&(21, 20, 1)).unwrap();

    // Give a token a non-identity /matrix transform so its Watch is Watch::Polled
    // (identity matrices are normalized to null by stored_transform).
    let obj = create(&mut vm, "/obj/token");
    let mat = create(&mut vm, "/matrix");
    vm.set_var(&Value::Ref(mat), "a", Value::Num(1.5)).unwrap();
    vm.set_var(&Value::Ref(obj), "transform", Value::Ref(mat)).unwrap();
    let stored_mat = vm
        .obj(obj)
        .unwrap()
        .vars
        .get_sym(sym::TRANSFORM)
        .and_then(Value::as_ref)
        .expect("non-identity transform must be stored as a /matrix ref");
    vm.relocate(obj, Some(tile));

    let first = view(&mut vm, client, &rx);
    assert!(!first.is_empty());
    assert!(
        vm.caches.native_mirror.polled_len() >= 1,
        "atom with /matrix transform must register in Mirror::polled_atoms"
    );
    let scans_after_first = vm.caches.native_mirror.look_again_count();

    // Quiet ticks must keep the tile version intact with ZERO look_again tile rescans.
    for _ in 0..5 {
        let idle = view(&mut vm, client, &rx);
        assert!(idle.is_empty(), "unchanged polled atom must emit no frames");
        assert_eq!(
            vm.caches.native_mirror.look_again_count(),
            scans_after_first,
            "unchanged polled atom must NOT trigger look_again tile rescans"
        );
    }

    // Mutating the stored matrix in place must invalidate only that atom's tile and emit an update.
    vm.set_var(&Value::Ref(stored_mat), "a", Value::Num(2.)).unwrap();
    let updated = view(&mut vm, client, &rx);
    assert!(
        updated.iter().any(|(k, _)| *k == T_APPEARANCE),
        "in-place matrix mutation must emit updated appearance"
    );
    assert_eq!(
        vm.caches.native_mirror.look_again_count(),
        scans_after_first + 1,
        "only the polled atom's single tile should rescan"
    );
    let scans_after_update = vm.caches.native_mirror.look_again_count();
    assert!(view(&mut vm, client, &rx).is_empty());
    assert_eq!(vm.caches.native_mirror.look_again_count(), scans_after_update);

    // Deleting the polled atom must prune it from polled_atoms immediately.
    vm.delete(obj).unwrap();
    let removed = view(&mut vm, client, &rx);
    assert!(!removed.is_empty());
    assert_eq!(
        vm.caches.native_mirror.polled_len(),
        0,
        "deleted polled atom must be pruned from polled_atoms immediately"
    );
    let scans_after_delete = vm.caches.native_mirror.look_again_count();
    assert!(view(&mut vm, client, &rx).is_empty());
    assert_eq!(vm.caches.native_mirror.look_again_count(), scans_after_delete);
}

#[test]
fn emit_missile_encodes_z_greater_than_one_turf_ref() {
    use crate::byond_media::{decode_missile, MISSILE};

    let (_root, mut vm) = room_from(
        r#"
/client/authenticate = 0
/world
    maxx = 10
    maxy = 8
    maxz = 2
    view = 4
/turf/icon = 'equipment.dmi'
/obj/projectile
    icon = 'equipment.dmi'
    icon_state = "body"
/mob/Login()
    ..()
    loc = locate(4, 4, 2)
"#,
    );
    let (client, rx) = connect(&mut vm, "z2_shooter");
    let start_turf = *vm.grid.get(&(3, 4, 2)).unwrap();
    let end_turf = *vm.grid.get(&(6, 4, 2)).unwrap();
    let proj = create(&mut vm, "/obj/projectile");
    vm.relocate(proj, Some(start_turf));
    view(&mut vm, client, &rx);

    let mut frame = Frame::new(Value::Null, Value::Null);
    vm.call_global_pub(
        &mut frame,
        "missile",
        vec![
            (None, Value::Ref(proj)),
            (None, Value::Ref(start_turf)),
            (None, Value::Ref(end_turf)),
        ],
    )
    .unwrap();
    let missiles: Vec<_> = rx
        .try_iter()
        .filter_map(|p| match p {
            WsPayload::Native(MISSILE, body) => Some(decode_missile(&body).unwrap()),
            _ => None,
        })
        .collect();
    assert_eq!(missiles.len(), 1);
    let expected_idx = ((2u32 - 1) * 8 + (4 - 1)) * 10 + (3 - 1);
    assert_eq!(
        missiles[0].start_turf_ref,
        (1u32 << 24) | expected_idx,
        "emit_missile must include (z - 1) * maxy * maxx in start_turf_ref"
    );
    assert_eq!((missiles[0].start_x, missiles[0].start_y), (2, 3));
    assert_eq!((missiles[0].end_x, missiles[0].end_y), (5, 3));
}

#[test]
fn native_client_caps_caches_and_browser_subpass_skips_mirror_open() {
    let (_root, mut vm) = room();
    assert!(vm.caches.native_mirror.client_caps.get().is_none());
    let caps1 = vm.native_client_caps();
    assert!(vm.caches.native_mirror.client_caps.get().is_some());
    let caps2 = vm.native_client_caps();
    assert_eq!(caps1, caps2);

    // invalidate_proc_settings must clear the cached capabilities.
    vm.invalidate_proc_settings(&Default::default());
    assert!(vm.caches.native_mirror.client_caps.get().is_none());
    assert_eq!(vm.native_client_caps(), caps1);

    // Browser-only subpass must not call Mirror::open even when a native client is connected.
    let (native_client, _nat_rx) = connect(&mut vm, "nat_user");
    let (b_tx, _b_rx) = channel();
    let browser_client = vm.connect(
        &Login {
            key: "browser_user".into(),
            locale: "en".into(),
            token: String::new(),
            cid: String::new(),
            address: "127.0.0.1".into(),
            view_delta: false,
        },
        WsOut::from_channel(b_tx),
    );
    vm.send_views_for(None);
    let pass_before = vm.caches.native_mirror.pass_count();
    vm.send_views_for(Some(browser_client));
    assert_eq!(
        vm.caches.native_mirror.pass_count(),
        pass_before,
        "browser-only subpass must skip Mirror::open"
    );
    vm.send_views_for(Some(native_client));
    assert_eq!(
        vm.caches.native_mirror.pass_count(),
        pass_before + 1,
        "native subpass must open Mirror"
    );
}

#[test]
fn cached_visual_scene_and_images_track_child_mutations_overrides_and_openspace() {
    let (_root, mut vm) = room_from(
        r#"/world
    maxx = 8
    maxy = 8
    maxz = 2
/turf
    icon = 'equipment.dmi'
    icon_state = "floor"
/obj/light
    icon = 'equipment.dmi'
    icon_state = "body"
/obj/prop
    icon = 'equipment.dmi'
    icon_state = "body"
/mob/player
    icon = 'equipment.dmi'
    icon_state = "body"
/mob/player/Login()
    ..()
    loc = locate(4, 4, 1)
"#,
    );
    let (client, rx) = connect(&mut vm, "viewer");
    let turf = *vm.grid.get(&(4, 4, 1)).unwrap();
    let lower_turf = *vm.grid.get(&(4, 4, 2)).unwrap();
    let lower_adj = *vm.grid.get(&(5, 4, 2)).unwrap();

    // Nullspace lighting object attached to turf.vis_contents + referenced lower turf.
    let light = create(&mut vm, "/obj/light");
    let lower_prop = create(&mut vm, "/obj/prop");
    vm.relocate(lower_prop, Some(lower_turf));
    vm.vis_link_at(turf, &Value::Ref(light), None);
    vm.vis_link_at(turf, &Value::Ref(lower_turf), None);

    // Private image attached to turf (using available equipment.dmi so all_settled == true).
    let img = create(&mut vm, "/image");
    vm.set_var(&Value::Ref(img), "icon", Value::Resource("equipment.dmi".into())).unwrap();
    vm.set_var(&Value::Ref(img), "icon_state", Value::str("body")).unwrap();
    vm.set_var(&Value::Ref(img), "loc", Value::Ref(turf)).unwrap();
    vm.set_var(&Value::Ref(client), "images", Value::list(vec![Value::Ref(img)])).unwrap();

    // Initial view populates VisualCache and ImagesCache (cross-checked by view.audit).
    let initial = view(&mut vm, client, &rx);
    assert!(!initial.is_empty());
    {
        let nv = vm.clients[&client].native.as_ref().unwrap();
        assert!(nv.visual_cache.membership_valid);
        assert!(nv.images_cache.bindings_valid);
        assert!(nv.images_cache.all_settled);
    }

    // Idle ticks hit both caches and emit 0 frames (still cross-checked by view.audit).
    assert!(view(&mut vm, client, &rx).is_empty());
    assert!(view(&mut vm, client, &rx).is_empty());

    // Mutate only the off-map vis_contents child's color without mutating vis_contents list.
    vm.set_var(&Value::Ref(light), "color", Value::str("#ff0000")).unwrap();
    let color_frames = view(&mut vm, client, &rx);
    assert!(!color_frames.is_empty(), "off-map vis_contents child mutation must emit updates");
    assert!(view(&mut vm, client, &rx).is_empty());

    // Toggle image.override on a cached private image -> must invalidate ImagesCache & re-emit.
    vm.set_var(&Value::Ref(img), "override", Value::Num(1.0)).unwrap();
    let ovr_frames = view(&mut vm, client, &rx);
    assert!(!ovr_frames.is_empty(), "image.override mutation must invalidate ImagesCache");
    assert!(view(&mut vm, client, &rx).is_empty());

    // Move an atom off a referenced lower turf -> must invalidate VisualCache referenced_turfs.
    vm.relocate(lower_prop, Some(lower_adj));
    let moved_lower = view(&mut vm, client, &rx);
    assert!(!moved_lower.is_empty(), "standing atom leaving referenced_turf must update view");
    assert!(view(&mut vm, client, &rx).is_empty());

    // Detach vis_contents child -> vis_contents_rev invalidates VisualCache cleanly.
    assert!(vm.vis_unlink(turf, light));
    let unlinked = view(&mut vm, client, &rx);
    assert!(!unlinked.is_empty());
    assert!(view(&mut vm, client, &rx).is_empty());
}

#[test]
fn a_visual_scene_outlives_changes_it_does_not_show() {
    let (_root, mut vm) = room_from(
        r#"/world
    maxx = 40
    maxy = 8
    maxz = 1
/turf
    icon = 'equipment.dmi'
    icon_state = "floor"
/obj/light
    icon = 'equipment.dmi'
    icon_state = "body"
/mob/player
    icon = 'equipment.dmi'
    icon_state = "body"
/mob/player/Login()
    ..()
    loc = locate(4, 4, 1)
"#,
    );
    let (client, rx) = connect(&mut vm, "viewer");
    let near = *vm.grid.get(&(4, 4, 1)).unwrap();
    let far = *vm.grid.get(&(38, 4, 1)).unwrap();
    let light = create(&mut vm, "/obj/light");
    vm.vis_link_at(near, &Value::Ref(light), None);
    view(&mut vm, client, &rx);
    view(&mut vm, client, &rx);
    let collected = |vm: &Vm| vm.clients[&client].native.as_ref().unwrap().visual_cache.collected;
    let before = collected(&vm);

    let elsewhere = create(&mut vm, "/obj/light");
    vm.vis_link_at(far, &Value::Ref(elsewhere), None);
    assert!(view(&mut vm, client, &rx).is_empty());
    vm.destroy_without_del(elsewhere);
    assert!(view(&mut vm, client, &rx).is_empty());
    assert_eq!(collected(&vm), before, "what happens out of sight must not cost a new scene");

    // A shown child gets a child of its own, two of them swap places, then one is deleted.
    let nested = create(&mut vm, "/obj/light");
    vm.vis_link_at(light, &Value::Ref(nested), None);
    assert!(!view(&mut vm, client, &rx).is_empty());
    let second = create(&mut vm, "/obj/light");
    vm.vis_link_at(light, &Value::Ref(second), None);
    assert!(!view(&mut vm, client, &rx).is_empty());
    vm.vis_unlink(light, nested);
    vm.vis_link_at(light, &Value::Ref(nested), None);
    assert!(!view(&mut vm, client, &rx).is_empty());
    vm.destroy_without_del(nested);
    assert!(!view(&mut vm, client, &rx).is_empty());
    assert_eq!(collected(&vm), before + 4);
    assert!(view(&mut vm, client, &rx).is_empty());
}

#[test]
fn native_view_pixel_step_zero_t38_cache_stability_and_slow_socket_pacing() {
    use std::net::{TcpListener, TcpStream};
    use std::sync::Arc;
    use std::time::Instant;

    let (_root, mut vm) = room_from(
        r#"/world
    maxx = 15
    maxy = 15
    maxz = 1
    view = 5
    mob = /mob/crew
/turf
    icon = 'equipment.dmi'
    icon_state = "floor"
/obj/item
    icon = 'equipment.dmi'
    icon_state = "body"
/obj/hud
    icon = 'equipment.dmi'
    icon_state = "body"
    screen_loc = "1,1"
/mob/crew
    icon = 'equipment.dmi'
    icon_state = "body"
/mob/crew/Login()
    ..()
    loc = locate(8, 8, 1)
/datum/ephemeral
    var/x = 1
"#,
    );

    // 1. Connect 4 healthy DreamSeeker clients + 1 browser client (to check atom_app_cache isolation).
    let mut healthy = Vec::new();
    let mut rxs = Vec::new();
    let mut mobs = Vec::new();
    for i in 0..4usize {
        let (c, rx) = connect(&mut vm, &format!("healthy_{i}"));
        let mob = vm.get_var(&Value::Ref(c), "mob").unwrap().as_ref().unwrap();
        let turf = *vm.grid.get(&(7 + i as i32, 8, 1)).unwrap();
        vm.relocate(mob, Some(turf));
        let hud = create(&mut vm, "/obj/hud");
        vm.set_var(&Value::Ref(c), "screen", Value::list(vec![Value::Ref(hud)])).unwrap();
        healthy.push(c);
        rxs.push(rx);
        mobs.push(mob);
    }
    let item = create(&mut vm, "/obj/item");
    vm.relocate(item, Some(*vm.grid.get(&(8, 7, 1)).unwrap()));

    let img = create(&mut vm, "/image");
    vm.set_var(&Value::Ref(img), "loc", Value::Ref(mobs[0])).unwrap();
    vm.set_var(&Value::Ref(img), "maptext", Value::str("<span>hello</span>")).unwrap();
    for &c in &healthy {
        vm.set_var(&Value::Ref(c), "images", Value::list(vec![Value::Ref(img)])).unwrap();
    }

    // 2. Connect 2 slow DreamSeeker clients backed by real NativeSender::socket_channel.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let mut slow_clients = Vec::new();
    let mut _slow_rxs = Vec::new();
    let mut _peers = Vec::new();
    for i in 0..2usize {
        let sock = TcpStream::connect(addr).unwrap();
        let (peer, _) = listener.accept().unwrap();
        let (sender, out_rx) = crate::net::NativeSender::socket_channel(Arc::new(sock));
        let out = WsOut::with_native_catalog(sender, Default::default());
        let login = Login {
            key: format!("slow_{i}"),
            locale: "en".into(),
            token: String::new(),
            cid: String::new(),
            address: "127.0.0.1".into(),
            view_delta: false,
        };
        let c = vm.connect(&login, out);
        slow_clients.push(c);
        _slow_rxs.push(out_rx);
        _peers.push(peer);
    }

    // Initial warmup view for every client.
    vm.tick_count += 1;
    vm.tick_start = Instant::now();
    vm.send_views();
    for rx in &rxs {
        while rx.try_recv().is_ok() {}
    }

    let img_before: Vec<u32> = healthy.iter().map(|&c| vm.clients[&c].native.as_ref().unwrap().images_cache.collected).collect();
    let vis_before: Vec<u32> = healthy.iter().map(|&c| vm.clients[&c].native.as_ref().unwrap().visual_cache.collected).collect();

    // 3. Pure sub-tile pixel_x / step_x updates + unrelated /datum deletion:
    //    must emit ZERO T_APPEARANCE (38) frames and ZERO ImagesCache/VisualCache recollects,
    //    while still delivering updated type 7/8 Placed offsets (verified by audit.rs).
    for step in 1..=4i32 {
        vm.tick_count += 1;
        vm.time += 0.5;
        vm.tick_start = Instant::now();
        let tmp = create(&mut vm, "/datum/ephemeral");
        vm.destroy_without_del(tmp);
        for &m in &mobs {
            vm.set_var(&Value::Ref(m), "pixel_x", Value::Num((step * 2) as f32)).unwrap();
            vm.set_var(&Value::Ref(m), "step_x", Value::Num(step as f32)).unwrap();
        }
        vm.set_var(&Value::Ref(item), "pixel_x", Value::Num((step * 3) as f32)).unwrap();
        vm.send_views();

        let mut t38_count = 0usize;
        let mut t7_or_8_count = 0usize;
        for rx in &rxs {
            while let Ok(msg) = rx.try_recv() {
                match msg {
                    WsPayload::Native(t, _) => {
                        if t == T_APPEARANCE { t38_count += 1; }
                        if t == T_MOB_POSITION || t == T_OBJ_POSITION { t7_or_8_count += 1; }
                    }
                    WsPayload::NativeBatch(frames) => {
                        for (t, _) in frames {
                            if t == T_APPEARANCE { t38_count += 1; }
                            if t == T_MOB_POSITION || t == T_OBJ_POSITION { t7_or_8_count += 1; }
                        }
                    }
                    _ => {}
                }
            }
        }
        assert_eq!(t38_count, 0, "movable pixel_x/step_x must not emit T_APPEARANCE (38)");
        assert!(t7_or_8_count > 0, "movable pixel_x/step_x must still emit type 7/8 Placed updates");
    }

    // Check browser appearance_json_str still includes `"x":12` on `item` (no own_look atom_app_cache poisoning!).
    let browser_json = vm.appearance_json_str(&Value::Ref(item), None, 0).unwrap();
    assert!(
        browser_json.contains("\"x\":12"),
        "browser appearance_json_str must retain movable pixel_x after native own_look: {browser_json}"
    );
    let native_json = vm.own_appearance_json(item, None, 0).unwrap();
    assert!(
        !native_json.contains("\"x\":"),
        "native own_appearance_json must omit movable pixel_x: {native_json}"
    );

    let img_after: Vec<u32> = healthy.iter().map(|&c| vm.clients[&c].native.as_ref().unwrap().images_cache.collected).collect();
    let vis_after: Vec<u32> = healthy.iter().map(|&c| vm.clients[&c].native.as_ref().unwrap().visual_cache.collected).collect();
    assert_eq!(img_after, img_before, "unrelated /datum deletion & pixel steps must not bust ImagesCache");
    assert_eq!(vis_after, vis_before, "unrelated /datum deletion & pixel steps must not bust VisualCache");

    // 4. Multi-tick skip (5 mirror passes while item mutates): ImagesCache & VisualCache still hit via pass_history!
    for step in 5..=9i32 {
        vm.tick_count += 1;
        vm.set_var(&Value::Ref(item), "pixel_x", Value::Num((step * 2) as f32)).unwrap();
        let mut mirror = std::mem::take(&mut vm.caches.native_mirror);
        mirror.open(&vm);
        mirror.close();
        vm.caches.native_mirror = mirror;
    }
    vm.send_native_view(healthy[0]);
    assert_eq!(
        vm.clients[&healthy[0]].native.as_ref().unwrap().images_cache.collected,
        img_before[0],
        "multi-tick NativePace skip must keep ImagesCache incremental hit"
    );
    assert_eq!(
        vm.clients[&healthy[0]].native.as_ref().unwrap().visual_cache.collected,
        vis_before[0],
        "multi-tick NativePace skip must keep VisualCache incremental hit"
    );

    // 5. Slow clients paused at MAX_UNSENT_VIEWS must NEVER steal due_native_views() pacing slots!
    for &sc in &slow_clients {
        while vm.clients[&sc].out.queued_native_views() < crate::world::view::MAX_UNSENT_VIEWS {
            assert!(vm.clients[&sc].out.send_native_frames(vec![(T_MOB_POSITION, vec![0u8; 8])]));
        }
    }
    vm.caches.native_pace = crate::world::view::NativePace::with_cost(30_000.0); // tight capacity (< 4)
    let mut healthy_served = 0usize;
    let mut slow_selected = 0usize;
    for _ in 0..8 {
        vm.tick_start = Instant::now();
        if let Some(batch) = vm.due_native_views() {
            for c in batch {
                if slow_clients.contains(&c) {
                    slow_selected += 1;
                } else {
                    healthy_served += 1;
                }
            }
        }
    }
    assert_eq!(slow_selected, 0, "paused slow-TCP clients must never steal NativePace turns");
    assert!(healthy_served > 0, "healthy clients must receive pacing turns");
}
