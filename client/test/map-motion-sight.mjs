import assert from 'node:assert/strict';
import test from 'node:test';
import { GLTextures } from '../dist/gl-textures.js';
import { MapFrameMotion } from '../dist/map-frame-motion.js';
import { stepGlide, trajectoryGlide } from '../dist/movement-glide.js';
import { glideAt } from '../dist/view.js';
import { SurfaceMemory, SEE_MOBS, SEE_OBJS, SEE_TURFS, SEE_THRU, buildFogGrid, freezeSurface, isFullXray, ordinaryEye, sightShadeBlocks, sightShadeCells, sightShadeFades, sightFadeAlpha, sightShadeLights, xrayRevealsOp } from '../dist/sight-shade.js';

const view = { t: 'view', cx: 10, cy: 7, cz: 1, eyeId: 1, mobId: 1, rx: 1, ry: 1, screen: [],
  atoms: [[4, 10, 7, 0, '', {}]], sightShade: '100' };

test('motion records camera and independent sprite pixels against the last submitted frame', () => {
  const motion = new MapFrameMotion(), glides = new Map();
  assert.equal(motion.sample(view, [0, 0], glides, 0, [0, 0]), true);
  motion.submitted();
  assert.equal(motion.sample(view, [.3, 0], glides, 4, [0, 0]), false);
  assert.equal(motion.sample(view, [.3, 0], glides, 4, [1/3, 0]), true);
  // A deferred frame did not change the submitted projection.
  assert.equal(motion.sample(view, [.3, 0], glides, 8, [1/3, 0]), true);
  motion.submitted();
  assert.equal(motion.sample(view, [.35, 0], glides, 12, [1/3, 0]), false);
  glides.set(2, { ox: 2, oy: 0, t0: 12, ms: 20 });
  assert.equal(motion.sample(view, [.35, 0], glides, 12, [1/3, 0]), true);
  motion.submitted();
  assert.equal(motion.sample(view, [.35, 0], glides, 35, [1/3, 0]), true);
  motion.submitted();
  assert.equal(motion.sample(view, [.35, 0], glides, 50, [1/3, 0]), false);
});

test('surface memory is bounded and resets on a new floor or character', () => {
  const memory = new SurfaceMemory();
  assert.equal(ordinaryEye({ ...view, sightShade: undefined }), false);
  // Feedback #198-7: Contained mobs (e.g. cyborg in recharger, locker, sleeper, mech) have
  // eyeId !== mobId while server still emits sightShade — keep ordinaryEye FoW & surface memory!
  assert.equal(ordinaryEye({ ...view, eyeId: 8 }), true);
  assert.equal(ordinaryEye({ ...view, mobId: undefined }), false);
  assert.equal(ordinaryEye({ ...view, cz: undefined }), false);
  assert.equal(ordinaryEye(view), true);
  const image = {};
  const surface = { image, pixels: new Uint8Array(4096) };
  memory.scopeTo(view);
  memory.save(9, 6, surface);
  // Entering a recharger changes eyeId without resetting SurfaceMemory scoped to mobId:cz.
  memory.scopeTo({ ...view, eyeId: 8 });
  assert.equal(memory.get(9, 6)?.image, image);
  for (let x = 100; x < 2148; x++) memory.save(x, 6, surface);
  assert.equal(memory.get(9, 6), undefined);
  assert.equal(memory.get(2147, 6)?.image, image);
  assert.ok(memory.get(2147, 6).pageIndex < 32);
  memory.scopeTo({ ...view, cz: 2 });
  assert.equal(memory.get(2147, 6), undefined);
  memory.save(9, 6, surface);
  memory.scopeTo({ ...view, cz: 2, mobId: 2 });
  assert.equal(memory.get(9, 6), undefined);
  assert.equal(sightShadeBlocks(view, 15, 15), true);
  assert.equal(sightShadeBlocks(view, 32, 15), false);
  assert.equal(sightShadeCells(view.sightShade, 3, 3).length, 1);
});

