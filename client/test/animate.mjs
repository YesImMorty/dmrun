import assert from 'node:assert/strict';
import { appearanceEnd, endTime, sample, sampleFilter } from '../dist/animate.js';
import { bindAnimation } from '../dist/scene-animation.js';
import { flatten, flattenState } from '../dist/sprites.js';

const step = (t, key, from, to, f = 0) => ({ t, e: 0, f, v: [[key, from, to]] });
const base = { mode: 'base', s: 5, l: 2, st: [step(20, 'x', 0, 40), step(10, 'x', 40, 0)] };
const parallel = { mode: 'parallel', s: 8, l: 1, st: [step(10, 'x', 0, 25), step(10, 'x', 25, 0)] };
assert.equal(sample([base, parallel], 4).x, 0);
assert.equal(sample([base, parallel], 15).x, 37.5);
assert.equal(sample([base, parallel], 40).x, 10);
assert.equal(sample([base, parallel], 80).x, 0);

const replacement = { mode: 'replace', s: 17, l: 1, st: [step(8, 'x', 0, -16)] };
const replaced = [base, parallel, replacement];
assert.equal(sample(replaced, 17).x, 46.5);
assert.equal(sample(replaced, 21).x, 15.25);
assert.equal(sample(replaced, 25).x, -16);
assert.equal(endTime(replaced), 25);

const slice = { start: 20, phase: 9, duration: 8, loops: 2 };
assert.equal(sample([base], 20, slice).x, 8);
assert.equal(sample([base], 24, slice).x, 16);
assert.equal(sample([base], 28, slice).x, 8);
assert.equal(sample([base], 36, slice).x, 24);
assert.equal(endTime([base], slice), 36);

const identity = [1, 0, 0, 0, 1, 0];
const halfTurn = [-1, 0, 12, 0, -1, 0];
const rotation = { mode: 'base', s: 0, l: 1, st: [step(10, 'tr', identity, halfTurn)] };
const matrix = sample([rotation], 5).tr;
assert.ok(Math.abs(Math.hypot(matrix[0], matrix[3]) - 1) < 1e-9);
assert.equal(matrix[2], 6);
assert.deepEqual(sample([{ ...rotation, st: [step(10, 'tr', identity, halfTurn, 2)] }], 5).tr, [0, 0, 6, 0, 0, 0]);

// DMRun server tracks (without `mode`) must also use polar rotation interpolation
// unless ANIMATION_LINEAR_TRANSFORM (flag 2) is explicitly set.
const serverRotation = { s: 0, l: -1, st: [{ t: 10, e: 0, v: [['tr', identity, halfTurn]] }] };
const serverMatrix = sample([serverRotation], 5).tr;
assert.ok(Math.abs(Math.hypot(serverMatrix[0], serverMatrix[3]) - 1) < 1e-9);
assert.equal(serverMatrix[2], 6);
assert.deepEqual(sample([{ s: 0, l: 1, st: [step(10, 'tr', identity, halfTurn, 2)] }], 5).tr, [0, 0, 6, 0, 0, 0]);

// Match the two-part tool-storage nudge on an older server still emitting l=0.
const nudge = { s: 0, l: 0, st: [step(1.5, 'x', 0, 4), step(2, 'x', 4, 0)] };
assert.equal(sample([nudge], 1.5).x, 4);
assert.equal(endTime([nudge]), 3.5);
for (const t of [3.5, 3.75, 7, 35]) assert.equal(sample([nudge], t), null);
assert.equal(endTime([{ ...nudge, l: 2 }]), 7);
assert.equal(sample([{ ...nudge, l: 2 }], 5).x, 4);
assert.equal(endTime([{ ...nudge, l: -1 }]), Infinity);
assert.equal(sample([{ ...nudge, l: -1 }], 8.5).x, 4);

console.log('PASS native animation timeline, parallel offsets, replacements and slices');

const balloon = {
  y: 38, a: 0, mt: '无法挣脱',
  an: [
    { s: 10, l: 1, st: [step(20, 'y', 0, 38)] },
    { s: 10, l: 1, st: [step(2, 'a', 0, 255), step(3, 'a', 255, 255), step(15, 'a', 255, 0)] },
  ],
};
function balloonAt(time) {
  const maptext = [];
  flattenState.maptext = maptext;
  flattenState.animTime = time;
  try {
    flatten([17, 2, 2, 2, '', balloon], [], { n: 0 });
    return [maptext[0].py, maptext[0].alpha];
  } finally {
    flattenState.maptext = flattenState.animTime = null;
  }
}
assert.equal(endTime(balloon.an), 30);
assert.deepEqual(balloonAt(10), [0, 0]);
assert.deepEqual(balloonAt(11), [1.9000000000000001, 0.5]);
assert.deepEqual(balloonAt(15), [9.5, 1]);
assert.deepEqual(balloonAt(20), [19, 2 / 3]);
assert.deepEqual(balloonAt(30), [38, 0]);

