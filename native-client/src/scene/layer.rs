use crate::protocol::DecodedView;
use crate::scene::flatten::DrawOp;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

/// `BACKGROUND_LAYER` puts an atom behind ordinary layers on the same plane
/// despite its larger numeric value (tg's black lighting backdrop relies on this).
pub const BACKGROUND_LAYER: f32 = 20_000.0;
pub const TOPDOWN_LAYER: f32 = 10_000.0;
pub const EFFECTS_LAYER: f32 = 5_000.0;
pub const SIDE_MAP: i32 = 2;

/// Physical tile row for a pixel-stepped atom (`step_y`) under BYOND `SIDE_MAP`.
///
/// Matches both DMRun's centered step range (`[-16, +15]` staying on tile `ty`)
/// and BYOND pixel movement (`[0, 15]` on `ty`, `[16, 31]` advancing to `ty + 1`),
/// keeping world-Y row transitions continuous across tile boundaries.
#[inline]
pub fn side_map_step_row(ty: i32, step_y: f32) -> i32 {
    ty + ((step_y + 16.0) / 32.0).floor() as i32
}

/// Apply BYOND `SIDE_MAP`'s half-tile `pixel_y` rounding to a base tile row.
///
/// Per BYOND's `SIDE_MAP` rules, `pixel_y` only shifts depth row after strictly
/// crossing half a tile (`|pixel_y| > 16px`), so both table-top items (`[-16, +16]`)
/// and south-shifted / centered large sprites (`pixel_y = -16`) stay on their own row,
/// while wall mounts (`±24..32`) and status-display text (`-32`) move to adjacent rows.
#[inline]
pub fn side_map_offset_row(base_row: i32, pixel_y: f32) -> i32 {
    let abs = pixel_y.abs();
    if abs <= 16.0 {
        return base_row;
    }
    let delta = ((abs - 16.0) / 32.0).ceil() as i32;
    if pixel_y > 0.0 {
        base_row + delta
    } else {
        base_row - delta
    }
}

/// Row shift for a live vertical glide (`glide_y` in pixels) under BYOND `SIDE_MAP`.
///
/// Per BYOND's `SIDE_MAP` rules, when gliding places an atom across multiple turfs,
/// it sorts on the nearer (southernmost) occupied turf: `glide_y < 0` (gliding north
/// from `ty - 1` into `ty`) stays on row `ty - 1` until `glide_y.round() == 0.0`,
/// while `0.0 <= glide_y.round() < 32.0` (gliding south into `ty`) sorts on row `ty`.
#[inline]
pub fn side_map_glide_row_delta(glide_y: f32) -> i32 {
    let rgy = glide_y.round();
    if rgy == 0.0 {
        0
    } else {
        (rgy / 32.0).floor() as i32
    }
}

/// Fallback physical tile row from combined `side_y` when an explicit `side_row`
/// is not provided. Rounds half-up so `-16px` stays on its tile row.
#[inline]
pub fn side_map_row(side_y: f32) -> i32 {
    ((side_y + 16.0) / 32.0).floor() as i32
}

/// Infer BYOND `SIDE_MAP` when connected to a server that has not sent `t: "map_format"`.
/// In BYOND, `TOPDOWN_LAYER` (`10000..19999`) is only used on non-topdown worlds (`SIDE_MAP`).
#[inline]
pub fn infer_side_map(view: &DecodedView) -> bool {
    view.atoms.iter().any(|atom| {
        atom.app
            .l
            .is_some_and(|l| l >= TOPDOWN_LAYER && l < BACKGROUND_LAYER)
    })
}

/// Compare two BYOND layers, matching `client/src/layer.ts::compareLayers`.
///
/// Screen objects normally draw above map objects on the same plane, while
/// `BACKGROUND_LAYER` and `EFFECTS_LAYER` bands take precedence.
pub fn compare_layers(a: f32, b: f32, screen_a: bool, screen_b: bool) -> Ordering {
    let bg_a = a >= BACKGROUND_LAYER;
    let bg_b = b >= BACKGROUND_LAYER;
    if bg_a != bg_b {
        return if bg_a { Ordering::Less } else { Ordering::Greater };
    }
    let band_a = ((a - if bg_a { BACKGROUND_LAYER } else { 0.0 }) / EFFECTS_LAYER).floor() as i64;
    let band_b = ((b - if bg_b { BACKGROUND_LAYER } else { 0.0 }) / EFFECTS_LAYER).floor() as i64;
    if band_a != band_b {
        return band_a.cmp(&band_b);
    }
    if screen_a != screen_b {
        return if screen_a {
            Ordering::Greater
        } else {
            Ordering::Less
        };
    }
    a.total_cmp(&b)
}