test('sight edge fades meet at visible and remembered boundaries', () => {
  const adjacent = sightShadeFades('010', 3, 3, new Set());
  assert.equal(adjacent.length, 8);
  assert(!adjacent.some(cell => cell.x === 32 && cell.y === 32));
  const remembered = sightShadeFades('3', 3, 1, new Set([0]));
  assert.deepEqual(remembered.map(cell => cell.x), [0, 32, 64]);
  assert.deepEqual(sightShadeFades('3', 3, 1, new Set([0, 1])).map(cell => cell.x), [64]);
  for (let distance = 0; distance < 18; distance++) {
    assert(sightFadeAlpha(distance) > sightFadeAlpha(distance + 1));
  }
  assert.equal(sightFadeAlpha(18), 0);
  assert.equal(sightFadeAlpha(32), 0);
});

test('surfaces without usable published light never reach rasterization', () => {
  const ground = [2, 9, 6, 0, 'floor', { i: 'floor.dmi' }];
  const chair = [3, 9, 6, 1, 'chair', { i: 'chair.dmi', surface: true }];
  const frameFor = () => { throw new Error('An unlit sprite became visible'); };
  assert.equal(freezeSurface(ground, [ground, chair], true, frameFor), null);
  const dark = [...ground.slice(0, 5), { ...ground[5],
    o: [{ i: 'icons/effects/lighting_object.dmi', s: 'lighting_dark' }] }];
  assert.equal(freezeSurface(dark, [dark, chair], true, frameFor), null);
});

test('remembered surfaces apply the published lighting overlay once', (t) => {
  const draws = [];
  const canvasContext = {
    globalCompositeOperation: 'source-over',
    fillRect() {},
    drawImage(image) { draws.push([image, this.globalCompositeOperation]); },
  };
  const before = Object.getOwnPropertyDescriptor(globalThis, 'document');
  Object.defineProperty(globalThis, 'document', {
    configurable: true, value: { createElement: () => ({ getContext: () => canvasContext }) },
  });
  t.after(() => {
    if (before) Object.defineProperty(globalThis, 'document', before);
    else delete globalThis.document;
  });
  const light = { i: 'icons/effects/lighting_object.dmi', p: 10 };
  const ground = [2, 9, 6, 0, 'floor', { i: 'floor.dmi', p: 10, o: [light] }];
  assert.ok(freezeSurface(ground, [ground], true, op => ({ image: op.icon, sw: 32, sh: 32 })));
  assert.deepEqual(draws, [['floor.dmi', 'source-over'], [light.i, 'multiply']]);
});

test('boundary color comes only from adjacent visible, unguarded light', () => {
  const r = [0.7, 0.1, 0.1, 0];
  const b = [0.1, 0.1, 0.7, 0];
  const red = { i: 'icons/effects/lighting_object.dmi', c: [...r, ...r, ...r, ...r, 0, 0, 0, 1] };
  const blue = { i: red.i, c: [...b, ...b, ...b, ...b, 0, 0, 0, 1] };
  const view = { cx: 2, cy: 1, rx: 1, ry: 0, sightShade: '2', edgeGuard: [3],
    atoms: [[1, 1, 1, 0, '', { o: [red] }], [2, 2, 1, 0, '', { o: [blue] }], [3, 3, 1, 0, '', { o: [blue] }]] };
  const tones = sightShadeLights(view);
  assert.deepEqual([...tones], [1, 0, 0]);
  const [neutral] = sightShadeCells(view.sightShade, 3, 1);
  const [warm] = sightShadeCells(view.sightShade, 3, 1, tones);
  assert.equal(warm.sy - neutral.sy, 256);
  const [occluded] = sightShadeCells(view.sightShade, 3, 1, new Int8Array([0, 3, 0]));
  assert.deepEqual(occluded, neutral);
});