// Compare inherited colors, transforms, alpha, maptext and hit slots against a
// fresh flatten at the same time, including the terminal sample of a finite track.
const animatedRow = [11,1,1,2,'test',{m:2,p:3,filters:[{type:'color',color:'#abcdef'}],f:32,
  an:[rotation],o:[{i:'lamp.dmi',mt:'lamp',an:[{s:0,l:1,st:[{t:10,e:0,v:[
    ['a',0,220], ['c','#ff0000','#00ff00'], ['x',4,12], ['z',0,2],
  ]}]}]}]}];
function snapshot(time) {
  const ops = [], hits = [], texts = [];
  flattenState.maptext = texts;
  flattenState.animTime = time;
  try { flatten(animatedRow,ops,{n:11},undefined,hits); }
  finally { flattenState.maptext = flattenState.animTime = null; }
  return {ops,hits,texts};
}
const initial = snapshot(0);
const binding = bindAnimation(animatedRow, appearanceEnd(animatedRow[5]), 0, 11, undefined,
  initial.ops, initial.hits, initial.texts);
for (const time of [1, 4, 9, 10, 15]) {
  const dirty = new Set();
  binding.update(time, dirty);
  assert.deepEqual(initial, snapshot(time));
  if (time < 10) assert.deepEqual([...dirty],[3]);
}

// A projectile can cross its tile boundary between two parallel animations.
// The authoritative -16 offset belongs to the new tile, one tile to the east.
{
  const app = { x: -16, an: [
    { s: 20, l: 1, parallel: true, st: [{ t: .25, e: 0, v: [['x', 0, 8]] }] },
    { s: 20, l: 1, parallel: true, st: [{ t: .25, e: 0, v: [['x', -24, -16]] }] },
  ] };
  for (const [time, expected] of [[20, 0], [20.0625, 4], [20.125, 8], [20.1875, 12], [20.25, 16]]) {
    const animated = sample(app.an, time, undefined, app);
    assert.equal(32 + (animated?.x ?? app.x), expected);
  }
}

// Chained ANIMATION_PARALLEL | ANIMATION_CONTINUE segments across 3 turfs span
// the entire 0.5 ds tick at constant velocity without freezing mid-tick or
// hiding early on a trailing time=0 alpha=0 impact step.
{
  const app = { x: 0, a: 0, an: [
    { s: 20, l: 1, parallel: true, st: [{ t: .125, e: 0, v: [['x', -32, -16]] }] },
    { s: 20.125, l: 1, parallel: true, st: [{ t: .25, e: 0, v: [['x', -48, -16]] }] },
    { s: 20.375, l: 1, parallel: true, st: [
      { t: .125, e: 0, v: [['x', -16, 0]] },
      { t: 0, e: 0, v: [['a', 255, 0]] },
    ] },
  ] };
  for (const [time, expected] of [[20, 32], [20.0625, 40], [20.125, 48], [20.25, 64], [20.375, 80], [20.4375, 88]]) {
    const animated = sample(app.an, time, undefined, app);
    assert.equal(96 + animated.x, expected);
    assert.equal(animated.a, 255);
  }
  assert.equal(sample(app.an, 20.5, undefined, app), null);
}

// Filterless KEEP_TOGETHER atoms with transform/rotation animations must still
// open a composite group so offset overlays (e.g. donuts inside a spinning donut
// box) transform as one unit around the parent icon rather than spinning separately.
{
  const donutRotation = { mode: 'base', s: 0, l: 1, st: [step(10, 'tr', identity, [-1, 0, 0, 0, -1, 0])] };
  const donutBoxRow = [42, 3, 4, 2, 'donut box', {
    i: 'food.dmi', s: 'donutbox', f: 32, an: [donutRotation],
    o: [{ i: 'food.dmi', s: 'donut', w: 5 }, { i: 'food.dmi', s: 'donut', w: 10 }],
  }];
  const snap = (time) => {
    const ops = [], hits = [], texts = [];
    flattenState.maptext = texts;
    flattenState.animTime = time;
    try { flatten(donutBoxRow, ops, { n: 1 }, undefined, hits); }
    finally { flattenState.maptext = flattenState.animTime = null; }
    return { ops, hits, texts };
  };
  const baseSnap = snap(0);
  const anchor = baseSnap.ops.find(op => op.groupAnchor);
  assert.ok(anchor, 'expected groupAnchor for KEEP_TOGETHER rotating donut box');
  assert.equal(anchor.filters, undefined);
  assert.deepEqual(anchor.transform, identity);
  const members = baseSnap.ops.filter(op => !op.groupAnchor);
  assert.equal(members.length, 3);
  assert.ok(members.every(op => op.group === anchor.group && op.transform === undefined));

  const donutBind = bindAnimation(donutBoxRow, appearanceEnd(donutBoxRow[5]), 0, 1, undefined,
    baseSnap.ops, baseSnap.hits, baseSnap.texts);
  for (const time of [0, 2.5, 5, 10]) {
    donutBind.update(time, new Set());
    assert.deepEqual(baseSnap, snap(time));
  }
  console.log('PASS KEEP_TOGETHER filterless composite rotation');
}

