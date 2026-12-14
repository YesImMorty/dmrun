import assert from 'node:assert/strict';
import { test } from 'node:test';
import { canvasSurfaceClip, clipFilteredSurface, drawSubmapFrame, particleSurfaceClip, placeParticleClip, shiftSurfaceClip, submapClip, withSurfaceClip } from '../dist/submap-renderer.js';
import { packSpriteVertices, sameSpriteClip, spriteScissor, SPRITE_FLOATS, SPRITE_STRIDE } from '../dist/gpu-types.js';
import { loadFonts, maptextRevision, MaptextLayer } from '../dist/maptext.js';
import { ParticleEmitter } from '../dist/particles.js';
import { flatten, flattenState, TILE } from '../dist/sprites.js';
import { subMapFitBox, subMapOps } from '../dist/view.js';

const spec = { id: 1, width: 100, height: 100, spawning: 0, lifespan: 2, velocity: [200, 0] };
const emitters = new Map([[8, new ParticleEmitter(spec, 0)], [9, new ParticleEmitter(spec, 0)]]);
const screen = [
  [8, 'tiny:1,1', 'first', { i: 'owner.dmi', particles: spec }],
  [9, 'other:3,2', 'second', { i: 'owner.dmi', particles: spec }],
];

flattenState.particles = (owner, particle, base, seq, ops) => {
  const clip = { ...base, px: base.px + (TILE - particle.width) / 2,
    py: base.py + (TILE - particle.height) / 2, w: particle.width, h: particle.height };
  for (const p of emitters.get(owner).particles) {
    ops.push({ ...base, icon: 'spark.dmi', px: p.position[0], py: p.position[1], seq: seq.n++, clip });
  }
  return clip;
};

try {
  const state = (id) => {
    const ops = subMapOps(screen).get(id);
    return {
      surface: ops.filter(op => op.particleSurface).map(op => [op.clip.abs, op.clip.px, op.clip.py, op.clip.w, op.clip.h]),
      particles: ops.filter(op => op.icon === 'spark.dmi').map(op => op.px),
      fit: ops.map(op => subMapFitBox(op, op.icon === 'owner.dmi' ? 32 : 1, op.icon === 'owner.dmi' ? 32 : 1)).filter(Boolean),
    };
  };
  const first = { surface: [[[0, 0], -34, -34, 100, 100]], particles: [], fit: [[0, 0, 32, 32], [-34, -34, 100, 100]] };
  const second = { surface: [[[64, 32], -34, -34, 100, 100]], particles: [], fit: [[64, 32, 32, 32], [30, -2, 100, 100]] };
  assert.deepEqual(state('tiny'), first);
  assert.deepEqual(state('other'), second);

  const emitter = emitters.get(8);
  emitter.burst(1, 0);
  assert.deepEqual(state('tiny'), { ...first, particles: [0] });
  emitter.advance(100);
  assert.deepEqual(state('tiny'), { ...first, particles: [200] });
  assert.deepEqual(state('other'), second);
  emitter.advance(200);
  assert.deepEqual(state('tiny'), first);

  const main = [];
  emitter.burst(1, 200);
  flatten([8, 0, 0, 3, 'first', screen[0][3]], main, { n: 0 });
  assert.equal(main.filter(op => op.particleSurface).length, 0);
  assert.equal(main.filter(op => op.icon === 'spark.dmi').length, 1);
  screen[0][3] = { i: 'owner.dmi' };
  assert.deepEqual(state('tiny'), { surface: [], particles: [], fit: [[0, 0, 32, 32]] });
} finally {
  flattenState.particles = null;
}
console.log('PASS particle surfaces stay fixed inside their secondary maps');