test('camera motion reuses surface pages and uploads only changed 32-pixel slots', () => {
  const uploads = [];
  const gpu = {
    kind: 'webgpu',
    create: (width, height) => ({ width, height }),
    upload: (surface, pixels, region) => uploads.push({ surface, pixels, region }),
  };
  const textures = new GLTextures(gpu);
  const page = {};
  const pixels = new Uint8Array(4096);
  const chair = { image: { width: 32, height: 32 }, pixels };
  const empty = { image: { width: 32, height: 32 }, pixels };
  const a = textures.surfaceTile(page, 10, 8, chair);
  const b = textures.surfaceTile(page, 10, 8, chair);
  assert.equal(a.image, b.image);
  assert.deepEqual(a.uv, [.25, .125, .375, .25]);
  assert.equal(uploads.length, 1);
  assert.deepEqual(uploads[0].region, [64, 32, 32, 32]);
  textures.surfaceTile(page, 10, 8, empty);
  textures.surfaceTile(page, 11, 8, chair);
  assert.equal(uploads.length, 3);
  assert.ok(uploads.every(upload => upload.surface === a.image && upload.pixels.length === 4096));
  const glUploads = [];
  const gl = new GLTextures({ kind: 'webgl', create: gpu.create,
    uploadImage: (surface, image, premultiply, origin) => glUploads.push({ image, premultiply, origin }),
  });
  gl.surfaceTile(page, 10, 8, { image: chair.image });
  assert.deepEqual(glUploads, [{ image: chair.image, premultiply: true, origin: [64, 32] }]);
});

test('fractional eye steps can learn a slower confirmed cadence without prediction or reversal drift', () => {
  const tick = 50, tileMs = 32 / 10.646705 * tick, step = 11 / 32;
  const a = stepGlide(undefined, step, 0, tileMs, tick, 0, 0);
  const b = stepGlide(a, step, 0, tileMs, tick, 101, 100);
  const c = stepGlide(b, step, 0, tileMs, tick, 201, 200);
  assert(a.ms < 70 && b.ms < 70);
  assert(c.ms > 100 && c.ms < 107);
  assert(glideAt(c, 300)[0] > 0);
  assert.deepEqual(glideAt(c, 309), [0, 0]);
  const reverse = stepGlide(c, -step, 0, tileMs, tick, 301, 300);
  assert(reverse.ms < 70);
  assert(Math.abs(glideAt(reverse, 301)[0] + 11 - glideAt(c, 301)[0]) < 1e-12);
  assert.deepEqual(glideAt(reverse, 371), [0, 0]);
  const faster = stepGlide(c, step, 0, tileMs, tick, 251, 250);
  assert(faster.ms < 70);
});

test('full tile eye movement learns authoritative cadence across delayed dispatch', () => {
  const tick = 50;
  const a = stepGlide(undefined, 1, 0, 50, tick, 0, 0);
  const b = stepGlide(a, 1, 0, 50, tick, 180, 100);
  const c = stepGlide(b, 1, 0, 50, tick, 182, 200);
  assert.equal(a.ms, 67.5); // One-tick fast movement reserve
  assert(c.ms >= 100 && c.ms <= 107);
  // The packet burst must not introduce an extrapolated position.
  assert(glideAt(c, 232)[0] > 0);
  assert.deepEqual(glideAt(c, 290), [0, 0]);
});

test('slow controlled movement follows repeated 300–400 ms server steps with stale glide size', () => {
  const tick = 50, distance = 8 / 32;
  const a = stepGlide(undefined, distance, 0, 200, tick, 0, 0);
  const b = stepGlide(a, distance, 0, 200, tick, 355, 350);
  const c = stepGlide(b, distance, 0, 200, tick, 680, 650);
  assert.equal(glideAt(c, 840)[0] > 0, true);
  assert.equal(glideAt(c, 960)[0] > 0, true);
  assert.deepEqual(glideAt(c, 1020), [0, 0]);
});

test('clocked full strides retain their first response and avoid plateaus under repeated dispatch bursts', () => {
  const tick = 50;
  const delays = [0, 40, 25, 60, 12, 3, 45, 1];
  const receives = Array.from({ length: 100 }, (_, i) => i * tick + delays[i % delays.length]);
  for (let i = 1; i < receives.length; i++) receives[i] = Math.max(receives[i], receives[i - 1]);
  let count = 0, glide, previous, repeated = 0;
  for (let now = 4; now < 5000; now += 1000 / 60) {
    while (receives[count] <= now) {
      glide = stepGlide(glide, -1, 0, tick, tick, receives[count], count * tick);
      count++;
    }
    const x = Math.round(count * 32 + glideAt(glide, now)[0]);
    if (previous === undefined) assert(x > 0);
    else {
      assert(x >= previous && x <= count * 32);
      if (x === previous) repeated++;
    }
    previous = x;
  }
  assert(repeated < 20);
  assert.deepEqual(glideAt(glide, receives.at(-1) + 80), [0, 0]);
});

