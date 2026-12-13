use super::*;

// Plain map payloads for the single stock-owner fixture. The native transport
// has already removed the checksum before MapView::apply. The turf refs are
// (3,5,1) and (7,5,1) on the 9x9 world.
const LEFT: &str = "000000000800000007260000000000";
const RIGHT: &str = "0000000008000000072a0000000000";
const REMOVE: &str = "00000000";

fn room() -> MapView {
    let mut map = MapView::default();
    map.apply(62, &hex("090009000900090007000700070007000200020002000200"))
        .unwrap();
    map.apply(38, &hex(FLOOR)).unwrap();
    let mut grid = vec![0; 6];
    grid.extend(2u32.to_le_bytes());
    grid.extend(u32::MAX.to_le_bytes());
    grid.push(79);
    map.apply(97, &grid).unwrap();
    map.camera = Some([4, 4]);
    map
}

fn palette(map: &mut MapView) {
    // Use an existing public appearance definition in the fixture's slot 8.
    // The owner capture retained record headers, not the marker's palette body.
    let mut definition = hex(TOY);
    definition[..4].copy_from_slice(&8u32.to_le_bytes());
    map.apply(38, &definition).unwrap();
}

#[test]
fn private_turf_rows_need_a_visible_host_and_appearance() {
    let mut map = room();
    map.apply(51, &hex(LEFT)).unwrap();
    let id = browser_id(6, 0, 0);
    let view = map.publish(true, icon).unwrap();
    assert!(!view["atoms"]
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row[0] == id));
    palette(&mut map);
    let delta = map.publish(true, icon).unwrap();
    let host = browser_id(3, 0, 2 | (4 << 16));
    assert_eq!(delta["atoms"][0][0], id);
    assert_eq!(delta["atoms"][0][7], host);
    assert!(map.pick(id).is_none());
    assert_eq!(map.pick(host).unwrap().kind, 3);
    map.camera = Some([8, 4]);
    map.resources_changed();
    let delta = map.publish(true, icon).unwrap();
    assert!(!delta["atom_order"].as_array().unwrap().contains(&json!(id)));
}

#[test]
fn stock_owner_lifecycle_is_private_to_one_map_session() {
    let headers: Value = serde_json::from_str(include_str!(
        "../../../../tests/native/private-images/evidence/stock-owner/public-headers.json"
    ))
    .unwrap();
    let mut owner = room();
    let mut peer = room();
    for map in [&mut owner, &mut peer] {
        palette(map);
        assert_eq!(
            map.publish(true, icon).unwrap()["atoms"]
                .as_array()
                .unwrap()
                .len(),
            49
        );
    }
    let id = browser_id(6, 0, 0);
    let mut observed = Vec::new();
    for header in headers.as_array().unwrap() {
        let Some(encoded) = header["public_body_hex"].as_str() else {
            continue;
        };
        let kind = header["kind"].as_u64().unwrap() as u16;
        let stage = header["stage"].as_u64().unwrap();
        let (payload, x) = match stage {
            2 => (LEFT, 3),
            3 | 5 | 7 => (RIGHT, 7),
            4 => (REMOVE, 0),
            _ => panic!("unexpected stock image stage"),
        };
        if stage == 7 {
            owner = room();
            palette(&mut owner);
            assert!(owner.publish(true, icon).unwrap()["atoms"]
                .as_array()
                .unwrap()
                .iter()
                .all(|r| r[0] != id));
        }
        let payload = hex(payload);
        let wire = hex(encoded);
        assert_eq!(header["role"], "A");
        assert_eq!(header["body_bytes"], wire.len());
        assert_eq!(wire.len(), payload.len() + 1);
        assert_eq!(
            wire.last().copied(),
            Some(payload.iter().copied().fold(0u8, u8::wrapping_add))
        );
        owner.apply(kind, &payload).unwrap();
        let delta = owner.publish(true, icon).unwrap();
        assert_eq!(delta["t"], "view_delta");
        if x == 0 {
            assert!(!delta["atom_order"].as_array().unwrap().contains(&json!(id)));
        } else {
            let host = browser_id(3, 0, (x - 1) | (4 << 16));
            let row = &delta["atoms"][0];
            assert_eq!(
                (&row[0], &row[1], &row[2], &row[5]["s"], &row[7]),
                (
                    &json!(id),
                    &json!(x),
                    &json!(5),
                    &json!("ripleytoy"),
                    &json!(host)
                )
            );
        }
        peer.resources_changed();
        assert!(peer.publish(true, icon).is_none());
        observed.push((stage, kind));
    }
    assert_eq!(observed, [(2, 51), (3, 53), (4, 52), (5, 51), (7, 51)]);
}

