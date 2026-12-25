//! Exercise the same per-client sender as the game tick.
use super::*;
use crate::byond_media::{decode_animate, AnimatePacket, ANIMATE};
use crate::natives::{AnimStep, AnimTrack};
use crate::net::{Login, WsOut, WsPayload};
use serde_json::json;
use std::sync::mpsc::{channel, Receiver};

fn view(vm: &mut Vm, client: ObjId, rx: &Receiver<WsPayload>) -> Vec<(u16, Vec<u8>)> {
    vm.send_native_view(client, &mut HashMap::default());
    rx.try_iter()
        .filter_map(|msg| match msg {
            WsPayload::Native(t, b) => Some((t, b)),
            _ => None,
        })
        .collect()
}
fn connect(vm: &mut Vm, key: &str) -> (ObjId, Receiver<WsPayload>) {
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
fn create(vm: &mut Vm, path: &str) -> ObjId {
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
    let root = tempfile::tempdir().unwrap();
    let dme = root.path().join("room.dme");
    std::fs::write(
        root.path().join("equipment.dmi"),
        include_bytes!("../../../../tests/native/equipment.dmi"),
    )
    .unwrap();
    std::fs::write(
        &dme,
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
    .unwrap();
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
fn packets(frames: &[(u16, Vec<u8>)]) -> Vec<AnimatePacket> {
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
        vm.ext.animations.insert(id, vec![sequence.clone()]);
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
    let placed: Vec<u32> = frames
        .iter()
        .filter(|(kind, b)| matches!(*kind, T_MOB_POSITION | T_OBJ_POSITION) && b.starts_with(&[1, 0, 1]))
        .map(|(_, b)| u32::from_le_bytes(b[3..7].try_into().unwrap()))
        .collect();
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
    let mut gone = vec![1, 1];
    push_u32(&mut gone, reused);
    push_u16(&mut gone, 1);
    assert!(removal.iter().any(|(kind, b)| *kind == T_OBJ_POSITION && b.starts_with(&gone)));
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
    let mut placed = vec![1, 0, 1];
    push_u32(&mut placed, reused);
    push_u16(&mut placed, 2);
    assert!(frames.iter().any(|(kind, b)| *kind == T_OBJ_POSITION && b.starts_with(&placed)));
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
    let app = visual::appearance(&mut vm, turf, &mut HashMap::default()).unwrap();
    assert!(
        serde_json::from_str::<serde_json::Value>(&app).unwrap()["o"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let added = view(&mut vm, client, &rx);
    let own = added.iter().find(|(t, _)| *t == 51).unwrap();
    assert_eq!(&own.1[8..], &[7, 1, 0, 0, 0, 1, 0, 1, 24, 0, 0, 0]);
    let pos = [1, 0, 1, 1, 0, 0, 0, 0, 0];
    let (_, entry) = added
        .iter()
        .find(|(t, b)| *t == 216 && b.starts_with(&pos))
        .unwrap();
    let mut tail = vec![1, 0, 2];
    push_u32(&mut tail, wire(&vm, client, child));
    assert_eq!(&entry[13..], tail);
    assert!(added.iter().any(|(t, b)| *t == 8
        && b.get(9) == Some(&1)
        && b.ends_with(&[1, 0, 1, 1, 0, 0, 0, 0, 0])));
    assert!(!view(&mut vm, peer, &other).iter().any(|(t, _)| *t == 51));
    assert!(view(&mut vm, client, &rx).is_empty());
    vm.set_var(&Value::Ref(image), "loc", Value::Null).unwrap();
    vm.set_var(&Value::Ref(turf), "vis_contents", Value::list(vec![]))
        .unwrap();
    let removed = view(&mut vm, client, &rx);
    assert!(removed
        .iter()
        .any(|(t, b)| *t == 53 && b[8..13] == [0, 255, 255, 0, 0]));
    assert!(removed.contains(&(216, [&pos[..], &[255, 255, 0, 0, 0, 0]].concat())));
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
        frames
            .into_iter()
            .filter_map(|(kind, body)| {
                if kind != T_OBJ_POSITION || !body.starts_with(&[1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]) {
                    return None;
                }
                assert_eq!(&body[15..17], &[1, 0]);
                assert_eq!(body.last(), Some(&0));
                Some((
                    u32::from_le_bytes(body[11..15].try_into().unwrap()),
                    body[17..body.len() - 1].to_vec(),
                ))
            })
            .collect()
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
fn turf_membership_matches_the_stock_516_1689_bridge_capture() {
    // Same hello-room attach/detach records read by bridge::view's
    // stock_visual_contents_attach_and_detach_from_turf test.
    let empty = visual::Membership::new();
    let entries = [(visual::Owner::Turf([7, 8, 0]), (0, vec![(2, 0)]))].into();
    let mut frames = Vec::new();
    visual::update(&empty, &entries, &mut frames);
    visual::update(&entries, &entries, &mut frames);
    visual::update(&entries, &empty, &mut frames);
    assert_eq!(
        frames,
        [
            (
                216,
                vec![1, 0, 1, 7, 0, 8, 0, 0, 0, 0, 0, 0, 0, 1, 0, 2, 0, 0, 0, 0]
            ),
            (216, vec![1, 0, 1, 7, 0, 8, 0, 0, 0, 255, 255, 0, 0, 0, 0]),
        ]
    );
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
                    dir: 2,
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
                    dir: 2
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
        .all(|id| vm.clients[&client].view_ids.contains(id)));
    let positions = frames
        .iter()
        .filter(|(kind, _)| *kind == T_OBJ_POSITION)
        .count();
    assert!(positions >= objects.len());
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

#[test]
fn nullspace_eye_still_receives_private_screen_edits_and_map_removals() {
    let (_root, mut vm) = room();
    let (client, rx) = connect(&mut vm, "owner");
    let mob = vm.client_mob(client).unwrap();
    let tile = *vm.grid.get(&(2, 1, 1)).unwrap();
    let token = create(&mut vm, "/obj/token");
    vm.relocate(token, Some(tile));
    view(&mut vm, client, &rx);
    assert!(vm.clients[&client].view_ids.contains(&token));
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
    assert!(vm.clients[&client].view_ids.contains(&hud));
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
    assert!(!vm.clients[&client].view_ids.contains(&hud));
    vm.set_var(&Value::Ref(mob), "see_invisible", Value::Num(15.))
        .unwrap();
    let visible = view(&mut vm, client, &rx);
    assert!(visible.contains(&(7, vec![0x81, 2, 15, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])));
    assert!(!visible.iter().any(|(t, _)| *t == 118));
    assert!(vm.clients[&client].view_ids.contains(&hud));
    vm.set_var(&Value::Ref(hud), "invisibility", Value::Num(101.))
        .unwrap();
    let hidden = view(&mut vm, client, &rx);
    let refresh = &hidden.iter().find(|(t, _)| *t == 118).unwrap().1;
    assert_eq!(refresh.len(), 14);
    assert_eq!(refresh[0], 3);
    assert_eq!(&refresh[1..10], &record[1..10]);
    assert!(!vm.clients[&client].view_ids.contains(&hud));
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
    vm.send_native_view(client, &mut HashMap::default());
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
    assert!(!vm.clients[&client].view_ids.contains(&dim_area));
    assert!(!vm.clients[&client].view_ids.contains(&hidden_area));
    assert!(!vm.clients[&client].view_ids.contains(&ghost_area));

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
    assert!(vm.clients[&client].view_ids.contains(&dim_area));
    assert!(vm.clients[&client].view_ids.contains(&ghost_area));
    assert!(!vm.clients[&client].view_ids.contains(&hidden_area));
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
    assert!(vm.clients[&native_client].view_contains(low_turf));
    assert!(vm.clients[&native_client].view_contains(high_area));
    assert!(vm.clients[&native_client].view_contains(token));
    assert!(vm.clients[&native_client].view_contains(mob));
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
        FlickTarget::State { state, atom_kind: 1, atom_id, .. }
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
    let (kind, stat_wire, dir, app_id) = vm.clients[&client]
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
                    dir,
                    app_id,
                },
                index: 0,
            }],
        )
    );

    // 2. emit_missile start_atom must carry compact wire IDs for both mob and obj emitters.
    let mut frame = Frame::new(Value::Null, Value::Null);
    vm.call_global_pub(
        &mut frame,
        "missile",
        vec![
            (None, Value::Ref(token)),
            (None, Value::Ref(mob)),
            (None, Value::Ref(end_turf)),
        ],
    )
    .unwrap();
    vm.call_global_pub(
        &mut frame,
        "missile",
        vec![
            (None, Value::Ref(token)),
            (None, Value::Ref(token)),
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
    assert_eq!(missiles.len(), 2);
    assert_eq!(missiles[0].start_atom, Some((1, mob_wire)));
    assert_eq!(missiles[1].start_atom, Some((2, token_wire)));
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
fn ring_beyond_the_view_carries_real_turfs_and_near_movables_but_no_input() {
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

    // The view still decides what input can reach.
    let mob = vm.client_mob(client).unwrap();
    let map = vm.client_map(client).unwrap();
    let mut expected: crate::fast::HashSet<ObjId> = map.atoms.iter().copied().filter(|&id| vm.visible_to(mob, id)).collect();
    expected.extend(map.atoms.iter().filter_map(|&id| vm.obj(id).filter(|o| o.kind == Kind::Turf).and_then(|o| o.loc)));
    assert_eq!(vm.clients[&client].view_ids, expected);
    let ring_turf = *vm.grid.get(&(24, 20, 1)).unwrap();
    assert!(!vm.clients[&client].view_contains(ring_turf));
    assert_eq!(native_click(&mut vm, client, near, (22, 20)), 1.);
    assert_eq!(native_click(&mut vm, client, ring[0], (24, 20)), 1.);
    assert_eq!(native_click(&mut vm, client, ring_turf, (24, 20)), 1.);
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
fn the_ring_keeps_the_sight_rules_of_the_view() {
    let (_root, mut vm) = open_room(r#"
    for(var/yy in 18 to 22)
        new /turf/wall(locate(23, yy, 1))
    new /turf/wall(locate(16, 24, 1))
"#);
    let token = create(&mut vm, "/obj/token");
    vm.relocate(token, Some(*vm.grid.get(&(16, 22, 1)).unwrap()));
    vm.set_var(&Value::Ref(token), "invisibility", Value::Num(30.)).unwrap();
    let (client, rx) = connect(&mut vm, "sight");
    let mob = vm.client_mob(client).unwrap();
    let frames = view(&mut vm, client, &rx);
    let mut grid = CachedGrid::default();
    grid.apply(&frames);
    assert_eq!(grid.turf(27, 20), Some(0));
    assert_ne!(grid.turf(23, 20), Some(0));
    assert_ne!(grid.turf(11, 20), Some(0));
    assert_seen_as_by_a_wider_view(&mut vm, client, &grid);
    assert!(!positioned_ids(&frames).contains(&on_wire(&vm, client, token)));

    // A step inside the buffer that changes what is seen sends a patch, not the grid.
    step(&mut vm, mob, 0, 1);
    let frames = view(&mut vm, client, &rx);
    assert_eq!(kinds(&frames), [241]);
    grid.apply(&frames);
    assert_seen_as_by_a_wider_view(&mut vm, client, &grid);

    vm.set_var(&Value::Ref(mob), "see_invisible", Value::Num(30.)).unwrap();
    let frames = view(&mut vm, client, &rx);
    assert!(positioned_ids(&frames).contains(&on_wire(&vm, client, token)));
    assert!(!vm.clients[&client].view_contains(token));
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
    assert!(vm.clients[&client].view_contains(hud_obj));
    assert!(vm.clients[&client].view_contains(child));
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
fn multi_tile_movable_anchored_in_ring_is_not_duplicated_by_margin() {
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
    let mut map = vm.client_map(client).unwrap();
    let in_view = map.atoms.len();
    assert!(map.atoms.contains(&wide));
    vm.client_map_margin(client, [(11, 29), (11, 29)], (5, 5), &mut map.atoms);
    assert_eq!(map.atoms.iter().filter(|&&id| id == wide).count(), 1);
    assert!(!map.atoms[in_view..].contains(&wide));

    let frames = view(&mut vm, client, &rx);
    let wide_wire = on_wire(&vm, client, wide);
    assert_eq!(positioned_ids(&frames).into_iter().filter(|&w| w == wide_wire).count(), 1);
    assert!(vm.clients[&client].view_contains(wide));
}

// Inside the view a cell is drawn when its turf is clickable; in the ring, when a view reaching the buffer edge would include it.
fn assert_seen_as_by_a_wider_view(vm: &mut Vm, client: ObjId, grid: &CachedGrid) {
    let (cx, cy, _) = vm.coords(vm.client_mob(client).unwrap()).unwrap();
    let [x0, y0] = [grid.origin[0], grid.origin[1]].map(|v| i32::from(v) + 1);
    let side = i32::from(CachedGrid::SIDE);
    let [wx, wy] = [(cx - x0).max(x0 + side - 1 - cx), (cy - y0).max(y0 + side - 1 - cy)];
    vm.set_var(&Value::Ref(client), "view", Value::str(&format!("{}x{}", 2 * wx + 1, 2 * wy + 1))).unwrap();
    let wide: crate::fast::HashSet<ObjId> = vm.client_map(client).unwrap().atoms.into_iter().collect();
    vm.set_var(&Value::Ref(client), "view", Value::Num(3.)).unwrap();
    for y in y0..y0 + side {
        for x in x0..x0 + side {
            let turf = *vm.grid.get(&(x, y, 1)).unwrap();
            let drawn = grid.turf(x as u16, y as u16).unwrap() != 0;
            let expected = if (x - cx).abs() <= 3 && (y - cy).abs() <= 3 {
                vm.clients[&client].view_contains(turf)
            } else {
                wide.contains(&turf)
            };
            assert_eq!(drawn, expected, "turf {x},{y}");
        }
    }
}

fn open_room(extra: &str) -> (tempfile::TempDir, Vm) {
    let root = tempfile::tempdir().unwrap();
    let dme = root.path().join("open.dme");
    std::fs::write(
        root.path().join("equipment.dmi"),
        include_bytes!("../../../../tests/native/equipment.dmi"),
    )
    .unwrap();
    std::fs::write(
        &dme,
        format!(r#"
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
"#),
    )
    .unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, root.path().into(), Default::default());
    vm.ext.native_resources = Some(
        crate::byond_resources::Resources::load(
            root.path(),
            vec!["equipment.dmi".into()],
            &root.path().join("open.rsc"),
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
    // A new object carries its id after the leading flag, removal and field bytes.
    frames.iter().filter(|(t, b)| matches!(*t, T_MOB_POSITION | T_OBJ_POSITION) && b.len() > 7 && b[..3] == [1, 0, 1])
        .map(|(_, b)| u32::from_le_bytes(b[3..7].try_into().unwrap())).collect()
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
    ] {
        let (_root, vm) = hook_room(hooks);
        let settings = crate::byond_native::client_settings(1, 0, vm.native_client_caps());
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
fn compiled_show_popup_menus_is_not_resent_after_login() {
    let (_root, mut vm) = hook_room("/client/show_popup_menus = 0");
    let (client, rx) = connect(&mut vm, "popup");
    let frames = view(&mut vm, client, &rx);
    assert!(!frames.iter().any(|(t, _)| *t == crate::byond_native::T_CLIENT_SETTINGS));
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