test('a single multi-tile canvas fits its root without shifting a scaled character (#213)', () => {
  for (const [size, scale] of [[32, .8], [32, 1], [32, 1.1], [64, 1.11], [64, 1.5], [96, 2]]) {
    const ops = subMapOps([[31, 'portrait_[0x23]:1,1', 'avatar', {
      i: 'canvas.dmi', u: [{ i: 'shade.dmi', x: -28, y: -40 }],
      o: [{ i: 'actor.dmi', x: (size - 32) / 2, tr: [scale, 0, 0, 0, scale, (scale - 1) * 16] }],
    }]]).get('portrait_[0x23]');
    const base = ops.find(op => op.icon === 'canvas.dmi');
    const body = ops.find(op => op.icon === 'actor.dmi');
    const fit = subMapFitBox(base, size, size);
    assert.deepEqual(fit, [0, 0, size, size]);
    if (size > 32) assert.equal(ops.filter(op => op.submapRoot).length, 1);
    assert.deepEqual(subMapFitBox(ops.find(op => op.icon === 'shade.dmi'), 128, 128), [0, 0, 32, 32]);
    const ctx = recordingContext();
    let center, matrix;
    ctx.translate = (...v) => { center = v; };
    ctx.transform = (...v) => { matrix = v; };
    drawSubmapFrame(ctx, { op: body, ic: { img: {}, meta: { w: 32, h: 32 } },
      sx: 0, sy: 0, x: body.abs[0] + body.px, y: body.abs[1] + body.py }, fit[0], fit[3], () => null);
    const zoom = 192 / fit[2];
    assert.equal((center[0] + matrix[4]) * zoom, 96, 'horizontal center');
    assert.ok(Math.abs((center[1] + matrix[5] + matrix[3] * 16) * zoom - 192) < 1e-6, 'feet stay anchored');
    assert.equal(ctx.draws.length, 1);
  }
  const offset = subMapOps([[4, 'device:1,1', '', { i: 'big.dmi', x: -16 }]]).get('device')[0];
  assert.deepEqual(subMapFitBox(offset, 64, 64), [0, 0, 32, 32]);
  const range = subMapOps([[5, 'map:1,1 to 2,1', '', { i: 'wide.dmi' }]]).get('map');
  assert.equal(range.length, 2);
  for (const op of range) assert.equal(subMapFitBox(op, 64, 64)[2], 32);
});

test('subMapFitBox uses tile-grid screen_loc base extents and ignores child pixel_x/pixel_y & oversized overhang (#198-6)', () => {
  // 7x7 camera viewport (tiles 1,1..7,7 -> 0..224px) with an east-wall firealarm at px=+26
  // and a 64x64 machine at px=-16 on the rightmost turf (abs=[192,96]).
  const cameraScreen = [
    [1, 'cam1984:1,1', 'floor_sw', { i: 'floor.dmi' }],
    [2, 'cam1984:7,4', 'floor_e', {
      i: 'floor.dmi',
      o: [
        { i: 'firealarm.dmi', x: 26, y: 0 },
        { i: 'big_machine.dmi', x: -16, y: 0 },
      ],
    }],
    [3, 'cam1984:7,7', 'floor_ne', { i: 'floor.dmi' }],
  ];
  const ops = subMapOps(cameraScreen).get('cam1984');
  let [x0, y0, x1, y1] = [Infinity, Infinity, -Infinity, -Infinity];
  for (const op of ops) {
    const w = op.icon === 'big_machine.dmi' ? 64 : 32;
    const h = op.icon === 'big_machine.dmi' ? 64 : 32;
    const fit = subMapFitBox(op, w, h);
    assert.ok(fit);
    const [fx, fy, fw, fh] = fit;
    x0 = Math.min(x0, Math.floor(fx / TILE) * TILE);
    y0 = Math.min(y0, Math.floor(fy / TILE) * TILE);
    x1 = Math.max(x1, Math.ceil((fx + fw) / TILE) * TILE);
    y1 = Math.max(y1, Math.ceil((fy + fh) / TILE) * TILE);
  }
  // Rightmost boundary stays strictly at 7 * 32 = 224 (not expanded to 256 by firealarm px=+26 or 64x64 overhang).
  assert.deepEqual([x0, y0, x1, y1], [0, 0, 224, 224]);
  // Fallback to full sprite bounds when no tile/screen base rect exists.
  assert.deepEqual(subMapFitBox({ px: 10, py: -4, tx: 0, ty: 0 }, 48, 48), [10, -4, 48, 48]);
});

const owner = { id: 8, tx: 0, ty: 0, abs: [6, 3], transform: [1, -1, 2, 1, 1, 4] };

function recordingContext() {
  const path = [], stack = [], draws = [];
  return {
    path, stack, draws, saves: 0, restores: 0, globalAlpha: 1, globalCompositeOperation: 'source-over',
    save() { this.saves++; stack.push([this.globalAlpha, this.globalCompositeOperation]); },
    restore() { this.restores++; [this.globalAlpha, this.globalCompositeOperation] = stack.pop(); },
    beginPath() { path.length = 0; }, moveTo(...p) { path.push(p); }, lineTo(...p) { path.push(p); },
    closePath() {}, fill() {}, rect(...p) { path.push(p); }, clip() {}, translate() {}, transform() {},
    drawImage(...args) { draws.push(args); },
  };
}

