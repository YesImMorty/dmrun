use crate::protocol::DecodedView;
use crate::scene::flatten::DrawOp;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

pub use dmrun_client_core::scene_math::{
    BACKGROUND_LAYER, EFFECTS_LAYER, SIDE_MAP, SideMapOverlapKey, TOPDOWN_LAYER, compare_layers,
    resolve_side_map_overlaps, side_map_glide_row_delta, side_map_offset_row, side_map_row,
    side_map_step_row,
};

pub fn infer_side_map(view: &DecodedView) -> bool {
    dmrun_client_core::scene_math::infer_side_map(view.atoms.iter().filter_map(|atom| atom.app.l))
}

/// Compare two sprites/maptexts by BYOND plane, layer band, optional `SIDE_MAP` depth, sub, and seq.
///
/// Matches `client/src/layer.ts::compareDepth` + `compareDrawOps` bit-for-bit.
#[allow(clippy::too_many_arguments)]
#[inline]
pub fn compare_depth(
    plane_a: i32,
    layer_a: f32,
    stack_seq_a: u64,
    sub_a: f64,
    screen_a: bool,
    side_y_a: Option<f32>,
    side_row_a: Option<i32>,
    seq_a: u64,
    plane_b: i32,
    layer_b: f32,
    stack_seq_b: u64,
    sub_b: f64,
    screen_b: bool,
    side_y_b: Option<f32>,
    side_row_b: Option<i32>,
    seq_b: u64,
    ignore_side: bool,
) -> Ordering {
    use dmrun_client_core::scene_math::{self, Depth};
    scene_math::compare_depth(
        &Depth {
            plane: plane_a,
            layer: layer_a,
            stack_seq: stack_seq_a,
            sub: sub_a,
            screen: screen_a,
            side_y: side_y_a,
            side_row: side_row_a,
            seq: seq_a,
        },
        &Depth {
            plane: plane_b,
            layer: layer_b,
            stack_seq: stack_seq_b,
            sub: sub_b,
            screen: screen_b,
            side_y: side_y_b,
            side_row: side_row_b,
            seq: seq_b,
        },
        ignore_side,
    )
}

/// Depth comparator for `DrawOp`: `plane -> band -> screen -> [SIDE_MAP row] -> layer -> [SIDE_MAP y] -> stack_seq -> sub -> seq`.
#[inline]
pub fn compare_draw_ops(a: &DrawOp, b: &DrawOp) -> Ordering {
    compare_depth(
        a.plane, a.layer, a.stack_seq, a.sub, a.screen, a.side_y, a.side_row, a.seq,
        b.plane, b.layer, b.stack_seq, b.sub, b.screen, b.side_y, b.side_row, b.seq,
        false,
    )
}

#[inline]
fn compare_group_members(a: &DrawOp, b: &DrawOp) -> Ordering {
    compare_depth(
        a.plane, a.layer, a.stack_seq, a.sub, a.screen, a.side_y, a.side_row, a.seq,
        b.plane, b.layer, b.stack_seq, b.sub, b.screen, b.side_y, b.side_row, b.seq,
        true,
    )
}

#[inline]
fn overlap_key(op: &DrawOp) -> SideMapOverlapKey {
    SideMapOverlapKey {
        plane: op.plane,
        layer: op.layer,
        screen: op.screen,
        side_y: op.side_y,
        side_phys_y: op.side_phys_y,
        vis_x: (op.tx as f32) * 32.0 + op.px,
        vis_y: (op.ty as f32) * 32.0 + op.py,
    }
}

pub fn sort_draw_ops(ops: &mut [DrawOp]) {
    ops.sort_by(compare_draw_ops);
    if ops.iter().any(|op| op.side_y.is_some()) {
        resolve_side_map_overlaps(ops, overlap_key);
    }
}

