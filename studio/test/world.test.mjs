// Exercise exactly the editor's TypeScript without a DOM, player data or an external server.
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

const require = createRequire(new URL('../../client/package.json', import.meta.url));
const { buildSync } = require('esbuild');
const { outputFiles } = buildSync({
  stdin: {
    contents:
      'export * from "./changes"; export * from "./display"; export * from "./icon-index"; export * from "./blocks"; export * from "./checks"; export * from "./model"; export * from "./draft"; export * from "./play"; export { Viewport, toolHint } from "./viewport";',
    resolveDir: fileURLToPath(new URL('../src/world/', import.meta.url)),
    loader: 'ts',
  },
  bundle: true,
  write: false,
  format: 'esm',
  target: 'es2022',
});
const moduleText = outputFiles[0].text + '\n//# sourceURL=world-model.js';
const {
  baseline,
  changes,
  appearance,
  display,
  service,
  fixture,
  walkable,
  frameRect,
  parseIcons,
  tileAppearance,
  capture,
  copyTile,
  rotateBlock,
  rotateObject,
  paste,
  fits,
  blocksFor,
  remember,
  checkPlan,
  draft,
  restore,
  Plan,
  station,
  Playtest,
  Viewport,
  toolHint,
  validPath,
  stroke,
  pos,
  index,
  near,
  startPoint,
} = await import('data:text/javascript;base64,' + Buffer.from(moduleText).toString('base64'));

const brush = (path, dir = 2) => ({ layer: path.split('/')[1], path, tool: 'paint', dir });
const erase = (layer = 'obj') => ({ layer, tool: 'erase', path: '', dir: 2 });
const prefab = (path, vars = []) => ({ path, kind: path.split('/')[1], vars });
const floor = prefab('/turf/open/floor');
const room = prefab('/area/room');
const source = {
  width: 3,
  height: 2,
  x: 5,
  y: 10,
  z: 4,
  path: 'maps/示例.dmm',
  sha256: 'a'.repeat(64),
  keys: ['a', 'b', null, null, 'b', 'a'],
  dictionary: {
    a: [floor, room],
    b: [
      prefab('/mob/visitor'),
      prefab('/obj/lamp', [{ key: 'name', value: '"Work light"' }]),
      floor,
      prefab('/area/lobby'),
    ],
  },
};
const original = () => new Plan(3, 2, source);
const restoreHere = (raw) =>
  restore(raw, async (crop) => {
    const { keys, dictionary, sha256, ...expected } = source;
    assert.deepEqual(crop, expected);
    return source;
  });

