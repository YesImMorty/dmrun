import assert from 'node:assert/strict';
import {
  SIDE_MAP,
  TOPDOWN_LAYER,
  compareDepth,
  compareDrawOps,
  compareLayers,
  orderGroupedDrawOps,
  sideMapGlideRowDelta,
  sideMapOffsetRow,
  sideMapRow,
  sideMapStepRow,
  sortDrawOps,
} from '../dist/layer.js';
import { flatten, flattenState } from '../dist/sprites.js';
import { appearanceEnd } from '../dist/animate.js';
import { bindAnimation } from '../dist/scene-animation.js';

// The lighting backdrop must precede its lights, despite its larger number.
const layers = [20, 20021, 3, 20020, 15003, 5003, 10003, 35003, 25003, 30003];
layers.sort(compareLayers);
assert.deepEqual(layers, [20020, 20021, 25003, 30003, 35003, 3, 20, 5003, 10003, 15003]);
assert.equal(compareLayers(20021, 20021), 0);
// Screen objects sort above ordinary map objects, independent of layer.
assert.ok(compareLayers(1, 99, true, false) > 0);
assert.ok(compareLayers(99, 1, false, true) < 0);
assert.ok(compareLayers(1, 5001, true, false) < 0);
assert.ok(compareLayers(20021, 2, true, false) < 0);
assert.ok(compareLayers(5001, 10001, true, false) < 0);
assert.ok(compareLayers(5, 6, true, true) < 0);
// Filter group anchors and detached mouse hit boxes can arrive out of sequence.
// Ties keep insertion order even when sequence and depth both match.
const scene = Array.from({ length: 10_000 }, (_, i) => ({
  plane: [-21, 0, 4][i % 3], layer: layers[i % layers.length],
  stackSeq: Math.floor(i / 5) % 17,
  sub: [0, -0.25, 180][Math.floor(i / 3) % 3],
  screen: i % 7 === 0, seq: (i * 7) % 13, id: i,
}));
assert.deepEqual(sortDrawOps(scene.slice()), scene.toSorted(compareDrawOps));

// KEEP_TOGETHER / filtered groups (lying down, throwing, entering water) must
// sort their members by depth (layer & float-layer sub), not by overlay seq.
const anchor = { id: 1, plane: -4, layer: 4, sub: 0, screen: false, seq: 10, group: 10, groupAnchor: true };
const hair = { id: 1, plane: -4, layer: 4, sub: 188, screen: false, seq: 11, group: 10, state: 'hair' };
const clothes = { id: 1, plane: -4, layer: 4, sub: 174, screen: false, seq: 12, group: 10, state: 'uniform' };
const body = { id: 1, plane: -4, layer: 4, sub: 170, screen: false, seq: 13, group: 10, state: 'body' };
const nestedAnchor = { id: 1, plane: -4, layer: 4, sub: 180, screen: false, seq: 14, group: 14, parentGroup: 10, groupAnchor: true };
const nestedTop = { id: 1, plane: -4, layer: 4, sub: 180.4, screen: false, seq: 15, group: 14, state: 'hat_badge' };
const nestedBase = { id: 1, plane: -4, layer: 4, sub: 180.1, screen: false, seq: 16, group: 14, state: 'hat_base' };
const ordered = orderGroupedDrawOps([anchor, hair, clothes, body, nestedAnchor, nestedTop, nestedBase]);
assert.deepEqual(ordered.map(op => op.groupAnchor ? `anchor:${op.group}` : op.state), [
  'anchor:10', 'body', 'uniform', 'anchor:14', 'hat_base', 'hat_badge', 'hair',
]);

// --- BYOND SIDE_MAP (world.map_format = 2) depth sorting (Feedback #206) ---
assert.equal(SIDE_MAP, 2);
assert.equal(TOPDOWN_LAYER, 10000);

// Symmetric half-tile pixel_y threshold: offsets in [-16, +16] stay on the same row
// (table items, south-max pixel_shift, 64x64 sprites), while |pixel_y| > 16 shifts rows.
for (const [pixelY, expected] of [
  [-49, 8], [-48, 9], [-32, 9], [-24, 9], [-17, 9],
  [-16, 10], [-15, 10], [0, 10], [15, 10], [16, 10],
  [17, 11], [24, 11], [32, 11], [48, 11], [49, 12],
]) {
  assert.equal(sideMapOffsetRow(10, pixelY), expected, `sideMapOffsetRow(10, ${pixelY})`);
}
// Step-based row transition is continuous across tile boundaries for both centered
// DMRun free movement ([-16, +15]) and BYOND pixel movement ([0, 31]).
assert.equal(sideMapStepRow(11, -16), 11);
assert.equal(sideMapStepRow(10, 16), 11);
assert.equal(sideMapStepRow(10, 15), 10);
assert.equal(sideMapStepRow(11, -17), 10);
assert.equal(sideMapRow(10 * 32 - 16), 10);
assert.equal(sideMapRow(10 * 32), 10);
assert.equal(sideMapRow(10 * 32 + 15), 10);
assert.equal(sideMapRow(10 * 32 + 16), 11);
assert.equal(sideMapRow(10 * 32 - 24), 9);
assert.equal(sideMapRow(10 * 32 - 32), 9);