/// Order `DrawOp`s while keeping `KEEP_TOGETHER` / filtered groups contiguous AND
/// sorting each group's members by depth (`plane`, `layer`, `sub`, `seq`) rather
/// than raw `seq` (Bugs 6 & 11 invariant, matching `orderGroupedDrawOps`).
pub fn order_grouped_ops(mut ops: Vec<DrawOp>) -> Vec<DrawOp> {
    if !ops.iter().any(|op| op.group.is_some()) {
        sort_draw_ops(&mut ops);
        return ops;
    }

    struct GroupNode {
        anchor: Option<DrawOp>,
        parent: Option<u64>,
        members: Vec<DrawOp>,
    }

    enum Unit {
        Leaf(DrawOp),
        Group { anchor: DrawOp, items: Vec<Unit> },
    }

    impl Unit {
        fn key(&self) -> &DrawOp {
            match self {
                Self::Leaf(op) => op,
                Self::Group { anchor, .. } => anchor,
            }
        }

        fn expand(self, out: &mut Vec<DrawOp>) {
            match self {
                Self::Leaf(op) => out.push(op),
                Self::Group { anchor, items } => {
                    out.push(anchor);
                    for item in items {
                        item.expand(out);
                    }
                }
            }
        }
    }

    let mut group_nodes: HashMap<u64, GroupNode> = HashMap::new();
    let mut group_order: Vec<u64> = Vec::new();
    let mut plain: Vec<DrawOp> = Vec::new();

    for op in ops {
        let Some(gid) = op.group else {
            plain.push(op);
            continue;
        };
        let entry = group_nodes.entry(gid).or_insert_with(|| {
            group_order.push(gid);
            GroupNode {
                anchor: None,
                parent: None,
                members: Vec::new(),
            }
        });
        if op.group_anchor {
            entry.parent = op.parent_group;
            entry.anchor = Some(op);
        } else {
            entry.members.push(op);
        }
    }

    // Build parent -> children adjacency list.
    let mut children_of: HashMap<u64, Vec<u64>> = HashMap::new();
    for &gid in &group_order {
        if let Some(parent) = group_nodes.get(&gid).and_then(|n| n.parent) {
            children_of.entry(parent).or_default().push(gid);
        }
    }

    fn build_group(
        gid: u64,
        nodes: &mut HashMap<u64, GroupNode>,
        children_of: &HashMap<u64, Vec<u64>>,
        built: &mut HashSet<u64>,
    ) -> Option<Unit> {
        if built.contains(&gid) {
            return None;
        }
        let has_anchor = nodes.get(&gid).and_then(|n| n.anchor.as_ref()).is_some();
        if !has_anchor {
            return None;
        }
        built.insert(gid);
        let node = nodes.remove(&gid)?;
        let anchor = node.anchor?;
        let mut items: Vec<Unit> = node.members.into_iter().map(Unit::Leaf).collect();
        if let Some(child_ids) = children_of.get(&gid) {
            for &cid in child_ids {
                if let Some(unit) = build_group(cid, nodes, children_of, built) {
                    items.push(unit);
                }
            }
        }
        // CRITICAL (Bugs 6 & 11): sort group members by depth (layer, sub, seq), NOT raw seq!
        items.sort_by(|a, b| compare_group_members(a.key(), b.key()));
        Some(Unit::Group { anchor, items })
    }

    let mut built: HashSet<u64> = HashSet::new();
    let mut root_units: Vec<Unit> = plain.into_iter().map(Unit::Leaf).collect();

    // Pass 1: top-level groups (no parent).
    for &gid in &group_order {
        let is_top = group_nodes
            .get(&gid)
            .is_some_and(|n| n.parent.is_none());
        if !is_top {
            continue;
        }
        if let Some(unit) = build_group(gid, &mut group_nodes, &children_of, &mut built) {
            root_units.push(unit);
        } else if let Some(node) = group_nodes.remove(&gid) {
            for op in node.members {
                root_units.push(Unit::Leaf(op));
            }
        }
    }

    // Pass 2: orphan groups whose parent was missing still must render.
    for &gid in &group_order {
        if built.contains(&gid) {
            continue;
        }
        if let Some(unit) = build_group(gid, &mut group_nodes, &children_of, &mut built) {
            root_units.push(unit);
        } else if let Some(node) = group_nodes.remove(&gid) {
            for op in node.members {
                root_units.push(Unit::Leaf(op));
            }
        }
    }

    root_units.sort_by(|a, b| compare_draw_ops(a.key(), b.key()));
    if root_units.iter().any(|u| u.key().side_y.is_some()) {
        resolve_side_map_overlaps(&mut root_units, |u| overlap_key(u.key()));
    }

    let mut result = Vec::new();
    for unit in root_units {
        unit.expand(&mut result);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{App, AtomRow, DecodedView, ServerPacket};
    use crate::scene::flatten::{
        MaptextOp, flatten_atom_with_side_map, flatten_atom_with_side_map_glide,
    };
    use std::sync::Arc;

    fn mk_atom(id: u64, x: i32, y: i32, rank: u8, app: App) -> AtomRow {
        AtomRow {
            id,
            x,
            y,
            rank,
            name: format!("atom_{id}").into(),
            app: Arc::new(app),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
        }
    }

    #[test]
    fn side_map_row_keeps_table_items_on_row_and_separates_adjacent_tiles() {
        for (pixel_y, expected) in [
            (-49.0, 8), (-48.0, 9), (-32.0, 9), (-24.0, 9), (-17.0, 9),
            (-16.0, 10), (-15.0, 10), (0.0, 10), (15.0, 10), (16.0, 10),
            (17.0, 11), (24.0, 11), (32.0, 11), (48.0, 11), (49.0, 12),
        ] {
            assert_eq!(
                side_map_offset_row(10, pixel_y),
                expected,
                "side_map_offset_row(10, {pixel_y})"
            );
        }
        assert_eq!(side_map_step_row(11, -16.0), 11);
        assert_eq!(side_map_step_row(10, 16.0), 11);
        assert_eq!(side_map_step_row(10, 15.0), 10);
        assert_eq!(side_map_step_row(11, -17.0), 10);

        assert_eq!(side_map_row(10.0 * 32.0 - 16.0), 10);
        assert_eq!(side_map_row(10.0 * 32.0), 10);
        assert_eq!(side_map_row(10.0 * 32.0 + 15.0), 10);
        assert_eq!(side_map_row(10.0 * 32.0 + 16.0), 11);
        assert_eq!(side_map_row(10.0 * 32.0 - 24.0), 9);
        assert_eq!(side_map_row(10.0 * 32.0 - 32.0), 9);
    }

    #[test]
    fn side_map_keeps_south_edge_stepped_and_shifted_mobs_behind_doors_and_tables() {
        let airlock = mk_atom(
            601,
            10,
            10,
            1,
            App {
                i: Some("door.dmi".into()),
                s: Some("closed_door".into()),
                p: Some(-4),
                l: Some(3.1),
                ..Default::default()
            },
        );
        let table = mk_atom(
            602,
            10,
            10,
            1,
            App {
                i: Some("table.dmi".into()),
                s: Some("wood_table".into()),
                p: Some(-4),
                l: Some(2.8),
                ..Default::default()
            },
        );
        let cases = [
            (
                "free-move south edge (step_y=-16)",
                mk_atom(701, 10, 11, 2, App {
                    i: Some("h.dmi".into()), s: Some("mob".into()), p: Some(-4), l: Some(4.0),
                    f: Some(32), y: Some(-16.0), step: Some([0.0, -16.0]), ..Default::default()
                }),
            ),
            (
                "free-move south edge + visual shift (step_y=-16, pixel_z=-2)",
                mk_atom(702, 10, 11, 2, App {
                    i: Some("h.dmi".into()), s: Some("mob".into()), p: Some(-4), l: Some(4.0),
                    f: Some(32), y: Some(-16.0), z: Some(-2.0), step: Some([0.0, -16.0]), ..Default::default()
                }),
            ),
            (
                "BYOND pixel-move halfway north (ty=10, step_y=+16)",
                mk_atom(703, 10, 10, 2, App {
                    i: Some("h.dmi".into()), s: Some("mob".into()), p: Some(-4), l: Some(4.0),
                    f: Some(32), y: Some(16.0), step: Some([0.0, 16.0]), ..Default::default()
                }),
            ),
            (
                "pixel_shift / 64x64 sprite (ty=11, pixel_z=-16)",
                mk_atom(704, 10, 11, 2, App {
                    i: Some("h.dmi".into()), s: Some("mob".into()), p: Some(-4), l: Some(4.0),
                    f: Some(32), z: Some(-16.0), ..Default::default()
                }),
            ),
            (
                "48x48 sprite stepped south (ty=11, step_y=-8, pixel_z=-8)",
                mk_atom(705, 10, 11, 2, App {
                    i: Some("h.dmi".into()), s: Some("mob".into()), p: Some(-4), l: Some(4.0),
                    f: Some(32), y: Some(-8.0), z: Some(-8.0), step: Some([0.0, -8.0]), ..Default::default()
                }),
            ),
            (
                "scaled KEEP_TOGETHER mob (ty=11, pixel_z=-8, body_size=1.2)",
                mk_atom(706, 10, 11, 2, App {
                    i: Some("h.dmi".into()), s: Some("mob".into()), p: Some(-4), l: Some(4.0),
                    f: Some(32), z: Some(-8.0), tr: Some([1.2, 0.0, 0.0, 0.0, 1.2, 3.2]),
                    o: Some(vec![App {
                        i: Some("tail.dmi".into()), s: Some("shark_tail".into()),
                        l: Some(-170.0), y: Some(-16.0), ..Default::default()
                    }]),
                    ..Default::default()
                }),
            ),
        ];
        for (label, mob) in cases {
            let mut ops = Vec::new();
            let mut mt = Vec::new();
            let mut seq = 1u64;
            for a in [&mob, &airlock, &table] {
                flatten_atom_with_side_map(a, &mut ops, &mut mt, &mut seq, None, None, true);
            }
            let ordered = order_grouped_ops(ops);
            let states: Vec<&str> = ordered
                .iter()
                .filter(|o| !o.group_anchor)
                .map(|o| o.state.as_str())
                .collect();
            let mob_i = states.iter().position(|&s| s == "mob").unwrap();
            let tbl_i = states.iter().position(|&s| s == "wood_table").unwrap();
            let door_i = states.iter().position(|&s| s == "closed_door").unwrap();
            assert!(
                mob_i < tbl_i && tbl_i < door_i,
                "{label}: mob must sort behind wood_table and closed_door, got {states:?}"
            );
        }
    }

    #[test]
    fn side_map_sorts_northern_mob_behind_southern_airlock_and_counter() {
        let mob = mk_atom(
            101,
            10,
            11,
            2,
            App {
                i: Some("human.dmi".into()),
                s: Some("body".into()),
                p: Some(0),
                l: Some(4.0),
                f: Some(32), // KEEP_TOGETHER
                o: Some(vec![
                    App {
                        i: Some("tail.dmi".into()),
                        s: Some("naga_tail".into()),
                        l: Some(-180.0),
                        y: Some(-12.0),
                        ..Default::default()
                    },
                    App {
                        i: Some("case.dmi".into()),
                        s: Some("briefcase".into()),
                        l: Some(-170.0),
                        ..Default::default()
                    },
                ]),
                ..Default::default()
            },
        );
        let airlock = mk_atom(
            102,
            10,
            10,
            1,
            App {
                i: Some("door.dmi".into()),
                s: Some("closed".into()),
                p: Some(0),
                l: Some(3.1),
                ..Default::default()
            },
        );
        let counter = mk_atom(
            103,
            10,
            10,
            1,
            App {
                i: Some("table.dmi".into()),
                s: Some("bar".into()),
                p: Some(0),
                l: Some(2.8),
                z: Some(8.0),
                ..Default::default()
            },
        );
        let floor_s = mk_atom(
            104,
            10,
            10,
            0,
            App {
                i: Some("floor.dmi".into()),
                s: Some("tile_s".into()),
                p: Some(-4),
                l: Some(TOPDOWN_LAYER + 2.0),
                ..Default::default()
            },
        );
        let floor_n = mk_atom(
            105,
            10,
            11,
            0,
            App {
                i: Some("floor.dmi".into()),
                s: Some("tile_n".into()),
                p: Some(-4),
                l: Some(TOPDOWN_LAYER + 3.0),
                ..Default::default()
            },
        );

        let mut ops = Vec::new();
        let mut mt: Vec<MaptextOp> = Vec::new();
        let mut seq = 1u64;
        for a in [&mob, &airlock, &counter, &floor_s, &floor_n] {
            flatten_atom_with_side_map(a, &mut ops, &mut mt, &mut seq, None, None, true);
        }
        let ordered = order_grouped_ops(ops);
        let plane0: Vec<String> = ordered
            .iter()
            .filter(|o| o.plane == 0 && !o.group_anchor)
            .map(|o| format!("{}:{}", o.id, o.state))
            .collect();
        assert_eq!(
            plane0,
            vec![
                "101:body",
                "101:naga_tail",
                "101:briefcase",
                "103:bar",
                "102:closed",
            ]
        );
        let floor: Vec<u64> = ordered.iter().filter(|o| o.plane == -4).map(|o| o.id).collect();
        assert_eq!(floor, vec![104, 105]);

        // Under TOPDOWN_MAP (side_map = false), layer order wins regardless of Y.
        let mut top_ops = Vec::new();
        let mut top_seq = 1u64;
        for a in [&mob, &airlock, &counter] {
            flatten_atom_with_side_map(a, &mut top_ops, &mut mt, &mut top_seq, None, None, false);
        }
        let top_ordered = order_grouped_ops(top_ops);
        let top_ids: Vec<String> = top_ordered
            .iter()
            .filter(|o| !o.group_anchor)
            .map(|o| format!("{}:{}", o.id, o.state))
            .collect();
        assert_eq!(
            top_ids,
            vec![
                "103:bar",
                "102:closed",
                "101:body",
                "101:naga_tail",
                "101:briefcase",
            ]
        );
    }

    #[test]
    fn side_map_handles_table_items_status_display_and_pixel_y_vs_pixel_z() {
        let table = mk_atom(
            201,
            5,
            5,
            1,
            App {
                i: Some("t.dmi".into()),
                s: Some("table".into()),
                p: Some(0),
                l: Some(2.8),
                ..Default::default()
            },
        );
        let cup_top = mk_atom(
            202,
            5,
            5,
            1,
            App {
                i: Some("t.dmi".into()),
                s: Some("cup_top".into()),
                p: Some(0),
                l: Some(3.0),
                y: Some(16.0),
                ..Default::default()
            },
        );
        let cup_bot = mk_atom(
            203,
            5,
            5,
            1,
            App {
                i: Some("t.dmi".into()),
                s: Some("cup_bot".into()),
                p: Some(0),
                l: Some(3.0),
                y: Some(-16.0),
                ..Default::default()
            },
        );
        let mut ops = Vec::new();
        let mut mt = Vec::new();
        let mut seq = 1u64;
        for a in [&cup_top, &table, &cup_bot] {
            flatten_atom_with_side_map(a, &mut ops, &mut mt, &mut seq, None, None, true);
        }
        sort_draw_ops(&mut ops);
        let states: Vec<&str> = ops.iter().map(|o| o.state.as_str()).collect();
        assert_eq!(states, vec!["table", "cup_top", "cup_bot"]);

        // Plate (L=3, y=0) vs food (pixel_y=+5 behind; pixel_z=+5 in front).
        let plate = mk_atom(
            301,
            5,
            5,
            1,
            App {
                i: Some("p.dmi".into()),
                s: Some("plate".into()),
                p: Some(0),
                l: Some(3.0),
                ..Default::default()
            },
        );
        let food_y = mk_atom(
            302,
            5,
            5,
            1,
            App {
                i: Some("p.dmi".into()),
                s: Some("food_y".into()),
                p: Some(0),
                l: Some(3.0),
                y: Some(5.0),
                ..Default::default()
            },
        );
        let food_z = mk_atom(
            303,
            5,
            5,
            1,
            App {
                i: Some("p.dmi".into()),
                s: Some("food_z".into()),
                p: Some(0),
                l: Some(3.0),
                z: Some(5.0),
                ..Default::default()
            },
        );
        let mut ops2 = Vec::new();
        let mut seq2 = 1u64;
        for a in [&plate, &food_y, &food_z] {
            flatten_atom_with_side_map(a, &mut ops2, &mut mt, &mut seq2, None, None, true);
        }
        sort_draw_ops(&mut ops2);
        let states2: Vec<&str> = ops2.iter().map(|o| o.state.as_str()).collect();
        assert_eq!(states2, vec!["food_y", "plate", "food_z"]);

        // ServerPacket::from_json_str handles map_format packet, and infer_side_map detects TOPDOWN_LAYER.
        let pkt = ServerPacket::from_json_str(r#"{"t":"map_format","format":2}"#).unwrap();
        assert!(matches!(pkt, ServerPacket::MapFormat { format: 2 }));

        let mut view = DecodedView {
            is_delta: false,
            cx: 10,
            cy: 10,
            cz: Some(1),
            rx: 2,
            ry: 2,
            mob_id: None,
            eye_id: None,
            eye_step: None,
            eye_pixel: [0.0, 0.0],
            client_anim: None,
            eye_glide: None,
            eye_mount: None,
            wt: Some(0.0),
            tl: 0.5,
            pipeline: true,
            sight_flags: 0,
            sight_opaque: None,
            ack_seq:None, visible_lights:None, sight_solid_opaque:None, eye_step_frac:None, sight_turf_opaque: None,
            sight_shade: None,
            atoms: vec![table],
            screen: vec![],
        };
        assert!(!infer_side_map(&view));
        view.atoms.push(mk_atom(
            400,
            10,
            10,
            0,
            App {
                i: Some("floor.dmi".into()),
                l: Some(TOPDOWN_LAYER + 2.0),
                ..Default::default()
            },
        ));
        assert!(infer_side_map(&view));
    }

    #[test]
    fn side_map_glide_keeps_moving_mob_on_nearer_turf_above_open_firelock() {
        for (gy, expected) in [
            (-64.0f32, -2),
            (-33.0, -2),
            (-32.0, -1),
            (-16.0, -1),
            (-1.0, -1),
            (-0.4, 0),
            (0.0, 0),
            (0.4, 0),
            (1.0, 0),
            (16.0, 0),
            (31.0, 0),
            (32.0, 1),
        ] {
            assert_eq!(
                side_map_glide_row_delta(gy),
                expected,
                "side_map_glide_row_delta({gy})"
            );
        }

        let firelock = mk_atom(
            801,
            10,
            10,
            1,
            App {
                i: Some("d.dmi".into()),
                s: Some("door_open".into()),
                p: Some(-4),
                l: Some(2.6),
                ..Default::default()
            },
        );
        let closed_door = mk_atom(
            802,
            10,
            10,
            1,
            App {
                i: Some("d.dmi".into()),
                s: Some("door_closed".into()),
                p: Some(-4),
                l: Some(3.1),
                ..Default::default()
            },
        );
        let south_mob = mk_atom(
            803,
            10,
            10,
            2,
            App {
                i: Some("h.dmi".into()),
                s: Some("south_mob".into()),
                p: Some(-4),
                l: Some(4.0),
                f: Some(32),
                ..Default::default()
            },
        );
        let north_mob = mk_atom(
            804,
            10,
            11,
            2,
            App {
                i: Some("h.dmi".into()),
                s: Some("north_mob".into()),
                p: Some(-4),
                l: Some(4.0),
                f: Some(32),
                ..Default::default()
            },
        );

        for gy in [-31.0f32, -16.0, -1.0] {
            let mut ops = Vec::new();
            let mut mt = Vec::new();
            let mut seq = 1u64;
            flatten_atom_with_side_map_glide(&firelock, &mut ops, &mut mt, &mut seq, None, None, true, 0.0);
            flatten_atom_with_side_map_glide(&south_mob, &mut ops, &mut mt, &mut seq, None, None, true, 0.0);
            flatten_atom_with_side_map_glide(&north_mob, &mut ops, &mut mt, &mut seq, None, None, true, gy);
            let ordered = order_grouped_ops(ops);
            let states: Vec<&str> = ordered
                .iter()
                .filter(|o| !o.group_anchor)
                .map(|o| o.state.as_str())
                .collect();
            assert_eq!(
                states,
                vec!["door_open", "north_mob", "south_mob"],
                "north glide gy={gy} must sort north_mob above door_open and behind south_mob"
            );
        }

        // Settled at gy = 0 on ty = 11: mob sorts behind closed door at ty = 10.
        {
            let mut ops = Vec::new();
            let mut mt = Vec::new();
            let mut seq = 1u64;
            flatten_atom_with_side_map_glide(&closed_door, &mut ops, &mut mt, &mut seq, None, None, true, 0.0);
            flatten_atom_with_side_map_glide(&north_mob, &mut ops, &mut mt, &mut seq, None, None, true, 0.0);
            let ordered = order_grouped_ops(ops);
            let states: Vec<&str> = ordered
                .iter()
                .filter(|o| !o.group_anchor)
                .map(|o| o.state.as_str())
                .collect();
            assert_eq!(states, vec!["north_mob", "door_closed"]);
        }

        // Gliding south onto open firelock (ty = 10, gy = +31..0): nearer turf is row 10 -> mob above firelock.
        for gy in [31.0f32, 16.0, 1.0, 0.0] {
            let mut ops = Vec::new();
            let mut mt = Vec::new();
            let mut seq = 1u64;
            flatten_atom_with_side_map_glide(&firelock, &mut ops, &mut mt, &mut seq, None, None, true, 0.0);
            flatten_atom_with_side_map_glide(&south_mob, &mut ops, &mut mt, &mut seq, None, None, true, gy);
            let ordered = order_grouped_ops(ops);
            let states: Vec<&str> = ordered
                .iter()
                .filter(|o| !o.group_anchor)
                .map(|o| o.state.as_str())
                .collect();
            assert_eq!(
                states,
                vec!["door_open", "south_mob"],
                "south glide gy={gy} must sort south_mob above door_open"
            );
        }
    }

    #[test]
    fn side_map_stacked_tables_items_draw_above_southern_table_and_below_same_tile_mob() {
        let table_n = mk_atom(901, 33, 186, 1, App {
            i: Some("t.dmi".into()), s: Some("table_n".into()), p: Some(-4), l: Some(2.8),
            ..Default::default()
        });
        let table_s = mk_atom(902, 33, 185, 1, App {
            i: Some("t.dmi".into()), s: Some("table_s".into()), p: Some(-4), l: Some(2.8),
            ..Default::default()
        });
        let bottle = mk_atom(903, 33, 186, 1, App {
            i: Some("i.dmi".into()), s: Some("bottle".into()), p: Some(-4), l: Some(3.0),
            x: Some(-7.0), y: Some(-12.0), ..Default::default()
        });
        let beaker = mk_atom(904, 33, 186, 1, App {
            i: Some("i.dmi".into()), s: Some("beaker".into()), p: Some(-4), l: Some(3.0),
            x: Some(6.0), y: Some(-14.0), ..Default::default()
        });
        let mut ops = Vec::new();
        let mut mt = Vec::new();
        let mut seq = 1u64;
        for a in [&beaker, &table_s, &bottle, &table_n] {
            flatten_atom_with_side_map(a, &mut ops, &mut mt, &mut seq, None, None, true);
        }
        let ordered = order_grouped_ops(ops);
        let states: Vec<&str> = ordered.iter().map(|o| o.state.as_str()).collect();
        assert_eq!(states, vec!["table_n", "table_s", "bottle", "beaker"]);

        let airlock_s = mk_atom(905, 33, 185, 1, App {
            i: Some("d.dmi".into()), s: Some("airlock_s".into()), p: Some(-4), l: Some(3.1),
            ..Default::default()
        });
        let mob_s = mk_atom(906, 33, 185, 2, App {
            i: Some("h.dmi".into()), s: Some("mob_s".into()), p: Some(-4), l: Some(4.0),
            f: Some(32), ..Default::default()
        });
        let mut ops2 = Vec::new();
        let mut seq2 = 1u64;
        for a in [&mob_s, &bottle, &airlock_s, &table_s, &table_n] {
            flatten_atom_with_side_map(a, &mut ops2, &mut mt, &mut seq2, None, None, true);
        }
        let ordered2 = order_grouped_ops(ops2);
        let states2: Vec<&str> = ordered2.iter().filter(|o| !o.group_anchor).map(|o| o.state.as_str()).collect();
        assert_eq!(states2, vec!["table_n", "table_s", "bottle", "airlock_s", "mob_s"]);

        let dropped = mk_atom(907, 10, 10, 1, App {
            i: Some("i.dmi".into()), s: Some("dropped".into()), p: Some(-4), l: Some(3.0),
            y: Some(-6.0), ..Default::default()
        });
        let mob_same = mk_atom(908, 10, 10, 2, App {
            i: Some("h.dmi".into()), s: Some("mob".into()), p: Some(-4), l: Some(4.0),
            f: Some(32), ..Default::default()
        });
        let mut ops3 = Vec::new();
        let mut seq3 = 1u64;
        for a in [&mob_same, &dropped] {
            flatten_atom_with_side_map(a, &mut ops3, &mut mt, &mut seq3, None, None, true);
        }
        let ordered3 = order_grouped_ops(ops3);
        let states3: Vec<&str> = ordered3.iter().filter(|o| !o.group_anchor).map(|o| o.state.as_str()).collect();
        assert_eq!(states3, vec!["dropped", "mob"]);

        let mob_n = mk_atom(909, 33, 186, 2, App {
            i: Some("h.dmi".into()), s: Some("mob_n".into()), p: Some(-4), l: Some(4.0),
            f: Some(32), ..Default::default()
        });
        let mut ops4 = Vec::new();
        let mut seq4 = 1u64;
        for a in [&mob_n, &bottle, &table_s, &table_n] {
            flatten_atom_with_side_map(a, &mut ops4, &mut mt, &mut seq4, None, None, true);
        }
        let ordered4 = order_grouped_ops(ops4);
        let states4: Vec<&str> = ordered4.iter().filter(|o| !o.group_anchor).map(|o| o.state.as_str()).collect();
        assert_eq!(states4, vec!["table_n", "table_s", "bottle", "mob_n"]);
    }

    #[test]
    fn fishing_hud_draws_vis_contents_completion_bar_above_float_frame_overlay() {
        use crate::protocol::AppearanceFilter;

        let make_hud = |flipped: bool| {
            mk_atom(
                2001,
                0,
                0,
                3,
                App {
                    i: Some("icons/hud/fishing_hud.dmi".into()),
                    s: Some(if flipped { "background_flip" } else { "background_default" }.into()),
                    p: Some(40),
                    l: Some(3.0),
                    f: Some(558), // APPEARANCE_UI | KEEP_TOGETHER
                    tr: flipped.then_some([1.0, 0.0, 0.0, 0.0, -1.0, 0.0]),
                    o: Some(vec![
                        App {
                            i: Some("icons/hud/fishing_hud.dmi".into()),
                            s: Some("frame_wood".into()),
                            l: Some(-1.0),
                            ..Default::default()
                        },
                        App {
                            i: Some("icons/hud/fishing_hud.dmi".into()),
                            s: Some("bait_bottom".into()),
                            p: Some(40),
                            l: Some(3.0),
                            o: Some(vec![App {
                                i: Some("icons/hud/fishing_hud.dmi".into()),
                                s: Some("bait_top".into()),
                                l: Some(-1.0),
                                ..Default::default()
                            }]),
                            ..Default::default()
                        },
                        App {
                            i: Some("icons/hud/fishing_hud.dmi".into()),
                            s: Some("fish".into()),
                            p: Some(40),
                            l: Some(3.0),
                            ..Default::default()
                        },
                        App {
                            i: Some("icons/hud/fishing_hud.dmi".into()),
                            s: Some("completion_overlay".into()),
                            p: Some(40),
                            l: Some(3.0),
                            filters: Some(vec![AppearanceFilter {
                                filter_type: Some("alpha".into()),
                                icon: Some("data/dmrun-rsc/icon-mask.dmi".into()),
                                x: Some(0.0),
                                y: Some(-56.0),
                                flags: Some(0),
                                ..Default::default()
                            }]),
                            ..Default::default()
                        },
                    ]),
                    ..Default::default()
                },
            )
        };

        for flipped in [false, true] {
            let hud = make_hud(flipped);
            let mut ops = Vec::new();
            let mut mt = Vec::new();
            let mut seq = 1u64;
            flatten_atom_with_side_map(&hud, &mut ops, &mut mt, &mut seq, Some([200.0, 150.0]), None, false);
            let ordered = order_grouped_ops(ops);
            let states: Vec<&str> = ordered
                .iter()
                .filter(|o| !o.group_anchor)
                .map(|o| o.state.as_str())
                .collect();
            assert_eq!(
                states,
                vec![
                    if flipped { "background_flip" } else { "background_default" },
                    "frame_wood",
                    "bait_bottom",
                    "bait_top",
                    "fish",
                    "completion_overlay",
                ],
                "fishing HUD (flipped={flipped}) must draw completion_overlay above frame_wood"
            );
        }

        // Same-layer sibling atoms with explicit underlays & float overlays keep each stack intact.
        let atom_a = mk_atom(
            2010,
            5,
            5,
            1,
            App {
                i: Some("a.dmi".into()),
                s: Some("a_base".into()),
                p: Some(0),
                l: Some(3.0),
                u: Some(vec![
                    App { i: Some("a.dmi".into()), s: Some("a_under_abs".into()), l: Some(3.0), ..Default::default() },
                    App { i: Some("a.dmi".into()), s: Some("a_under_flt".into()), l: Some(-1.0), ..Default::default() },
                ]),
                o: Some(vec![
                    App { i: Some("a.dmi".into()), s: Some("a_over_flt".into()), l: Some(-1.0), ..Default::default() },
                ]),
                ..Default::default()
            },
        );
        let atom_b = mk_atom(
            2011,
            5,
            5,
            1,
            App {
                i: Some("b.dmi".into()),
                s: Some("b_base".into()),
                p: Some(0),
                l: Some(3.0),
                o: Some(vec![
                    App { i: Some("b.dmi".into()), s: Some("b_over_flt".into()), l: Some(-1.0), ..Default::default() },
                ]),
                ..Default::default()
            },
        );
        let mut ops = Vec::new();
        let mut mt = Vec::new();
        let mut seq = 1u64;
        for atom in [&atom_a, &atom_b] {
            flatten_atom_with_side_map(atom, &mut ops, &mut mt, &mut seq, None, None, false);
        }
        let ordered = order_grouped_ops(ops);
        let states: Vec<&str> = ordered.iter().map(|o| o.state.as_str()).collect();
        assert_eq!(
            states,
            vec!["a_under_abs", "a_under_flt", "a_base", "a_over_flt", "b_base", "b_over_flt"]
        );
    }
}