test('rotated owner keeps exact clipped edges in submap, nested Canvas and GPU coordinates', () => {
  const clip = particleSurfaceClip(owner, 10, 8, 8, 4);
  assert.deepEqual([clip.px, clip.py, clip.w, clip.h], [6, 6, 12, 12]);
  const gpuClip = placeParticleClip(clip, 12, 9);
  const canvasClip = submapClip({ clip }, 2, 40);
  assert.deepEqual(canvasSurfaceClip(gpuClip, 40, 2), canvasClip);
  const ctx = recordingContext();
  withSurfaceClip(ctx, canvasClip, () => {});
  assert.deepEqual(ctx.path, [[14, 31], [22, 23], [18, 19], [10, 27]]);
  const local = shiftSurfaceClip(gpuClip, 3, 5);
  assert.deepEqual(local.slice(0, 4), [9, 4, 12, 12]);
  assert.deepEqual(local.slice(4), gpuClip.slice(4));
  assert.ok(sameSpriteClip(local, [...local]));
  assert.equal(sameSpriteClip(local, local.slice(0, 4)), false);
  const mirrored = particleSurfaceClip({ ...owner, transform: [-2, 0, 0, 0, 1, 0] }, 0, 0, 8, 4);
  assert.deepEqual(placeParticleClip(mirrored, -8, -2), [-8, -2, 16, 4]);
  const shear = particleSurfaceClip({ ...owner, transform: [1, 1, -2, 0, -1, 3] }, 0, 0, 8, 4);
  assert.deepEqual(placeParticleClip(shear, shear.px, shear.py), [-8, 1, 12, 4, 0, 4, 8, 0, 4, -4]);
  assert.deepEqual(spriteScissor([0.25, 0.25, 0, 0], 16, 16), [0, 0, 0, 0]);
  assert.deepEqual(spriteScissor([0.75, -1, 2, 5], 3, 3), [1, 0, 2, 3]);
  const singular = particleSurfaceClip({ ...owner, transform: [1, 2, 0, 2, 4, 0] }, 0, 0, 8, 4);
  assert.equal(singular.w * singular.h, 0);

  // A sprite covering the AABB protrudes beyond the diamond. A fragment
  // interpolates (u*w,v*w,w); both backends discard outside [0,w]^2.
  const data = new Float32Array(SPRITE_FLOATS);
  const sp = { image: {}, x: 12, y: 9, width: 12, height: 12, alpha: 1, blend: 0, clip: gpuClip };
  packSpriteVertices(data, 0, sp, 0, 1 / 16, 1 / 16);
  const vertex = i => [...data.slice(i * SPRITE_STRIDE + 27, (i + 1) * SPRITE_STRIDE)];
  assert.deepEqual(vertex(0), [-0.25, 0.5, 1]);
  const corners = [16, 9, 1, 48, 34, 2, 36, 39, 3, 80, 84, 4];
  packSpriteVertices(data, 0, { ...sp, corners }, 0, 1 / 16, 1 / 16);
  assert.deepEqual(vertex(0), [0, 0, 1]);
  assert.deepEqual(vertex(1), [2, 0, 2]);
  assert.deepEqual(vertex(5), [4, 4, 4]);
  packSpriteVertices(data, 0, { ...sp, clip: undefined }, 0, 1 / 16, 1 / 16);
  assert.equal(vertex(0)[2], 0, 'reusing a vertex buffer clears the clip');
});

function globals(t, values) {
  for (const [name, value] of Object.entries(values)) {
    const old = Object.getOwnPropertyDescriptor(globalThis, name);
    Object.defineProperty(globalThis, name, { configurable: true, writable: true, value });
    t.after(() => old ? Object.defineProperty(globalThis, name, old) : delete globalThis[name]);
  }
}