{
  // 1) Northern human mob (ty=11, MOB_LAYER=4.0, KEEP_TOGETHER with negative-pixel_y naga tail)
  //    must draw BEHIND southern closed glass airlock (ty=10, CLOSED_DOOR_LAYER=3.1)
  //    and southern bar counter (ty=10, TABLE_LAYER=2.8, pixel_z=+8).
  const mobRow = [101, 10, 11, 2, 'Naga', {
    i: 'human.dmi', s: 'body', p: 0, l: 4.0, f: 32, // KEEP_TOGETHER
    o: [
      { i: 'tail.dmi', s: 'naga_tail', l: -180, y: -12 }, // visual overhang downward; stays on mob's row!
      { i: 'case.dmi', s: 'briefcase', l: -170 },
    ],
  }];
  const airlockRow = [102, 10, 10, 1, 'Airlock', { i: 'door.dmi', s: 'closed', p: 0, l: 3.1 }];
  const counterRow = [103, 10, 10, 1, 'Counter', { i: 'table.dmi', s: 'bar', p: 0, l: 2.8, z: 8 }];
  const floorSouth = [104, 10, 10, 0, 'FloorS', { i: 'floor.dmi', s: 'tile', p: -4, l: TOPDOWN_LAYER + 2 }];
  const floorNorth = [105, 10, 11, 0, 'FloorN', { i: 'floor.dmi', s: 'tile', p: -4, l: TOPDOWN_LAYER + 3 }];

  const sideOps = [];
  const sideSeq = { n: 1 };
  for (const row of [mobRow, airlockRow, counterRow, floorSouth, floorNorth]) {
    flatten(row, sideOps, sideSeq, undefined, undefined, false, true);
  }
  const sideOrdered = orderGroupedDrawOps(sideOps);
  const worldPlaneIds = sideOrdered.filter(op => op.plane === 0 && !op.groupAnchor).map(op => `${op.id}:${op.state}`);
  assert.deepEqual(worldPlaneIds, [
    '101:body',
    '101:naga_tail',
    '101:briefcase',
    '103:bar',
    '102:closed',
  ], 'under SIDE_MAP, northern mob & KEEP_TOGETHER tail must sort behind southern counter and airlock');

  // Under TOPDOWN_LAYER (FLOOR_PLANE), Y-sorting is bypassed so lower layer (FloorS) stays behind higher layer (FloorN).
  const floorPlaneIds = sideOrdered.filter(op => op.plane === -4).map(op => op.id);
  assert.deepEqual(floorPlaneIds, [104, 105], 'TOPDOWN_LAYER must stay top-down by layer regardless of Y');

  // Under TOPDOWN_MAP (sideMap=false), traditional layer order puts mob (4.0) in front of airlock (3.1) and counter (2.8).
  const topOps = [];
  const topSeq = { n: 1 };
  for (const row of [mobRow, airlockRow, counterRow]) {
    flatten(row, topOps, topSeq, undefined, undefined, false, false);
  }
  const topOrdered = orderGroupedDrawOps(topOps);
  const topIds = topOrdered.filter(op => !op.groupAnchor).map(op => `${op.id}:${op.state}`);
  assert.deepEqual(topIds, [
    '103:bar',
    '102:closed',
    '101:body',
    '101:naga_tail',
    '101:briefcase',
  ], 'under TOPDOWN_MAP, layer order must remain unchanged');
}

{
  // 2) Same-tile table (TABLE_LAYER=2.8) + item placed anywhere on top (pixel_y in [-16, +16], OBJ_LAYER=3.0):
  //    item must stay on top of the table.
  const table = [201, 5, 5, 1, 'Table', { i: 't.dmi', s: 'table', p: 0, l: 2.8 }];
  const topEdgeItem = [202, 5, 5, 1, 'CupTop', { i: 't.dmi', s: 'cup_top', p: 0, l: 3.0, y: 16 }];
  const botEdgeItem = [203, 5, 5, 1, 'CupBot', { i: 't.dmi', s: 'cup_bot', p: 0, l: 3.0, y: -16 }];
  const ops = [];
  const seq = { n: 1 };
  for (const row of [topEdgeItem, table, botEdgeItem]) flatten(row, ops, seq, undefined, undefined, false, true);
  const ids = sortDrawOps(ops).map(op => op.state);
  assert.deepEqual(ids, ['table', 'cup_top', 'cup_bot'], 'items placed anywhere in [-16, +16] on a table must draw on top of the table and Y-sort among themselves');
}

{
  // 2b) Northern mob at the south edge of tile ty=11 (free movement step_y=-16, visual pixel_z=-2,
  //     pixel_shift / 64x64 sprite pixel_z=-16, 48x48 stepped south with pixel_z=-8, scaled KEEP_TOGETHER
  //     transform with tail pixel_y=-16, and BYOND pixel movement ty=10 step_y=+16) must ALL draw
  //     BEHIND southern closed airlock & table at ty=10.
  const airlock = [601, 10, 10, 1, 'Airlock', { i: 'door.dmi', s: 'closed_door', p: -4, l: 3.1 }];
  const table = [602, 10, 10, 1, 'Table', { i: 'table.dmi', s: 'wood_table', p: -4, l: 2.8 }];
  const cases = [
    ['free-move south edge (step_y=-16)', [701, 10, 11, 2, 'Mob', { i: 'h.dmi', s: 'mob', p: -4, l: 4.0, f: 32, y: -16, step: [0, -16] }]],
    ['free-move south edge + visual shift (step_y=-16, pixel_z=-2)', [702, 10, 11, 2, 'Mob', { i: 'h.dmi', s: 'mob', p: -4, l: 4.0, f: 32, y: -16, z: -2, step: [0, -16] }]],
    ['BYOND pixel-move halfway north (ty=10, step_y=+16)', [703, 10, 10, 2, 'Mob', { i: 'h.dmi', s: 'mob', p: -4, l: 4.0, f: 32, y: 16, step: [0, 16] }]],
    ['pixel_shift / 64x64 sprite (ty=11, pixel_z=-16)', [704, 10, 11, 2, 'Mob', { i: 'h.dmi', s: 'mob', p: -4, l: 4.0, f: 32, z: -16 }]],
    ['48x48 sprite stepped south (ty=11, step_y=-8, pixel_z=-8)', [705, 10, 11, 2, 'Mob', { i: 'h.dmi', s: 'mob', p: -4, l: 4.0, f: 32, y: -8, z: -8, step: [0, -8] }]],
    ['scaled KEEP_TOGETHER mob (ty=11, pixel_z=-8, body_size=1.2)', [706, 10, 11, 2, 'Mob', {
      i: 'h.dmi', s: 'mob', p: -4, l: 4.0, f: 32, z: -8, tr: [1.2, 0, 0, 0, 1.2, 3.2],
      o: [{ i: 'tail.dmi', s: 'shark_tail', l: -170, y: -16 }],
    }]],
  ];
  for (const [label, mob] of cases) {
    const ops = [];
    const seq = { n: 1 };
    for (const row of [mob, airlock, table]) flatten(row, ops, seq, undefined, undefined, false, true);
    const orderedStates = orderGroupedDrawOps(ops).filter(op => !op.groupAnchor).map(op => op.state);
    assert.ok(
      orderedStates.indexOf('mob') < orderedStates.indexOf('wood_table') &&
      orderedStates.indexOf('wood_table') < orderedStates.indexOf('closed_door'),
      `${label}: mob must sort behind wood_table and closed_door, got ${JSON.stringify(orderedStates)}`,
    );
  }
}