// Under SIDE_MAP, animating pixel_y (`y`) changes physical sideY / sideRow depth
// sorting, so bindAnimation must fall back to structural re-layout (undefined)
// while keeping the fast binding for visual-only offsets (`x`, `w`, `z`) and for
// TOPDOWN_MAP (`sideMap = false`).
{
  const flattenRow = (row, time, sideMap, pos) => {
    const ops = [], hits = [], texts = [];
    flattenState.maptext = texts;
    flattenState.animTime = time;
    try { flatten(row, ops, { n: 1 }, pos, hits, false, sideMap); }
    finally { flattenState.maptext = flattenState.animTime = null; }
    return { ops, hits, texts };
  };

  const yRow = [70, 5, 5, 2, 'mob', {
    i: 'mob.dmi', s: 'stand', y: 0,
    an: [{ s: 0, l: 1, st: [step(10, 'y', -24, 0)] }],
  }];
  const sideYSnap = flattenRow(yRow, 0, true);
  assert.equal(
    bindAnimation(yRow, appearanceEnd(yRow[5]), 0, 1, undefined,
      sideYSnap.ops, sideYSnap.hits, sideYSnap.texts, true),
    undefined,
    'SIDE_MAP root pixel_y animation must trigger structural re-layout',
  );

  // TOPDOWN_MAP (sideMap = false) still uses the fast binding for pixel_y.
  const topDownYSnap = flattenRow(yRow, 0, false);
  const topDownYBind = bindAnimation(yRow, appearanceEnd(yRow[5]), 0, 1, undefined,
    topDownYSnap.ops, topDownYSnap.hits, topDownYSnap.texts, false);
  assert.ok(topDownYBind, 'TOPDOWN_MAP root pixel_y animation must keep fast binding');
  topDownYBind.update(5, new Set());
  assert.equal(topDownYSnap.ops[0].py, -12);
  topDownYBind.update(10, new Set());
  assert.equal(topDownYSnap.ops[0].py, 0);

  // SIDE_MAP visual-only offsets (`x`, `w`, `z`) keep the fast binding.
  for (const key of ['z', 'w', 'x']) {
    const row = [71, 5, 5, 2, 'mob', {
      i: 'mob.dmi', s: 'stand',
      an: [{ s: 0, l: 1, st: [step(10, key, -16, 16)] }],
    }];
    const snap = flattenRow(row, 0, true);
    const baseSideRow = snap.ops[0].sideRow;
    const bind = bindAnimation(row, appearanceEnd(row[5]), 0, 1, undefined,
      snap.ops, snap.hits, snap.texts, true);
    assert.ok(bind, `SIDE_MAP ${key} animation must keep fast binding`);
    const dirty = new Set();
    bind.update(5, dirty);
    assert.equal(snap.ops[0].sideRow, baseSideRow);
    assert.equal(key === 'z' ? snap.ops[0].py : snap.ops[0].px, 0);
    assert.ok(dirty.has(0));
  }

  // Non-KEEP_TOGETHER child animating `y` on SIDE_MAP also affects child sideRow;
  // KEEP_TOGETHER locks child sideY so it stays on the fast path.
  const childYTrack = [{ s: 0, l: 1, st: [step(10, 'y', -24, 0)] }];
  const unlockedChildRow = [72, 5, 5, 2, 'mob', {
    i: 'mob.dmi', s: 'stand', o: [{ i: 'mob.dmi', s: 'hat', an: childYTrack }],
  }];
  const unlockedSnap = flattenRow(unlockedChildRow, 0, true);
  assert.equal(
    bindAnimation(unlockedChildRow, appearanceEnd(unlockedChildRow[5]), 0, 1, undefined,
      unlockedSnap.ops, unlockedSnap.hits, unlockedSnap.texts, true),
    undefined,
  );
  const lockedChildRow = [73, 5, 5, 2, 'mob', {
    i: 'mob.dmi', s: 'stand', f: 32, o: [{ i: 'mob.dmi', s: 'hat', an: childYTrack }],
  }];
  const lockedSnap = flattenRow(lockedChildRow, 0, true);
  assert.ok(
    bindAnimation(lockedChildRow, appearanceEnd(lockedChildRow[5]), 0, 1, undefined,
      lockedSnap.ops, lockedSnap.hits, lockedSnap.texts, true),
  );

  // Screen/HUD atoms (`pos` set) have no sideRow even when `sideMap` is true.
  const hudSnap = flattenRow(yRow, 0, true, [10, 20]);
  assert.ok(
    bindAnimation(yRow, appearanceEnd(yRow[5]), 0, 1, [10, 20],
      hudSnap.ops, hudSnap.hits, hudSnap.texts, true),
  );

  console.log('PASS SIDE_MAP pixel_y structural fallback vs visual-only fast bindings');
}