test('clocked turns begin at the confirmed corner', () => {
  const first = stepGlide(undefined, -1, 0, 50, 50, 0, 0);
  const turn = stepGlide(first, 0, -1, 50, 50, 25, 50);
  assert.deepEqual(glideAt(turn, 25), [0, -32]);
  assert.equal(glideAt(turn, 50)[1], -32 * (1 - 25 / 67.5));
});

test('jittery pixel-step cadences glide without premature stalls', () => {
  const tick = 50, tileMs = 170, step = 9 / 32;
  const times = [0, 50, 100, 165, 215, 265, 330, 380];
  let glide;
  for (let i = 0; i < times.length; i++) {
    glide = stepGlide(glide, step, 0, tileMs, tick, times[i], Math.floor(i * 53));
    if (i < times.length - 1) {
      const gap = times[i + 1] - times[i];
      // Slide should still be active right before typical next tick so rAF stays fluid.
      assert(glide.ms >= Math.min(gap, tick) - 2, `step ${i} ms=${glide.ms} gap=${gap}`);
    }
  }
});

test('Bresenham living-mob pixel steps preserve cadence continuity without jitter spikes', () => {
  const tick = 50, tileMs = 182;
  const strides = [8, 9, 9, 9, 8, 9, 9, 9, 8, 9];
  const velocities = [];
  let glide;
  for (let i = 0; i < strides.length; i++) {
    const t = i * 50;
    glide = stepGlide(glide, strides[i] / 32, 0, tileMs, tick, t, t);
    if (i >= 3) {
      assert(glide.authorityInterval !== undefined, `step ${i} lost authorityInterval`);
      assert(glide.phaseMin !== undefined && glide.phaseMax !== undefined, `step ${i} lost phase window`);
      velocities.push(Math.abs(glide.ox) / glide.ms);
    }
  }
  const minV = Math.min(...velocities), maxV = Math.max(...velocities);
  assert(maxV / minV <= 1.15, `expected smooth velocity across Bresenham 8/9 steps, got ratio ${(maxV / minV).toFixed(3)}`);
});

test('Bresenham living-mob pixel steps keep constant linear velocity under arrival jitter', () => {
  const tick = 50, tileMs = 182;
  const strides = [8, 9, 9, 9, 8, 9, 9, 9, 8, 9];
  const receives = [0, 50, 100, 158, 200, 256, 300, 355, 402, 450];
  const velocities = [];
  let glide;
  for (let i = 0; i < strides.length; i++) {
    glide = stepGlide(glide, strides[i] / 32, 0, tileMs, tick, receives[i], i * tick);
    if (i < strides.length - 1) {
      assert(receives[i] + glide.ms >= receives[i + 1], `step ${i} stalled before next arrival`);
    }
    if (i >= 3) velocities.push(Math.abs(glide.ox) / glide.ms);
  }
  const minV = Math.min(...velocities), maxV = Math.max(...velocities);
  assert(maxV / minV <= 1.02, `expected constant linear velocity under jitter, got ratio ${(maxV / minV).toFixed(4)}`);
});