{
  // 2c) Vertically stacked tables: items near the south edge of the northern table
  //     (bottle pixel_y=-12, large beaker pixel_y=-14, OBJ_LAYER=3.0) physically overlap
  //     the southern table (TABLE_LAYER=2.8) and must draw ON TOP of both tables, while
  //     still drawing BEHIND a southern closed airlock (3.1) or mob (4.0), and a dropped
  //     item with negative pixel_y must still draw BEHIND a mob standing on the same tile.
  const tableN = [901, 33, 186, 1, 'TableN', { i: 't.dmi', s: 'table_n', p: -4, l: 2.8 }];
  const tableS = [902, 33, 185, 1, 'TableS', { i: 't.dmi', s: 'table_s', p: -4, l: 2.8 }];
  const bottle = [903, 33, 186, 1, 'Bottle', { i: 'i.dmi', s: 'bottle', p: -4, l: 3.0, x: -7, y: -12 }];
  const beaker = [904, 33, 186, 1, 'Beaker', { i: 'i.dmi', s: 'beaker', p: -4, l: 3.0, x: 6, y: -14 }];
  const ops = [];
  const seq = { n: 1 };
  for (const row of [beaker, tableS, bottle, tableN]) flatten(row, ops, seq, undefined, undefined, false, true);
  const states = orderGroupedDrawOps(ops).map(op => op.state);
  assert.deepEqual(states, ['table_n', 'table_s', 'bottle', 'beaker'],
    'northern table items overhanging south must draw on top of both northern and southern tables');

  // Still behind southern closed airlock (3.1) and southern mob (4.0).
  const airlockS = [905, 33, 185, 1, 'AirlockS', { i: 'd.dmi', s: 'airlock_s', p: -4, l: 3.1 }];
  const mobS = [906, 33, 185, 2, 'MobS', { i: 'h.dmi', s: 'mob_s', p: -4, l: 4.0, f: 32 }];
  const ops2 = [];
  const seq2 = { n: 1 };
  for (const row of [mobS, bottle, airlockS, tableS, tableN]) flatten(row, ops2, seq2, undefined, undefined, false, true);
  const states2 = orderGroupedDrawOps(ops2).filter(o => !o.groupAnchor).map(o => o.state);
  assert.deepEqual(states2, ['table_n', 'table_s', 'bottle', 'airlock_s', 'mob_s']);

  // Dropped item (pixel_y=-6, layer=3.0) must draw BEHIND mob standing on the same tile (layer=4.0).
  const dropped = [907, 10, 10, 1, 'Item', { i: 'i.dmi', s: 'dropped', p: -4, l: 3.0, y: -6 }];
  const mobSame = [908, 10, 10, 2, 'Mob', { i: 'h.dmi', s: 'mob', p: -4, l: 4.0, f: 32 }];
  const ops3 = [];
  const seq3 = { n: 1 };
  for (const row of [mobSame, dropped]) flatten(row, ops3, seq3, undefined, undefined, false, true);
  const states3 = orderGroupedDrawOps(ops3).filter(o => !o.groupAnchor).map(o => o.state);
  assert.deepEqual(states3, ['dropped', 'mob'], 'negative pixel_y dropped item must stay behind same-tile mob');

  // 3-cycle case (TableN + Bottle(py=-12) + Mob on TableN + TableS) breaks deterministically by lowest layer.
  const mobN = [909, 33, 186, 2, 'MobN', { i: 'h.dmi', s: 'mob_n', p: -4, l: 4.0, f: 32 }];
  const ops4 = [];
  const seq4 = { n: 1 };
  for (const row of [mobN, bottle, tableS, tableN]) flatten(row, ops4, seq4, undefined, undefined, false, true);
  const states4 = orderGroupedDrawOps(ops4).filter(o => !o.groupAnchor).map(o => o.state);
  assert.deepEqual(states4, ['table_n', 'table_s', 'bottle', 'mob_n']);
}

{
  // 3) status_display_text (pixel_y=-32, pixel_z=+32) sorts in front of status_display (pixel_y=0),
  //    and plate (L=3, y=0) vs food (L=3, pixel_y=+5 -> behind; pixel_z=+5 -> in front).
  const display = [301, 5, 5, 1, 'Display', { i: 'd.dmi', s: 'frame', p: 0, l: 3.5 }];
  const displayText = [302, 5, 5, 1, 'Text', { i: 'd.dmi', s: 'text', p: 0, l: 3.0, y: -32, z: 32 }];
  const ops1 = [];
  const seq1 = { n: 1 };
  flatten(displayText, ops1, seq1, undefined, undefined, false, true);
  flatten(display, ops1, seq1, undefined, undefined, false, true);
  assert.deepEqual(sortDrawOps(ops1).map(op => op.state), ['frame', 'text']);

  const plate = [303, 5, 5, 1, 'Plate', { i: 'p.dmi', s: 'plate', p: 0, l: 3.0 }];
  const foodPy = [304, 5, 5, 1, 'FoodY', { i: 'p.dmi', s: 'food_y', p: 0, l: 3.0, y: 5 }];
  const foodPz = [305, 5, 5, 1, 'FoodZ', { i: 'p.dmi', s: 'food_z', p: 0, l: 3.0, z: 5 }];
  const ops2 = [];
  const seq2 = { n: 1 };
  flatten(plate, ops2, seq2, undefined, undefined, false, true);
  flatten(foodPy, ops2, seq2, undefined, undefined, false, true);
  flatten(foodPz, ops2, seq2, undefined, undefined, false, true);
  assert.deepEqual(sortDrawOps(ops2).map(op => op.state), ['food_y', 'plate', 'food_z'],
    'pixel_y=+5 sorts behind plate while visual-only pixel_z=+5 stays on plate Y and draws after it');
}

