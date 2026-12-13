use super::*;
use std::io::Write;
use std::process::{Command, Stdio};

fn frames() -> impl Iterator<Item = (u16, Vec<u8>)> {
    parse(include_str!("516.1689.frames"))
}

fn parse(input: &str) -> impl Iterator<Item = (u16, Vec<u8>)> + '_ {
    input.lines().map(|line| {
        let (kind, hex) = line.split_once(' ').unwrap();
        let body = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        (kind.parse().unwrap(), body)
    })
}

fn icon(slot: u32) -> Option<&'static str> {
    ["equipment.dmi", "garments.dmi"]
        .get(slot as usize)
        .copied()
}

fn states() -> Vec<Value> {
    states_with(icon)
}

fn states_with<'a>(icon: impl Fn(u32) -> Option<&'a str>) -> Vec<Value> {
    let mut map = MapView::default();
    frames()
        .filter_map(|(kind, bytes)| {
            map.apply(kind, &bytes).unwrap();
            map.publish(true, &icon)
        })
        .collect()
}

fn wearer(view: &Value) -> &Value {
    view["atoms"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r[4] == "Wearer")
        .unwrap()
}

#[test]
fn stock_equipment_changes_have_distinct_slots_and_ordered_layers() {
    let views = states();
    assert_eq!(views.len(), 7);
    let initial_id = &wearer(&views[0])[0];
    for (stage, view) in views.iter().enumerate() {
        assert_eq!(view["t"], if stage == 0 { "view" } else { "view_delta" });
        let row = wearer(view);
        assert_eq!(&row[0], initial_id);
        assert_eq!(row[5]["i"], "equipment.dmi");
        if stage != 0 {
            assert_eq!(view["atoms"].as_array().unwrap().len(), 1);
        }
        if matches!(stage, 0 | 3) {
            assert!(row[5].get("o").is_none() && row[5].get("u").is_none());
            continue;
        }
        let pack = &row[5]["u"][0];
        assert_eq!(
            (&pack["s"], &pack["i"], &pack["a"]),
            (&json!("pack"), &json!("garments.dmi"), &json!(128))
        );
        let overlays = row[5]["o"].as_array().unwrap();
        assert_eq!(overlays.len(), 2);
        let (jacket, badge) = if stage == 2 {
            (&overlays[1], &overlays[0])
        } else {
            (&overlays[0], &overlays[1])
        };
        assert_eq!(
            (&jacket["s"], &jacket["i"], &jacket["c"], &jacket["x"]),
            (
                &json!("jacket"),
                &json!("garments.dmi"),
                &json!("#80ffff"),
                &json!(4)
            )
        );
        assert_eq!(
            (&badge["s"], &badge["i"]),
            (&json!("badge"), &json!("equipment.dmi"))
        );
    }
    assert_eq!(wearer(&views[1]), wearer(&views[4]));
    assert_eq!(wearer(&views[0]), wearer(&views[3]));
    assert_eq!(wearer(&views[5])[5]["c"], "#123456");
    assert_eq!(wearer(&views[5])[5]["a"], 138);
    let matrix = &wearer(&views[6])[5];
    assert_eq!(
        matrix["c"],
        json!([
            0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.5, 0.0, 0.0, 0.0, 0.0, 1.0, 0.125,
            0.0, 0.0, 0.0
        ])
    );
    assert!(matrix.get("a").is_none());
}

fn definition(id: u32) -> Vec<u8> {
    frames()
        .find(|(k, b)| *k == 38 && b.starts_with(&id.to_le_bytes()))
        .unwrap()
        .1
}

// Keep the stock body intact apart from the IDs and the two count-prefixed lists.
fn layers(id: u32, overlays: &[u32], underlays: &[u32]) -> Vec<u8> {
    let mut b = definition(10);
    b[..4].copy_from_slice(&id.to_le_bytes());
    let suffix = b.split_off(b.len() - 6);
    b.truncate(b.len() - 4);
    for ids in [overlays, underlays] {
        b.extend((ids.len() as u16).to_le_bytes());
        for id in ids {
            b.extend(id.to_le_bytes());
        }
    }
    b.extend(suffix);
    b
}