test('offline DMM export keeps missing object directions inherited in legacy drafts', async () => {
  const { outputFiles } = buildSync({
    stdin: {
      contents: 'export { standaloneMap } from "./project";',
      resolveDir: fileURLToPath(new URL('../src/world/', import.meta.url)),
      loader: 'ts',
    },
    bundle: true,
    write: false,
    format: 'esm',
    target: 'es2022',
    banner: { js: 'const document = { currentScript: { services: {} } };' },
  });
  const { standaloneMap } = await import('data:text/javascript;base64,' + Buffer.from(outputFiles[0].text).toString('base64'));
  const plan = new Plan(1, 1);
  const legacy = JSON.parse(draft(plan));
  legacy.edits[0].objects = [{ path: '/obj/lamp' }, { path: '/obj/chair', dir: 2 }];
  const restored = await restoreHere(JSON.stringify(legacy));
  assert.match(standaloneMap(restored), /\(\/obj\/lamp,\/obj\/chair\{dir = 2\},/);
  assert.throws(() => standaloneMap(original()), /requires_studio/);
});

test('coordinates start at one, strokes include endpoints and never wrap a row', () => {
  for (let i = 0; i < 16384; i++) assert.equal(index(pos(i, 128), 128), i);
  assert.deepEqual(stroke({ x: 3, y: 1 }, { x: 1, y: 3 }, 3), [2, 4, 6]);
  assert.deepEqual(stroke({ x: 3, y: 2 }, { x: 1, y: 1 }, 3, true), [0, 1, 2, 3, 4, 5]);
  assert.deepEqual(stroke({ x: 1, y: 2 }, { x: 1, y: 2 }, 3), [3]);
  assert.deepEqual(near('m', 255, 255, 3, 255, 255), {
    path: 'm',
    x: 221,
    y: 233,
    z: 3,
    width: 35,
    height: 23,
  });
  const p = new Plan(3, 2);
  p.paint([0, 1, 4, 5], brush('/turf/wall'));
  assert.deepEqual(p.fill({ x: 3, y: 1 }, 'turf'), [2]);
  for (const n of [0, -1, 1.25, NaN, 129]) assert.throws(() => new Plan(2, n), /invalid_size/);
  assert.equal(new Plan(23, 15).sample, false);
  assert.equal(station().sample, true);
});

test('fill stops at variables and inherited directions on the active layer only', async () => {
  const origin = { x: 1, y: 1 };
  const lamp = prefab('/obj/lamp');
  for (const [slot, field, value] of [
    [0, 'dir', '2'],
    [0, 'name', '"Desk lamp"'],
    [1, 'color', '"#eeffff"'],
    [1, 'dir', '4'],
    [2, 'name', '"One room"'],
  ]) {
    const a = [lamp, floor, room], b = structuredClone(a);
    b[slot].vars.push({ key: field, value });
    const { path, kind } = a[slot];
    const src = {
      ...source, width: 4, height: 1, keys: ['a', 'c', 'b', 'a'],
      dictionary: { a, b, c: structuredClone(a) },
    };
    const p = new Plan(4, 1, src);
    assert.deepEqual(p.fill(origin, kind), [0, 1], kind + '.' + field);
    assert.deepEqual(p.fill(origin, kind === 'obj' ? 'turf' : 'obj'), [0, 1, 2, 3]);
    assert.deepEqual(p.fill(origin, 'tile'), [0], 'whole-tile stamps still use the original dictionary key');
    p.paint(p.fill(origin, kind), brush(kind === 'obj' ? path : path + '/other', 1));
    assert.deepEqual(p.export().edits.map(e => e.x), [5, 6]);
    assert.deepEqual(p.tiles.slice(2), [{ key: 'b' }, { key: 'a' }]);
    const copy = await restore(draft(p), async () => src);
    assert.deepEqual(copy.fill(origin, kind), [0, 1]);
    p.history();
    assert.deepEqual(p.export().edits, []);
    assert.deepEqual(p.fill(origin, kind), [0, 1]);
    p.history(true);
    assert.deepEqual(p.export(), copy.export());
  }
});

test('fill honors explicit direction overrides and distinct missing layers', () => {
  const east = prefab('/obj/lamp', [{ key: 'dir', value: '4' }]);
  const lamp = prefab('/obj/lamp');
  const p = new Plan(2, 1, {
    ...source, width: 2, height: 1, keys: ['a', 'b'],
    dictionary: { a: [lamp, prefab('/turf'), room], b: [east, room] },
  });
  const at = { x: 1, y: 1 };
  assert.deepEqual(p.fill(at, 'turf'), [0], 'an absent layer is not a /turf prefab');
  assert.deepEqual(p.fill(at, 'obj'), [0]);
  p.paint([0], brush('/obj/lamp', 4));
  assert.deepEqual(p.fill(at, 'obj'), [0, 1]);
  p.paint([1], brush('/obj/lamp', 2));
  assert.deepEqual(p.fill(at, 'obj'), [0]);
});

test('whole-tile fill and stamp ignore layer edit order across draft restoration', async () => {
  const src = { ...source, height: 1, keys: ['a', 'a', 'b'] };
  const plan = new Plan(3, 1, src);
  const layers = ['/turf/wall', '/obj/lamp', '/area/kitchen'];
  for (const path of layers) plan.paint([0], brush(path));
  for (const path of [...layers].reverse()) plan.paint([1], brush(path));
  const restored = await restore(draft(plan), async () => src);
  for (const p of [plan, restored]) {
    const at = { x: 1, y: 1 };
    const stamp = i => ({ ...brush('/turf'), tool: 'stamp', stamp: copyTile(p.tiles[i]) });
    const rev = p.revision;
    const targets = p.fill(at, 'tile');
    assert.deepEqual(targets, [0, 1]);
    assert.deepEqual(p.paint([1], stamp(0)), []);
    assert.equal(p.revision, rev);
    assert.deepEqual(p.export().edits[0].repeat, [[6, 10, 4]]);
    assert.deepEqual(p.paint(targets, stamp(2)), [0, 1]);
    assert.deepEqual(p.export().edits, [{ x: 5, y: 10, z: 4, key: 'b', repeat: [[6, 10, 4]] }]);
    p.history();
    assert.deepEqual(p.fill(at, 'tile'), targets);
  }
});

test('sample fill matches the entire stack while a turf brush preserves other layers and holes', async () => {
  const p = original();
  const at = { x: 1, y: 1 };
  assert.deepEqual(p.fill(at, 'tile'), [0]);
  assert.deepEqual(p.fill(at, 'turf'), [0, 1, 4, 5]);
  p.paint(p.tiles.keys(), brush('/turf/plate'));
  assert.equal(p.tiles[2], null);
  assert.equal(p.original(p.tiles[1])[0].kind, 'mob');
  const lamp = p.object(p.tiles[1], p.objects(p.tiles[1])[0]);
  assert.equal(lamp.vars[0].value, '"Work light"');
  assert.deepEqual(p.export().edits[1].repeat, [[6, 11, 4]]);
  p.paint([1], brush('/obj/lamp', 4));
  assert.deepEqual(p.tiles[1].objects, [{ source_index: 1, dir: 4 }]);
  p.paint([0], { tool: 'stamp', stamp: p.tiles[1] });
  assert.equal(p.tiles[0].key, 'b');
  const restored = await restoreHere(draft(p));
  assert.deepEqual(restored.export(), p.export());
  assert.equal(restored.dirty, false);
  restored.paint([0], erase());
  assert.equal(restored.objects(restored.tiles[1]).length, 1);
  assert.equal(restored.original(restored.tiles[0])[0].kind, 'mob');
});

test('dirty state uses a monotonic revision across branches, saved versions and duplicate points', () => {
  const p = new Plan(2, 1);
  assert.deepEqual(p.paint([1, 1, 0], brush('/turf/plate')), [1, 0]);
  assert.equal(p.dirty, true);
  const first = p.revision;
  p.savedAt(first);
  assert.equal(p.dirty, false);
  assert.deepEqual(p.paint([0, 1], brush('/turf/plate')), []);
  assert.deepEqual(p.history(), [1, 0]);
  assert.equal(p.dirty, true);
  assert.deepEqual(p.history(true), [1, 0]);
  assert.equal(p.dirty, false);
  p.history();
  p.paint([0], brush('/turf/wall'));
  p.savedAt(first);
  assert.equal(p.dirty, true);
  assert.equal(p.canRedo, false);
  for (let i = 0; i < 125; i++) p.paint([1], brush(i % 2 ? '/turf/wall' : '/turf/floor'));
  let count = 0;
  while (p.canUndo) {
    p.history();
    count++;
  }
  assert.equal(count, 100);
  while (p.canRedo) {
    p.history(true);
    count--;
  }
  assert.equal(count, 0);
});

test('path grammar, hidden layers and whole-stroke stack validation match the DMM writer', () => {
  assert.equal(validPath('/obj/' + 'a'.repeat(128), 'obj'), true);
  assert.equal(validPath('/obj/' + 'a'.repeat(129), 'obj'), false);
  for (const path of ['/turf/b', '/obj/a/b{density=1}', '/obj/2', '/obj//foo', '/obj/a\n', '#include']) {
    assert.equal(validPath(path, 'obj'), false, path);
  }
  const p = new Plan(2, 1);
  for (let i = 0; i < 254; i++) p.paint([1], brush('/obj/lamp' + i));
  const before = draft(p);
  assert.throws(() => p.paint([0, 1], brush('/obj/chair')), /invalid_stack/);
  assert.equal(draft(p), before);
  const bare = new Plan(1, 1, {
    ...source,
    width: 1,
    height: 1,
    keys: ['a'],
    dictionary: { a: [prefab('/obj/mug')] },
  });
  assert.throws(() => bare.paint([0], erase()), /invalid_stack/);
  assert.equal(bare.dirty, false);
  bare.paint([0], brush('/turf/open'));
  bare.paint([0], erase());
  assert.equal(bare.tiles[0].turf, '/turf/open');
});

test('painting a root path adds an absent prefab rather than accepting a display fallback', async () => {
  const src = {
    ...source, width: 1, height: 1, keys: ['a'],
    dictionary: { a: [prefab('/obj/mug')] },
  };
  for (const [kind, label] of [['turf', 'terrain'], ['area', 'area']]) {
    const root = '/' + kind, p = new Plan(1, 1, src), first = baseline(p);
    assert.deepEqual(p.paint([0], erase(kind)), []);
    assert.deepEqual(p.paint([0], brush(root)), [0]);
    assert.deepEqual(p.paint([0], brush(root)), []);
    assert.deepEqual(changes(p, first).points[0].layers, [label]);
    assert.equal(p.export().edits[0][kind], root);
    p.history();
    assert.equal(p.dirty, false);
    p.history(true);
    const restored = await restore(draft(p), async () => src);
    restored.paint([0], brush(root + '/other'));
    restored.paint([0], brush(root));
    assert.deepEqual(restored.export(), p.export());
    restored.paint([0], erase('obj'));
    assert.deepEqual(restored.export().edits[0].objects, []);
    assert.equal(restored.export().edits[0][kind], root);
    assert.throws(() => restored.paint([0], erase(kind)), /invalid_stack/);
    p.paint([0], erase(kind));
    assert.deepEqual(p.export().edits, []);
  }
});

test('legacy and grouped drafts never accept ambiguous keys, holes, stale maps or missing coordinates', async () => {
  const p = original();
  p.paint([1], brush('/obj/lamp', 4));
  const v1 = JSON.parse(draft(p));
  assert.equal(v1.format, 'dmrun-world-v1');
  for (
    const edit of [
      (d) => d.region.sha256 = 'b'.repeat(64),
      (d) => d.region.path = '../elsewhere.dmm',
      (d) => d.region.path = 'C:\\elsewhere.dmm',
      (d) => d.region.z = 4097,
      (d) => d.edits[0].x = 7,
      (d) => d.edits[0].key = 'missing',
      (d) => d.edits[0].objects[0].source_index = 0,
      (d) => d.edits[0].objects.push({ source_index: 1 }),
      (d) => d.edits[0].objects[0].dir = 3,
      (d) => d.edits[0].turf = '/turf/{bad}',
      (d) => d.edits[0].objects = [{ path: '/obj/o', unknown: 1 }],
      (d) => d.edits.push(d.edits[0]),
      (d) => d.edits[0].repeat = [[6, 11, 4]],
    ]
  ) {
    const bad = structuredClone(v1);
    edit(bad);
    await assert.rejects(restoreHere(JSON.stringify(bad)), /invalid_draft/);
  }
  const data = JSON.parse(draft(new Plan(2, 2)));
  assert.equal(data.format, 'dmrun-world-v2');
  for (const repeat of [null, [], [[1, 1, 1]], [[1, 2]], [[1, 2, 1]], [[2, 2, 1], [2, 2, 1], [1, 2, 1]]]) {
    const bad = structuredClone(data);
    bad.edits[0].repeat = repeat;
    await assert.rejects(restoreHere(JSON.stringify(bad)), /invalid_draft/);
  }
  assert.equal((await restoreHere(JSON.stringify(v1))).object(p.tiles[1], p.tiles[1].objects[0]).dir, 4);
});

test('draft restore rejects duplicate JSON members before fetching a source', async () => {
  const p = original();
  p.paint([1, 4], brush('/obj/lamp', 4));
  const raw = draft(p);
  for (const bad of [
    raw.slice(0, -1) + ',"edits":[]}',
    raw.replace('"edits":', '"edi\\u0074s" : [],"edits":'),
    raw.replace('"path":', '"path":"other.dmm","path":'),
    raw.replace('"key":', '"key":"a","key":'),
    raw.replace('"dir":', '"dir":2, "d\\u0069r":'),
    raw.replace('"repeat":', '"repeat":[],"repeat":'),
  ]) {
    assert.notEqual(bad, raw);
    await assert.rejects(restore(bad, () => assert.fail('must reject before loading')), /invalid_draft/);
  }
  const data = JSON.parse(raw);
  data.region.path = 'maps/a{b} "c".dmm';
  const valid = JSON.stringify(data, null, 2).replace('"edits":', '"edi\\u0074s" :');
  const copy = await restore(valid, async crop => ({ ...source, ...crop }));
  assert.deepEqual(copy.export().edits, p.export().edits);
  assert.equal(draft(p), raw);
});

test('128 by 128 dense fill is re-openable, bounded and independent on later changes', async () => {
  const p = new Plan(128, 128);
  const objects = Array.from(
    { length: 26 },
    (_, n) => ({ path: n % 2 ? '/obj/lamp' : '/obj/chair', dir: 2 }),
  );
  p.edit(p.tiles.keys(), (tile) => ({ ...tile, objects }));
  const text = draft(p);
  assert.ok(text.length < 256 * 1024);
  const restored = await restoreHere(text);
  assert.deepEqual(restored.export(), p.export());
  assert.equal(restored.tiles[16383].objects.length, 26);
  restored.paint([0], erase());
  assert.equal(restored.tiles[0].objects.length, 25);
  assert.equal(restored.tiles[16383].objects.length, 26);
  const tooLarge = new Plan(128, 128);
  tooLarge.paint([1], brush('/turf/wall'));
  tooLarge.history();
  const long = 'a'.repeat(120) + '/' + 'b'.repeat(115) + '/' + 'c'.repeat(60);
  assert.throws(
    () => tooLarge.edit(tooLarge.tiles.keys(), (tile, i) => ({ ...tile, turf: '/turf/' + long + i })),
    /edit_budget/,
  );
  assert.equal(tooLarge.dirty, false);
  assert.equal(tooLarge.canRedo, true);
  tooLarge.history(true);
  assert.equal(tooLarge.tiles[1].turf, '/turf/wall');
});

test('keyboard sampling, painting and placement use the current playtest tile, not the map centre', async () => {
  const p = station(), play = new Playtest(p);
  await play.start();
  for (let i = 0; i < 3; i++) await play.send({ op: 'move', dir: 8 });
  const player = { x: 9, y: 8 }, middle = { x: 12, y: 8 };
  assert.deepEqual(play.player, { ...player, dir: 8 });
  const actions = [];
  let tool = 'brush';
  const view = Object.assign(Object.create(Viewport.prototype), {
    o: {
      plan: () => p, play: () => play, tool: () => tool,
      pick: at => actions.push(at), place: at => actions.push(at),
      edit: ids => p.paint(ids, brush('/turf/wall')), inspect() {},
    },
  });
  const press = (code, extra = {}) => view.keyboard({
    code, getModifierState: () => false, preventDefault() {}, ...extra,
  });
  press('KeyP', { isComposing: true });
  press('Space', { isComposing: true });
  press('KeyP', { getModifierState: key => key === 'AltGraph' });
  assert.deepEqual(actions, []);
  assert.equal(p.dirty, false);
  press('KeyP');
  assert.deepEqual(actions.pop(), player);
  press('Space');
  assert.deepEqual(p.history(), [index(player, p.width)]);
  tool = 'place';
  press('Enter');
  assert.deepEqual(actions.pop(), player, 'placement sends only x/y, without the actor direction');
  view.selected = { x: 10, y: 8 };
  press('KeyP');
  assert.deepEqual(actions.pop(), view.selected);
  view.cursor = { x: 11, y: 8 };
  press('KeyP');
  assert.deepEqual(actions.pop(), view.cursor);
  play.stop();
  view.cursor = view.selected = undefined;
  view.o.play = () => undefined;
  press('KeyP');
  assert.deepEqual(actions.pop(), middle);
});

test('a late follow camera cannot stretch a single edit, or interrupt a pinch', () => {
  const p = new Plan(75, 15);
  // Exercise the pointer and camera methods without a GPU, DOM or animation loop.
  const view = Object.assign(Object.create(Viewport.prototype), {
    canvas: {
      clientWidth: 320, clientHeight: 256,
      getBoundingClientRect: () => ({ left: 0, top: 0, width: 320, height: 256 }),
      focus() {}, setPointerCapture() {},
    },
    o: { plan: () => p, tool: () => 'brush', edit: ids => p.paint(ids, brush('/turf/wall')), inspect() {} },
    draw() {}, camera: { x: 20, y: 8, size: 32 }, touches: new Map(),
  });
  const point = { pointerId: 1, pointerType: 'mouse', button: 0, clientX: 160, clientY: 128, preventDefault() {} };
  view.down(point);
  view.center({ x: 25, y: 8 }, false);
  assert.equal(view.camera.x, 20);
  view.up(point);
  assert.equal(view.camera.x, 25);
  assert.deepEqual(p.history(), [index({ x: 20, y: 8 }, p.width)]);
  assert.equal(p.dirty, false);
  const touch = { ...point, pointerType: 'touch' };
  const other = { ...touch, pointerId: 2, clientX: 200 };
  view.down(touch);
  view.center({ x: 30, y: 8 }, false);
  view.down(other);
  view.center({ x: 31, y: 8 }, false);
  view.up(other);
  view.up(touch);
  assert.equal(view.camera.x, 25);
  assert.equal(p.dirty, false);
  assert.equal(p.history(true).length, 1);
});

test('captured pointers cannot paint, fill or paste under the controls outside the canvas', () => {
  const p = new Plan(75, 15);
  let tool = 'brush';
  const view = Object.assign(Object.create(Viewport.prototype), {
    canvas: {
      getBoundingClientRect: () => ({ left: 20, top: 100, width: 320, height: 256 }),
      focus() {}, setPointerCapture() {},
    },
    o: {
      plan: () => p, tool: () => tool, preview: () => ({ layer: 'turf' }), inspect() {},
      edit: ids => p.paint(ids, brush('/turf/wall')),
      capture: () => assert.fail('offscreen capture'), paste: () => assert.fail('offscreen paste'),
    },
    draw() {}, camera: { x: 20, y: 8, size: 32 }, touches: new Map(), keys: new Map(),
  });
  const at = (clientX, clientY) => ({ pointerId: 1, pointerType: 'touch', button: 0, clientX, clientY, preventDefault() {} });
  view.down(at(180, 228));
  view.motion(at(180, 344));
  view.up(at(180, 452));
  assert.deepEqual(p.history(), [8, 7, 6, 5, 4].map(y => index({ x: 20, y }, p.width)));
  // Re-entering away from the exit must not draw a chord through the map.
  view.down(at(180, 344));
  view.motion(at(180, 452));
  view.up(at(308, 344));
  assert.deepEqual(p.history(), [20, 24].map(x => index({ x, y: 4 }, p.width)));
  for (tool of ['fill', 'capture', 'paste']) {
    for (const end of [at(19, 228), at(340, 228), at(180, 99), at(180, 356)]) {
      view.down(at(180, 228));
      view.up(end);
      assert.equal(p.dirty, false);
      assert.equal(view.touches.size, 0);
    }
  }
});

test('a changed viewport cannot turn a stationary press into an unintended stroke', () => {
  const p = new Plan(25, 15);
  const bounds = { left: 0, top: 0, width: 650, height: 450 };
  let tool = 'brush';
  const view = Object.assign(Object.create(Viewport.prototype), {
    canvas: {
      clientWidth: 650, clientHeight: 450,
      getBoundingClientRect: () => ({ ...bounds }),
      focus() {}, setPointerCapture() {},
    },
    o: {
      plan: () => p, tool: () => tool, edit: ids => p.paint(ids, brush('/turf/wall')), inspect() {},
      capture: () => assert.fail('unexpected capture'), paste: () => assert.fail('unexpected paste'),
    },
    draw() {}, camera: { x: 13, y: 8, size: 24 }, touches: new Map(), keys: new Map(),
  });
  const point = { pointerId: 1, pointerType: 'mouse', button: 0, clientX: 325, clientY: 225, preventDefault() {} };
  for (tool of ['brush', 'line', 'rect', 'erase', 'capture', 'paste']) {
    view.down(point);
    bounds.left += 36;
    view.up(point);
    bounds.left = 0;
    assert.equal(p.dirty, false);
    assert.equal(view.drag, undefined);
  }
  tool = 'brush';
  view.down(point);
  bounds.width = 460;
  view.motion(point);
  view.up(point);
  assert.equal(p.dirty, false);
  bounds.width = 650;
  view.down(point);
  view.center({ x: 16, y: 8 });
  view.up(point);
  assert.equal(p.canUndo, false);
  view.down(point);
  view.up({ ...point, clientX: 373 });
  assert.deepEqual(p.history(), [16, 17, 18].map(x => index({ x, y: 8 }, p.width)));
});

test('E resolves after movement and turning while a clicked target stays absolute', async () => {
  const live = new Playtest(station());
  await live.start();
  for (let i = 0; i < 2; i++) await live.send({ op: 'move', dir: 8 });
  assert.equal(live.player.x, 10);
  // One tap west followed immediately by E reaches the airlock at X8.
  assert.deepEqual(await Promise.all([
    live.send({ op: 'move', dir: 8 }), live.send({ op: 'useAhead' }),
  ]), ['moved', 'door_opened']);
  assert.equal(await live.send({ op: 'use', x: 9, y: 8 }), 'nothing');
  assert.equal(await live.send({ op: 'useAhead' }), 'door_closed');
  await live.send({ op: 'move', dir: 4 });
  await live.send({ op: 'place', x: 9, y: 8 });
  assert.deepEqual(await Promise.all([
    live.send({ op: 'move', dir: 8 }), live.send({ op: 'useAhead' }),
  ]), ['blocked', 'door_opened']);
  live.stop();
});

test('metadata and ground edits on an occupied open door keep the runtime state isolated', async () => {
  const p = new Plan(2, 1);
  p.paint([1], brush('/obj/door'));
  const live = new Playtest(p);
  await live.start();
  assert.equal(await live.send({ op: 'use', x: 2, y: 1 }), 'door_opened');
  assert.equal(await live.send({ op: 'move', dir: 4 }), 'moved');
  for (const path of ['/area/office', '/turf/plating', '/obj/lamp']) {
    p.paint([1], brush(path));
    assert.equal(await live.send({ op: 'patch', edits: [{ x: 2, y: 1, cell: p.cells[1] }] }), 'patched');
    assert.equal(live.player.x, 2);
    assert.equal(live.cells[1].props[0].open, true);
  }
  assert.equal(p.cells[1].props[0].open, undefined);
  p.paint([1], brush('/turf/wall'));
  assert.equal(await live.send({ op: 'patch', edits: [{ x: 2, y: 1, cell: p.cells[1] }] }), 'relocated');
  assert.equal(live.player.x, 1);
  assert.throws(() => startPoint([{ ground: 'space', props: [] }], 1), /no_walkable_tile/);
  live.stop();
});

test('one object turns through all eight literal facings and a full turn restores the source key', () => {
  const map = structuredClone(source);
  map.dictionary.b.push(
    ...['5', '6', '10', '9', '1', '4', '2', '8', 'DIR_CUSTOM', '0'].map((value) =>
      prefab('/obj/panel', [{ key: 'dir', value }, { key: 'name', value: '"仪表台"' }])
    ),
  );
  const p = new Plan(3, 2, map);
  const rotate = (j) =>
    p.edit([1], (tile) => {
      const stack = [...p.objects(tile)];
      stack[j] = rotateObject(p, tile, stack[j]);
      return p.withObjects(tile, stack);
    });
  const tile = p.tiles[1], initial = p.objects(tile);
  assert.equal(rotateObject(p, tile, initial[0]), undefined, 'no guessed type default');
  assert.equal(rotateObject(p, tile, initial[0], 8).dir, 1);
  assert.equal(
    rotateObject(p, tile, initial.at(-2), 8),
    undefined,
    'expression wins over an indexed default',
  );
  assert.equal(rotateObject(p, tile, initial.at(-1)), undefined);
  for (const [i, dir] of [6, 10, 9, 5, 4, 2, 8, 1].entries()) {
    const n = i + 1;
    rotate(n);
    const changed = p.tiles[1], item = p.objects(changed)[n];
    assert.equal(item.dir, dir);
    assert.equal(p.object(changed, item).vars[1].value, '"仪表台"');
    for (let r = 0; r < 3; r++) rotate(n);
    assert.deepEqual(p.tiles[1], { key: 'b' });
    assert.deepEqual(p.export().edits, []);
  }
  p.history();
  assert.equal(p.export().edits.length, 1);
  p.history(true);
  assert.deepEqual(p.export().edits, []);
});

test('removing another object cannot close the occupied door or move the player during a queued patch', async () => {
  const p = new Plan(2, 1);
  p.paint([1], brush('/obj/lamp'));
  p.paint([1], brush('/obj/door'));
  const live = new Playtest(p);
  const patch = () => live.send({ op: 'patch', edits: [{ x: 2, y: 1, cell: p.cells[1] }] });
  await live.start();
  assert.equal(await live.send({ op: 'use', x: 2, y: 1 }), 'door_opened');
  assert.equal(await live.send({ op: 'move', dir: 4 }), 'moved');
  p.edit([1], (t) => p.withObjects(t, t.objects.slice(1)));
  const remove = patch();
  p.history();
  const undo = patch();
  assert.deepEqual(await Promise.all([remove, undo]), ['patched', 'patched']);
  assert.equal(live.player.x, 2);
  assert.equal(live.cells[1].props[1].open, true);
  p.history(true);
  assert.equal(await patch(), 'patched');
  p.paint([1], brush('/obj/door', 4));
  assert.equal(await patch(), 'patched');
  assert.equal(live.cells[1].props[0].open, true);
  assert.equal(live.cells[1].props[0].dir, 4);
  assert.equal(p.cells[1].props[0].open, undefined);
  p.edit([1], (t) => p.withObjects(t, [{ path: '/obj/door/replacement', dir: 4 }]));
  assert.equal(await patch(), 'relocated', 'a different door must start closed');
  assert.equal(live.player.x, 1);
  live.stop();
});

test('duplicate lamps retain only their own live state after a stack edit', async () => {
  const p = new Plan(2, 1);
  for (const path of ['/obj/lamp/a', '/obj/lamp/b']) p.paint([1], brush(path));
  const live = new Playtest(p);
  await live.start();
  assert.equal(await live.send({ op: 'use', x: 2, y: 1 }), 'lamp_off');
  p.edit([1], (t) => p.withObjects(t, t.objects.slice(1)));
  await live.send({ op: 'patch', edits: [{ x: 2, y: 1, cell: p.cells[1] }] });
  assert.equal(live.cells[1].props[0].lit, false);
  assert.equal(p.cells[1].props[0].lit, undefined);
  live.stop();
});

test('remote actions run in order and stale revisions close the session without a local fallback', async () => {
  const p = station(), calls = [];
  const transport = async (request) => {
    calls.push([request.op, request.seq]);
    return {
      player: { x: 12, y: 8, dir: 2 },
      session: 'test',
      changes: [],
      event: request.op,
      seq: request.op === 'move' ? 25 : calls.length,
    };
  };
  const live = new Playtest(p, transport);
  await live.start();
  const first = live.send({ op: 'look' }),
    second = live.send({ op: 'move', dir: 1 }),
    last = live.send({ op: 'move', dir: 2 });
  assert.equal(await first, 'look');
  await assert.rejects(second, /stale_revision/);
  assert.equal(await last, '');
  live.stop();
  assert.deepEqual(calls, [['load', undefined], ['look', 1], ['move', 2], ['close', 2]]);
});

test('closing a tab during a load releases the late session once', async () => {
  const pending = Promise.withResolvers(), calls = [];
  const live = new Playtest(station(), (request) => {
    calls.push(request.op);
    return pending.promise;
  });
  const started = live.start();
  live.stop();
  pending.resolve({
    session: 'delayed',
    seq: 1,
    player: { x: 12, y: 8, dir: 2 },
    changes: [],
    event: 'load',
  });
  await started;
  assert.deepEqual(calls, ['load', 'close']);
  assert.equal(live.player, undefined);
});

test("route check respects usable airlocks, target stacking, and the author's initial layout", () => {
  const stationReport = checkPlan(station());
  assert.deepEqual(stationReport.findings, []);
  assert.equal(stationReport.reachable, stationReport.passable);
  const p = new Plan(6, 1);
  p.paint([0], brush('/obj/landmark/start'));
  p.paint([2], brush('/obj/door'));
  p.paint([5], brush('/obj/lamp'));
  assert.equal(checkPlan(p).reachable, 6);
  p.paint([2], brush('/obj/lamp'));
  const before = draft(p);
  const report = checkPlan(p);
  assert.equal(report.start, 0);
  assert.equal(report.reachable, 2);
  assert.deepEqual(report.findings.map((f) => [f.key, f.indices]), [
    ['coveredControl', [2]],
    ['isolatedTile', [3, 4, 5]],
    ['isolatedControl', [5]],
  ]);
  assert.equal(draft(p), before);
  p.history();
  assert.equal(checkPlan(p).reachable, 6);
});

test('route check reports fallback spawn and limits without filling holes or wrapping rows', () => {
  const p = original();
  p.paint([0], brush('/obj/spawn'));
  p.paint([0], brush('/turf/wall'));
  p.paint([5], brush('/obj/custom'));
  let report = checkPlan(p);
  assert.equal(report.start, 1);
  assert.equal(report.reachable, 3);
  const keys = () => report.findings.map((f) => f.key);
  assert.deepEqual(keys(), ['spawnBlocked', 'customFixtures', 'spawnFallback']);
  p.paint([4], brush('/turf/wall'));
  report = checkPlan(p);
  assert.equal(report.reachable, 1);
  assert.ok(keys().includes('isolatedTile'));
  p.paint([1, 5], brush('/obj/spawn'));
  report = checkPlan(p);
  assert.ok(keys().includes('spawnMultiple'));
  for (let i = 0; i < 17; i++) p.paint([5], brush('/obj/item' + i));
  report = checkPlan(p);
  assert.equal(report.findings[0].key, 'too_many_objects');
  p.paint([1, 5], brush('/turf/wall'));
  assert.equal(checkPlan(p).findings[0].key, 'no_walkable_tile');
  const q = new Plan(2, 2);
  q.paint([0, 3], brush('/turf/wall'));
  q.paint([2], brush('/obj/lamp'));
  report = checkPlan(q);
  assert.equal(report.reachable, 1);
  assert.deepEqual(keys(), ['isolatedTile', 'spawnFallback']);
});

test('rectangular copies keep the original tile and prefab metadata when pasted over their source', () => {
  const p = new Plan(4, 2);
  p.paint([0, 4], brush('/turf/a'));
  p.paint([1, 5], brush('/turf/b'));
  p.paint([4], brush('/area/quarters'));
  p.paint([5], brush('/obj/console', 8));
  const before = draft(p);
  const block = capture(p, { x: 2, y: 1 }, { x: 1, y: 2 });
  assert.deepEqual(block.from, { x: 1, y: 2 });
  assert.deepEqual([block.width, block.height], [2, 2]);
  assert.deepEqual(paste(p, block, { x: 2, y: 2 }), [5, 6, 1, 2]);
  assert.deepEqual(p.tiles.slice(4, 7).map((t) => t.turf), ['/turf/a', '/turf/a', '/turf/b']);
  assert.equal(p.tiles[5].area, '/area/quarters');
  assert.deepEqual(p.tiles[6].objects, [{ path: '/obj/console', dir: 8 }]);
  p.history();
  assert.equal(draft(p), before);
  assert.throws(() => paste(p, block, { x: 4, y: 2 }), /blockBounds/);
  assert.ok(p.canRedo);
  assert.equal(draft(p), before);
  p.history(true);
  assert.ok(!p.canRedo);
  assert.throws(() => paste(new Plan(4, 2), block, { x: 1, y: 2 }), /blockBounds/);
});
test('rotating a room changes the preview only, retains all layers and undoes in one action', () => {
  const p = new Plan(6, 4);
  p.paint([6], brush('/turf/plating'));
  p.paint([6], brush('/area/quarters'));
  p.paint([6], brush('/obj/door', 4));
  p.paint([6], brush('/obj/light', 1));
  p.paint([2], brush('/obj/chair', 8));
  const saved = draft(p), rev = p.revision;
  const b = capture(p, { x: 1, y: 2 }, { x: 3, y: 1 });
  const turned = rotateBlock(b);
  assert.deepEqual([turned.width, turned.height], [2, 3]);
  assert.deepEqual(turned.entries[0].cell.props.map((o) => o.dir), [2, 4]);
  assert.equal(fits(turned, { x: 5, y: 2 }), false);
  assert.equal(fits(turned, { x: 5, y: 3 }), true);
  assert.equal(rotateBlock(rotateBlock(rotateBlock(turned))), b);
  assert.equal(p.revision, rev);
  assert.equal(draft(p), saved);
  paste(p, turned, { x: 5, y: 3 });
  const dest = p.tiles[17];
  assert.equal(dest.turf, '/turf/plating');
  assert.equal(dest.area, '/area/quarters');
  assert.deepEqual(dest.objects, [{ path: '/obj/door', dir: 2 }, { path: '/obj/light', dir: 4 }]);
  assert.deepEqual(p.tiles[4].objects, [{ path: '/obj/chair', dir: 1 }]);
  assert.equal(p.tiles[6].objects[0].dir, 4);
  p.history();
  assert.equal(draft(p), saved);
});

test('turns keep sparse DMM keys, unknown dirs, implicit defaults, actors and unrelated vars intact', () => {
  const map = structuredClone(source);
  const dirs = ['1', '4', '2', '8', '5', '6', '10', '9', 'DIR_CUSTOM', '0'];
  map.dictionary.b.push(...dirs.map((value) =>
    prefab('/obj/device', [
      { key: 'dir', value },
      { key: 'name', value: '"Fixed label"' },
    ])
  ));
  const p = new Plan(3, 2, map);
  const b = capture(p, { x: 1, y: 2 }, { x: 2, y: 2 });
  const turned = rotateBlock(b);
  assert.equal(turned.entries.length, 1);
  assert.equal(fits(turned, { x: 3, y: 2 }), false);
  assert.deepEqual(paste(p, turned, { x: 1, y: 2 }), [0]);
  const tile = p.tiles[0];
  assert.equal(tile.key, 'b');
  assert.equal(p.original(tile)[0].path, '/mob/visitor');
  assert.deepEqual(tile.objects[0], { source_index: 1 });
  assert.deepEqual(tile.objects.slice(1).map((o) => o.dir), [4, 2, 8, 1, 6, 10, 9, 5, undefined, undefined]);
  assert.equal(p.object(tile, tile.objects[1]).vars[1].value, '"Fixed label"');
  assert.equal(p.object(tile, tile.objects.at(-2)).vars[0].value, 'DIR_CUSTOM');
  const full = rotateBlock(rotateBlock(rotateBlock(turned)));
  assert.equal(full, b);
  assert.equal(full.entries[0].tile.objects, undefined);
});

test('DMM selection skips sparse source cells but refuses an occupied destination hole', () => {
  const p = original();
  const b = capture(p, { x: 1, y: 2 }, { x: 2, y: 2 });
  assert.equal(b.entries.length, 1);
  assert.ok(fits(b, { x: 1, y: 1 }));
  assert.ok(!fits(b, { x: 2, y: 1 }));
  assert.throws(() => capture(p, { x: 1, y: 2 }, { x: 1, y: 2 }), /hole/);
  assert.deepEqual(paste(p, b, { x: 2, y: 2 }), [5]);
  const cell = p.tiles[5];
  assert.equal(p.original(cell)[0].path, '/mob/visitor');
  assert.equal(p.object(cell, p.objects(cell)[0]).vars[0].value, '"Work light"');
  assert.equal(p.tiles[3], null);
  assert.equal(p.export().edits[0].key, 'b');
  for (let i = 0; i < 8; i++) remember(capture(p, { x: 1, y: 1 }, { x: 2, y: 1 }));
  assert.equal(blocksFor(p).length, 4);
  assert.deepEqual(blocksFor(original()), []);
});

test('comparison counts distinct changed cells in source coordinates, independently of dirty flags', async () => {
  const explicit = structuredClone(source);
  explicit.dictionary.b[1].vars.push({ key: 'dir', value: '2' });
  const p = new Plan(3, 2, explicit);
  const base = baseline(p);
  assert.deepEqual(changes(p, base), { points: [], bounds: undefined });
  p.paint([0, 1, 2, 3, 4, 5], brush('/turf/open/floor/other'));
  p.paint([1], brush('/area/engineering'));
  p.paint([1], brush('/obj/lamp', 4));
  const report = changes(p, base);
  assert.deepEqual(report.points.map(p => p.index), [0, 1, 4, 5]);
  assert.deepEqual(report.points[1].layers, ['terrain', 'fixtures', 'area']);
  assert.deepEqual(report.points[1].rotation, [2, 4]);
  assert.deepEqual(report.bounds, { from: { x: 5, y: 10, z: 4 }, to: { x: 7, y: 11, z: 4 } });
  assert.doesNotMatch(JSON.stringify(report), /Work light|lamp|maps|engineering/);
  const saved = draft(p);
  p.savedAt(p.revision);
  assert.equal(p.dirty, false);
  assert.deepEqual(changes(p, baseline(p)), report);
  const restored = await restore(saved, async () => explicit);
  assert.deepEqual(changes(restored, baseline(restored)), report, 'DMM comparison includes restored edits');
  p.history();
  assert.deepEqual(changes(p, base).points[1].layers, ['terrain', 'area']);
  p.history(true);
  assert.deepEqual(changes(p, base), report);
  assert.equal(draft(p), saved);
  p.paint([1], brush('/obj/lamp', 2));
  p.paint([1], brush('/area/lobby'));
  p.paint([0, 1, 4, 5], brush('/turf/open/floor'));
  assert.equal(p.dirty, true);
  assert.equal(changes(p, base).points.length, 0, 'returning to the original by hand clears highlights');
  p.paint([1], erase());
  p.paint([1], brush('/obj/lamp'));
  assert.deepEqual(changes(p, base).points[0].layers, ['fixtures'], 'replacing a named light loses metadata');
});

test('implicit project direction is not the same as an explicit SOUTH edit', async () => {
  const p = original(), base = baseline(p), tile = p.tiles[1];
  const index = new Map([['/obj/lamp', { dir: 4, file: 'icons/lamp.dmi', state: 'lit' }]]);
  const direction = () => tileAppearance(p, p.tiles[1], index).props[0].dir;
  assert.equal(direction(), 4);
  const next = rotateObject(p, tile, p.objects(tile)[0], 4);
  p.edit([1], t => p.withObjects(t, [next]));
  assert.equal(direction(), 2);
  assert.deepEqual(changes(p, base).points[0].layers, ['fixtures']);
  assert.equal(changes(p, base).points[0].rotation, undefined, 'no guessed arrow for inherited dir');
  const rotated = draft(p), restored = await restoreHere(rotated);
  assert.deepEqual(changes(restored, baseline(restored)), changes(p, base));
  p.history();
  assert.equal(direction(), 4);
  assert.equal(changes(p, base).points.length, 0);
  assert.deepEqual(p.paint([1], brush('/obj/lamp', 2)), [1]);
  assert.deepEqual(p.paint([1], brush('/obj/lamp', 2)), []);
  assert.equal(draft(p), rotated);
  assert.equal(direction(), 2);
});

function turnFirst(plan, i, indexedDir) {
  return plan.edit([i], (tile) => {
    const stack = [...plan.objects(tile)];
    stack[0] = rotateObject(plan, tile, stack[0], indexedDir);
    assert.ok(stack[0]);
    return plan.withObjects(tile, stack);
  });
}

test('an explicit direction equal to the project default stays explicit after rotation', async () => {
  const p = original();
  const at = { x: 2, y: 1 };
  p.paint([1], brush('/obj/lamp', 1));
  const room = rotateBlock(capture(p, at, at));
  turnFirst(p, 1, 4);
  assert.deepEqual(p.export().edits[0].objects, [{ source_index: 1, dir: 4 }]);
  assert.deepEqual(paste(p, room, at), [], 'the inspector and a one-cell rotated paste agree');
  const restored = await restoreHere(draft(p));
  assert.equal(restored.objects(restored.tiles[1])[0].dir, 4);
  assert.deepEqual(changes(restored, baseline(restored)).points[0].layers, ['fixtures']);
  p.paint([1], brush('/obj/lamp', 2));
  const south = draft(p);
  for (let n = 0; n < 4; n++) turnFirst(p, 1, 2);
  assert.equal(draft(p), south);
});

test('an inherited turn keeps its starting direction across an index change, undo and redo', () => {
  const p = original(), before = draft(p);
  turnFirst(p, 1, 4);
  turnFirst(p, 1, 8);
  assert.equal(p.objects(p.tiles[1])[0].dir, 8, 'a new default does not end a half-turn');
  p.history();
  p.history(true);
  turnFirst(p, 1, undefined);
  turnFirst(p, 1, 1);
  assert.equal(draft(p), before);
  assert.deepEqual(p.export().edits, [], 'restore the complete original dictionary entry');
  const map = structuredClone(source);
  map.dictionary.b[1].vars.push({ key: 'dir', value: ' 5 ' });
  const raw = JSON.stringify(map);
  const literal = new Plan(3, 2, map);
  for (let n = 0; n < 4; n++) turnFirst(literal, 1, 6);
  assert.deepEqual(literal.export().edits, []);
  assert.equal(JSON.stringify(map), raw, 'literal spelling and unrelated variables remain intact');
});

test('a pasted, stamped or restored mid-turn value has no hidden rotation history', async () => {
  const p = original();
  for (let n = 0; n < 3; n++) turnFirst(p, 1, 4);
  const at = { x: 2, y: 1 };
  const block = capture(p, at, at);
  assert.equal(rotateBlock(block).entries[0].tile.objects[0].dir, 4);
  paste(p, block, { x: 2, y: 2 });
  p.paint([0], { tool: 'stamp', stamp: copyTile(p.tiles[1]) });
  const saved = draft(p);
  const restored = await restoreHere(saved);
  assert.equal(draft(restored), saved);
  for (const [plan, i] of [[p, 0], [p, 4], [restored, 1]]) {
    turnFirst(plan, i, 4);
    assert.deepEqual(plan.objects(plan.tiles[i]), [{ source_index: 1, dir: 4 }]);
  }
  turnFirst(p, 1, 4);
  assert.deepEqual(p.tiles[1], { key: 'b' }, 'the original can still finish its turn');
});

test('comparison includes relative stack order while ignoring equivalent dictionary keys', () => {
  const mob = prefab('/mob/test'), lamp = prefab('/obj/lamp');
  const a = [lamp, mob, floor, room], b = [mob, lamp, floor, room];
  const p = new Plan(3, 1, {
    ...source, width: 3, height: 1, keys: ['a', 'b', 'c'],
    dictionary: { a, b, c: structuredClone(a) },
  });
  const base = baseline(p);
  p.paint([0], { tool: 'stamp', stamp: p.tiles[1] });
  assert.deepEqual(changes(p, base).points[0].layers, ['otherLayer']);
  assert.equal(p.export().edits[0].key, 'b');
  p.history();
  assert.equal(changes(p, base).points.length, 0);
  p.paint([0], { tool: 'stamp', stamp: p.tiles[2] });
  assert.equal(changes(p, base).points.length, 0);
});

test('comparison preserves entry layout for new maps and ignores transient playtest state', async () => {
  const p = station(), base = baseline(p);
  const session = new Playtest(p);
  await session.start();
  await session.send({ op: 'move', dir: 8 });
  session.stop();
  assert.equal(changes(p, base).points.length, 0);
  p.paint([0], brush('/obj/lamp'));
  assert.equal(changes(p, baseline(p)).points.length, 1);
  p.paint([0], erase());
  assert.equal(changes(p, base).points.length, 0);
  const plain = new Plan(128, 128), initial = baseline(plain);
  plain.paint(plain.tiles.keys(), brush('/area/gallery'));
  assert.equal(changes(plain, initial).points.length, 16384);
  const imported = await restore(draft(plain), () => assert.fail('standalone draft should need no server'));
  assert.equal(changes(imported, baseline(imported)).points.length, 0);
  plain.history();
  assert.equal(changes(plain, initial).points.length, 0);
});

test('world tools provide distinct keys and seven complete labels for each action or message', async () => {
  const source = await readFile(new URL('../src/world/copy.ts', import.meta.url), 'utf8');
  const rows = source.match(/const rows\s*=\s*`([^`]+)`/)[1].split('\n');
  const labels = new Set();
  for (const row of rows) {
    const [key, ...translations] = row.split('|');
    assert.ok(key && !labels.has(key), key);
    labels.add(key);
    assert.equal(translations.length, 7, key);
    assert.ok(translations.every((s) => s.trim()), key);
  }
  for (const key of ['station', 'capture', 'paste', 'checkMap', 'compare', 'changeCount', 'comparePng', 'play', 'conflict', 'lost',
    'walkHint', 'pilotHint', 'placeHint', 'liveEditHint']) {
    assert.ok(labels.has(key), key);
  }
  assert.equal(toolHint('pilot', true), 'pilotHint');
  assert.equal(toolHint('place', true), 'placeHint');
  assert.equal(toolHint('brush', false), 'paintHint');
  for (const tool of ['brush', 'line', 'rect', 'fill']) assert.equal(toolHint(tool, true), 'liveEditHint');
  for (const tool of ['capture', 'paste', 'erase', 'inspect', 'pan']) {
    assert.equal(toolHint(tool, true), toolHint(tool, false));
  }
});

const typeIndex = (types) => JSON.stringify({ format: 'dmrun-atelier-icons-v1', types });

test('icon index permits only relative project DMI files and unique static object or turf types', () => {
  const row = ['/obj/lamp', '图标/ceiling light.DMI', 'lit', 2];
  assert.deepEqual(parseIcons(typeIndex([row])).get('/obj/lamp'), {
    file: row[1],
    state: 'lit',
    dir: 2,
  });
  for (
    const source of [
      [],
      [row, row],
      [null],
      [['/mob/test', ...row.slice(1)]],
      [['/obj/x', row[1], 'x']],
      [[row[0], row[1], null, 4]],
      [[row[0], row[1], 'x', 3]],
      [[row[0], row[1], 'x\n', 4]],
    ]
  ) assert.throws(() => parseIcons(typeIndex(source)), /badIcons/);
  assert.throws(() => parseIcons(typeIndex([row]).replace('v1', 'v2')), /badIcons/);
  for (
    const file of [
      '../other.dmi',
      '/abs.dmi',
      '//remote/a.dmi',
      'http://host/a.dmi',
      'C:\\file.dmi',
      'a\\b.dmi',
      'v/.//a.dmi',
      'a/./b.dmi',
      'a/%2e%2e/b.dmi',
      'a/../b.dmi',
      'a.dmi?b.dmi',
      'x\0.dmi',
      'x.png',
    ]
  ) assert.throws(() => parseIcons(typeIndex([[row[0], file, 'lit', 1]])), /badIcons/);
});

test('DMM literals, imported type defaults and edited directions stay independent of map serialization', () => {
  const types = parseIcons(typeIndex([
    ['/turf/open/floor', 'icons/floor.dmi', 'base', 8],
    ['/obj/lamp', 'icons/lamps.dmi', 'lit', 4],
  ]));
  const plan = original(), tile = plan.tiles[1];
  const before = draft(plan);
  assert.deepEqual(tileAppearance(plan, tile, types), {
    ground: { file: 'icons/floor.dmi', state: 'base', dir: 8 },
    props: [{ file: 'icons/lamps.dmi', state: 'lit', dir: 4 }],
  });
  assert.equal(before, draft(plan));
  const override = [{ key: 'icon', value: "'icons/other.dmi'" }, { key: 'icon_state', value: '"夜灯"' }, {
    key: 'dir',
    value: '8',
  }];
  assert.deepEqual(appearance(types, '/obj/lamp', override, 2), {
    file: 'icons/other.dmi',
    state: '夜灯',
    dir: 2,
  });
  assert.equal(appearance(types, '/obj/lamp', override).dir, 8);
  for (
    const [key, value] of [['icon', 'SOME_FILE'], ['icon', "'../evil.dmi'"], ['icon_state', 'pick("x")'], [
      'icon_state',
      '"[value]"',
    ], ['dir', 'rand(1, 8)']]
  ) {
    assert.equal(appearance(types, '/obj/lamp', [{ key, value }]), undefined);
  }
  assert.equal(tileAppearance(plan, { ...tile, turf: '/turf/wall' }, types).ground, undefined);
  assert.equal(
    tileAppearance(plan, { ...tile, objects: [{ source_index: 1, dir: 1 }] }, types).props[0].dir,
    1,
  );
});

test('project sprites use the first non-movement frame in BYOND direction order', () => {
  const sheet = {
    width: 32,
    height: 32,
    cols: 4,
    rows: 3,
    states: [
      { name: 'fixture', movement: true, dirs: 4, frames: 1, first_slot: 0 },
      { name: 'fixture', movement: false, dirs: 8, frames: 1, first_slot: 4 },
    ],
  };
  const spec = { file: 'atlas.dmi', state: 'fixture', dir: 9 };
  for (const [i, dir] of [2, 1, 4, 8, 6, 10, 5, 9].entries()) {
    assert.deepEqual(frameRect(sheet, { ...spec, dir }), {
      x: i % 4 * 32,
      y: (1 + Math.floor(i / 4)) * 32,
      width: 32,
      height: 32,
    });
  }
  assert.equal(frameRect(sheet, { ...spec, state: 'missing' }), undefined);
  sheet.states[1].dirs = 1;
  assert.equal(frameRect(sheet, spec).x, 0);
  sheet.states[1].first_slot = 12;
  assert.equal(frameRect(sheet, spec), undefined);
});

test('display layers do not change the source or simulation and follow undo', () => {
  const p = original();
  for (
    const name of [
      '/obj/structure/cable',
      '/obj/machinery/atmospherics/pipe/straight',
      '/obj/effect/spawner/structure',
      '/obj/door',
    ]
  ) p.paint([0], brush(name));
  const saved = draft(p), map = p.export();
  const normal = display(p, 'structureView');
  const all = display(p, 'allView');
  const serviceView = display(p, 'serviceView');
  const areas = display(p, 'areaView');
  assert.deepEqual(normal.at(0).overlays, ['hidden', 'hidden', 'hidden', 'visible']);
  assert.deepEqual(all.at(0).overlays, Array(4).fill('visible'));
  assert.deepEqual(serviceView.at(0).overlays, ['wire', 'pipe', 'hidden', 'hidden']);
  assert.deepEqual(display(p, 'terrainView').at(0).overlays, Array(4).fill('hidden'));
  assert.equal(normal.at(2), undefined);
  assert.equal(areas.at(0).tint, areas.at(5).tint);
  assert.equal(walkable(p.cells[0]), false);
  assert.deepEqual(p.export(), map);
  assert.equal(draft(p), saved);
  p.paint([0], brush('/area/hall'));
  assert.notEqual(areas.at(0).tint, areas.at(5).tint);
  p.history(false);
  assert.equal(areas.at(0).tint, areas.at(5).tint);
  p.history(false);
  assert.deepEqual(serviceView.at(0).overlays, ['wire', 'pipe', 'hidden']);
  assert.equal(walkable(p.cells[0]), true);
  p.history(true);
  assert.deepEqual(p.export(), map);
});

test('fixture approximations do not turn spawners, tablets or portable devices into obstacles', () => {
  for (
    const path of [
      '/obj/item/tablet',
      '/obj/effect/spawner/structure/window',
      '/obj/item/portable',
      '/obj/effect/mapping_helpers/airlock',
      '/obj/machinery/flightpod',
      '/obj/effect/glow/lighting',
    ]
  ) {
    assert.equal(fixture(path), 'unknown', path);
  }
  assert.equal(fixture('/obj/structure/table/reinforced'), 'table');
  assert.equal(fixture('/obj/machinery/door/airlock'), 'door');
  assert.equal(fixture('/obj/effect/landmark/start/doctor'), 'spawn');
  assert.equal(fixture('/obj/spawn_point'), 'spawn');
  assert.equal(service('/obj/item/cable_coil'), undefined);
  assert.equal(service('/obj/structure/disposalpipe/straight'), 'pipe');
});