{
  // 4) Strict weak ordering sanity check across mixed bands, screen objects, and sideY values.
  const mixed = [
    { id: 1, plane: 0, layer: 20020, sub: 0, screen: false, sideY: 100, seq: 1 }, // BACKGROUND_LAYER
    { id: 2, plane: 0, layer: 4, sub: 0, screen: false, sideY: 352, seq: 2 },     // north mob (row 11)
    { id: 3, plane: 0, layer: 3.1, sub: 0, screen: false, sideY: 320, seq: 3 },   // south airlock (row 10)
    { id: 4, plane: 0, layer: 1, sub: 0, screen: true, seq: 4 },                  // HUD screen obj
    { id: 5, plane: 0, layer: 5002, sub: 0, screen: false, sideY: 352, seq: 5 },  // EFFECTS_LAYER
    { id: 6, plane: 0, layer: 10002, sub: 0, screen: false, sideY: 320, seq: 6 }, // TOPDOWN_LAYER
    { id: 7, plane: 0, layer: 10003, sub: 0, screen: false, sideY: 352, seq: 7 }, // TOPDOWN_LAYER higher
  ];
  const sorted = sortDrawOps(mixed.slice().reverse());
  assert.deepEqual(sorted.map(o => o.id), [1, 2, 3, 4, 5, 6, 7]);
  assert.equal(compareDepth(sorted[1], sorted[2]), -1);
}

{
  // 5) Live vertical glide under SIDE_MAP follows BYOND's nearer-turf rule:
  //    gliding north from an open firelock (ty=10, layer=2.6) to ty=11 (layer=4.0)
  //    keeps the mob on row 10 while gy < 0 (legs still crossing the firelock),
  //    and transitions cleanly to row 11 once gy reaches 0.
  for (const [gy, expected] of [
    [-64, -2], [-33, -2], [-32, -1], [-16, -1], [-1, -1],
    [-0.4, 0], [0, 0], [0.4, 0], [1, 0], [16, 0], [31, 0], [32, 1],
  ]) {
    assert.equal(sideMapGlideRowDelta(gy), expected, `sideMapGlideRowDelta(${gy})`);
  }

  const firelock = [801, 10, 10, 1, 'Firelock', { i: 'd.dmi', s: 'door_open', p: -4, l: 2.6 }];
  const closedDoor = [802, 10, 10, 1, 'ClosedDoor', { i: 'd.dmi', s: 'door_closed', p: -4, l: 3.1 }];
  const southMob = [803, 10, 10, 2, 'SouthMob', { i: 'h.dmi', s: 'south_mob', p: -4, l: 4.0, f: 32 }];
  const northMob = [804, 10, 11, 2, 'NorthMob', { i: 'h.dmi', s: 'north_mob', p: -4, l: 4.0, f: 32 }];

  // Gliding north out of the open firelock (ty=11, gy=-31..-1): mob stays ABOVE firelock,
  // while a stationary mob on row 10 still sorts in front of the northward-gliding mob.
  for (const gy of [-31, -16, -1]) {
    const ops = [];
    const seq = { n: 1 };
    flatten(firelock, ops, seq, undefined, undefined, false, true, 0);
    flatten(southMob, ops, seq, undefined, undefined, false, true, 0);
    flatten(northMob, ops, seq, undefined, undefined, false, true, gy);
    const states = orderGroupedDrawOps(ops).filter(o => !o.groupAnchor).map(o => o.state);
    assert.deepEqual(states, ['door_open', 'north_mob', 'south_mob'],
      `north glide gy=${gy} must draw north_mob above door_open and behind south_mob`);
  }
  // At gy=-32 (exact start of glide, still at y=320), north_mob also draws above door_open.
  {
    const ops = [];
    const seq = { n: 1 };
    flatten(firelock, ops, seq, undefined, undefined, false, true, 0);
    flatten(northMob, ops, seq, undefined, undefined, false, true, -32);
    const states = orderGroupedDrawOps(ops).filter(o => !o.groupAnchor).map(o => o.state);
    assert.deepEqual(states, ['door_open', 'north_mob'],
      'north glide gy=-32 must draw north_mob above door_open');
  }

  // Once glide settles at gy=0 on ty=11, mob moves cleanly behind a closed door at ty=10.
  {
    const ops = [];
    const seq = { n: 1 };
    flatten(closedDoor, ops, seq, undefined, undefined, false, true, 0);
    flatten(northMob, ops, seq, undefined, undefined, false, true, 0);
    const states = orderGroupedDrawOps(ops).filter(o => !o.groupAnchor).map(o => o.state);
    assert.deepEqual(states, ['north_mob', 'door_closed'],
      'settled mob on ty=11 must draw behind closed door on ty=10');
  }

  // Gliding south onto the open firelock (ty=10, gy=+31..+1): nearer turf is row 10 -> mob above firelock.
  for (const gy of [31, 16, 1, 0]) {
    const ops = [];
    const seq = { n: 1 };
    flatten(firelock, ops, seq, undefined, undefined, false, true, 0);
    flatten(southMob, ops, seq, undefined, undefined, false, true, gy);
    const states = orderGroupedDrawOps(ops).filter(o => !o.groupAnchor).map(o => o.state);
    assert.deepEqual(states, ['door_open', 'south_mob'],
      `south glide gy=${gy} must draw south_mob above door_open on nearer turf`);
  }
}