fn equipped() -> MapView {
    let mut map = MapView::default();
    for (kind, b) in frames() {
        map.apply(kind, &b).unwrap();
        if kind == 7 && b[0] == 1 {
            break;
        }
    }
    map
}

#[test]
fn late_dependencies_refresh_all_wearers_and_preserve_duplicate_edges() {
    let mut map = equipped();
    let parent = layers(9, &[30, 30], &[6]);
    map.apply(38, &parent).unwrap();
    let mut model = layers(8, &[30], &[]);
    model.splice(4..10, b"Model".iter().copied());
    map.apply(38, &model).unwrap();
    let view = map.publish(true, icon).unwrap();
    assert!(wearer(&view)[5].get("o").is_none());
    let mut new_child = definition(5); // Inherited badge on both wearers
    new_child[..4].copy_from_slice(&30u32.to_le_bytes());
    map.apply(38, &new_child).unwrap();
    let delta = map.publish(true, icon).unwrap();
    assert_eq!(delta["atoms"].as_array().unwrap().len(), 2);
    let o = wearer(&delta)[5]["o"].as_array().unwrap();
    assert_eq!(o.len(), 2);
    assert_eq!(o[0], o[1]);
    assert_eq!(o[0]["i"], "equipment.dmi");

    map.apply(38, &layers(30, &[3], &[])).unwrap();
    let delta = map
        .publish(true, |slot| (slot == 0).then_some("equipment.dmi"))
        .unwrap();
    let nested = &wearer(&delta)[5]["o"][0]["o"][0];
    assert_eq!(nested["s"], "jacket");
    assert!(nested.get("i").is_none());
    map.resources_changed();
    let delta = map.publish(true, icon).unwrap();
    assert_eq!(wearer(&delta)[5]["o"][1]["o"][0]["i"], "garments.dmi");

    new_child.pop();
    assert!(map.apply(38, &new_child).is_err());
    let delta = map.publish(true, icon).unwrap();
    assert!(wearer(&delta)[5].get("o").is_none());
    assert_eq!(wearer(&delta)[5]["u"][0]["s"], "pack");
}

#[test]
fn shared_inherited_slot_resolves_per_parent_across_resource_install() {
    let mut map = equipped();
    let mut nested = layers(30, &[5], &[]);
    // The stock Wearer name and empty description precede the slot.
    nested[12..16].copy_from_slice(&1u32.to_le_bytes());
    map.apply(38, &nested).unwrap();
    map.apply(38, &layers(9, &[5, 30], &[])).unwrap();
    let view = map
        .publish(true, |slot| (slot == 0).then_some("equipment.dmi"))
        .unwrap();
    let parts = &wearer(&view)[5]["o"];
    assert_eq!(parts[0]["i"], "equipment.dmi");
    assert!(parts[1].get("i").is_none());
    assert!(parts[1]["o"][0].get("i").is_none());
    map.resources_changed();
    let delta = map.publish(true, icon).unwrap();
    let parts = &wearer(&delta)[5]["o"];
    assert_eq!(parts[0]["i"], "equipment.dmi");
    assert_eq!(parts[1]["i"], "garments.dmi");
    assert_eq!(parts[1]["o"][0]["i"], "garments.dmi");
}

fn descendants(v: &Value) -> usize {
    ["u", "o"]
        .iter()
        .filter_map(|k| v[k].as_array())
        .flatten()
        .map(|c| 1 + descendants(c))
        .sum()
}