test('fog grid packing and partial vs full xray visibility helpers match BYOND sight flags', () => {
  const baseView = { t: 'view', cx: 10, cy: 7, cz: 1, eyeId: 1, mobId: 1, rx: 1, ry: 1, screen: [],
    atoms: [], sightShade: '100', sightOpaque: '200' };
  const grid = buildFogGrid(baseView);
  assert(grid instanceof Uint8Array);
  assert.equal(grid.length, 3 * 3 * 4);
  // Without sightTurfOpaque, G falls back to R (sightOpaque) and B carries sightShade.
  // Cell 0 (0,0): R=0, G=0, B=255, A=255; Cell 1 (1,0): R=255, G=255, B=0, A=255
  assert.deepEqual([...grid.slice(0, 8)], [0, 0, 255, 255, 255, 255, 0, 255]);

  // With explicit sightTurfOpaque, movable-only opaque cells (smoke/doors) pack R=255, G=0.
  const smokeGrid = buildFogGrid({ ...baseView, sightOpaque: '300', sightTurfOpaque: '200' });
  assert(smokeGrid instanceof Uint8Array);
  assert.deepEqual([...smokeGrid.slice(0, 8)], [255, 0, 255, 255, 255, 255, 0, 255]);

  assert.equal(ordinaryEye(baseView), true);
  assert.equal(ordinaryEye({ ...baseView, sightFlags: SEE_MOBS }), false);

  assert.equal(isFullXray(0), false);
  assert.equal(isFullXray(SEE_MOBS | SEE_OBJS), false);
  assert.equal(isFullXray(SEE_TURFS), false);
  assert.equal(isFullXray(SEE_MOBS | SEE_OBJS | SEE_TURFS), true);
  assert.equal(isFullXray(SEE_THRU), true);

  assert.equal(xrayRevealsOp(2, undefined, SEE_MOBS), true);
  assert.equal(xrayRevealsOp(1, undefined, SEE_MOBS), false);
  assert.equal(xrayRevealsOp(1, undefined, SEE_OBJS), true);
  assert.equal(xrayRevealsOp(0, undefined, SEE_TURFS), false);
  assert.equal(xrayRevealsOp(1, 42, SEE_MOBS), true);
  assert.equal(xrayRevealsOp(2, undefined, SEE_THRU), false);

  // Under fogMode === 1 (SEE_TURFS dimmed architecture), SEE_OBJS and non-mob images
  // are already rendered dimmed inside RENDER_PLANE_GAME; only SEE_MOBS thermals pop through.
  assert.equal(xrayRevealsOp(1, undefined, SEE_TURFS | SEE_OBJS, 1), false);
  assert.equal(xrayRevealsOp(1, 42, SEE_TURFS | SEE_OBJS, 1), false);
  assert.equal(xrayRevealsOp(2, undefined, SEE_TURFS | SEE_MOBS, 1), true);
  assert.equal(xrayRevealsOp(1, 42, SEE_TURFS | SEE_MOBS, 1), true);
  assert.equal(xrayRevealsOp(1, undefined, SEE_OBJS, 0), true);
});

test('SS14 continuous item trajectory glides multi-tile moves, preserves diagonal arcs, and damps reversals', () => {
  // NO_STEPS (-1) and long teleports (>8 tiles) still snap cleanly.
  assert.equal(trajectoryGlide(undefined, -1, 0, -1, 50, 0), undefined);
  assert.equal(trajectoryGlide(undefined, -10, 0, 0, 50, 0), undefined);

  // Multi-tile move with glideSize == 0 smoothly glides instead of snapping.
  const thrown = trajectoryGlide(undefined, -3, -1, 0, 50, 100);
  assert.ok(thrown && thrown.curved);
  assert.deepEqual(glideAt(thrown, 100), [-96, -32]);
  assert.deepEqual(glideAt(thrown, 100 + thrown.ms), [0, 0]);
  let prevX = thrown.ox;
  for (let i = 1; i <= 20; i++) {
    const [sx, sy] = glideAt(thrown, 100 + (thrown.ms * i) / 20);
    assert(sx >= prevX - 1e-6 && sx <= 1e-6, `monotonic x failed: ${sx} vs ${prevX}`);
    assert(sy <= 1e-6, `overshoot y: ${sy}`);
    prevX = sx;
  }

  // Bresenham diagonal stair-step (East then North mid-glide) preserves C0 visual position without corner snap.
  const s1 = trajectoryGlide(undefined, -1, 0, 0, 50, 0);
  const midT = s1.ms * 0.45;
  const before = glideAt(s1, midT);
  assert(before[0] < -5);
  const s2 = trajectoryGlide(s1, 0, -1, 0, 50, midT);
  const atTurn = glideAt(s2, midT);
  assert(Math.abs(atTurn[0] - before[0]) < 1e-6, `corner snap: ${before[0]} -> ${atTurn[0]}`);
  assert(Math.abs(atTurn[1] + 32) < 1e-6);
  const q = glideAt(s2, midT + s2.ms * 0.25);
  assert(q[0] > atTurn[0] && q[0] < 1 && q[1] > atTurn[1] && q[1] < 0);
  assert.deepEqual(glideAt(s2, midT + s2.ms), [0, 0]);

  // 180° wall bounce damps previous velocity cleanly (no backwards overshoot).
  const east = trajectoryGlide(undefined, -1, 0, 0, 50, 0);
  const bounceT = east.ms * 0.3;
  const bounce = trajectoryGlide(east, 1, 0, 0, 50, bounceT);
  assert(bounce.ox > 0);
  for (let i = 1; i <= 20; i++) {
    const [sx] = glideAt(bounce, bounceT + (bounce.ms * i) / 20);
    assert(sx <= bounce.ox + 1e-6 && sx >= -1e-6, `reversal overshoot: ${sx}`);
  }
});