{
  // 6) Robotics Lab column (177, 120..123, 4) regression (Bug 4):
  //    prox_121 (vis_y=3876) and table_120 (vis_y=3840) are 36px >= 32px apart so no spurious
  //    3-cycle forms; plasteel_120 draws AFTER table_120, item_122(pixel_y=-6) draws AFTER both
  //    table_122 and table_121, and table_120 stays BEFORE unrelated southern rows (118, 110).
  const atoms = [
    [1001, 177, 123, 1, 'Table123', { i: 't.dmi', s: 'table_123', p: -4, l: 2.8 }],
    [1002, 177, 122, 1, 'Table122', { i: 't.dmi', s: 'table_122', p: -4, l: 2.8 }],
    [1003, 177, 122, 1, 'Item122', { i: 'i.dmi', s: 'item_122', p: -4, l: 3.0, y: -6 }],
    [1004, 177, 121, 1, 'Table121', { i: 't.dmi', s: 'table_121', p: -4, l: 2.8 }],
    [1005, 177, 121, 1, 'Prox121', { i: 'i.dmi', s: 'prox_121', p: -4, l: 3.0, y: 4 }],
    [1006, 177, 120, 1, 'Table120', { i: 't.dmi', s: 'table_120', p: -4, l: 2.8 }],
    [1007, 177, 120, 1, 'Sniffer120', { i: 'i.dmi', s: 'sniffer_120', p: -4, l: 2.9, y: 5 }],
    [1008, 177, 120, 1, 'Plasteel120', { i: 'i.dmi', s: 'plasteel_120', p: -4, l: 3.0 }],
    [1009, 180, 118, 1, 'Other118', { i: 't.dmi', s: 'other_118', p: -4, l: 2.8 }],
    [1010, 180, 110, 1, 'Other110', { i: 't.dmi', s: 'other_110', p: -4, l: 2.8 }],
  ];
  const ops = [];
  const seq = { n: 1 };
  for (const row of atoms) flatten(row, ops, seq, undefined, undefined, false, true);
  const states = orderGroupedDrawOps(ops).map(o => o.state);
  assert.ok(states.indexOf('table_120') < states.indexOf('plasteel_120'),
    `plasteel_120 must draw after table_120, got ${JSON.stringify(states)}`);
  assert.ok(
    states.indexOf('table_122') < states.indexOf('item_122') &&
    states.indexOf('table_121') < states.indexOf('item_122'),
    `item_122(y=-6) must draw after both table_122 and table_121, got ${JSON.stringify(states)}`,
  );
  assert.ok(
    states.indexOf('plasteel_120') < states.indexOf('other_118') &&
    states.indexOf('other_118') < states.indexOf('other_110'),
    `table_120/plasteel_120 must stay before southern rows, got ${JSON.stringify(states)}`,
  );

  // True visual-overlap 3-cycle breaks locally at its own row via Tarjan SCC condensation,
  // never deferring table_120 past unrelated southern rows.
  const cycAtoms = [
    [1101, 177, 121, 1, 'Overhang121', { i: 'i.dmi', s: 'overhang_121', p: -4, l: 3.0, y: -12 }],
    [1102, 177, 121, 2, 'ShiftedMob121', { i: 'h.dmi', s: 'shifted_mob_121', p: -4, l: 4.0, f: 32, z: -4 }],
    [1103, 177, 120, 1, 'Table120', { i: 't.dmi', s: 'table_120', p: -4, l: 2.8 }],
    [1104, 177, 120, 1, 'Plasteel120', { i: 'i.dmi', s: 'plasteel_120', p: -4, l: 3.0 }],
    [1105, 180, 118, 1, 'Other118', { i: 't.dmi', s: 'other_118', p: -4, l: 2.8 }],
    [1106, 180, 110, 1, 'Other110', { i: 't.dmi', s: 'other_110', p: -4, l: 2.8 }],
  ];
  const cycOps = [];
  const cycSeq = { n: 1 };
  for (const row of cycAtoms) flatten(row, cycOps, cycSeq, undefined, undefined, false, true);
  const cycStates = orderGroupedDrawOps(cycOps).filter(o => !o.groupAnchor).map(o => o.state);
  assert.ok(cycStates.indexOf('table_120') < cycStates.indexOf('plasteel_120'),
    `plasteel_120 must draw after table_120 even with a local 3-cycle, got ${JSON.stringify(cycStates)}`);
  assert.ok(
    cycStates.indexOf('plasteel_120') < cycStates.indexOf('other_118') &&
    cycStates.indexOf('other_118') < cycStates.indexOf('other_110'),
    `local 3-cycle must break before southern rows, got ${JSON.stringify(cycStates)}`,
  );
}

{
  // 7) HoS wooden table regression: hourglass on north wood table (ty=138, l=3.0, x=-4, y=-12)
  //    visually overhangs south wood table (ty=137, l=2.8) and must draw AFTER both tables.
  const woodN = [1201, 173, 138, 1, 'WoodTableN', { i: 't.dmi', s: 'wood_n', p: -4, l: 2.8 }];
  const woodS = [1202, 173, 137, 1, 'WoodTableS', { i: 't.dmi', s: 'wood_s', p: -4, l: 2.8 }];
  const hourglass = [1203, 173, 138, 1, 'Hourglass', { i: 'i.dmi', s: 'hourglass', p: -4, l: 3.0, x: -4, y: -12 }];
  const paper = [1204, 173, 137, 1, 'Paper', { i: 'i.dmi', s: 'paper', p: -4, l: 3.0 }];
  const ops = [];
  const seq = { n: 1 };
  for (const row of [woodN, woodS, hourglass, paper]) flatten(row, ops, seq, undefined, undefined, false, true);
  const states = orderGroupedDrawOps(ops).map(o => o.state);
  assert.ok(
    states.indexOf('wood_n') < states.indexOf('hourglass') &&
    states.indexOf('wood_s') < states.indexOf('hourglass'),
    `hourglass(y=-12) must draw above both north and south wooden tables, got ${JSON.stringify(states)}`,
  );
  assert.ok(
    states.indexOf('wood_s') < states.indexOf('paper'),
    `paper on south wooden table must draw above south table, got ${JSON.stringify(states)}`,
  );
}

