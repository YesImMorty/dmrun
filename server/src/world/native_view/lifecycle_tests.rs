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
    for (k, id) in [(1, 1), (2, obj.0), (4, area.0), (2, hud.0), (13, 0)] {
        let p = initial
            .iter()
            .find(|p| (p.atom_kind, p.atom_id) == (k, id))
            .unwrap();
        assert_eq!(p.steps[0].loops, -1);
    }
    let second = &initial
        .iter()
        .find(|p| p.atom_id == hud.0 && p.atom_kind == 2)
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
    assert_eq!(changed[0].atom_id, obj.0);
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
        .any(|p| p.atom_id == hud.0 && p.steps.len() == 1));
    let mob = vm.client_mob(client).unwrap();
    vm.relocate(mob, Some(far));
    view(&mut vm, client, &rx);
    vm.time += 7.;
    vm.relocate(mob, Some(turf));
    let reentry = packets(&view(&mut vm, client, &rx));
    for (kind, id) in [(2, obj.0), (1, 1)] {
        assert!(reentry
            .iter()
            .any(|p| (p.atom_kind, p.atom_id, p.elapsed_ds) == (kind, id, -7.)));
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
    push_u32(&mut tail, child.0);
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
        .any(|(t, b)| *t == 118 && b[4..8] == hud.0.to_le_bytes()));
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
    let first = &initial[&token.0];
    assert_eq!(first, &initial[&indicator.0]);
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
    assert_eq!(detached[&token.0], 0xffffu32.to_le_bytes());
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
        .any(|(kind, b)| *kind == 8 && b.starts_with(&[1, 1]) && b[2..6] == token.0.to_le_bytes()));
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
        assert_eq!(body[9..13], host.0.to_le_bytes());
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