test('full-tile walking steps avoid step-2 slowdown brake and step-3 velocity surge', () => {
  const tick = 50, tileMs = 150;
  let glide;
  const velocities = [];
  for (let i = 0; i < 6; i++) {
    const t = i * 150;
    glide = stepGlide(glide, -1, 0, tileMs, tick, t, t);
    velocities.push(Math.abs(glide.ox) / glide.ms);
  }
  const minV = Math.min(...velocities), maxV = Math.max(...velocities);
  assert(maxV / minV <= 1.12, `expected smooth velocity across steps 1..6, got ratio ${(maxV / minV).toFixed(3)} (${velocities.map(v => v.toFixed(4)).join(', ')})`);
  assert(Math.abs(glide.ox) <= 40, `expected bounded offset, got ${glide.ox}`);
});

test('a rAF timestamp preceding a retarget samples the preceding leg exactly once', () => {
  let g = stepGlide(undefined, -1, 0, 150, 50, 10, 1000);
  for (let i = 1; i < 100; i++) {
    const t = 10 + i * 150;
    const next = stepGlide(g, -1, 0, 150, 50, t, 1000 + i * 150);
    for (const age of [0, 0.2, 4, 9, 16]) {
      assert(Math.abs(glideAt(next, t - age)[0] + 32 - glideAt(g, t - age)[0]) < 1e-8);
    }
    assert(!next.before.before);
    g = next;
  }
  assert.deepEqual(glideAt(g, g.t0 + g.ms + 1), [0, 0]);
});

test('early packets retain linear speed and a long pause resets phase', () => {
  let glide;
  const jitter = [0, 8, -5, 10, -8];
  for (let i = 0; i < 90; ++i) {
    const now = i * 150 + jitter[i % jitter.length];
    const next = stepGlide(glide, -1, 0, 150, 50, now, 10000 + i * 150);
    if (i >= 4) {
      assert(glide.t0 + glide.ms >= now);
      assert(Math.abs(-next.ox / next.ms - 32 / 150) < 0.003);
      assert(next.ms <= 200);
    }
    glide = next;
  }
  const fresh = stepGlide(glide, -1, 0, 150, 50, 30000, 40000);
  assert.equal(fresh.phaseMax, -10000); // Reset to current arrival phase
  assert.equal(fresh.authorityInterval, undefined);
  assert.equal(fresh.before, undefined);
});

test('diagonal stride rounding preserves both components at the retarget', () => {
  const a = stepGlide(undefined, -9 / 32, -8 / 32, 180, 50, 0, 0);
  const b = stepGlide(a, -8 / 32, -9 / 32, 180, 50, 45, 50);
  const [x, y] = glideAt(a, 45);
  assert(Math.abs(b.ox + 8 - x) < 1e-8 && Math.abs(b.oy + 9 - y) < 1e-8);
});

test('repeated whole tiles correct even a small metadata speed mismatch', () => {
  let g;
  for (let i = 0; i < 40; i++) {
    const now = 150 * i;
    g = stepGlide(g, -1, 0, 140, 50, now, now);
    if (i < 3) continue;
    assert(g.ms >= 150);
    assert(Math.abs(-g.ox / g.ms - 32 / 150) < 1e-6);
  }
});