{
  // 8) Multi-tile KEEP_TOGETHER tram subfloor regression:
  //    tram southwest root at (65, 130) has KEEP_TOGETHER | PIXEL_SCALE (544) with overlays at
  //    pixel_y = 0, 32, 64, 96, 128 on layer 2.57 (no offscreen composite group).
  //    Upper-row subfloor overlays must sort on their actual rows (131..134) BEHIND floors (2.58),
  //    benches (3.0), and mobs (4.0) on those rows, while single-tile KEEP_TOGETHER overhangs
  //    (e.g. y = -12) remain locked to their parent row.
  const tramSubfloor = [1301, 65, 130, 1, 'TramSW', {
    i: 'tram.dmi', s: 'subfloor_130', p: -4, l: 2.57, f: 544,
    o: [
      { i: 'tram.dmi', s: 'subfloor_131', y: 32 },
      { i: 'tram.dmi', s: 'subfloor_132', y: 64 },
      { i: 'tram.dmi', s: 'subfloor_133', y: 96 },
      { i: 'tram.dmi', s: 'subfloor_134', y: 128 },
    ],
  }];
  const floor131 = [1302, 65, 131, 1, 'Floor131', { i: 'tram.dmi', s: 'floor_131', p: -4, l: 2.58 }];
  const bench132 = [1303, 65, 132, 1, 'Bench132', { i: 'tram.dmi', s: 'bench_132', p: -4, l: 3.0 }];
  const cat132 = [1304, 65, 132, 2, 'Cat132', { i: 'mob.dmi', s: 'cat_132', p: -4, l: 4.0, f: 32 }];
  const door134 = [1305, 65, 134, 1, 'Door134', { i: 'tram.dmi', s: 'door_134', p: -4, l: 2.59 }];
  const ops = [];
  const seq = { n: 1 };
  for (const row of [tramSubfloor, floor131, bench132, cat132, door134]) {
    flatten(row, ops, seq, undefined, undefined, false, true);
  }
  const states = orderGroupedDrawOps(ops).filter(o => !o.groupAnchor).map(o => o.state);
  assert.ok(states.indexOf('subfloor_131') < states.indexOf('floor_131'),
    `subfloor_131 must draw behind floor_131, got ${JSON.stringify(states)}`);
  assert.ok(states.indexOf('subfloor_132') < states.indexOf('bench_132'),
    `subfloor_132 must draw behind bench_132, got ${JSON.stringify(states)}`);
  assert.ok(states.indexOf('subfloor_132') < states.indexOf('cat_132'),
    `subfloor_132 must draw behind cat_132, got ${JSON.stringify(states)}`);
  assert.ok(states.indexOf('subfloor_134') < states.indexOf('door_134'),
    `subfloor_134 must draw behind door_134, got ${JSON.stringify(states)}`);

  // Single-tile KEEP_TOGETHER overhang (|y| < 32) stays locked to parent's row.
  const naga = [1306, 10, 11, 2, 'Naga', {
    i: 'mob.dmi', s: 'naga_body', p: -4, l: 4.0, f: 32,
    o: [{ i: 'mob.dmi', s: 'naga_tail', y: -12 }],
  }];
  const southWall = [1307, 10, 10, 1, 'SouthWall', { i: 'wall.dmi', s: 'south_wall', p: -4, l: 3.1 }];
  const nagaOps = [];
  const nagaSeq = { n: 1 };
  for (const row of [naga, southWall]) flatten(row, nagaOps, nagaSeq, undefined, undefined, false, true);
  const nagaStates = orderGroupedDrawOps(nagaOps).filter(o => !o.groupAnchor).map(o => o.state);
  assert.deepEqual(nagaStates, ['naga_body', 'naga_tail', 'south_wall'],
    'single-tile KEEP_TOGETHER child overhang must remain locked behind south_wall');
}