/// Compare two sprites/maptexts by BYOND plane, layer band, optional `SIDE_MAP` depth, sub, and seq.
///
/// Matches `client/src/layer.ts::compareDepth` + `compareDrawOps` bit-for-bit.
#[allow(clippy::too_many_arguments)]
#[inline]
pub fn compare_depth(
    plane_a: i32,
    layer_a: f32,
    sub_a: f64,
    screen_a: bool,
    side_y_a: Option<f32>,
    side_row_a: Option<i32>,
    seq_a: u64,
    plane_b: i32,
    layer_b: f32,
    sub_b: f64,
    screen_b: bool,
    side_y_b: Option<f32>,
    side_row_b: Option<i32>,
    seq_b: u64,
    ignore_side: bool,
) -> Ordering {
    let ord = plane_a.cmp(&plane_b);
    if ord != Ordering::Equal {
        return ord;
    }
    let bg_a = layer_a >= BACKGROUND_LAYER;
    let bg_b = layer_b >= BACKGROUND_LAYER;
    if bg_a != bg_b {
        return if bg_a { Ordering::Less } else { Ordering::Greater };
    }
    let band_a = ((layer_a - if bg_a { BACKGROUND_LAYER } else { 0.0 }) / EFFECTS_LAYER).floor() as i64;
    let band_b = ((layer_b - if bg_b { BACKGROUND_LAYER } else { 0.0 }) / EFFECTS_LAYER).floor() as i64;
    if band_a != band_b {
        return band_a.cmp(&band_b);
    }
    if screen_a != screen_b {
        return if screen_a {
            Ordering::Greater
        } else {
            Ordering::Less
        };
    }
    if !ignore_side && !screen_a && !bg_a && band_a <= 0 {
        if let (Some(sy_a), Some(sy_b)) = (side_y_a, side_y_b) {
            let row_a = side_row_a.unwrap_or_else(|| side_map_row(sy_a));
            let row_b = side_row_b.unwrap_or_else(|| side_map_row(sy_b));
            let row_ord = row_b.cmp(&row_a);
            if row_ord != Ordering::Equal {
                return row_ord;
            }
            let layer_ord = layer_a.total_cmp(&layer_b);
            if layer_ord != Ordering::Equal {
                return layer_ord;
            }
            let y_ord = sy_b.total_cmp(&sy_a);
            if y_ord != Ordering::Equal {
                return y_ord;
            }
            return sub_a
                .total_cmp(&sub_b)
                .then_with(|| seq_a.cmp(&seq_b));
        }
    }
    layer_a
        .total_cmp(&layer_b)
        .then_with(|| sub_a.total_cmp(&sub_b))
        .then_with(|| seq_a.cmp(&seq_b))
}

/// Depth comparator for `DrawOp`: `plane -> band -> screen -> [SIDE_MAP row] -> layer -> [SIDE_MAP y] -> sub -> seq`.
#[inline]
pub fn compare_draw_ops(a: &DrawOp, b: &DrawOp) -> Ordering {
    compare_depth(
        a.plane, a.layer, a.sub, a.screen, a.side_y, a.side_row, a.seq,
        b.plane, b.layer, b.sub, b.screen, b.side_y, b.side_row, b.seq,
        false,
    )
}

#[inline]
fn compare_group_members(a: &DrawOp, b: &DrawOp) -> Ordering {
    compare_depth(
        a.plane, a.layer, a.sub, a.screen, a.side_y, a.side_row, a.seq,
        b.plane, b.layer, b.sub, b.screen, b.side_y, b.side_row, b.seq,
        true,
    )
}

pub fn sort_draw_ops(ops: &mut [DrawOp]) {
    ops.sort_by(compare_draw_ops);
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
            name: format!("atom_{id}"),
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
                "free-move south edge + breathing (step_y=-16, pixel_y=-2)",
                mk_atom(702, 10, 11, 2, App {
                    i: Some("h.dmi".into()), s: Some("mob".into()), p: Some(-4), l: Some(4.0),
                    f: Some(32), y: Some(-18.0), step: Some([0.0, -16.0]), ..Default::default()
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
                "pixel_shift / 64x64 sprite (ty=11, pixel_y=-16)",
                mk_atom(704, 10, 11, 2, App {
                    i: Some("h.dmi".into()), s: Some("mob".into()), p: Some(-4), l: Some(4.0),
                    f: Some(32), y: Some(-16.0), ..Default::default()
                }),
            ),
            (
                "48x48 sprite stepped south (ty=11, step_y=-8, pixel_y=-8)",
                mk_atom(705, 10, 11, 2, App {
                    i: Some("h.dmi".into()), s: Some("mob".into()), p: Some(-4), l: Some(4.0),
                    f: Some(32), y: Some(-16.0), step: Some([0.0, -8.0]), ..Default::default()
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
            sight_turf_opaque: None,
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
}