test('trajectoryGlide holds constant linear velocity for Bresenham pixel mobs and walking NPCs', () => {
  // 1. Continuous pixel-stepped mob alternating Bresenham 10, 11, 10, 11 px/tick.
  const strides = [10, 11, 10, 11, 10, 11, 10, 11, 10, 11];
  let prev;
  for (let i = 0; i < strides.length; i++) {
    const t = i * 50;
    const now = t + [0, 3, -2, 4][i % 4];
    const g = trajectoryGlide(prev, -strides[i] / 32, 0, 10.5, 50, now, t, false);
    assert.ok(g && !g.curved, `pixel-stepped mob step ${i} must stay linear`);
    if (i >= 3) {
      const vStart = Math.abs(g.ox) / g.ms;
      assert(Math.abs(vStart - 10.5 / 50) < 0.015, `step ${i} speed drift: ${vStart}`);
      // Linear glide has constant velocity across the whole duration (no brake to zero).
      const p1 = glideAt(g, now + g.ms * 0.25)[0];
      const p2 = glideAt(g, now + g.ms * 0.75)[0];
      assert(Math.abs((p2 - p1) / (g.ms * 0.5) - vStart) < 1e-6);
    }
    prev = g;
  }

  // 2. 1-tile walking NPC (glideSize = 8 -> 200ms/tile) stays linear on straight runs,
  //    then switches smoothly to Cubic Hermite on a 90° turn mid-glide.
  let npc;
  for (let i = 0; i < 8; i++) {
    const t = i * 200;
    npc = trajectoryGlide(npc, -1, 0, 8, 50, t, t, false);
    assert.ok(npc && !npc.curved, `1-tile walking NPC step ${i} must stay linear`);
  }
  const turn = trajectoryGlide(npc, 0, -1, 8, 50, 7 * 200 + 100, 8 * 200, false);
  assert.ok(turn && turn.curved, '90-degree turn mid-glide must preserve Cubic Hermite arc');

  // 3. Within-tile pixel-only nudge keeps Cubic Hermite and pixelOnly flag.
  const nudge = trajectoryGlide(undefined, -8 / 32, 0, 8, 50, 100, 100, true);
  assert.ok(nudge && nudge.curved && nudge.pixelOnly);
});

test('sub-tile corner-funneling preserves small orthogonal glide residual while full-tile 90° turns drop it', () => {
  // 1. Sub-tile diagonal (10, -6) px followed at 50% progress by cardinal (10, 0) px:
  //    preserves the in-flight -3px Y residual instead of snapping it to 0 on a single frame.
  const tick1 = stepGlide(undefined, 10 / 32, -6 / 32, 160, 50, 0, 0);
  const midT = tick1.ms * 0.5;
  const rem = glideAt(tick1, midT);
  assert(Math.abs(rem[0] - 5) < 1e-6 && Math.abs(rem[1] + 3) < 1e-6, `unexpected mid residual: ${rem}`);

  const tick2 = stepGlide(tick1, 10 / 32, 0, 160, 50, midT, 50);
  assert(Math.abs(tick2.oy - rem[1]) < 1e-6 && Math.abs(tick2.oy + 3) < 1e-6,
    `expected preserved -3px Y residual, got oy=${tick2.oy}`);
  assert(Math.abs(tick2.ox - (10 + rem[0])) < 1e-6);
  assert.deepEqual(glideAt(tick2, midT + tick2.ms), [0, 0]);

  // 2. Large (>12px) orthogonal residual still drops on a sub-tile turn.
  const big = stepGlide(undefined, 1, 0, 200, 50, 0, 0);
  const bigT = big.ms * 0.4; // rem_x = 19.2px > 12px
  assert(Math.abs(glideAt(big, bigT)[0]) > 12);
  const smallY = stepGlide(big, 0, 10 / 32, 160, 50, bigT, 50);
  assert.equal(smallY.ox, 0);

  // 3. Full-tile 90° turn (32, 0) -> (0, 32) cleanly drops orthogonal X residual even when <= 12px.
  const fullX = stepGlide(undefined, 1, 0, 50, 50, 0, 0);
  const turnT = fullX.ms * 0.75; // rem_x = 8px <= 12px
  assert(Math.abs(glideAt(fullX, turnT)[0]) <= 12);
  const fullY = stepGlide(fullX, 0, 1, 50, 50, turnT, 50);
  assert.equal(fullY.ox, 0);
  assert.equal(fullY.oy, 32);
});