// Healthdoll wound outline filter animation (`animate(filter, alpha=200, time=15, loop=-1); animate(alpha=0, time=15)`):
// must keep appearanceEnd = Infinity, sample alpha into `#rrggbbAA` color on outline filters,
// and update `op.filters` in-place via fast `bindAnimation` without structural rebuilds.
{
  const woundFilter = {
    type: 'outline',
    size: 1.2,
    color: '#ff003300',
    alpha: 0,
    an: [{
      s: 0,
      l: -1,
      st: [
        step(15, 'a', 0, 200),
        step(15, 'a', 200, 0),
      ],
    }],
  };
  const healthdollLimbRow = [90, 1, 1, 1, 'chest', {
    i: 'hud.dmi',
    s: 'chest',
    p: 40,
    filters: [woundFilter],
  }];
  assert.equal(appearanceEnd(healthdollLimbRow[5]), Infinity);
  assert.equal(sampleFilter(woundFilter, 0).color, '#ff003300');
  assert.equal(sampleFilter(woundFilter, 7.5).color, '#ff003364');
  assert.equal(sampleFilter(woundFilter, 15).color, '#ff0033c8');
  assert.equal(sampleFilter(woundFilter, 22.5).color, '#ff003364');
  assert.equal(sampleFilter(woundFilter, 30).color, '#ff003300');

  const flattenHud = (time) => {
    const ops = [], hits = [], texts = [];
    flattenState.maptext = texts;
    flattenState.animTime = time;
    try { flatten(healthdollLimbRow, ops, { n: 1 }, [16, 16], hits, false, true); }
    finally { flattenState.maptext = flattenState.animTime = null; }
    return { ops, hits, texts };
  };
  const snap0 = flattenHud(0);
  const binding = bindAnimation(
    healthdollLimbRow,
    appearanceEnd(healthdollLimbRow[5]),
    0,
    1,
    [16, 16],
    snap0.ops,
    snap0.hits,
    snap0.texts,
    true,
  );
  assert.ok(binding, 'HUD healthdoll wound_outline filter animation must use fast in-place binding');
  for (const [time, expectedColor] of [[0, '#ff003300'], [7.5, '#ff003364'], [15, '#ff0033c8'], [22.5, '#ff003364'], [30, '#ff003300']]) {
    const dirty = new Set();
    binding.update(time, dirty);
    assert.equal(snap0.ops[0].filters?.[0]?.color, expectedColor, `t=${time}`);
    if (time > 0) assert.ok(dirty.has(40), `plane 40 should be dirtied at t=${time}`);
  }
  console.log('PASS healthdoll wound_outline filter animation');
}

// Slow sub-pixel bobbing (e.g. observer ghost pixel_z 0 -> 2 over 10 ds) keeps
// exact float coordinates on DrawOp while suppressing no-op plane dirty marks
// when rasterScale renders onto an integer pixel grid.
{
  const bobRow = [99, 5, 5, 2, 'ghost', {
    i: 'mob.dmi', s: 'ghost', p: 5,
    an: [{ s: 0, l: -1, st: [step(10, 'z', 0, 2), step(10, 'z', 2, 0)] }],
    o: [{ i: 'mob.dmi', s: 'ghost_e', p: -46 }],
  }];
  const ops = [], hits = [], texts = [];
  flattenState.animTime = 0;
  try { flatten(bobRow, ops, { n: 1 }, undefined, hits); }
  finally { flattenState.animTime = null; }
  const binding = bindAnimation(bobRow, Infinity, 0, 1, undefined, ops, hits, texts, false);
  assert.ok(binding);
  const scale1x = [1, 1];
  const d1 = new Set();
  binding.update(0.5, d1, scale1x); // dy = 0.1 -> rounds to 0, same as 0
  assert.equal(d1.size, 0, 'sub-pixel delta within same integer pixel must not dirty emissive/ghost planes');
  assert.ok(Math.abs(ops[0].py - 0.1) < 1e-6, 'exact float py is still updated on DrawOp');
  const d2 = new Set();
  binding.update(3.0, d2, scale1x); // dy = 0.6 -> rounds to 1
  assert.ok(d2.has(5) && d2.has(-46), 'crossing an integer pixel boundary marks both planes dirty');
  console.log('PASS sub-pixel no-op animation dirty suppression');
}