#[test]
fn cyclic_deep_and_oversized_palettes_have_bounded_visible_results() {
    let mut map = equipped();
    map.apply(38, &layers(9, &[9, 30], &[6])).unwrap();
    for id in 30..50 {
        map.apply(38, &layers(id, &[id + 1; 16], &[])).unwrap();
    }
    let view = map.publish(true, icon).unwrap();
    let row = wearer(&view);
    assert_eq!(row[5]["s"], "body");
    assert!(descendants(&row[5]) <= MAX_LAYERS_PER_ATOM);
    assert!(map
        .reported_layers
        .contains("cyclic or deeply nested equipment"));
    assert!(map.reported_layers.contains("equipment expansion limit"));

    map.apply(38, &layers(9, &[5; MAX_LAYER_REFS], &[]))
        .unwrap();
    for id in 100..200 {
        map.entities.insert(
            (2, id),
            Entity {
                serial: 1,
                pos: Some([6, 6, 0]),
                loc: Some(0xffff),
                app: Some(9),
                dir: None,
                ..Default::default()
            },
        );
    }
    let view = map.publish(true, icon).unwrap();
    let total: usize = view["atoms"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| descendants(&r[5]))
        .sum();
    assert!(total > MAX_LAYERS_PER_ATOM && total <= MAX_LAYERS_PER_VIEW);
    assert!(view.to_string().len() < MAX_LAYER_BYTES);

    assert!(map
        .apply(38, &layers(9, &[5; MAX_LAYER_REFS], &[6]))
        .is_err());
    let delta = map.publish(true, icon).unwrap();
    assert_eq!(descendants(&wearer(&delta)[5]), 0);
    assert_eq!(wearer(&delta)[5]["i"], "equipment.dmi");
    let mut matrix = definition(14);
    let at = matrix.len() - 80;
    matrix[at..at + 4].copy_from_slice(&f32::NAN.to_le_bytes());
    assert!(map.apply(38, &matrix).is_err());
}

#[test]
fn stock_reset_flags_and_explicit_direction_are_independent() {
    let mut map = equipped();
    let mut ids = Vec::new();
    for (kind, body) in parse(include_str!("flags-516.1689.frames")) {
        ids.push(u32::from_le_bytes(body[..4].try_into().unwrap()));
        map.apply(kind, &body).unwrap();
    }
    assert_eq!(ids.len(), 6);
    // Appearance 9 in the second capture is a child. Rebind the wearer to
    // a separate parent so the two independent palettes do not collide.
    map.apply(38, &layers(99, &ids, &[])).unwrap();
    map.apply(9, &[1, 0, 0, 0, 99, 0, 0, 0, 0]).unwrap();
    let view = map.publish(true, icon).unwrap();
    let children = wearer(&view)[5]["o"].as_array().unwrap();
    for (node, (state, flags, dir)) in children.iter().zip([
        ("f0", 0, None),
        ("f2", 2, None),
        ("f4", 4, None),
        ("f6", 6, None),
        ("ds", 0, Some(2)),
        ("de", 0, Some(4)),
    ]) {
        assert_eq!(node["s"], state);
        assert_eq!(node["f"].as_u64().unwrap_or(0), flags);
        assert_eq!(node["d"].as_u64(), dir);
    }
    assert_eq!(children.len(), 6);
}

#[test]
#[ignore = "requires Chromium, the browser bundle and a built dmrun HTTP server"]
fn stock_equipment_browser_pixels() {
    let script = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../tests/native/reverse-equipment/pixels.mjs"
    );
    use crate::bridge::resources::{ResourceSession, TransferStep};
    use crate::byond_resources::Resources;
    use std::path::Path;

    let native = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/native");
    let source = Resources::load(
        &native,
        vec!["equipment.dmi".into(), "garments.dmi".into()],
        &native.join("reverse-equipment/icons-516.1689.rsc.bin"),
        true,
    )
    .unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let mut resources = ResourceSession::new(tmp.path(), "outfit").unwrap();
    resources.announce(&source.announcement()).unwrap();
    let mut transfer = source
        .transfer(&resources.request().unwrap().unwrap())
        .unwrap();
    let mut body = transfer.offer();
    while let TransferStep::Ack(ack) = resources.receive(&body).unwrap() {
        body = transfer.chunk(&ack).unwrap();
    }
    for (slot, name) in ["equipment.dmi", "garments.dmi"].into_iter().enumerate() {
        let installed = resources.icon_path(slot as u32).unwrap();
        assert_eq!(
            std::fs::read(tmp.path().join(installed)).unwrap(),
            std::fs::read(native.join(name)).unwrap()
        );
    }
    let views = states_with(|slot| resources.icon_path(slot));
    let mut node = Command::new("node")
        .arg(script)
        .arg(tmp.path())
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    node.stdin
        .take()
        .unwrap()
        .write_all(&serde_json::to_vec(&views).unwrap())
        .unwrap();
    assert!(node.wait().unwrap().success());
}
