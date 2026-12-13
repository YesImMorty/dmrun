use super::*;

const CAMERA: &str = include_str!(
    "../../../../tests/native/camera/frames.jsonl"
);
const TWO_HUD: &str =
    include_str!("../../../../tests/native/camera/two-hud.json");

fn bytes(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn icon(slot: u32) -> Option<&'static str> {
    match slot {
        1 => Some("equipment.dmi"),
        2 => Some("garments.dmi"),
        _ => None,
    }
}

fn camera() -> (MapView, Vec<u8>, Vec<u8>) {
    let mut map = MapView::default();
    let mut appearance = Vec::new();
    let mut binding = Vec::new();
    for line in CAMERA.lines() {
        let frame: Value = serde_json::from_str(line).unwrap();
        if frame["stage"] != 0 {
            break;
        }
        let kind = frame["kind"].as_u64().unwrap() as u16;
        if matches!(kind, 62 | 97 | 7 | 8 | 9 | 38) {
            let body = bytes(frame["body_hex"].as_str().unwrap());
            match frame["seq"].as_u64().unwrap() {
                17 => appearance = body,
                25 => binding = body,
                _ => map.apply(kind, &body).unwrap(),
            }
        }
    }
    (map, appearance, binding)
}

fn edit(map: &mut MapView, stage: usize) {
    let trace: Value = serde_json::from_str(TWO_HUD).unwrap();
    for f in trace["stages"][stage]["stock_updates"].as_array().unwrap() {
        if f["kind"] == 118 {
            map.apply(118, &bytes(f["body_hex"].as_str().unwrap()))
                .unwrap();
        }
    }
}

#[test]
fn stock_screen_appearance_edit_keeps_member_order() {
    let mut screen = Membership::default();
    let add = bytes("020e0002f3870500d6f470810100021c0002bf800500aff204310000");
    screen.apply(&add).unwrap();
    let ids: Vec<_> = screen.entries.iter().map(Member::browser_id).collect();
    screen.apply(&bytes("030e0002f3870500d6f4275e0200")).unwrap();
    assert_eq!(screen.entries.iter().map(Member::browser_id).collect::<Vec<_>>(), ids);
    assert_eq!(screen.entries[0].appearance, 0x25e27);
    assert_eq!(screen.entries[1].appearance, 0x3104);
}

#[test]
fn stock_hud_requires_membership_appearance_and_matching_binding() {
    let (mut owner, app, binding) = camera();
    let (mut other, _, _) = camera();
    for m in [&mut owner, &mut other] {
        m.apply(8, &binding).unwrap();
        assert_eq!(m.publish(true, icon).unwrap()["screen"], json!([]));
    }
    edit(&mut owner, 0);
    assert!(owner.publish(true, icon).is_none());
    owner.apply(38, &app).unwrap();
    other.apply(38, &app).unwrap();
    let d = owner.publish(true, icon).unwrap();
    let id = browser_id(4, 5, 2);
    assert_eq!(d["screen_order"], json!([id]));
    assert_eq!(
        d["screen"][0],
        json!([id,"1,1","indicator",{"s":"jacket","i":"garments.dmi","l":3.0,"d":2,"m":1}])
    );
    let click = owner.pick_at(id, Some("1:3,1:4")).unwrap();
    assert_eq!(
        (click.kind, click.reference, click.x, click.y),
        (1, 2, 1, 2)
    );
    assert!(owner.pick_at(id, Some("10:3,1:4")).is_none());
    assert!(other.publish(true, icon).is_none());
    assert!(other.pick_at(id, Some("1:3,1:4")).is_none());

    // Reuse the native reference at a different generation. The stock list
    // entry cannot authorize this new object, even before the next publish.
    let mut reuse = binding.clone();
    for i in [7, 20, 31, 39, 50] {
        reuse[i..i + 2].copy_from_slice(&6u16.to_le_bytes());
    }
    owner.apply(8, &reuse).unwrap();
    assert!(owner.pick_at(id, Some("1:3,1:4")).is_none());
    assert_eq!(
        owner.publish(true, icon).unwrap()["screen_order"],
        json!([])
    );
}