test('filtered submap leaves, early returns and exceptions all balance the Canvas stack', t => {
  const ctx = recordingContext();
  globals(t, { document: { createElement: () => ({ getContext: () => ({
    drawImage() {}, getImageData: () => ({ data: [] }), putImageData() {},
  }) }) } });
  const clip = particleSurfaceClip(owner, 10, 8, 8, 4);
  const frame = { op: { clip, colors: [], filters: [{ type: 'blur' }], alpha: 0.5, blend: 2 },
    x: 0, y: 0, sx: 0, sy: 0, ic: { img: { src: 'spark' }, meta: { w: 1, h: 1 } } };
  const filtered = { canvas: {}, x: 3, y: 4 };
  drawSubmapFrame(ctx, frame, 2, 40, (op, img, w, h, x, y, clipFor) => {
    assert.deepEqual(clipFor(op, 3, 7), submapClip(op, 5, 33));
    return filtered;
  });
  assert.deepEqual(ctx.draws, [[filtered.canvas, 3, 4]]);
  drawSubmapFrame(ctx, frame, 2, 40, () => null);
  assert.equal(ctx.draws.length, 2);
  assert.throws(() => drawSubmapFrame(ctx, frame, 2, 40, () => { throw Error('filter failed'); }), /filter failed/);
  withSurfaceClip(ctx, submapClip(frame.op, 2, 40), () => {
    assert.throws(() => withSurfaceClip(ctx, [0, 0, 1, 1], () => { throw Error('inner'); }), /inner/);
  });
  withSurfaceClip(ctx, [0, 0, 0, 1], () => assert.fail('empty clip drew'));
  frame.op.clip = undefined;
  frame.op.filters = [];
  drawSubmapFrame(ctx, frame, 2, 40, () => assert.fail('unfiltered leaf requested its filters'));
  let masked = false;
  ctx.fill = () => {
    assert.equal(ctx.globalCompositeOperation, 'destination-in');
    assert.equal(ctx.globalAlpha, 1);
    masked = true;
  };
  clipFilteredSurface(ctx, [0, 0, 3, 4]);
  assert.equal(masked, true);
  assert.equal(ctx.stack.length, 0);
  assert.equal(ctx.saves, ctx.restores);
  assert.equal(ctx.globalAlpha, 1);
  assert.equal(ctx.globalCompositeOperation, 'source-over');
});

// Minimal sfnt name table with English and localized UTF-16 family records.
function fontData(entries) {
  const strings = entries.map(([, , text]) => Buffer.from(text, 'utf16le').swap16());
  const size = 6 + entries.length * 12, length = size + strings.reduce((sum, s) => sum + s.length, 0);
  const buf = new ArrayBuffer(28 + length), view = new DataView(buf);
  view.setUint32(0, 0x00010000);
  view.setUint16(4, 1);
  view.setUint32(12, 0x6e616d65);
  view.setUint32(20, 28);
  view.setUint32(24, length);
  view.setUint16(30, entries.length);
  view.setUint16(32, size);
  let offset = 0;
  entries.forEach(([id, language], n) => {
    const at = 34 + n * 12;
    for (const [i, v] of [3, 1, language, id, strings[n].length, offset].entries()) view.setUint16(at + i * 2, v);
    new Uint8Array(buf, 28 + size + offset).set(strings[n]);
    offset += strings[n].length;
  });
  return buf;
}

test('skin fonts settle once, invalidate a cold raster and report recoverable errors by file', async t => {
  const fonts = [], warnings = [], requests = [];
  const bytes = fontData([[16, 0x409, 'Fusion Pixel'], [16, 0x804, '缝合像素'], [1, 0x409, 'Fusion Pixel Regular']]);
  const fullNameOnly = fontData([[4, 0x409, 'Map Condensed']]);
  let finishFace;
  const gate = new Promise(resolve => { finishFace = resolve; });
  let online = false;
  globals(t, {
    document: { fonts: { add: f => fonts.push(f.family) } },
    fetch: async url => {
      requests.push(url);
      if (url.endsWith('retry.ttf') && !online) return { ok: false, status: 404 };
      const data = url.endsWith('corrupt.ttf') ? new ArrayBuffer(2) : url.endsWith('retry.ttf') ? fullNameOnly : bytes;
      return { ok: true, arrayBuffer: async () => data };
    },
    FontFace: class {
      constructor(family) { this.family = family; }
      async load() { await gate; return this; }
    },
  });
  t.mock.method(console, 'warn', (...args) => warnings.push(args.map(String).join(' ')));
  const layer = new MaptextLayer({}, () => {});
  layer.rasterFast = () => ({ canvas: { font: fonts.at(-1) ?? 'fallback' }, x: 0, y: 0 });
  const request = { html: '冷启动', w: 30, h: 12 };
  const cold = layer.raster(request);
  assert.equal(cold.canvas.font, 'fallback');
  const revision = maptextRevision(), ready = [];
  const notify = () => ready.push(maptextRevision());
  const url = p => '/rsc/' + p;
  const pending = loadFonts(['fusion.ttf', 'fusion.ttf', 'corrupt.ttf', 'retry.ttf'], url, notify);
  const shared = loadFonts(['fusion.ttf'], url);
  assert.deepEqual(ready, []);
  finishFace();
  await Promise.all([pending, shared]);
  assert.equal(requests.filter(p => p.endsWith('fusion.ttf')).length, 1);
  assert.deepEqual(fonts, ['Fusion Pixel', '缝合像素', 'Fusion Pixel Regular']);
  assert.deepEqual(ready, [revision + 1]);
  assert.equal(warnings.length, 2);
  assert.ok(warnings.some(w => w.includes('retry.ttf') && w.includes('404')));
  assert.ok(warnings.some(w => w.includes('corrupt.ttf')));
  assert.equal(layer.raster(request).canvas.font, 'Fusion Pixel Regular');
  await loadFonts(['fusion.ttf'], url, notify);
  assert.equal(ready.length, 1);
  online = true;
  await loadFonts(['retry.ttf'], url, notify);
  assert.deepEqual(ready, [revision + 1, revision + 2]);
  assert.equal(fonts.at(-1), 'Map Condensed');
});