{
  // 9) Fishing minigame HUD progress bar regression:
  //    fishing_hud (layer 3, KEEP_TOGETHER) has a FLOAT_LAYER (-1) overlay ("frame_wood") whose
  //    pixels are opaque over the progress bar region, followed by same-layer (layer 3)
  //    vis_contents children (hud_bait, hud_fish, and filtered hud_completion).
  //    BYOND draws fishing_hud + its float overlay BEFORE vis_contents children on layer 3,
  //    both in normal mode and when FISHING_MINIGAME_RULE_FLIP opens a KEEP_TOGETHER group.
  const makeFishingHud = (flipped = false) => [2001, 0, 0, 3, 'fishing minigame', {
    i: 'icons/hud/fishing_hud.dmi',
    s: flipped ? 'background_flip' : 'background_default',
    p: 40,
    l: 3,
    f: 558, // APPEARANCE_UI | KEEP_TOGETHER
    ...(flipped ? { tr: [1, 0, 0, 0, -1, 0] } : {}),
    o: [
      { i: 'icons/hud/fishing_hud.dmi', s: 'frame_wood', l: -1 },
      {
        i: 'icons/hud/fishing_hud.dmi', s: 'bait_bottom', p: 40, l: 3,
        o: [{ i: 'icons/hud/fishing_hud.dmi', s: 'bait_top', l: -1 }],
      },
      { i: 'icons/hud/fishing_hud.dmi', s: 'fish', p: 40, l: 3 },
      {
        i: 'icons/hud/fishing_hud.dmi', s: 'completion_overlay', p: 40, l: 3,
        filters: [{ type: 'alpha', name: 'completion_mask', icon: 'data/dmrun-rsc/icon-mask.dmi', x: 0, y: -56, flags: 0 }],
      },
    ],
  }];

  for (const flipped of [false, true]) {
    const ops = [];
    const seq = { n: 1 };
    flatten(makeFishingHud(flipped), ops, seq, [200, 150]);
    const states = orderGroupedDrawOps(ops).filter(o => !o.groupAnchor).map(o => o.state);
    assert.deepEqual(states, [
      flipped ? 'background_flip' : 'background_default',
      'frame_wood',
      'bait_bottom',
      'bait_top',
      'fish',
      'completion_overlay',
    ], `fishing HUD (flipped=${flipped}) must draw completion_overlay above frame_wood`);
  }

  // Also exercise sortDrawOps's >= 256 bucketed fast path (where real station views live).
  const largeOps = [];
  const largeSeq = { n: 1 };
  for (let i = 0; i < 300; i++) {
    flatten([3000 + i, i % 20, Math.floor(i / 20), 0, 'floor', { i: 'f.dmi', s: 'floor', p: -4, l: 2 }], largeOps, largeSeq);
  }
  flatten(makeFishingHud(false), largeOps, largeSeq, [200, 150]);
  const hudStates = orderGroupedDrawOps(largeOps)
    .filter(o => o.plane === 40 && !o.groupAnchor)
    .map(o => o.state);
  assert.deepEqual(hudStates, [
    'background_default',
    'frame_wood',
    'bait_bottom',
    'bait_top',
    'fish',
    'completion_overlay',
  ], 'bucketed sortDrawOps (>=256 ops) must keep frame_wood behind hud_completion');

  // Relocated staticRows (sequence offset) must preserve stackSeq ordering across atoms.
  const atomA = [2010, 5, 5, 1, 'A', {
    i: 'a.dmi', s: 'a_base', p: 0, l: 3,
    u: [
      { i: 'a.dmi', s: 'a_under_abs', l: 3 },
      { i: 'a.dmi', s: 'a_under_flt', l: -1 },
    ],
    o: [{ i: 'a.dmi', s: 'a_over_flt', l: -1 }],
  }];
  const atomB = [2011, 5, 5, 1, 'B', {
    i: 'b.dmi', s: 'b_base', p: 0, l: 3,
    o: [{ i: 'b.dmi', s: 'b_over_flt', l: -1 }],
  }];
  const opsA = [], opsB = [];
  flatten(atomA, opsA, { n: 1 });
  flatten(atomB, opsB, { n: 1 });
  const relocated = new Map();
  for (const op of opsA) relocated.set(op, op.seq + 100);
  for (const op of opsB) relocated.set(op, op.seq + 200);
  const seqFn = (op) => relocated.get(op) ?? op.seq;
  const combined = [...opsB, ...opsA];
  sortDrawOps(combined, seqFn);
  assert.deepEqual(combined.map(o => o.state), [
    'a_under_abs',
    'a_under_flt',
    'a_base',
    'a_over_flt',
    'b_base',
    'b_over_flt',
  ], 'relocated same-layer atoms must keep float underlays/overlays attached to their owning stack');

  // Monotonic-stack >=256 bucket fast path: floating underlays/overlays attached to their
  // owning atom must sort locally by (sub, seq) without falling back to full O(K log K) sort,
  // and orderGroupedDrawOps must keep group anchors in original encounter order.
  const bigScene = [];
  const bigSeq = { n: 1 };
  for (let i = 0; i < 320; i++) {
    const grouped = i % 25 === 0;
    flatten([4000 + i, i % 20, Math.floor(i / 20), 1, `obj${i}`, {
      i: 'o.dmi', s: `base_${i}`, p: -1, l: 3,
      f: grouped ? 32 : 0,
      u: i % 3 === 0 ? [{ i: 'o.dmi', s: `under_${i}`, l: -1 }] : undefined,
      o: [{ i: 'o.dmi', s: `over_${i}`, l: -1 }],
    }], bigScene, bigSeq);
  }
  const orderedBig = orderGroupedDrawOps(bigScene);
  for (let i = 0; i < 320; i++) {
    const bIdx = orderedBig.findIndex(o => o.state === `base_${i}`);
    const oIdx = orderedBig.findIndex(o => o.state === `over_${i}`);
    assert.ok(bIdx >= 0 && oIdx === bIdx + 1, `over_${i} must immediately follow base_${i}`);
    if (i % 3 === 0) {
      const uIdx = orderedBig.findIndex(o => o.state === `under_${i}`);
      assert.equal(uIdx, bIdx - 1, `under_${i} must immediately precede base_${i}`);
    }
    if (i > 0) {
      const prevBase = orderedBig.findIndex(o => o.state === `base_${i - 1}`);
      assert.ok(prevBase < bIdx, `atom ${i - 1} must precede atom ${i} across grouped/ungrouped mix`);
    }
  }
  // Regression #268: nested float-layer overlays inside closely spaced fractional float layers
  // (e.g. uniform accessory at FLOAT_LAYER (-1) nested under a below-suit tie at -LOW_NECK_LAYER
  // (-14.2) alongside a suit at -SUIT_LAYER (-14.0), and -UNDER_SUIT_LAYER (-14.1)) MUST stay
  // strictly beneath -SUIT_LAYER instead of overflowing the old +-0.25 scalar band.
  {
    const human = [5001, 10, 10, 2, 'Crew', {
      i: 'human.dmi', s: 'body', p: -4, l: 4,
      o: [
        { i: 'suit.dmi', s: 'labcoat', l: -14.0 },
        {
          i: 'neck.dmi', s: 'tie_low', l: -14.2,
          o: [{ i: 'acc.dmi', s: 'waistcoat_on_tie', l: -1 }],
        },
        { i: 'under.dmi', s: 'undersuit_14_1', l: -14.1 },
        {
          i: 'under.dmi', s: 'jumpsuit', l: -26.0,
          o: [{ i: 'acc.dmi', s: 'waistcoat_on_uniform', l: -1 }],
        },
        {
          i: 'under.dmi', s: 'bra_26_02', l: -26.02,
          o: [{ i: 'under.dmi', s: 'bra_trim', l: -1 }],
        },
        { i: 'under.dmi', s: 'undershirt_26_01', l: -26.01 },
      ],
    }];
    const ops = [];
    flatten(human, ops, { n: 1 });
    const ordered = orderGroupedDrawOps(ops);
    assert.deepEqual(
      ordered.map(o => o.state),
      [
        'body',
        'bra_26_02',
        'bra_trim',
        'undershirt_26_01',
        'jumpsuit',
        'waistcoat_on_uniform',
        'tie_low',
        'waistcoat_on_tie',
        'undersuit_14_1',
        'labcoat',
      ],
      '#268: nested FLOAT_LAYER overlays under -LOW_NECK_LAYER (-14.2) must stay below -UNDER_SUIT_LAYER (-14.1) and -SUIT_LAYER (-14.0)',
    );
  }

  // Regression #268 with KEEP_TOGETHER + BLEND_INSET_OVERLAY blood on the tie AND KEEP_APART underlay/overlay.
  {
    const humanGrouped = [5002, 10, 10, 2, 'BloodyCrew', {
      i: 'human.dmi', s: 'body', p: -4, l: 4,
      o: [
        { i: 'suit.dmi', s: 'suit', l: -14.0 },
        {
          l: -14.2, f: 32, // KEEP_TOGETHER wrapper from build_worn_icon()
          u: [{ i: 'fx.dmi', s: 'tie_under_apart', l: -1, f: 64 }],
          o: [
            {
              i: 'neck.dmi', s: 'tie_low', l: -14.2,
              o: [{ i: 'acc.dmi', s: 'pocket_protector', l: -1 }],
            },
            { i: 'blood.dmi', s: 'blood_tie', l: -1, b: 5 },
          ],
        },
      ],
    }];
    const ops = [];
    flatten(humanGrouped, ops, { n: 1 });
    const ordered = orderGroupedDrawOps(ops).filter(o => !o.groupAnchor);
    assert.deepEqual(
      ordered.map(o => o.state),
      ['body', 'tie_under_apart', 'tie_low', 'pocket_protector', 'blood_tie', 'suit'],
      '#268: KEEP_TOGETHER tie group with nested accessory & blood must draw strictly below suit',
    );
  }

  // Regression #299 (post299.png): stepped human adjacent to vertically stacked tables creates
  // a 3-cycle pizzabox(3.0) -> stepped_human(4.0) -> table_lower(2.8) -> pizzabox(3.0).
  // Local Kahn cycle breaking inside the Tarjan SCC emits lowest layer (table_lower, L=2.8)
  // first so pizzabox draws on top of both tables and behind the stepped human.
  {
    const tableUpper = [6001, 10, 11, 1, 'TableUpper', { i: 't.dmi', s: 'table_upper', p: -4, l: 2.8 }];
    const pizzabox = [6002, 10, 11, 1, 'Pizzabox', { i: 'i.dmi', s: 'pizzabox', p: -4, l: 3.0, y: -14 }];
    const tableLower = [6003, 10, 10, 1, 'TableLower', { i: 't.dmi', s: 'table_lower', p: -4, l: 2.8 }];
    const steppedHuman = [6004, 11, 11, 2, 'SteppedHuman', {
      i: 'h.dmi', s: 'stepped_human', p: -4, l: 4.0, f: 32, x: -6, y: -15, step: [-6, -15],
    }];
    const ops = [];
    const seq = { n: 1 };
    for (const row of [steppedHuman, pizzabox, tableLower, tableUpper]) {
      flatten(row, ops, seq, undefined, undefined, false, true);
    }
    const ordered = orderGroupedDrawOps(ops).filter(o => !o.groupAnchor).map(o => o.state);
    assert.deepEqual(
      ordered,
      ['table_upper', 'table_lower', 'pizzabox', 'stepped_human'],
      '#299: pizzabox on table seam must draw above both tables and behind stepped human',
    );
  }

  // Regression #299 (scene-animation): under SIDE_MAP, finite drop animation (do_drop_animation
  // x:32->0, y:0->-14, l=1) must reject in-place binding so layout()+resolveSideMapOverlaps re-runs,
  // while infinite ghost hover (l=0 / l=-1, y:0->2) stays on the fast in-place binding.
  {
    const flattenAt = (row, time) => {
      const ops = [], hits = [], texts = [];
      flattenState.animTime = time;
      flattenState.maptext = texts;
      try { flatten(row, ops, { n: 1 }, undefined, hits, false, true); }
      finally { flattenState.animTime = null; flattenState.maptext = null; }
      return { ops, hits, texts };
    };
    const dropRow = [6010, 10, 11, 1, 'PizzaboxDrop', {
      i: 'i.dmi', s: 'pizzabox', p: -4, l: 3.0, x: 0, y: -14,
      an: [{ s: 0, l: 1, st: [{ t: 2, e: 0, v: [['x', 32, 0], ['y', 0, -14]] }] }],
    }];
    const dropSnap = flattenAt(dropRow, 0);
    assert.equal(
      bindAnimation(dropRow, appearanceEnd(dropRow[5]), 0, 1, undefined, dropSnap.ops, dropSnap.hits, dropSnap.texts, true),
      undefined,
      '#299: do_drop_animation (x:32->0, y:0->-14, l=1) must reject in-place binding under SIDE_MAP',
    );

    const ghostHover = [6011, 10, 11, 2, 'Ghost', {
      i: 'g.dmi', s: 'ghost', p: -4, l: 4.0, y: 0,
      an: [{
        s: 0, l: 0,
        st: [
          { t: 10, e: 0, v: [['y', 0, 2]] },
          { t: 10, e: 0, v: [['y', 2, 0]] },
        ],
      }],
    }];
    const hoverSnap = flattenAt(ghostHover, 0);
    const hoverBind = bindAnimation(ghostHover, appearanceEnd(ghostHover[5]), 0, 1, undefined, hoverSnap.ops, hoverSnap.hits, hoverSnap.texts, true);
    assert.ok(hoverBind, '#299: infinite small positive ghost hover (l=0, y:0->2) must keep fast in-place binding under SIDE_MAP');
  }
}

console.log('PASS background layer & SIDE_MAP ordering');