#[test]
fn unsupported_refresh_hides_the_previous_binding_until_it_is_resolved() {
    let mut map = room();
    palette(&mut map);
    map.apply(51, &hex(LEFT)).unwrap();
    let _ = map.publish(true, icon).unwrap();
    let id = json!(browser_id(6, 0, 0));
    let mut unknown = hex(RIGHT);
    unknown[8] = 0xff;
    assert!(map.apply(53, &unknown).is_err());
    let delta = map.publish(true, icon).unwrap();
    assert!(!delta["atom_order"].as_array().unwrap().contains(&id));
    map.apply(53, &hex(RIGHT)).unwrap();
    assert_eq!(map.publish(true, icon).unwrap()["atoms"][0][0], id);
    map.apply(52, &hex(REMOVE)).unwrap();
    let _ = map.publish(true, icon).unwrap();
    map.apply(53, &hex(LEFT)).unwrap();
    assert!(map.publish(true, icon).is_none());
}

#[test]
fn remove_with_a_suffix_leaves_membership_intact() {
    let mut map = room();
    palette(&mut map);
    map.apply(51, &hex(LEFT)).unwrap();
    let _ = map.publish(true, icon).unwrap();
    let mut invalid = hex(REMOVE);
    invalid.push(0);
    assert!(map.apply(52, &invalid).is_err());
    assert!(map.publish(true, icon).is_none());
    map.apply(53, &hex(RIGHT)).unwrap();
    assert_eq!(map.publish(true, icon).unwrap()["atoms"][0][1], 7);
    map.apply(52, &hex(REMOVE)).unwrap();
    let order = map.publish(true, icon).unwrap()["atom_order"].clone();
    assert!(!order
        .as_array()
        .unwrap()
        .contains(&json!(browser_id(6, 0, 0))));
}

#[test]
fn zero_world_dimension_cannot_publish_a_private_image() {
    for world in [[0, 9], [9, 0], [0, 0]] {
        let mut map = room();
        palette(&mut map);
        map.apply(51, &hex(LEFT)).unwrap();
        // Geometry::read rejects these on the wire. Exercise snapshot's own
        // guard before it computes the view bounds or the linear turf index.
        map.geometry.as_mut().unwrap().world = world;
        assert!(map.publish(true, icon).is_none());
    }
}

#[test]
fn obj_mob_hosts_and_override_images_match_capture_c() {
    let mut map = hello();
    let initial = map.publish(true, icon).unwrap();
    let initial_rows = initial["atoms"].as_array().unwrap();
    let obj_host = initial_rows.iter().find(|r| r[5]["s"] == "ripleytoy").unwrap()[0]
        .as_u64()
        .unwrap();
    let mob_host = initial_rows.iter().find(|r| r[5]["s"] == "corgi").unwrap()[0]
        .as_u64()
        .unwrap();
    let obj_ref = obj_host as u32;
    let mob_ref = mob_host as u32;

    // Register stock Capture C appearances: C[10] (id=8, normal) and C[12] (id=11, override=1).
    map.apply(38, &hex("08000000000001000000626164676500000030003000000000000204000000000001ffff0000000000000000000080bf00800200000180")).unwrap();
    map.apply(38, &hex("0b0000000000010000007061636b00000030003000000000000204000400000001ffff0000000000000000000080bf00800200000180")).unwrap();

    // Attach handle 0 -> toy obj (kind 1), normal app 8
    let mut add_obj = vec![];
    add_obj.extend(0u32.to_le_bytes());
    add_obj.extend(8u32.to_le_bytes());
    add_obj.push(1);
    add_obj.extend(obj_ref.to_le_bytes());
    add_obj.extend([0, 0]);
    map.apply(51, &add_obj).unwrap();

    // Attach handle 1 -> corgi mob (kind 2), override app 11
    let mut add_mob = vec![];
    add_mob.extend(1u32.to_le_bytes());
    add_mob.extend(11u32.to_le_bytes());
    add_mob.push(2);
    add_mob.extend(mob_ref.to_le_bytes());
    add_mob.extend([0, 0]);
    map.apply(51, &add_mob).unwrap();

    let view = map.publish(true, icon).unwrap();
    let order = view["atom_order"].as_array().unwrap();
    assert!(order.contains(&json!(obj_host)));
    assert!(!order.contains(&json!(mob_host)));
    assert!(order.contains(&json!(browser_id(6, 0, 0))));
    assert!(order.contains(&json!(browser_id(6, 0, 1))));
    // Overridden host remains clickable.
    assert_eq!(map.pick(mob_host).unwrap().reference, mob_ref);

    // Retarget handle 0 from obj to mob and remove handle 1.
    let mut retarget = vec![];
    retarget.extend(0u32.to_le_bytes());
    retarget.extend(8u32.to_le_bytes());
    retarget.push(2);
    retarget.extend(mob_ref.to_le_bytes());
    retarget.extend([0, 0]);
    map.apply(53, &retarget).unwrap();
    map.apply(52, &1u32.to_le_bytes()).unwrap();
    let delta = map.publish(true, icon).unwrap();
    let order = delta["atom_order"].as_array().unwrap();
    assert!(order.contains(&json!(mob_host)));
    assert!(!order.contains(&json!(browser_id(6, 0, 1))));
    let moved_img = delta["atoms"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r[0] == json!(browser_id(6, 0, 0)))
        .unwrap();
    assert_eq!(moved_img[7], json!(mob_host));
}