#[test]
fn stock_two_indicator_order_deltas_clear_and_restore() {
    let (mut map, app, binding) = camera();
    map.apply(38, &app).unwrap();
    map.apply(8, &binding).unwrap();
    // Generate only the second binding and placement; all six membership
    // packets below come verbatim from the two-indicator stock recording.
    let mut b = bytes("0100000000010300000006000a000000");
    b.push(0);
    map.apply(8, &b).unwrap();
    let mut second = app;
    second[..4].copy_from_slice(&10u32.to_le_bytes());
    let pos = second.len() - 5;
    second[pos..pos + 3].copy_from_slice(b"2,2");
    map.apply(38, &second).unwrap();
    let a = browser_id(4, 5, 2);
    let b = browser_id(4, 6, 3);
    let orders = [vec![a], vec![a, b], vec![b], vec![a, b], vec![], vec![b, a]];
    let changes = [vec![a], vec![b], vec![], vec![a], vec![], vec![b, a]];
    for stage in 0..6 {
        edit(&mut map, stage);
        let v = map.publish(true, icon).unwrap();
        assert_eq!(v["t"], if stage == 0 { "view" } else { "view_delta" });
        assert_eq!(
            v["screen"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| r[0].as_u64().unwrap())
                .collect::<Vec<_>>(),
            changes[stage]
        );
        if stage > 0 {
            assert_eq!(v["screen_order"], json!(orders[stage]));
        }
        for id in [a, b] {
            assert_eq!(
                map.pick_at(id, Some("2:1,2:1")).is_some(),
                orders[stage].contains(&id)
            );
        }
    }
    // Batch the stock clear and re-adds without publishing in between. Both
    // rows are unchanged, but the earlier reversed order must be replaced.
    edit(&mut map, 4);
    edit(&mut map, 0);
    edit(&mut map, 1);
    let reordered = map.publish(true, icon).unwrap();
    assert_eq!(reordered["screen"], json!([]));
    assert_eq!(reordered["screen_order"], json!([a, b]));
    edit(&mut map, 2);
    let full = map.publish(false, icon).unwrap();
    assert_eq!(full["t"], "view");
    assert_eq!(full["screen"][0][0], b);
    assert!(full.get("screen_order").is_none());
}

#[test]
fn invalid_screen_edits_revoke_hud_only() {
    for bad in [
        "020d000202000000050009000000",
        "010900050000000100",
        "010900000000000100020e00",
    ] {
        let (mut map, app, binding) = camera();
        map.apply(38, &app).unwrap();
        map.apply(8, &binding).unwrap();
        edit(&mut map, 0);
        let full = map.publish(true, icon).unwrap();
        let turf = full["atoms"][0][0].as_u64().unwrap();
        assert!(map.apply(118, &bytes(bad)).is_err());
        assert!(map.pick_at(browser_id(4, 5, 2), Some("1:1,1:1")).is_none());
        assert_eq!(map.publish(true, icon).unwrap()["screen_order"], json!([]));
        assert!(map.pick(turf).is_some());
    }
}

#[test]
fn screen_and_map_clicks_keep_distinct_locations_for_one_movable() {
    let (mut map, app, mut binding) = camera();
    map.apply(38, &app).unwrap();
    // Move the same stock HUD object onto the camera turf (5,6,1).
    binding[9..15].copy_from_slice(&[4, 0, 5, 0, 0, 0]);
    map.apply(8, &binding).unwrap();
    edit(&mut map, 0);
    let view = map.publish(true, icon).unwrap();
    let hud_id = view["screen"][0][0].as_u64().unwrap();
    let atom_id = browser_id(1, 5, 2);
    let hit = map.pick_at(hud_id, Some("1:3,1:4")).unwrap();
    let body =
        crate::bridge::click::encode_mouse(3, Some(hit), "mapwindow.map", &json!({"sl":"1:3,1:4","ix":3,"iy":4}), false)
            .unwrap();
    // Click the object ref, retaining the turf under the pointer at (1,2).
    assert_eq!(
        body[..17],
        [3, 0, 255, 255, 1, 2, 0, 0, 0, 3, 0, 3, 0, 0, 1, 0, 2]
    );
    assert!(body.ends_with(b"screen-loc=1:3,1:4\0"));
    let world = map.pick_at(atom_id, Some("1:3,1:4")).unwrap();
    assert_eq!((world.reference, world.x, world.y), (2, 5, 6));
    edit(&mut map, 2);
    let delta = map.publish(true, icon).unwrap();
    assert_eq!(delta["screen_order"], json!([]));
    assert!(delta["atom_order"]
        .as_array()
        .unwrap()
        .contains(&json!(atom_id)));
    assert!(map.pick_at(hud_id, Some("1:3,1:4")).is_none());
    assert!(map.pick_at(atom_id, None).is_some());
}

#[test]
fn screen_only_snapshot_and_mouse_transparent_redefinition() {
    let (mut map, mut app, binding) = camera();
    map.grid = None;
    edit(&mut map, 0);
    map.apply(38, &app).unwrap();
    assert!(map.publish(true, icon).is_none());
    map.apply(8, &binding).unwrap();
    let full = map.publish(true, icon).unwrap();
    assert_eq!(full["atoms"], json!([]));
    let id = full["screen"][0][0].as_u64().unwrap();
    assert!(map.pick_at(id, Some("1:3,1:4")).is_some());

    let flags = app
        .windows(9)
        .position(|b| b == [2, 4, 2, 0, 0, 0, 0, 1, 255])
        .unwrap()
        + 2;
    app[flags] |= 0x30;
    map.apply(38, &app).unwrap();
    assert!(map.pick_at(id, Some("1:3,1:4")).is_none());
    let delta = map.publish(true, icon).unwrap();
    assert_eq!(delta["screen"][0][3]["m"], 0);
    assert_eq!(delta["screen_order"], json!([id]));
}