test('wrapped CJK preserves ideographic space and whole graphemes, with a single CSS-width stroke', t => {
  const text = '你\u{E0100}界\u3000𠀀', firstLine = '你\u{E0100}界';
  const valid = new Set([0, 3, firstLine.length, firstLine.length + 1, text.length]);
  const calls = [];
  const ctx = {
    globalAlpha: 1, scale(x, y) { calls.push(['scale', x, y]); },
    measureText: () => ({ actualBoundingBoxAscent: 8, actualBoundingBoxDescent: 2 }),
    fillText: str => calls.push(['fill', str]),
    strokeText(str) { calls.push(['stroke', str, this.lineWidth, this.lineJoin]); },
  };
  const style = {
    backgroundImage: 'none', borderTopStyle: 'none', borderBottomStyle: 'none', borderRightStyle: 'none', borderLeftStyle: 'none',
    transform: 'none', display: 'inline', position: 'static', opacity: '1', textShadow: 'none', whiteSpace: 'normal',
    fontSize: '10px', fontFamily: 'Fusion Pixel', fontWeight: '400', fontStyle: 'normal',
    getPropertyValue: k => ({ '-webkit-text-stroke-width': '1px', '-webkit-text-stroke-color': 'black', 'paint-order': 'stroke fill' }[k] ?? ''),
  };
  const textNode = { nodeType: 3, textContent: text, data: text };
  const parent = { tagName: 'SPAN', childNodes: [textNode] };
  textNode.parentElement = parent;
  const rect = { left: 0, top: 0, width: 20, height: 10 };
  const probe = { style: {}, childNodes: [parent], scrollWidth: 20, scrollHeight: 20, getBoundingClientRect: () => ({ ...rect, height: 20 }),
    replaceChildren() {}, querySelectorAll: () => [parent], remove() {} };
  let from = 0, to = text.length;
  const range = {
    selectNodeContents() { from = 0; to = text.length; },
    setStart(node, at) { assert.ok(valid.has(at)); from = at; },
    setEnd(node, at) { assert.ok(valid.has(at)); to = at; },
    getClientRects: () => from < firstLine.length && to > firstLine.length ? [rect, rect] : [rect],
  };
  globals(t, {
    document: {
      createElement: tag => tag === 'canvas' ? { getContext: () => ctx } : probe,
      createTreeWalker() { let next = textNode; return { nextNode() { const n = next; next = null; return n; } }; },
      createRange: () => range,
    },
    getComputedStyle: () => style, Node: { TEXT_NODE: 3 }, NodeFilter: { SHOW_TEXT: 4 },
  });
  const layer = new MaptextLayer({ append() {} }, () => ({}));
  assert.ok(layer.raster({ html: text, w: 20, h: 20 }));
  assert.deepEqual(calls, [
    ['scale', 2, 2],
    ['stroke', firstLine, 1, 'round'], ['fill', firstLine],
    ['stroke', '\u3000𠀀', 1, 'round'], ['fill', '\u3000𠀀'],
  ]);
});
