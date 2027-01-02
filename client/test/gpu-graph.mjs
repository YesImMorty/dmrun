import assert from 'node:assert/strict';
import { test } from 'node:test';
import { GLPlaneGraph, compileGPUFilters, gpuBlendFallback, preflightGPUGraph } from '../dist/gl-graph.js';
import { colorMatrix } from '../dist/color.js';
import { GLCompositor, displaceCanvas } from '../dist/gl-compositor.js';
import { WebGPUCompositor } from '../dist/wgpu-compositor.js';
import { GLTextures } from '../dist/gl-textures.js';
import { displacementRegion, scaleGPUSprite } from '../dist/gpu-types.js';
import { classifyGpuTier } from '../dist/gpu-info.js';
import { coalesceNonOverlappingSpriteBlends, scaledRelayContentBounds, relayBoundsClip } from '../dist/gpu-sprite-bounds.js';
import { filterSources, RenderRevisions } from '../dist/render-cache.js';
import { icons, rawPixels, SceneAtlasPrefetch } from '../dist/sprites.js';

const file = 'icons/shift.dmi';
const iconFilter = { type: 'displace', icon: file };
const surface = (width, height) => ({ width, height, premultiplied: false });
const plane = (filters = [], operations = []) => ({ id: 1, filters, operations });
const compiled = compileGPUFilters([iconFilter], () => undefined).value;
const region = { image: surface(8, 12), uv: [0, 0.75, 0.5, 1] };

test('WebGL map timing polls completed queries only while telemetry is open', t => {
  const timer = { TIME_ELAPSED_EXT: 1, GPU_DISJOINT_EXT: 2 }, query = {};
  const gl = { getExtension: t.mock.fn(() => timer), getQuery: () => null,
    createQuery: () => query, beginQuery: t.mock.fn(), endQuery: t.mock.fn(), deleteQuery: t.mock.fn(),
    QUERY_RESULT_AVAILABLE: 3, QUERY_RESULT: 4, getParameter: () => false,
    getQueryParameter: (_, p) => p === 3 ? true : 4_500_000 };
  const gpu = Object.assign(Object.create(GLCompositor.prototype), { gl, lastTimerAt: -Infinity });
  gpu.beginFrame(false);
  assert.equal(gl.getExtension.mock.callCount(), 0);
  gpu.beginFrame(true);
  gpu.endFrame();
  gpu.beginFrame(true);
  assert.equal(gl.beginQuery.mock.callCount(), 1);
  gpu.lastTimerAt = -Infinity;
  gpu.beginFrame(true);
  assert.equal(gpu.lastGpuMs, 4.5);
  assert.equal(gl.deleteQuery.mock.callCount(), 1);
  gpu.endFrame();
  assert.equal(gl.endQuery.mock.callCount(), 2);
});

test('WebGPU timestamps include offscreen passes and present, with one query pair per sampled frame', () => {
  const gpu = Object.assign(Object.create(WebGPUCompositor.prototype), {
    timestampQuery: {}, timestampBusy: false, lastTimestampAt: -Infinity,
  });
  gpu.beginFrame();
  assert.deepEqual(gpu.timestampWrites(), {
    querySet: gpu.timestampQuery, beginningOfPassWriteIndex: 0, endOfPassWriteIndex: undefined,
  });
  assert.equal(gpu.timestampWrites(), undefined);
  assert.deepEqual(gpu.timestampWrites(true), {
    querySet: gpu.timestampQuery, beginningOfPassWriteIndex: undefined, endOfPassWriteIndex: 1,
  });
  gpu.beginFrame();
  assert.deepEqual(gpu.timestampWrites(true), {
    querySet: gpu.timestampQuery, beginningOfPassWriteIndex: 0, endOfPassWriteIndex: 1,
  });
  gpu.timestampBusy = true;
  gpu.beginFrame();
  assert.equal(gpu.timestampWrites(true), undefined);
});

function backend() {
  const calls = [];
  return {
    kind: 'webgpu', calls, deviceLost: false,
    create(w, h) { calls.push(['create', w, h]); return surface(w, h); },
    destroy(s) { calls.push(['destroy', s]); },
    displace(...args) { calls.push(['displace', ...args]); },
    upload(...args) { calls.push(['upload', ...args]); },
    uploadImage(...args) { calls.push(['uploadImage', ...args]); },
    clear(t) { t.premultiplied = false; }, blend() {},
    sprites(t) { t.premultiplied = true; },
    unpremultiply(t) { t.premultiplied = false; },
    premultiply(t) { t.premultiplied = true; },
  };
}

test('GPU tiers prioritize software and fallback adapters over hardware names', () => {
  for (const renderer of ['Google SwiftShader (NVIDIA)', 'llvmpipe', 'softpipe', 'lavapipe',
    'Microsoft Basic Render Driver', 'WARP', 'Software Renderer', 'Canvas']) {
    assert.equal(classifyGpuTier(renderer), 'software', renderer);
  }
  for (const renderer of ['NVIDIA GeForce RTX 4070', 'Radeon RX 7800 XT', 'Intel Arc A770 Graphics', 'Intel Arc B580 Graphics',
    'intel xe-hpg', 'intel xe2-hpg']) {
    assert.equal(classifyGpuTier(renderer), 'discrete', renderer);
  }
  for (const renderer of ['ANGLE (Intel UHD Graphics 770)', 'Mesa Intel(R) Graphics', 'AMD Radeon(TM) Graphics', 'Apple M4',
    'intel gen-12lp', 'intel gen-11', 'intel gen-9', 'intel xe-lpg', 'intel xe2-lpg']) {
    assert.equal(classifyGpuTier(renderer), 'integrated', renderer);
  }
  assert.equal(classifyGpuTier('NVIDIA GeForce', true), 'software');
  assert.equal(classifyGpuTier('WebKit WebGL', false), 'unknown');
  assert.equal(classifyGpuTier(''), 'unknown');
});

test('Original composites straight-alpha WebGL planes into one opaque world surface without post passes', () => {
  const gpu = backend();
  gpu.kind = 'webgl';
  gpu.blendOpaque = (...args) => gpu.calls.push(['opaque', ...args]);
  gpu.blend = () => assert.fail('Unexpected blend into a second framebuffer');
  gpu.post = () => assert.fail('Unexpected post-processing pass');
  gpu.present = (...args) => gpu.calls.push(['present', ...args]);
  const graph = new GLPlaneGraph(gpu, 8, 8);
  const frame = graph.render([
    { id: 0, target: 'world', world: true, operations: [] },
    { id: 1, lighting: true, blend: 4, operations: [] },
    { id: 2, target: 'hud', overlay: true, operations: [] },
  ]);
  graph.present(frame, frame);
  const blends = gpu.calls.filter(([operation]) => operation === 'opaque');
  assert.deepEqual(blends.map(([, , , mode]) => mode), [0, 4, 0]);
  assert.ok(blends.every(([, target]) => target === frame));
  assert.deepEqual(gpu.calls.at(-1), ['present', frame, frame, false]);
  assert.equal(gpu.calls.filter(([operation]) => operation === 'create').length, 4);
  graph.dispose();
});

test('HiDPI text stays in physical surfaces through a group, render target, and relay', () => {
  const gpu = backend(), graph = new GLPlaneGraph(gpu, 100, 80);
  gpu.sprites = (target, sprites, clear, sx = 1, sy = 1) => { target.premultiplied = true; gpu.calls.push(['sprites', target, sprites.map(sp => scaleGPUSprite(sp,sx,sy))]); };
  gpu.color = (target, source) => gpu.calls.push(['color', target, source]);
  gpu.blend = (target, source, destination) => gpu.calls.push(['blend', target, source, destination]);
  const raster = surface(36, 24);
  const group = { type: 'group', width: 16, height: 12, x: 5, y: 7, cacheKey: 'text', operations: [
    { type: 'sprites', sprites: [{ image: raster, x: 1, y: 2, width: 12, height: 8, alpha: 1, blend: 0 }] },
  ] };
  const planes = [
    { id: 0, operations: [], revision: 1 },
    { id: 1, hiDpi: true, target: '*text', operations: [group], revision: 2 },
    { id: 2, hiDpi: true, operations: [{ type: 'relay', source: 1, blend: 0, x: 1 }], revision: 3 },
  ];
  const size = ({ width, height }) => [width, height];
  for (const [width, height] of [[250, 240], [300, 320]]) {
    gpu.calls.length = 0;
    const result = graph.tryRender(planes, undefined, { width, height });
    assert.ok(result.ok);
    assert.deepEqual(size(result.value), [width, height]);
    const [groupDraw, planeDraw, relayDraw] = gpu.calls.filter(([op]) => op === 'sprites');
    assert.deepEqual(size(groupDraw[1]), [16 * width / 100, 12 * height / 80]);
    const [text] = groupDraw[2];
    assert.equal(text.image, raster);
    assert.deepEqual([text.x, text.y, text.width, text.height], [width / 100, 2 * height / 80, 12 * width / 100, 8 * height / 80]);
    assert.deepEqual(size(planeDraw[1]), [width, height]);
    assert.deepEqual(size(relayDraw[1]), [width, height]);
    assert.deepEqual(size(relayDraw[2][0].image), [width, height]);
    for (const image of [planeDraw[2][0].image, relayDraw[2][0].image]) {
      assert.equal(image.premultiplied, true);
      assert.equal(image.smooth, true);
    }
    const blends = gpu.calls.filter(([op]) => op === 'blend');
    assert.equal(blends.length, 1);
    const [composite] = blends;
    assert.deepEqual(composite.slice(1).map(size), [[width, height], [width, height], [width, height]]);
  }
  graph.dispose();
});

test('a color-filtered text plane resamples translucent edges in premultiplied space', () => {
  const gpu = backend(), graph = new GLPlaneGraph(gpu, 2, 1);
  const identity = [1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1, 0,0,0,0];
  const text = { ...surface(2, 1), premultiplied: true, smooth: true, pixel: [1, 1, 1, 1] };
  const toStraight = (rgba, premultiplied) => rgba.map((value, i) => i < 3 && premultiplied ? value / rgba[3] : value);
  gpu.sprites = (target, [sprite]) => {
    const { image, x } = sprite;
    // The relay moves the white glyph half a texel toward its transparent neighbor.
    const mixed = image.pixel.map(value => value * (x === 0.5 && image.smooth ? 0.5 : 1));
    const straight = toStraight(mixed, image.premultiplied);
    target.pixel = straight.map((value, i) => i < 3 ? value * mixed[3] : value);
    target.premultiplied = true;
  };
  gpu.color = (target, source) => {
    target.pixel = toStraight(source.pixel, source.premultiplied);
    target.premultiplied = false;
  };
  gpu.premultiply = (target, source) => {
    target.pixel = source.pixel.map((value, i) => i < 3 ? value * source.pixel[3] : value);
    target.premultiplied = true;
  };
  gpu.blend = (target, source) => { target.pixel = [...source.pixel]; };
  const planes = [
    { id: 1, hiDpi: true, target: '*text', color: identity, operations: [
      { type: 'sprites', sprites: [{ image: text, x: 0, y: 0, width: 2, height: 1, alpha: 1, blend: 0 }] },
    ] },
    { id: 2, hiDpi: true, operations: [{ type: 'relay', source: 1, blend: 0, x: 0.5 }] },
  ];
  const result = graph.tryRender(planes);
  assert.ok(result.ok);
  // 50% white over black is half brightness. Straight-alpha interpolation
  // would halve the RGB too and produce a quarter-bright edge.
  assert.deepEqual(result.value.pixel, [0.5, 0.5, 0.5, 0.5]);
  graph.dispose();
});

test('file displacement and render-source precedence are preserved by the wire compiler', () => {
  assert.deepEqual(compiled, [{ ...iconFilter, x: 0, y: 0, size: 32, flags: 0 }]);
  const wire = { ...iconFilter, x: -2.5, y: 1, flags: 1, size: 7, render_source: '*warp' };
  assert.deepEqual(compileGPUFilters([wire], name => name === '*warp' ? 0 : undefined).value,
    [{ type: 'displace', source: 0, x: -2.5, y: 1, flags: 1, size: 7 }]);
  assert.equal(compileGPUFilters([wire], () => undefined).reason.code, 'missing_resource');
  assert.equal(preflightGPUGraph([plane(compiled)], path => path === file), null);
  assert.equal(preflightGPUGraph([plane(compiled)], () => false).code, 'missing_resource');
});

test('a pending alpha-mask file leaves the remaining filter chain intact', () => {
  const mask = { type: 'alpha', icon: file, x: 2, y: -1, flags: 3 };
  const blur = { type: 'blur', size: 4 };
  assert.deepEqual(compileGPUFilters([mask, blur], () => undefined, () => null).value, [blur]);
  assert.deepEqual(compileGPUFilters([mask, blur], () => undefined, () => 0).value, [
    { type: 'mask', source: 0, x: 2, y: -1, inverse: true, swap: true },
    blur,
  ]);
  const named = { ...mask, render_source: '*mask' };
  assert.equal(compileGPUFilters([named], () => undefined, () => null).reason.detail, '*mask');
});

test('layer filters center the second image and apply blend mode to the top image', () => {
  const gpu = backend(), graph = new GLPlaneGraph(gpu, 10, 8);
  gpu.sprites = (_target, sprites) => gpu.calls.push(['sprites', sprites]);
  const wire = { type: 'layer', icon: file, x: 2, y: -1, blend_mode: 4, color: '#ff0000' };
  const imagePlane = { id: 2, width: 4, height: 2, target: '*layer', operations: [] };
  for (const flags of [0, 2]) {
    gpu.calls.length = 0;
    const result = compileGPUFilters([{ ...wire, flags }], () => undefined, () => 2);
    assert.ok(result.ok);
    assert.ok(graph.tryRender([plane(result.value), imagePlane]).ok);
    const [, sprites] = gpu.calls.find(([op]) => op === 'sprites');
    const layer = sprites[flags ? 0 : 1];
    assert.deepEqual([layer.x, layer.y, layer.width, layer.height], [5, 2, 4, 2]);
    assert.equal(layer.matrix[5], 0);
    assert.deepEqual(sprites.map(sprite => sprite.blend), [0, 4]);
  }
  assert.deepEqual(filterSources([wire], new Map(), name => name, () => 1), [`icon:${file}`]);
  graph.dispose();
});

test('preflight catches unsupported filters, blends and numeric limits before allocation', () => {
  for (const [f, code] of [
    [{ type: 'absent' }, 'unsupported_filter'],
    [{ type: 'outline', size: 16.1 }, 'unsupported_filter'],
    [{ type: 'drop_shadow', size: 33 }, 'unsupported_filter'],
    [{ type: 'drop_shadow', offset: 17 }, 'unsupported_filter'],
    [{ type: 'bloom', offset: 33 }, 'unsupported_filter'],
    [{ type: 'bloom', size: 65 }, 'unsupported_filter'],
    [{ type: 'outline', size: Infinity }, 'non_finite_param'],
    [{ ...iconFilter, y: NaN }, 'non_finite_param'],
    [{ type: 'color', color: [Infinity, 1, 0] }, 'non_finite_param'],
  ]) assert.equal(compileGPUFilters([f], () => 0).reason.code, code);
  for (const f of [{ type: 'outline', size: 16 }, { type: 'drop_shadow', size: 32 },
    { type: 'bloom', size: 64, offset: 32 }]) assert.ok(compileGPUFilters([f], () => 0).ok);
  assert.equal(gpuBlendFallback(5), null);
  assert.equal(gpuBlendFallback(6).code, 'unsupported_blend');
  const failed = op => preflightGPUGraph([plane([], [op])]);
  assert.equal(failed({ type: 'sprites', sprites: [{ blend: 6 }] }).code, 'unsupported_blend');
  assert.equal(failed({ type: 'sprites', sprites: [{ blend: 1, x: NaN }] }).code, 'non_finite_param');
  assert.equal(failed({ type: 'group', operations: [], filters: [{ type: 'other' }] }).code, 'unsupported_filter');
  assert.equal(preflightGPUGraph([{ ...plane(), filters: [{ type: 'wave', x: NaN }] }]).code, 'non_finite_param');
});

test('a missing icon, a nested cycle and device loss return distinct reasons on the same graph', () => {
  const gpu = backend(), graph = new GLPlaneGraph(gpu, 16, 16);
  const wanted = [plane(compiled)];
  const revisions = new RenderRevisions();
  const node = { local: 'same', sources: ['plane:1'] };
  assert.equal(revisions.update(new Map([['plane:1', node]])).cycleNode, 'plane:1');
  assert.equal(revisions.update(new Map([['plane:1', { ...node, sources: [] }]])).cycleNode, undefined);
  assert.deepEqual(graph.tryRender(wanted, () => null).reason, { code: 'missing_resource', detail: file });
  const relay = source => ({ type: 'relay', source, blend: 0 });
  const dependency = { ...plane(), id: 2, target: '*map', operations: [relay(1)] };
  const nested = plane([], [{ type: 'group', width: 4, height: 4, x: 0, y: 0, operations: [],
    filters: [{ type: 'displace', source: 2, x: 0, y: 0, size: 1, flags: 0 }] }]);
  assert.equal(graph.tryRender([nested, dependency]).reason.code, 'cycle_detected');
  assert.equal(graph.tryRender([nested]).reason.code, 'missing_resource');
  assert.equal(gpu.calls.length, 0);
  let loads = 0;
  assert.ok(graph.tryRender([plane([...compiled, ...compiled])], () => { loads++; return region; }).ok);
  assert.equal(loads, 1);
  const maps = gpu.calls.filter(([op]) => op === 'displace');
  assert.equal(maps.length, 2);
  for (const [, , map, , x, y, size, flags, uv] of maps) {
    assert.equal(map, region.image);
    assert.deepEqual([x, y, size, flags, uv], [0, 0, 32, 0, region.uv]);
  }
  gpu.deviceLost = true;
  assert.equal(graph.tryRender(wanted).reason.code, 'device_lost');
  graph.dispose();
});

test('resource readiness, replacement and path changes invalidate only dependent planes', () => {
  const revisions = new RenderRevisions(), gpu = backend(), graph = new GLPlaneGraph(gpu, 8, 8);
  function update(path, resourceRevision) {
    const nodes = new Map();
    const sources = filterSources([{ ...iconFilter, icon: path }], nodes, name => name, () => resourceRevision);
    nodes.set('emitter', { local: 'same op', sources });
    nodes.set('plane', { local: 'same plane', sources: ['emitter'] });
    nodes.set('floor', { local: 'unrelated', sources: [] });
    return revisions.update(nodes).revisions;
  }
  const cold = update(file, 0), warm = update(file, 1), steady = update(file, 1);
  assert.notEqual(cold.get('plane'), warm.get('plane'));
  assert.deepEqual(warm, steady);
  const render = rev => graph.tryRender([{ ...plane(compiled), revision: rev.get('plane') }], () => region);
  assert.ok(render(warm).ok && render(steady).ok);
  assert.equal(gpu.calls.filter(([op]) => op === 'displace').length, 1);
  const replacement = update(file, 2);
  assert.ok(render(replacement).ok);
  assert.equal(gpu.calls.filter(([op]) => op === 'displace').length, 2);
  const renamed = update('other.dmi', 2);
  assert.notEqual(renamed.get('plane'), replacement.get('plane'));
  assert.equal(renamed.get('floor'), cold.get('floor'));
  assert.deepEqual(filterSources([{ ...iconFilter, render_source: '*warp' }], new Map(), n => n, () => 1), ['*warp']);
  graph.dispose();
});

test('WebGL and WebGPU center the physical frame and bind its atlas origin in texels', () => {
  assert.deepEqual(displacementRegion(region.image, region.uv), [0, 9, 4, 3]);
  const target = surface(9, 6), args = [target, region.image, target, -1.5, 2, 7, 1, region.uv];
  const uniforms = {};
  const gl = { useComposite(kind) { assert.equal(kind, 1); }, gl: { useProgram() {}, uniform4f: (key, ...values) => uniforms[key] = values },
    uniforms: { maskBounds: 'placement', filterParams1: 'atlas', filterParams0: 'size' }, draw() {} };
  GLCompositor.prototype.displace.call(gl, ...args);
  assert.deepEqual(uniforms, { placement: [1, 3.5, 4, 3], atlas: [0, 9, 0, 0], size: [7, 0, 0, 0] });
  const wg = { paramFloats: new Float32Array(44), runFilter() {} };
  WebGPUCompositor.prototype.displace.call(wg, ...args);
  assert.deepEqual([...wg.paramFloats.slice(20, 24)], uniforms.placement);
  assert.deepEqual([...wg.paramFloats.slice(40)], uniforms.atlas);
  assert.equal(wg.paramFloats[36], 7);
});

test('both bloom extract passes receive exact byte thresholds', () => {
  const src = surface(1, 1), thresholds = [1, 127, 254];
  const args = [surface(1, 1), src, surface(1, 1), surface(1, 1), thresholds, 0, 0, 128];
  const glValues = [];
  GLCompositor.prototype.bloom.call({ useComposite(kind) { assert.equal(kind, 1); }, uniforms: { filterParams0: 'params', radius: 'radius' },
    gl: { useProgram() {}, uniform4f(key, ...values) { glValues.push(values); }, uniform1i() {} },
    draw() {},
  }, ...args);
  assert.deepEqual(glValues[0], [...thresholds, 0]);
  const floats = new Float32Array(44), wgValues = [];
  WebGPUCompositor.prototype.bloom.call({ paramFloats: floats, paramInts: new Int32Array(floats.buffer),
    dispatchCompute(entry) { if (entry === 'bloom_extract_grow') wgValues.push(...floats.slice(4, 7)); },
  }, ...args);
  assert.deepEqual(wgValues, thresholds);
});

test('filterIcon pins and reuses its atlas and replaces it on straight-RGBA arrival', t => {
  class TestImage { naturalWidth = 8; naturalHeight = 12; }
  t.mock.method(globalThis, 'fetch', () => { throw new Error('unexpected fetch'); });
  const old = globalThis.HTMLImageElement;
  globalThis.HTMLImageElement = TestImage;
  const img = new TestImage(), gpu = backend(), textures = new GLTextures(gpu, 0);
  t.after(() => {
    rawPixels.delete(img); icons.delete(file); textures.dispose();
    if (!old) delete globalThis.HTMLImageElement; else globalThis.HTMLImageElement = old;
  });
  icons.set(file, null);
  assert.equal(textures.filterIcon(file), null);
  icons.set(file, { img, meta: { w: 4, h: 3 } });
  textures.beginFrame();
  const initial = textures.filterIcon(file);
  assert.equal(textures.filterIcon(file).image, initial.image);
  assert.deepEqual(initial.uv, region.uv);
  textures.endFrame();
  assert.equal(gpu.calls.filter(([op]) => op === 'destroy').length, 0);
  rawPixels.set(img, { width: 8, height: 12, data: new Uint8Array(8 * 12 * 4) });
  textures.beginFrame();
  assert.notEqual(textures.filterIcon(file).image, initial.image);
  textures.endFrame();
  assert.deepEqual(gpu.calls.filter(([op]) => op === 'destroy'), [['destroy', initial.image]]);
});

test('Canvas displacement uses pixel centers, upward map offsets, neutral 128 and a clamped edge', () => {
  const data = (width, height, pixels) => ({ width, height, data: new Uint8ClampedArray(pixels ?? width * height * 4) });
  const src = data(3, 3);
  for (let i = 0; i < 9; i++) src.data.set([i * 20, 0, 0, 255], i * 4);
  let result;
  const ctx = { canvas: src, getImageData: () => src, createImageData: data, putImageData: img => result = img };
  const run = (rgba, ...args) => {
    displaceCanvas(ctx, data(1, 1, rgba), ...args);
    return result.data;
  };
  assert.deepEqual(run([128, 128, 0, 255]), src.data);
  assert.deepEqual(run([255, 255, 0, 0]), src.data);
  assert.equal(run([192, 128, 0, 255], 0, 0, 1)[4 * 4], 90); // center + half a texel
  assert.equal(run([128, 192, 0, 255], 0, 1, 2)[4], 80); // top-center pulls from center
  assert.equal(run([192, 128, 0, 255], 1, 0, 1)[5 * 4], 100); // edge footprint clamps
  assert.equal(run([255, 128, 0, 255], 1, 0, 2)[5 * 4 + 3], 0); // beyond extent
  assert.equal(run([255, 128, 0, 255], 1, 0, 2, 1)[5 * 4 + 3], 255);
});

test('world color grading excludes relayed HUD and screen inputs to layer filters', async () => {
  const { planeContents } = await import('../dist/render-cache.js');
  const nodes = new Map([['game', {sources:['floor']}], ['top', {sources:['game','hud']}],
    ['layer', {sources:['hud']}], ['floor', {sources:[]}], ['hud', {sources:[]}]]);
  const flags = planeContents(nodes, new Map([['floor',1], ['hud',2], ['layer',1]]));
  assert.equal(flags.get('game'), 1);
  assert.equal(flags.get('top'), 3);
  assert.equal(flags.get('layer'), 3);
});

test('native sprite and plane bloom cache revisions include threshold and radius', () => {
  const rev = new RenderRevisions();
  const snapshot = (threshold, size) => {
    const compiled = compileGPUFilters([{type:'bloom',threshold,size,offset:1,alpha:150}], () => undefined);
    assert.ok(compiled.ok);
    return rev.update(new Map([['lamp',{local:JSON.stringify(compiled.value),sources:[]}],
      ['scene',{local:'world',sources:['lamp']}]] )).revisions.get('scene');
  };
  const a = snapshot('#445566',4);
  assert.equal(snapshot('#445566',4),a);
  const newThreshold = snapshot('#446677',4);
  assert.notEqual(newThreshold,a);
  const b = snapshot('#446677',7);
  assert.notEqual(newThreshold,b);
  assert.equal(snapshot('#446677',7),b);
});

test('lowercase world and HUD targets require matching spellings and Z suffixes', async () => {
  const { isGameColorPlate, selectActiveGameColorPlate } = await import('../dist/render-cache.js');
  const world = '*game rendering plate: AUTOGENERATED RENDER TGT';
  const hud = '*non-game rendering plate: AUTOGENERATED RENDER TGT';
  const targets = new Map([[world, 990]]);
  assert.equal(isGameColorPlate(world, targets), false);
  targets.set(hud.replace('non-game', 'Non-Game'), 995);
  assert.equal(isGameColorPlate(world, targets), false);
  targets.set(hud, 995);
  assert.equal(isGameColorPlate(world, targets), true);
  assert.equal(isGameColorPlate(hud, targets), false);
  assert.equal(isGameColorPlate(world + ' #1', targets), false);
  assert.equal(selectActiveGameColorPlate(targets, [], new Map()), 990);
});

test('the tg world color target requires a paired HUD target on the same map', async () => {
  const { isGameColorPlate } = await import('../dist/render-cache.js');
  const world = '*Game rendering plate #0: AUTOGENERATED RENDER TGT #0';
  const hud = '*Non-Game rendering plate #0: AUTOGENERATED RENDER TGT #0';
  assert.equal(isGameColorPlate(world, new Map([[hud, 55]])), true);
  for (const target of [hud, undefined, world.replace('*Game', '*Unlit Game'), world.replaceAll('#0', '#1')]) {
    assert.equal(isGameColorPlate(target, new Map([[hud, 55]])), false);
  }
  assert.equal(isGameColorPlate(world, new Map()), false);
});

test('Ultra validates the light plate of an enhanced relay before allocating surfaces', () => {
  const gpu = backend(), graph = new GLPlaneGraph(gpu, 8, 8);
  const source = {id: 0, target: '*world', operations: []};
  const output = plane([], [{type: 'relay', source: 0, enhance: true, lightSource: 2}]);
  assert.equal(graph.tryRender([source, output]).reason.code, 'missing_resource');
  const light = {id: 2, target: '*light', operations: [{type: 'relay', source: 1}]};
  assert.equal(graph.tryRender([source, light, output]).reason.code, 'cycle_detected');
  assert.deepEqual(gpu.calls, []);
});

test('Ultra covers odd rectangular plates and bypasses jump flooding with GI disabled', async () => {
  const {UltraWorld, floodSteps} = await import('../dist/ultra-pipeline.js');
  const {PostPass} = await import('../dist/gpu-types.js');
  const {qualityPreset} = await import('../dist/graphics-quality.js');
  const gpu = backend(), ultra = new UltraWorld(gpu);
  const passes = [];
  gpu.post = (target, source, aux, pass, flags) => {
    assert.notEqual(target, source);
    assert.notEqual(target, aux);
    passes.push({target, source, aux, pass, flags});
  };
  const world = surface(65, 7), light = surface(65, 7), output = surface(65, 7);
  const q = qualityPreset('ultra');
  ultra.beginFrame();
  const shaded = ultra.cachedShade(world, light, q, 'world1');
  assert.deepEqual(passes.filter(p => p.pass === PostPass.Flood).map(p => p.flags), [16,8,4,2,1]);
  assert.deepEqual([passes[0].target.width, passes[0].target.height], [17,2]);
  assert.equal(passes.at(-1).target, shaded);
  passes.length = 0;
  ultra.beginFrame();
  assert.equal(ultra.cachedShade(world, light, q, 'world1'), shaded);
  assert.deepEqual(passes, []);
  passes.length = 0;
  const high = ultra.cachedShade(world, light, {...q, giQuality:'high'}, 'world1');
  assert.notEqual(high, shaded);
  assert.deepEqual(passes.filter(p => p.pass === PostPass.Flood).map(p => p.flags), [32,16,8,4,2,1]);
  assert.deepEqual(floodSteps(1, 1), []);
  assert.deepEqual([passes[0].target.width, passes[0].target.height], [33,4]);
  assert.equal(passes[0].aux, light);
  assert.equal(passes.at(-1).target, high);
  passes.length = 0;
  ultra.shade(output, world, undefined, {...q, gi2d: false});
  assert.equal(passes[0].aux, world);
  assert.deepEqual(passes.map(p => p.pass), [PostPass.Plate,PostPass.Transport,PostPass.Bilateral,PostPass.Material]);
  passes.length = 0;
  const large = surface(2070, 1479);
  ultra.shade(surface(2070, 1479), large, undefined, q);
  assert.deepEqual([passes[0].target.width, passes[0].target.height], [384,275]);
  ultra.dispose();
  assert.equal(gpu.calls.filter(([op]) => op === 'create').length, gpu.calls.filter(([op]) => op === 'destroy').length);
});

test('a moving 2070x1479 Ultra world reuses its GI plates and scratch buffers', async () => {
  const { UltraWorld } = await import('../dist/ultra-pipeline.js');
  const { qualityPreset } = await import('../dist/graphics-quality.js');
  const gpu = backend(), ultra = new UltraWorld(gpu);
  gpu.post = () => {};
  const world = surface(2070, 1479), quality = qualityPreset('ultra');
  for (let frame = 0; frame < 114; frame++) {
    ultra.beginFrame();
    assert.ok(ultra.cachedShade(world, undefined, quality, String(frame)));
    if (frame === 1) gpu.calls.length = 0;
  }
  assert.deepEqual(gpu.calls, []);
  ultra.dispose();
});

test('cold atlas uploads are budgeted across frames and warm atlases stay available', async t => {
  const { assetRevision } = await import('../dist/sprites.js');
  const previous = globalThis.HTMLImageElement;
  class Atlas { naturalWidth = 512; naturalHeight = 512; }
  globalThis.HTMLImageElement = Atlas;
  t.after(() => { globalThis.HTMLImageElement = previous; });
  const gpu = backend(), textures = new GLTextures(gpu);
  const first = new Atlas(), second = new Atlas();
  const frame = (img, path) => textures.frame(img, null, 0, 0, 32, 32, [], path);
  textures.beginFrame();
  const ready = frame(first, 'first');
  assert.ok(ready);
  assert.equal(frame(second, 'second'), null);
  assert.equal(frame(first, 'first').image, ready.image);
  textures.endFrame();
  assert.equal(assetRevision('first'), 0);
  assert.ok(assetRevision('second') > 0);
  textures.beginFrame();
  assert.ok(frame(second, 'second'));
  assert.equal(frame(first, 'first').image, ready.image);
  textures.endFrame();
  assert.equal(gpu.calls.filter(([op]) => op === 'uploadImage').length, 2);
  textures.dispose();
});

test('large atlas cells reuse regions until eviction and distinguish raw replacements and cell sizes', t => {
  class Atlas { naturalWidth = 1024; naturalHeight = 512; }
  const previous = globalThis.HTMLImageElement;
  const previousNow = performance.now;
  globalThis.HTMLImageElement = Atlas;
  performance.now = () => 1000;
  t.after(() => { globalThis.HTMLImageElement = previous; performance.now = previousNow; });
  const gpu = backend(), textures = new GLTextures(gpu, 2 * 32 * 32 * 4);
  const image = new Atlas();
  const raw = { width:1024, height:512, data:new Uint8Array(1024 * 512 * 4) };
  const cell = (x, w = 32, pixels = raw) => textures.frame(image, pixels, x, 0, w, 32, [], 'large');
  textures.beginFrame();
  const a = cell(0), b = cell(32);
  textures.endFrame();
  textures.beginFrame();
  assert.equal(cell(0), a);
  cell(64);
  textures.endFrame();
  assert.deepEqual(gpu.calls.filter(([op]) => op === 'destroy'), [['destroy', b.image]]);
  textures.beginFrame();
  assert.equal(cell(0), a);
  assert.notEqual(cell(32).image, b.image);
  assert.notEqual(cell(0, 16).image, a.image);
  assert.notEqual(cell(0, 32, {...raw}).image, a.image);
  textures.endFrame();
  textures.dispose();
});

test('stationary entry and warp upload a cold scene in one frame while walking stays bounded', t => {
  class Atlas { naturalWidth = 32; naturalHeight = 32; }
  const previous = globalThis.HTMLImageElement;
  const previousNow = performance.now;
  globalThis.HTMLImageElement = Atlas;
  performance.now = () => 1000;
  t.after(() => { globalThis.HTMLImageElement = previous; performance.now = previousNow; });
  const gpu = backend(), textures = new GLTextures(gpu);
  const prefetch = new SceneAtlasPrefetch();
  const metadata = { w: 32, h: 32, cols: 1, states: {} };
  const scene = (name, length) => {
    const atoms = Array.from({ length }, (_, i) => {
      const path = `${name}-${i}.dmi`;
      icons.set(path, { img: new Atlas(), meta: metadata });
      return [i, 0, 0, 0, '', { i: path }];
    });
    t.after(() => { for (const row of atoms) icons.delete(row[5].i); });
    return { atoms, screen: [] };
  };
  const render = (view, now, walking) => {
    textures.beginFrame(prefetch.burstUploads(now, walking));
    const ready = view.atoms.filter(row => {
      const path = row[5].i;
      return textures.frame(icons.get(path).img, null, 0, 0, 32, 32, [], path);
    }).length;
    textures.endFrame();
    return ready;
  };

  const starter = scene('join', 78);
  prefetch.update(starter, 0, false);
  assert.equal(render(starter, 1, false), 78);
  const next = scene('walking', 70);
  prefetch.update(next, 50, true);
  assert.equal(render(next, 51, true), 32);
  assert.equal(render(next, 52, true), 64);
  assert.equal(render(next, 53, true), 70);

  const warped = scene('warp', 70);
  // Mark the destination atlases as in flight until the decoder supplies them.
  const entries = warped.atoms.map(row => [row[5].i, icons.get(row[5].i)]);
  for (const [path] of entries) icons.set(path, null);
  prefetch.update(warped, 3000, false);
  for (const [path, atlas] of entries) icons.set(path, atlas);
  assert.equal(render(warped, 3001, false), 70);
  textures.dispose();
});

test('pixel maptext uses nearest texture sampling on both GPU backends', () => {
  const gpu = backend(), textures = new GLTextures(gpu);
  textures.beginFrame();
  assert.equal(textures.maptext({ width: 48, height: 12 }, true).image.smooth, false);
  assert.equal(textures.maptext({ width: 48, height: 12 }).image.smooth, true);
  textures.endFrame();
  textures.dispose();
});

test('world-only SMAA schedules edge detection, weights and neighborhood blending before the HUD', async () => {
  const { PostPass, ultraEntry } = await import('../dist/gpu-types.js');
  const { qualityPreset } = await import('../dist/graphics-quality.js');
  const { postFragmentGLSL } = await import('../dist/ultra-glsl.js');
  const { postModuleWGSL } = await import('../dist/ultra-wgsl.js');
  const passes = [PostPass.SmaaEdges, PostPass.SmaaWeights, PostPass.SmaaBlend];
  for (const pass of passes) {
    const name = ultraEntry[pass];
    assert.ok(postFragmentGLSL(name).includes('result = '+name+'(uv, mode)'));
    assert.ok(postModuleWGSL().includes('@fragment fn fs_'+name+'('));
  }
  const gpu = backend(), calls = [];
  gpu.post = (target, src, aux, pass, flags) => calls.push({ target, src, aux, pass, flags });
  gpu.blend = (target, src, dst) => calls.push({ target, src, dst });
  const planes = [
    { id: 0, world: true, operations: [] },
    { id: 1, overlay: true, operations: [] },
  ];
  const original = qualityPreset('original');
  new GLPlaneGraph(gpu,32,32,undefined,undefined,original).render(planes);
  assert.equal(calls.some(call => call.pass !== undefined), false);
  calls.length = 0;
  new GLPlaneGraph(gpu,32,32,undefined,undefined,{ ...original, antiAliasing: 'smaa' }).render(planes);
  const post = calls.filter(call => call.pass !== undefined);
  assert.deepEqual(post.map(x => x.pass), passes);
  assert.equal(post[1].src, post[0].target);
  assert.equal(post[2].aux, post[1].target);
  assert.equal(post[2].src, post[0].src);
  assert.equal(calls.at(-1).dst, post[2].target);

  for (const authoredBloom of [false,true]) {
    calls.length = 0;
    new GLPlaneGraph(gpu,32,32,undefined,undefined,{ ...original, bloom: 'medium' })
      .render([{ ...planes[0], authoredBloom }]);
    const combine = calls.find(c => c.pass === PostPass.Combine);
    assert.equal(combine.flags, authoredBloom ? 13 : 5);
  }
});

test('world resolution changes backing dimensions independently of the HUD and maptext', async () => {
  const { qualityPreset } = await import('../dist/graphics-quality.js');
  const display = {width: 120, height: 80};
  const original = qualityPreset('original');
  for (const [resolutionScale, factor] of [[original.resolutionScale,.5],['100%',1],['75%',.75],['125%',1.25],['150%',1.5],['200%',2]]) {
    const gpu = backend();
    gpu.color = () => {};
    const graph = new GLPlaneGraph(gpu,60,40,undefined,undefined,{ ...original, resolutionScale });
    const planes = [
      {id:0,revision:1,world:true,target:'world',operations:[]},
      {id:1,revision:2,overlay:true,hiDpi:true,operations:[]},
    ];
    const result = graph.tryRender(planes, undefined, display);
    assert.ok(result.ok);
    const size = s => [s.width,s.height];
    assert.deepEqual(size(graph.cache.get(0).surface), [120*factor,80*factor]);
    assert.deepEqual(size(graph.cache.get(1).surface), [120,80]);
    assert.deepEqual(size(result.value),[120,80]);
    graph.dispose();
  }
});

test('Original and GI, bloom, and SMAA preserve premultiplied text through a fractional relay', async () => {
  const { PostPass, IDENTITY_COLOR } = await import('../dist/gpu-types.js');
  const { qualityPreset } = await import('../dist/graphics-quality.js');
  for (const enhance of [false, true]) {
    const gpu = backend(), passes = [];
    const source = surface(8, 8), hud = surface(8, 8);
    const quality = qualityPreset('original');
    if (enhance) Object.assign(quality, { gi2d: true, giQuality: 'high', bloom: 'medium', antiAliasing: 'smaa' });
    const graph = new GLPlaneGraph(gpu, 8, 8, undefined, undefined, quality);
    gpu.post = (target, input, aux, pass, flags) => {
      assert.notEqual(target, input);
      assert.notEqual(target, aux);
      passes.push({ pass, smooth: input.smooth, premultiplied: input.premultiplied, flags });
      target.premultiplied = false;
    };
    gpu.color = target => { target.premultiplied = false; };
    gpu.sprites = (target, sprites) => {
      for (const { image, x } of sprites) {
        if (x === 0.5) {
          assert.equal(image.smooth, true);
          assert.equal(image.premultiplied, true);
        }
        if (image === hud) passes.push({ pass: 'hud' });
      }
      target.premultiplied = true;
    };
    const sprite = image => ({ type: 'sprites', sprites: [{ image, x: 0, y: 0, width: 8, height: 8, alpha: 1, blend: 0 }] });
    const planes = [
      { id: 0, target: '*world', hiDpi: true, color: IDENTITY_COLOR, authoredBloom: true, operations: [sprite(source)] },
      { id: 1, overlay: true, hiDpi: true, operations: [{ type: 'relay', source: 0, x: 0.5, enhance }, sprite(hud)] },
    ];
    assert.ok(graph.tryRender(planes).ok);
    if (enhance) {
      assert.deepEqual(passes.map(({ pass }) => pass), [
        PostPass.Plate, PostPass.Seed, PostPass.Flood, PostPass.Flood, PostPass.Transport, PostPass.Bilateral, PostPass.Material,
        PostPass.Extract, PostPass.Kawase, PostPass.Combine, PostPass.SmaaEdges, PostPass.SmaaWeights, PostPass.SmaaBlend, 'hud',
      ]);
      for (const pass of [PostPass.Plate, PostPass.Material, PostPass.Extract, PostPass.Combine]) {
        assert.ok(passes.some(p => p.pass === pass && p.smooth && p.premultiplied));
      }
      assert.equal(passes.find(p => p.pass === PostPass.Combine).flags, 13);
    } else assert.deepEqual(passes, [{ pass: 'hud' }]);
    graph.dispose();
  }
});

test('WebGL submits ordered instanced atlas slots, flushing only at capacity or a state boundary', t => {
  const draws = [], uploads = [], samplers = [], bound = [], recordUploads = [];
  let active = 0, samplerIndices, attribBase = 0, recordTex;
  const allocations = { vertices: [] };
  const deleted = new Set();
  const gl = new Proxy({
    TEXTURE0: 100, MAX_TEXTURE_IMAGE_UNITS: 200, ARRAY_BUFFER: 300, TRIANGLE_STRIP: 303,
    getParameter: key => key === 200 ? 32 : 'Test adapter',
    getExtension: () => null, isContextLost: () => false,
    createTexture: () => ({ id: Math.random() }),
    activeTexture: unit => { active = unit - 100; },
    bindTexture: (_, tex) => { bound[active] = tex; if (active === 16) recordTex = tex; },
    bindSampler: (slot, sampler) => { samplers[slot] = sampler; },
    deleteTexture: tex => deleted.add(tex),
    uniform1iv: (_, slots) => { samplerIndices = [...slots]; },
    vertexAttribPointer: (loc, _size, _type, _norm, stride, offset) => {
      if (loc === 0) {
        assert.equal(stride, 80);
        attribBase = offset / 80;
      }
    },
    bufferData: (target, data) => {
      if (target === 300 && typeof data === 'number') allocations.vertices.push(data);
    },
    bufferSubData: (target, offset, data, start, length) => {
      assert.equal(target, 300);
      const stride = 20;
      const slots = [];
      for (let i = start; i < start + length; i += stride) {
        slots.push(Math.floor(data[i + 17] / 4));
      }
      assert.equal(length, slots.length * stride);
      uploads.push({ offset, slots, data, length });
    },
    texSubImage2D: (...args) => { recordUploads.push(args); },
    drawArraysInstanced: (mode, firstVertex, vertexCount, instanceCount) => {
      assert.equal(mode, 303);
      assert.equal(firstVertex, 0);
      assert.equal(vertexCount, 4);
      const first = attribBase;
      const upload = uploads.at(-1);
      const start = first - upload.offset / 80;
      const slots = upload.slots.slice(start, start + instanceCount);
      assert.equal(slots.length, instanceCount);
      draws.push({ first, count: instanceCount, textures: slots.map(i => bound[samplerIndices[i]]), indices: samplerIndices, samplers: [...samplers] });
    },
  }, { get: (obj, key) => obj[key] ?? (() => ({})) });
  const old = globalThis.document;
  globalThis.document = { createElement: () => ({ getContext: () => gl }) };
  t.after(() => { if (old) globalThis.document = old; else delete globalThis.document; });
  const gpu = new GLCompositor();
  const target = { ...surface(64, 64), texture: {} };
  const sprites = Array.from({length: 17}, (_, i) => ({
    image: {...surface(8, 8), texture: {i}, smooth: i === 3}, x: i, y: 0, width: 8, height: 8, alpha: 1, blend: 0,
  }));
  gpu.sprites(target, sprites.slice(0, 6));
  assert.deepEqual(draws.map(d => d.count), [6]);
  assert.equal(uploads[0].length, 6 * 20);
  assert.equal(recordUploads.length, 0, 'no record texture upload when no color matrices or oriented clips are used');
  assert.deepEqual(draws[0].textures, sprites.slice(0, 6).map(s => s.image.texture));
  assert.ok(draws[0].samplers[3]);
  assert.deepEqual(draws[0].indices, [0,1,2,3,4,5,0,0,0,0,0,0,0,0,0,0]);
  draws.length = 0;
  gpu.sprites(target, [...sprites.slice(0,16), sprites[1], sprites[16]]);
  assert.deepEqual(draws.map(d => d.count), [17,1]);
  assert.deepEqual(draws.map(d => d.first), [6,23]);
  assert.equal(uploads.length, 2);
  assert.deepEqual(uploads.at(-1).slots, [...Array(16).keys(), 1, 0]);
  assert.equal(draws[1].textures[0], sprites[16].image.texture);
  assert.ok(uploads.every(upload => upload.data === uploads[0].data));
  assert.ok(samplers.every(s => s === null));
  draws.length = 0;
  gpu.sprites(target, [sprites[0], {...sprites[1], blend: 2}, {...sprites[2], blend: 2, clip: [0,0,4,4]}]);
  assert.deepEqual(draws.map(d => d.count), [1,1,1]);
  // Matrix upload happens only when a sprite carries a color matrix.
  gpu.sprites(target, [{ ...sprites[0], matrix: Array(20).fill(0) }]);
  assert.equal(recordUploads.length, 1);
  draws.length = 0;
  gpu.sprites(target, Array(8192).fill(sprites[0]));
  assert.equal(draws[0].first, 0, 'instance ring wraps cleanly');
  assert.deepEqual(allocations.vertices, [8192 * 80, 8192 * 80]);
  draws.length = 0;
  gpu.sprites(target, Array(8193).fill(sprites[0]));
  assert.equal(draws[0].first, 0, 'capacity growth resets the ring');
  assert.deepEqual(allocations.vertices, [8192 * 80, 8192 * 80, 16384 * 80]);
  gpu.dispose();
  assert.ok(deleted.has(recordTex));
  gl.getParameter = key => key === 200 ? 4 : 'Test adapter';
  draws.length = 0;
  new GLCompositor().sprites(target, sprites.slice(0,6));
  assert.deepEqual(draws.map(d => d.count), [3,3]);
});

test('Original draws plain planes into the opaque frame and isolates destination-dependent sprites', () => {
  const gpu = backend(), graph = new GLPlaneGraph(gpu, 32, 32);
  const draws = [], clears = [];
  gpu.sprites = (target, sprites, clear) => { draws.push({target, sprites, clear}); target.premultiplied = true; };
  gpu.clear = target => clears.push(target);
  const sprites = [{ image: {...surface(32,32), binaryAlpha: true}, x:0,y:0,width:32,height:32,alpha:1,blend:0 }];
  const plain = {id:1, operations:[{type:'sprites', sprites}]};
  const floor = {...plain, id:0};
  const frame = graph.render([plain, floor]);
  assert.deepEqual(clears, [frame]);
  assert.deepEqual(draws.map(d => [d.target, d.clear]), [[frame,false],[frame,false]]);
  assert.equal(gpu.calls.filter(([name]) => name === 'create').length, 1);
  for (const changed of [
    {target:'walls'}, {alpha:.5}, {blend:4}, {transform:[1,0,0,0,1,0]},
    {operations:[{type:'sprites',sprites:[{...sprites[0],blend:4}]}]},
    {operations:[{type:'sprites',sprites:[{...sprites[0],alpha:.5}]}]},
  ]) {
    gpu.color = () => {};
    draws.length = 0;
    graph.render([floor, {...plain,...changed}]);
    assert.notEqual(draws[0].target, draws[1].target);
  }
  graph.dispose();
});

test('HUD changes reuse GI across world prefixes, foregrounds and mixed world relays', async () => {
  const {PostPass} = await import('../dist/gpu-types.js');
  const {qualityPreset} = await import('../dist/graphics-quality.js');
  for (const route of ['prefix','foreground','relay']) {
    const gpu = backend(), passes = [];
    gpu.post = (out, src, aux, pass) => { passes.push(pass); out.premultiplied = false; };
    const q = {...qualityPreset('original'), gi2d:true};
    const graph = new GLPlaneGraph(gpu, 64, 64, undefined, undefined, q);
    const world = {id:0, world:true, revision:1, operations:[]};
    const light = {id:1, lighting:true, blend:4, revision:2, operations:[]};
    const hud = {id:2, overlay:true, revision:3, operations:[]};
    const scene = [world,light,hud];
    if (route === 'foreground') scene.unshift({id:-1, overlay:true, revision:4, operations:[]});
    if (route === 'relay') {
      world.target = '*world';
      light.target = '*light';
      hud.operations.push({type:'relay',source:0,lightSource:1,enhance:true,blend:0});
    }
    for (const [change, expected] of [[undefined,1],[hud,0],[world,1],[light,1]]) {
      if (change) change.revision += 10;
      // The caller supplies transitive revisions for relays, as renderNodes does.
      if (route === 'relay' && (change === world || change === light)) hud.revision++;
      passes.length = 0;
      graph.render(scene);
      assert.equal(passes.filter(p => p === PostPass.Seed).length, expected, route);
      assert.equal(passes.filter(p => p === PostPass.Transport).length, expected, route);
      assert.equal(passes.filter(p => p === PostPass.Material).length, expected, route);
    }
    graph.dispose();
  }
});

test('logical vertex packing matches scaled geometry, oriented clips and projective corners', async () => {
  const { IDENTITY_COLOR, packSpriteVertices, SPRITE_FLOATS, SPRITE_STRIDE, spriteScissor } = await import('../dist/gpu-types.js');
  const width = 96, height = 64, sx = 77 / 57, sy = 89 / 113;
  const sprite = { image: surface(8,8), x:7,y:3,width:8,height:8,alpha:.7,blend:0,
    clip:[4,4,12,10,2,1,8,2,-1,6], pivot:[11,5], transform:[1,.5,2,-.25,1,-1] };
  for (const corners of [undefined,[7,3,1,30,6,2,14,22,2,15,11,1]]) {
    const logical = {...sprite,corners};
    const scaled = scaleGPUSprite(logical,sx,sy);
    const before = new Float32Array(SPRITE_FLOATS), after = new Float32Array(SPRITE_FLOATS);
    packSpriteVertices(before,0,scaled,0,2/width,2/height);
    packSpriteVertices(after,0,logical,0,2/width,2/height,undefined,sx,sy);
    assert.deepEqual(after,before);
    const stride = SPRITE_STRIDE + 1;
    const triangles = new Float32Array(6 * stride), indexed = new Float32Array(4 * stride);
    const colored = { ...logical, uv: [0.25,0.5,0.5,0.75], matrix: IDENTITY_COLOR };
    packSpriteVertices(triangles,0,colored,1,2/width,2/height,3,sx,sy);
    assert.equal(packSpriteVertices(indexed,0,colored,1,2/width,2/height,3,sx,sy,true), indexed.length);
    for (const [vertex, corner] of [0,1,2,2,1,3].entries()) {
      assert.deepEqual(triangles.subarray(vertex * stride, (vertex + 1) * stride),
        indexed.subarray(corner * stride, (corner + 1) * stride));
    }
    assert.deepEqual(spriteScissor(logical.clip,width,height,sx,sy),spriteScissor(scaled.clip,width,height));
  }
});

test('direct Original planes preserve RGBA8 rounding across translucent edges', () => {
  // Model the RGBA8 stores between hardware sprite blending, unpremultiplication
  // and straight-alpha plane compositing. A named target forces the reference route.
  function pixel(planes) {
    const gpu = backend();
    const byte = n => Math.min(255, Math.round(n));
    gpu.clear = (out, rgba = [0,0,0,0]) => { out.pixel = rgba.map(c => byte(c * 255)); };
    gpu.sprites = (out, sprites, clear = true) => {
      if (clear) gpu.clear(out);
      for (const {image, alpha} of sprites) {
        const a = image.pixel[3] / 255 * alpha;
        out.pixel = out.pixel.map((d, i) => byte((i === 3 ? 255 : image.pixel[i]) * a + d * (1-a)));
      }
      out.premultiplied = true;
    };
    gpu.unpremultiply = (out, src) => {
      out.pixel = src.pixel.map((v,i) => i === 3 ? v : src.pixel[3] ? byte(255*v/src.pixel[3]) : 0);
      out.premultiplied = false;
    };
    gpu.blend = (out, src, dst) => {
      assert.equal(dst.pixel[3], 255);
      const a = src.pixel[3] / 255;
      const straight = src.pixel.map(v => src.premultiplied && a ? byte(v/a) : v);
      out.pixel = dst.pixel.map((d,i) => byte((i === 3 ? 255 : straight[i])*a + d*(1-a)));
    };
    return new GLPlaneGraph(gpu,1,1).render(planes).pixel;
  }
  const op = (...pixels) => ({type:'sprites', sprites:pixels.map(pixel => ({
    image:{...surface(1,1),pixel,binaryAlpha:pixel[3] === 0 || pixel[3] === 255},
    x:0,y:0,width:1,height:1,alpha:1,blend:0,
  }))});
  for (const alpha of [0,1,31,127,211,254,255]) {
    const planes = [
      {id:0,operations:[op([32,217,141,153],[226,91,34,alpha])]},
      {id:1,operations:[op([37,241,16,0])]},
      {id:2,operations:[op([18,41,93,alpha],[250,117,62,127])]},
    ];
    assert.deepEqual(pixel(planes), pixel(planes.map(p => ({...p,target:'layer'+p.id}))));
  }
});

test('large displays retain the working set of cached planes and temporary surfaces', async () => {
  const { qualityPreset } = await import('../dist/graphics-quality.js');
  const gpu = backend(), allocated = new Set();
  gpu.create = (w, h) => {
    const s = surface(w, h);
    allocated.add(s);
    gpu.calls.push('create');
    return s;
  };
  gpu.destroy = s => { assert.ok(allocated.delete(s)); gpu.calls.push('destroy'); };
  gpu.unpremultiply = () => assert.fail('ordinary sprite planes retain premultiplied RGBA');
  const graph = new GLPlaneGraph(gpu, 672, 480, undefined, undefined, { ...qualityPreset('original'), resolutionScale: '100%' });
  const sprite = { image: surface(32, 32), width: 32, height: 32, x: 0, y: 0, alpha: 1, blend: 0 };
  const planes = Array.from({length: 42}, (_, id) => ({
    id, target: 'plane' + id, revision: id < 35 ? 1 : undefined,
    operations: [{ type: 'sprites', sprites: [sprite] }],
  }));
  const draw = () => assert.ok(graph.tryRender(planes, undefined, {width: 2070, height: 1479}).ok);
  draw();
  for (let i = 0; i < 35; i++) assert.ok(graph.cache.get(i).surface.premultiplied);
  gpu.calls.length = 0;
  for (let i = 0; i < 4; i++) {
    planes[i].revision++;
    draw();
  }
  assert.deepEqual(gpu.calls, []);
  graph.dispose();
  assert.equal(allocated.size, 0);
});

test('scaled plane filters keep the foreground physical and their kernels logical', async () => {
  const { qualityPreset } = await import('../dist/graphics-quality.js');
  for (const filter of [
    {type:'shadow', blur:4, x:1, y:2, color:[0,0,0,1]},
    {type:'bloom', size:4, threshold:[100,100,100], offset:2, alpha:127},
    {type:'blur', size:4},
  ]) {
    const gpu = backend(), draws = [];
    gpu.color = () => {};
    gpu.sprites = (t, sprites) => { t.premultiplied = true; draws.push(sprites); };
    let kernel;
    gpu[filter.type] = (...args) => { kernel = args; };
    const graph = new GLPlaneGraph(gpu, 67, 48, undefined, undefined, { ...qualityPreset('original'), resolutionScale:'100%' });
    assert.ok(graph.tryRender([{...plane([filter]), overlay: filter.type !== 'blur'}], undefined, {width:207,height:148}).ok);
    assert.deepEqual([kernel[0].width,kernel[0].height], [67,48]);
    assert.equal(kernel[filter.type === 'bloom' ? 5 : 3], 4);
    const sprites = draws.at(-1);
    assert.ok(sprites.some(s => s.image.smooth && s.image.width === 67 && s.width === 207));
    if (filter.type !== 'blur') {
      assert.equal(kernel.at(-1), true);
      assert.ok(sprites.some(s => !s.image.smooth && s.image.width === 207));
    }
    graph.dispose();
  }
});

test('two uses of one world and light pair share one enhanced surface in a frame', async () => {
  const { qualityPreset } = await import('../dist/graphics-quality.js');
  const { PostPass } = await import('../dist/gpu-types.js');
  const gpu = backend(), passes = [];
  gpu.post = (_out, _src, _aux, pass) => passes.push(pass);
  const graph = new GLPlaneGraph(gpu, 32, 32, undefined, undefined, qualityPreset('high'));
  graph.render([
    {id:0, target:'*world', operations:[]},
    {id:1, operations:[{type:'relay', source:0, enhance:true}, {type:'relay', source:0, enhance:true, x:4}]},
  ]);
  for (const pass of [PostPass.Extract, PostPass.Kawase, PostPass.Combine])
    assert.equal(passes.filter(p => p === pass).length, 1);
  graph.dispose();
});

test('square outlines dispatch two axes only for radii of at least two', () => {
  const src = {...surface(12,8), tex:{}}, dst = {...surface(12,8), tex:{}}, scratch = surface(12,8);
  for (const [radius, square, modes] of [[1,true,[1]],[2,true,[2,3]],[3,false,[0]]]) {
    const glModes = [], wgModes = [];
    const args = [dst, src, radius, square, [0,0,0,1], false, scratch];
    GLCompositor.prototype.outline.call({ useComposite(kind) { assert.equal(kind, 1); },
      gl:{useProgram(){},uniform1i(){},uniform4f(){}}, uniforms:{},
      draw(_out, _src, _aux, operation, mode) { assert.equal(operation,4); glModes.push(mode); },
    }, ...args);
    const floats = new Float32Array(44);
    WebGPUCompositor.prototype.outline.call({
      paramFloats:floats, paramInts:new Int32Array(floats.buffer),
      dispatchCompute(entry) { assert.equal(entry,'outline_main'); wgModes.push(this.paramInts[13]); },
    }, ...args);
    assert.deepEqual(glModes, modes);
    assert.deepEqual(wgModes, modes);
  }
});

test('validate emitted GLSL and WGSL with offline compilers or a local Chromium GPU', { timeout: 240000 }, async t => {
  const { execFileSync, spawnSync } = await import('node:child_process');
  if (!process.env.GLSLANG_VALIDATOR || !process.env.NAGA) {
    let chromium = process.env.CHROME_PATH;
    if (!chromium) {
      for (const bin of ['chromium', 'chromium-browser', 'google-chrome']) {
        const found = spawnSync('which', [bin], {encoding:'utf8'}).stdout?.trim();
        if (found) { chromium = found; break; }
      }
    }
    if (!chromium) return t.skip('set GLSLANG_VALIDATOR and NAGA or CHROME_PATH for shader validation');
    const { fileURLToPath } = await import('node:url');
    execFileSync(process.execPath, ['scripts/check-gpu-shaders.mjs'], {
      cwd: fileURLToPath(new URL('..', import.meta.url)), timeout: 220000, env: {...process.env, CHROME_PATH: chromium},
    });
    return;
  }
  const { mkdtempSync, writeFileSync, rmSync } = await import('node:fs');
  const { tmpdir } = await import('node:os');
  const { join } = await import('node:path');
  const { ultraEntry } = await import('../dist/gpu-types.js');
  const { postFragmentGLSL } = await import('../dist/ultra-glsl.js');
  const { postModuleWGSL } = await import('../dist/ultra-wgsl.js');
  const { SPRITE_WGSL, COMPUTE_WGSL, COMPOSITE_WGSL } = await import('../dist/wgpu-shaders.js');
  const dir = mkdtempSync(join(tmpdir(), 'dmrun-shaders-'));
  t.after(() => rmSync(dir, {recursive:true, force:true}));
  function validate(name, shader, compiler) {
    const path = join(dir, name);
    writeFileSync(path, shader);
    execFileSync(compiler, [path], {stdio:'pipe'});
  }
  const gl = new Proxy({
    FRAGMENT_SHADER:'frag', VERTEX_SHADER:'vert', createShader:type => ({type}), getParameter:() => 16,
    getExtension:() => null, shaderSource:({type}, shader) => validate('compositor.' + type, shader, process.env.GLSLANG_VALIDATOR),
  }, { get:(obj, key) => obj[key] ?? (() => ({})) });
  const old = globalThis.document;
  globalThis.document = {createElement:() => ({getContext:() => gl})};
  try { const gpu = new GLCompositor(); gpu.useComposite(1); gpu.useComposite(2); }
  finally { if (old) globalThis.document = old; else delete globalThis.document; }
  for (const entry of Object.values(ultraEntry)) validate(entry + '.frag', postFragmentGLSL(entry), process.env.GLSLANG_VALIDATOR);
  for (const [name, shader] of Object.entries({sprite:SPRITE_WGSL, composite:COMPOSITE_WGSL, compute:COMPUTE_WGSL, ultra:postModuleWGSL()}))
    validate(name + '.wgsl', shader, process.env.NAGA);
});

test('Gaussian tap recurrence matches the reference kernel including transparent borders', async () => {
  const { blurKernel } = await import('../dist/gpu-types.js');
  for (const size of [0, .25, 1, 4, 8.5, 32, 64, 100]) {
    const { radius, ratio, total } = blurKernel(size, 17, 9);
    const sigma = size / 2;
    const fullRadius = Math.ceil(3 * sigma);
    assert.equal(radius, Math.min(fullRadius, 16));
    let sum = 1, weight = 1, step = ratio;
    for (let i = 1; i <= fullRadius; i++) {
      const expected = Math.exp(-.5 * (i / sigma) ** 2);
      weight *= step;
      step *= ratio * ratio;
      assert.ok(Math.abs(weight - expected) < 1e-10);
      sum += 2 * expected;
    }
    assert.ok(Math.abs(total - sum) < 1e-9);
  }
});

test('WebGL pairs shadow taps with a temporary sampler while WebGPU uses integer alpha taps', () => {
  const src = surface(16,16), dst = surface(16,16), scratch = surface(16,16);
  for (const [x,y,integer] of [[0,0,1],[-2,1,1],[-1.5,2,0],[2,-.5,0]]) {
    let glFlag, wgFlag;
    const sampler = {}, bound = [];
    const args = [dst,scratch,src,4,x,y,[1,0,0,.5]];
    GLCompositor.prototype.shadow.call({ useComposite(kind) { assert.equal(kind, 1); },
      gl:{useProgram(){},uniform1f(){},uniform1i(){},uniform2f(){},uniform4f(){},
        bindSampler(unit, object) { bound.push([unit, object]); }}, uniforms:{}, linearSampler: sampler,
      draw(_out, _src, _aux, op, _mode, _space, flags) { if (op === 6) glFlag = flags; },
    }, ...args);
    const floats = new Float32Array(44);
    WebGPUCompositor.prototype.shadow.call({
      paramFloats:floats, paramInts:new Int32Array(floats.buffer),
      dispatchCompute(entry) {
        if (entry === 'shadow_alpha_grow_h') assert.equal(this.paramInts[13], 1);
        if (entry === 'shadow_comp_v') wgFlag = this.paramInts[13];
      },
    }, ...args);
    assert.equal(glFlag, integer);
    assert.equal(wgFlag, integer);
    assert.deepEqual(bound, [[0, sampler], [0, null]]);
  }
});

test('WebGL narrows proven 1:1 relays without splitting texture runs or retaining stale bounds', t => {
  let packed;
  const draws = [];
  const gl = new Proxy({
    TEXTURE0: 100, MAX_TEXTURE_IMAGE_UNITS: 200,
    getParameter: () => 16, getExtension: () => null, isContextLost: () => false,
    bufferSubData: (_target, _offset, data, start, length) => { packed = data.slice(start, start + length); },
    drawArraysInstanced: (_mode, _first, _verts, count) => { draws.push(count); },
  }, { get: (obj, key) => obj[key] ?? (() => ({})) });
  const old = globalThis.document;
  globalThis.document = { createElement: () => ({ getContext: () => gl }) };
  t.after(() => { if (old) globalThis.document = old; else delete globalThis.document; });
  const gpu = new GLCompositor();
  const scene = { ...surface(640, 480), texture: {} };
  const source = { ...scene, texture: {}, contentBounds: [128, 96, 384, 288] };
  const overlay = { ...scene, texture: {}, contentBounds: [320, 240, 448, 336] };
  const transparent = { ...scene, texture: {}, contentBounds: [0, 0, 0, 0] };
  const sprite = image => ({ image, x: 0, y: 0, width: 640, height: 480, alpha: 1, blend: 0 });
  gpu.sprites(scene, [sprite(source), sprite(overlay), sprite(transparent)]);
  assert.deepEqual(draws, [2]);
  assert.equal(packed.length, 2 * 20);
  const approx = (actual, expected) => assert.ok(Math.abs(actual - expected) <= 1e-6);
  approx(packed[0], -.6);
  approx(packed[1], -.6);
  approx(packed[3], .2);
  approx(packed[12], .2);
  approx(packed[13], .2);
  approx(packed[14], .6);
  assert.deepEqual(scene.contentBounds, [128, 96, 448, 336]);

  const scaled = { ...surface(1281, 961), texture: {} };
  const sx = scaled.width / 640, sy = scaled.height / 480;
  gpu.sprites(scaled, [sprite(source), sprite(overlay)], true, sx, sy);
  const unmodified = packed;
  gpu.sprites(scaled, [sprite(source), sprite(transparent), sprite(overlay)], true, sx, sy);
  assert.deepEqual(draws.slice(-2), [2, 2]);
  assert.deepEqual(packed, unmodified);
  const drawCount = draws.length;
  gpu.sprites(scaled, [sprite(transparent)], true, sx, sy);
  assert.equal(draws.length, drawCount);
  assert.deepEqual(scaled.contentBounds, [0, 0, 0, 0]);
  gpu.sprites(scaled, [{ ...sprite(transparent), matrix: Array(20).fill(0) }], true, sx, sy);
  assert.equal(draws.at(-1), 1);
  gpu.sprites(scaled, [{ ...sprite(transparent), blend: 4 }], true, sx, sy);
  assert.equal(draws.length, drawCount + 2);

  gpu.sprites(scene, [{ ...sprite(source), blend: 4 }]);
  approx(packed[0], -1);
  approx(packed[3], 1);
  approx(packed[12], 0);
  assert.deepEqual(scene.contentBounds, [0, 0, 640, 480]);

  gpu.clear(source);
  assert.deepEqual(source.contentBounds, [0, 0, 0, 0]);
  gpu.upload(source, new Uint8Array(640 * 480 * 4));
  assert.equal(source.contentBounds, undefined);
  gpu.clear(scene);
  gpu.color(scene, source, Array(20).fill(0));
  assert.equal(scene.contentBounds, undefined);
  gpu.dispose();
});

test('regional damage covers both sprite poses, erasure and unproven source writes', async () => {
  const { spriteDamage, spatialDamage } = await import('../dist/plane-damage.js');
  const image = { width: 12, height: 12, premultiplied: false };
  const sprite = { image, x: 30, y: 10, width: 12, height: 12, alpha: 1, blend: 0 };
  const write = () => ({ revision: 1, previous: 0 });
  const measure = (sprites, previous) => spriteDamage(sprites, 500, 500, write, () => undefined, previous);
  const first = measure([sprite]);
  assert.equal(first.region, undefined);
  assert.deepEqual(measure([sprite], first.snapshots).region, [0, 0, 0, 0]);

  sprite.x = 35;
  const moved = measure([sprite], first.snapshots);
  assert.deepEqual(moved.region, [29, 9, 48, 23]);
  assert.deepEqual(measure([], moved.snapshots).region, [34, 9, 48, 23]);
  sprite.transform = [1, 0, 3, 0, 1, 0];
  assert.deepEqual(measure([sprite], moved.snapshots).region, [0, 0, 500, 500]);

  const relay = { ...sprite, image: { width: 500, height: 500, premultiplied: true },
    transform: undefined, x: 0, y: 0, width: 500, height: 500 };
  const before = measure([relay]).snapshots;
  const incoming = [32, 3, 63, 39];
  const propagate = previous => spriteDamage([relay], 500, 500,
    () => ({ revision: 3, previous, region: incoming }), () => undefined, before).region;
  assert.deepEqual(propagate(1), incoming);
  assert.deepEqual(propagate(2), [0, 0, 500, 500]);

  assert.deepEqual(spatialDamage(incoming, 500, 500,
    { type: 'shadow', blur: 4, x: -2.5, y: 5, color: [0, 0, 0, 1], offset: 2 }),
  [[30, 1, 65, 41], [23, 1, 72, 41], [19, 0, 76, 53]]);
});

test('retained surface budgets recover when the same plane changes backing size', () => {
  const gpu = backend();
  gpu.regionLighting = true;
  gpu.surfaceWrite = () => ({ revision: 1, previous: 0 });
  gpu.surfaceBounds = () => undefined;
  const graph = new GLPlaneGraph(gpu, 672, 480);
  const sprites = [{ image: surface(32, 32), x: 2, y: 3, width: 32, height: 32, alpha: 1, blend: 0 }];

  for (const [i, width] of [4083, 4084, 4085, 4086, 4087, 4088, 4089].entries()) {
    graph.render([{
      id: 1, width, height: 4096, target: 'visible', revision: i + 1,
      operations: [{ type: 'sprites', sprites }],
    }]);
    assert.equal(graph.regionPlanes.get(`1/${width}x4096`).surface.width, width);
    assert.ok(graph.regionBytes <= 128 * 1024 * 1024);
  }
  for (let i = 0; i < 60; i++) graph.render([]);
  assert.equal(graph.regionPlanes.size, 0);
  assert.equal(graph.regionBytes, 0);
  graph.dispose();
});
test('focused lighting follows only stationary native shadow dependencies', () => {
  const graph = new GLPlaneGraph(backend(), 672, 480);
  const planes = [
    { id: 1, filters: [{ type: 'shadow', blur: 4, x: 0, y: 0, color: [0, 0, 0, 1] }],
      operations: [{ type: 'relay', source: 2, blend: 1 }] },
    { id: 2, operations: [{ type: 'relay', source: 3, blend: 1 }] },
    { id: 3, operations: [] },
    { id: 4, operations: [{ type: 'relay', source: 3, blend: 1 }] },
  ];
  graph.worldOrigin = [512, 320];
  assert.deepEqual([...graph.shadowDependencies(planes)], []);
  assert.deepEqual([...graph.shadowDependencies(planes)], [1, 2, 3]);
  graph.worldOrigin = [512, 321];
  assert.deepEqual([...graph.shadowDependencies(planes)], []);
});

test('higher-density plane relay bounds preserve the sampler footprint and full fallback', () => {
  const image = { ...surface(672, 480), smooth: true };
  const sprite = { image, x: 0, y: 0, width: 672, height: 480, blend: 1, alpha: 1 };
  const sx = 1857 / 672, sy = 1326 / 480;
  const bounds = [0, 11, 15, 480];
  const project = (input, region = bounds) => scaledRelayContentBounds(input, region, sx, sy, 1857, 1326);
  assert.deepEqual(project(sprite), [0, 26, 46, 1326]);
  assert.deepEqual(project(sprite, [0, 0, 0, 0]), [0, 0, 0, 0]);
  assert.equal(scaledRelayContentBounds(sprite, undefined, sx, sy, 1857, 1326), undefined);
  assert.equal(project({ ...sprite, blend: 4 }), undefined);
  assert.equal(project({ ...sprite, uv: [0, 0, 0.9, 1] }), undefined);
  assert.equal(project({ ...sprite, clip: [0, 0, 10, 10] }), undefined);
  assert.equal(project({ ...sprite, transform: [1, 0, .25, 0, 1, 0] }), undefined);
  assert.equal(relayBoundsClip([0, 0, 1857, 1326], sprite, sx, sy), undefined);
});

test('rays filter defaults flags to FILTER_OVERLAY|FILTER_UNDERLAY (3) when omitted', () => {
  const compiled = compileGPUFilters([{ type: 'rays', size: 40 }], () => undefined);
  assert.ok(compiled.ok);
  assert.equal(compiled.value[0].type, 'rays');
  assert.equal(compiled.value[0].flags, 3);
  const zero = compileGPUFilters([{ type: 'rays', flags: 0 }], () => undefined);
  assert.ok(zero.ok);
  assert.equal(zero.value[0].flags, 0);
});

test('fogOfWar passes logical plane size even when physical backing is upscaled (AA off)', async () => {
  const { qualityPreset } = await import('../dist/graphics-quality.js');
  const gpu = backend();
  const fogCalls = [];
  gpu.post = () => {};
  gpu.fogOfWar = (target, source, fog) => {
    fogCalls.push({ tw: target.width, th: target.height, sw: source.width, sh: source.height, fog });
  };
  const graph = new GLPlaneGraph(gpu, 480, 480, undefined, undefined, {
    ...qualityPreset('original'), resolutionScale: '100%', antiAliasing: 'off',
  });
  const grid = surface(15, 15);
  const world = { id: 50, target: '*game', world: true, operations: [{ type: 'sprites', sprites: [{ image: surface(32, 32), x: 0, y: 0, width: 32, height: 32, alpha: 1, blend: 0 }] }] };
  const master = {
    id: 57, overlay: true, operations: [{
      type: 'relay', source: 50, alpha: 1, blend: 0,
      fog: { grid, eyeX: 7.5, eyeY: 7.5, padPx: 0, padY: 0, cols: 15, rows: 15, mode: 0 },
    }],
  };
  const res = graph.tryRender([world, master], () => null, { width: 960, height: 960 });
  assert.ok(res.ok);
  assert.equal(fogCalls.length, 1);
  assert.equal(fogCalls[0].sw, 960);
  assert.equal(fogCalls[0].sh, 960);
  assert.equal(fogCalls[0].fog.logicalWidth, 480);
  assert.equal(fogCalls[0].fog.logicalHeight, 480);
  graph.dispose();
});

test('lighting relay packs raw light and emissive alpha before smoothing and inverse mask on the first frame', async () => {
  const { qualityPreset } = await import('../dist/graphics-quality.js');
  const { PostPass } = await import('../dist/gpu-types.js');
  const gpu = backend(), events = [];
  gpu.post = (out, src, aux, pass, flags) => events.push({out,src,aux,pass,flags});
  gpu.mask = (out, mask, src) => events.push({out,src,mask,pass:'cut'});
  const graph = new GLPlaneGraph(gpu, 96,32, undefined, undefined, qualityPreset('ultra'));
  const grid = surface(3,1);
  graph.walls = {grid, transform:[96,32,0,0], version:'v1'};
  graph.render([
    {id:0,target:'*world',world:true,operations:[]},
    {id:1,target:'*RENDER_PLANE_EMISSIVE',operations:[]},
    {id:2,target:'*lighting_plane',lighting:true,operations:[],filters:[{type:'mask',source:1,inverse:true}]},
    {id:3,operations:[{type:'relay',source:0,lightSource:2,enhance:true}]},
  ]);
  const event = pass => events.find(e => e.pass === pass);
  const pack = event(PostPass.PackLight), smooth = event(PostPass.Lighting), cut = event('cut');
  assert.deepEqual(events.slice(0,3).map(e=>e.pass),[PostPass.PackLight, PostPass.Lighting, 'cut']);
  assert.equal(pack.src, smooth.src);
  assert.equal(pack.aux, cut.mask);
  assert.equal(smooth.out, cut.src);
  assert.equal(smooth.aux, grid);
  assert.equal(event(PostPass.Plate).aux, pack.out);
  assert.equal(event(PostPass.Occlude).aux, grid);
  assert.equal(event(PostPass.Seed).src, event(PostPass.Occlude).out);
  assert.equal(event(PostPass.Extract).aux, pack.out);
  graph.dispose();
});

test('dust reuses the direct shadow texture and never retraces cached lighting',async()=>{
  const {UltraWorld}=await import('../dist/ultra-pipeline.js');
  const {PostPass}=await import('../dist/gpu-types.js');
  const {qualityPreset}=await import('../dist/graphics-quality.js');
  const gpu=backend(), ultra=new UltraWorld(gpu);
  const passes=[];
  gpu.post=(target,src,aux,pass,flags,scale,transform,time)=>passes.push({target,aux,pass,flags,scale,transform,time});
  const world=surface(160,160), quality=qualityPreset('ultra');
  const transform=[160,160,8,16];
  ultra.walls={grid:surface(5,5),transform,version:'closed'};
  ultra.lighting={origin:[320,640],transform,lights:[[360,704,180,5,255,64,0,0,25]]};
  ultra.beginFrame(0);
  ultra.cachedShade(world,undefined,quality,'fixed');
  const direct=passes.filter(p=>p.pass===PostPass.Direct);
  assert.equal(direct.length,1);
  assert.equal(passes.at(-1).aux,direct[0].target);
  passes.length=0;
  ultra.beginFrame(1);
  ultra.cachedShade(world,undefined,{...quality,dustDensity:.8},'fixed');
  assert.equal(passes.length,1);
  assert.equal(passes[0].pass,PostPass.Material);
  assert.equal(passes[0].aux,direct[0].target);
  assert.equal(passes[0].scale,.8);
  assert.equal(passes[0].time,1);
  assert.deepEqual(passes[0].transform,[160,160,312,624]);
  ultra.dispose();
});

test('WebGL2 Ultra fast mode caps GI field resolution, skips 3rd bilateral pass, and honors fast flag in GLSL', async () => {
  const { UltraWorld } = await import('../dist/ultra-pipeline.js');
  const { PostPass } = await import('../dist/gpu-types.js');
  const { qualityPreset } = await import('../dist/graphics-quality.js');
  const { postFragmentGLSL } = await import('../dist/ultra-glsl.js');
  const glsl = postFragmentGLSL('transport');
  assert.ok(glsl.includes('bool fast = (flags & 4) != 0;'), 'transport GLSL must honor fast bit');

  const gpu = backend();
  gpu.kind = 'webgl';
  const passes = [];
  gpu.post = (target, src, aux, pass, flags) => passes.push({ target, pass, flags });
  const ultra = new UltraWorld(gpu);
  const world = surface(1600, 1600), light = surface(544, 544);
  const quality = qualityPreset('ultra');

  ultra.beginFrame();
  ultra.shade(surface(1600, 1600), world, light, quality);
  assert.ok(passes[0].target.width <= 256 && passes[0].target.height <= 256, `expected <=256 fast WebGL2 field, got ${passes[0].target.width}x${passes[0].target.height}`);
  assert.deepEqual(passes.filter(p => p.pass === PostPass.Bilateral).map(p => p.flags), [1, 2]);

  passes.length = 0;
  ultra.adaptiveFast = true;
  ultra.beginFrame();
  ultra.shade(surface(1600, 1600), world, light, quality);
  assert.ok(passes[0].target.width <= 192 && passes[0].target.height <= 192, `expected <=192 adaptiveFast WebGL2 field, got ${passes[0].target.width}x${passes[0].target.height}`);
  assert.deepEqual(passes.filter(p => p.pass === PostPass.Bilateral).map(p => p.flags), [1]);
  ultra.dispose();
});

test('physicalMotion keeps lighting/mask data planes logical and caps world backing at 2x', async () => {
  const { qualityPreset } = await import('../dist/graphics-quality.js');
  const gpu = backend();
  gpu.color = () => {};
  const graph = new GLPlaneGraph(gpu, 480, 480, undefined, undefined, qualityPreset('original'));
  graph.physicalMotion = true;
  const planes = [
    { id: 0, revision: 1, world: true, target: 'world', operations: [] },
    { id: 1, revision: 2, lighting: true, target: 'lighting_plane', operations: [] },
    { id: 2, revision: 3, target: 'RENDER_PLANE_EMISSIVE', operations: [] },
    { id: 3, revision: 4, overlay: true, hiDpi: true, operations: [] },
  ];
  const res = graph.tryRender(planes, undefined, { width: 1920, height: 1920 });
  assert.ok(res.ok);
  assert.deepEqual([graph.cache.get(0).surface.width, graph.cache.get(0).surface.height], [960, 960]);
  assert.deepEqual([graph.cache.get(1).surface.width, graph.cache.get(1).surface.height], [480, 480]);
  assert.deepEqual([graph.cache.get(2).surface.width, graph.cache.get(2).surface.height], [480, 480]);
  assert.deepEqual([graph.cache.get(3).surface.width, graph.cache.get(3).surface.height], [1920, 1920]);
  graph.dispose();
});

test('GLTextures burst uploads enforce pixel cap to prevent cold-join frame freezes', t => {
  class Atlas { naturalWidth = 512; naturalHeight = 512; }
  const previous = globalThis.HTMLImageElement;
  globalThis.HTMLImageElement = Atlas;
  t.after(() => { globalThis.HTMLImageElement = previous; });
  const gpu = backend(), textures = new GLTextures(gpu);
  textures.beginFrame(true);
  let uploaded = 0;
  for (let i = 0; i < 20; i++) {
    if (textures.frame(new Atlas(), null, 0, 0, 32, 32, [], `cold-${i}.dmi`)) uploaded++;
  }
  textures.endFrame();
  assert.ok(uploaded >= 1 && uploaded <= 8, `expected bounded burst upload count in 1..8, got ${uploaded}`);
  textures.dispose();
});

test('GLTextures packs small region=true DMI frames into a shared 2048x2048 dynamic atlas and keeps >128px frames individual', t => {
  class Atlas { naturalWidth = 1024; naturalHeight = 512; }
  const previous = globalThis.HTMLImageElement;
  const previousNow = performance.now;
  globalThis.HTMLImageElement = Atlas;
  performance.now = () => 1000;
  t.after(() => { globalThis.HTMLImageElement = previous; performance.now = previousNow; });
  const gpu = backend(), textures = new GLTextures(gpu, 64 * 1024 * 1024);
  const img = new Atlas();
  const raw = { width: 1024, height: 512, data: new Uint8Array(1024 * 512 * 4).fill(255) };
  textures.beginFrame();
  const r1 = textures.frame(img, raw, 0, 0, 32, 32, [], 'large.dmi');
  const r2 = textures.frame(img, raw, 32, 0, 32, 32, [], 'large.dmi');
  const big = textures.frame(img, raw, 0, 0, 256, 256, [], 'large.dmi');
  textures.endFrame();
  assert.equal(r1.image, r2.image, 'two 32x32 cropped frames share one dynamic atlas surface');
  assert.deepEqual([r1.image.width, r1.image.height], [2048, 2048]);
  assert.deepEqual(r1.uv, [0, 0, 32 / 2048, 32 / 2048]);
  assert.deepEqual(r2.uv, [32 / 2048, 0, 64 / 2048, 32 / 2048]);
  assert.equal(textures.pin(r1.image, r1.uv), true);
  assert.notEqual(big.image, r1.image, '>128px cropped frames stay on individual textures');
  assert.deepEqual([big.image.width, big.image.height], [256, 256]);
  assert.deepEqual(big.uv, [0, 0, 1, 1]);
  textures.dispose();
  assert.equal(textures.pin(r1.image, r1.uv), false, 'disposed atlas slots no longer pin');
});

test('postEncoding avoids 4x texelFetch on opaque premultiplied plates and hasBeams filters wide corridor tubes', async () => {
  const { postEncoding } = await import('../dist/gpu-types.js');
  const { hasBeams } = await import('../dist/ultra-pipeline.js');
  const { qualityPreset } = await import('../dist/graphics-quality.js');
  assert.equal(postEncoding({ width: 64, height: 64, premultiplied: true, opaque: true }), 0);
  assert.equal(postEncoding({ width: 64, height: 64, premultiplied: true, opaque: false }), 2);
  assert.equal(postEncoding({ width: 64, height: 64, premultiplied: true, smooth: true }), 1);
  const ultra = qualityPreset('ultra');
  assert.equal(hasBeams(ultra, [[0, 0, 128, 1, 255, 255, 255, 0, 85]]), false, '170 deg corridor tube (coneHalf=85) is excluded');
  assert.equal(hasBeams(ultra, [[0, 0, 128, 1, 255, 255, 255, 0, 45]]), true, 'narrow flashlight cone (coneHalf=45) enables beams');
  assert.equal(hasBeams(ultra, [[0, 0, 128, 1, 255, 255, 255, 0, 65]]), true, 'boundary coneHalf=65 enables beams');
});

test('WebGPU presentation backpressure uses a per-frame sliding window (<3 in-flight)', async () => {
  const resolvers = [];
  const gpu = Object.assign(Object.create(WebGPUCompositor.prototype), {
    trackPresentations: false,
    pendingPresentations: 0,
    configuredSize: '16:16',
    canvas: { width: 16, height: 16 },
    paramFloats: new Float32Array(44),
    paramInts: new Int32Array(44),
    encoderSurfaces: new Set(),
    dummyView: {},
    presentPipeline: {},
    device: {
      queue: {
        onSubmittedWorkDone: () => new Promise(r => resolvers.push(r)),
      },
    },
    setMatrix() {},
    allocUniform: () => 0,
    flushClear() {},
    flush() {},
    timestampWrites: () => undefined,
    getCompBindGroup: () => ({}),
    getEncoder: () => ({
      beginRenderPass: () => ({ setPipeline() {}, setBindGroup() {}, draw() {}, end() {} }),
    }),
    ctx: { getCurrentTexture: () => ({ createView: () => ({}) }) },
  });
  const src = { width: 16, height: 16, premultiplied: false, view: {} };
  assert.equal(gpu.canPresentFrame(), true);
  gpu.present(src);
  assert.equal(gpu.canPresentFrame(), true);
  gpu.present(src);
  assert.equal(gpu.canPresentFrame(), true);
  gpu.present(src);
  assert.equal(gpu.canPresentFrame(), false, '3 in-flight frames pause new submissions');
  resolvers.shift()();
  await Promise.resolve();
  assert.equal(gpu.canPresentFrame(), true, 'completing 1 frame immediately re-opens the sliding window');
});

test('GLCompositor creates FBOs lazily and allocates monotonic disjoint recordTexture rows within a frame', t => {
  let fboCreates = 0;
  const recordUploads = [];
  const gl = new Proxy({
    TEXTURE0: 100, MAX_TEXTURE_IMAGE_UNITS: 200, ARRAY_BUFFER: 300, TRIANGLE_STRIP: 303,
    FRAMEBUFFER_COMPLETE: 36053,
    getParameter: key => key === 200 ? 32 : 'Test adapter',
    getExtension: () => null, isContextLost: () => false,
    checkFramebufferStatus: () => 36053,
    createTexture: () => ({ id: Math.random() }),
    createFramebuffer: () => ({ id: ++fboCreates }),
    texSubImage2D: (_target, _level, xoff, yoff, width, height) => {
      recordUploads.push({ xoff, yoff, width, height });
    },
  }, { get: (obj, key) => obj[key] ?? (() => ({})) });
  const old = globalThis.document;
  globalThis.document = { createElement: () => ({ getContext: () => gl }) };
  t.after(() => { if (old) globalThis.document = old; else delete globalThis.document; });
  const gpu = new GLCompositor();
  const readOnly = gpu.create(64, 64);
  const target = gpu.create(64, 64);
  assert.equal(fboCreates, 0, 'create() does not eagerly allocate framebuffers for textures');
  assert.equal(readOnly.framebuffer, null);
  const m1 = Array(20).fill(0), m2 = Array(20).fill(1);
  const sprite = (matrix) => ({ image: readOnly, x: 0, y: 0, width: 32, height: 32, alpha: 1, blend: 0, matrix });
  gpu.beginFrame(false);
  gpu.sprites(target, [sprite(m1)]);
  assert.equal(fboCreates, 1, 'target FBO allocated lazily on first render');
  assert.equal(readOnly.framebuffer, null, 'read-only source never allocates an FBO');
  assert.deepEqual(recordUploads, [{ xoff: 0, yoff: 0, width: 320, height: 1 }]);
  // Reusing the same matrix in the same frame triggers zero additional record uploads.
  gpu.sprites(target, [sprite(m1)]);
  assert.equal(recordUploads.length, 1);
  // A new matrix in the same frame uploads to row 1, never overwriting row 0.
  gpu.sprites(target, [sprite(m2)]);
  assert.deepEqual(recordUploads.at(-1), { xoff: 0, yoff: 1, width: 320, height: 1 });
  gpu.endFrame();
  // Next frame reuses persistent matrix rows with zero redundant RGBA32F uploads.
  gpu.beginFrame(false);
  gpu.sprites(target, [sprite(m2)]);
  assert.equal(recordUploads.length, 2, 'repeating cached matrix across frames triggers zero texSubImage2D uploads');
  const m3 = Array(20).fill(0.5);
  gpu.sprites(target, [sprite(m3)]);
  assert.deepEqual(recordUploads.at(-1), { xoff: 0, yoff: 2, width: 320, height: 1 });
  gpu.endFrame();
  gpu.dispose();
});

test('GLTextures packs small/medium whole DMIs (<=256px) into shared dynamic atlas pages with exact sub-cell UVs', t => {
  class Sheet { constructor(w, h) { this.naturalWidth = w; this.naturalHeight = h; } }
  const previous = globalThis.HTMLImageElement;
  const previousNow = performance.now;
  globalThis.HTMLImageElement = Sheet;
  performance.now = () => 1000;
  t.after(() => { globalThis.HTMLImageElement = previous; performance.now = previousNow; });
  const gpu = backend(), textures = new GLTextures(gpu, 64 * 1024 * 1024);
  const small = new Sheet(64, 64), med = new Sheet(256, 256);
  textures.beginFrame();
  const c00 = textures.frame(small, null, 0, 0, 32, 32, [], 'small.dmi');
  const c10 = textures.frame(small, null, 32, 0, 32, 32, [], 'small.dmi');
  const m00 = textures.frame(med, null, 0, 0, 32, 32, [], 'med.dmi');
  textures.endFrame();
  assert.equal(c00.image, c10.image, 'cells of a small whole DMI share the dynamic atlas page');
  assert.equal(c00.image, m00.image, 'small and <=256px whole DMIs pack onto the same 2048x2048 atlas page');
  assert.deepEqual([c00.image.width, c00.image.height], [2048, 2048]);
  assert.deepEqual(c00.uv, [0, 32 / 2048, 32 / 2048, 64 / 2048]);
  assert.deepEqual(c10.uv, [32 / 2048, 32 / 2048, 64 / 2048, 64 / 2048]);
  assert.equal(textures.pin(c00.image, c00.uv), true);
  assert.equal(textures.pin(c10.image, c10.uv), true);
  assert.equal(textures.pin(m00.image, m00.uv), true);
  assert.equal(gpu.calls.filter(([op]) => op === 'create').length, 1, 'only 1 dynamic atlas texture created');
  textures.dispose();
});

test('GLPlaneGraph crops overscanned world relay via viewport UV before upscaling and pools lightInputs', async () => {
  const { PostPass } = await import('../dist/gpu-types.js');
  const { qualityPreset } = await import('../dist/graphics-quality.js');
  const gpu = backend();
  const createdSizes = [];
  const destroyed = [];
  gpu.create = (w, h) => { createdSizes.push([w, h]); return surface(w, h); };
  gpu.destroy = (s) => { destroyed.push([s.width, s.height]); };
  gpu.post = () => {};
  gpu.color = () => {};
  gpu.mask = () => {};
  const graph = new GLPlaneGraph(gpu, 672, 480, undefined, undefined, qualityPreset('high'));
  const display = { width: 1500, height: 1071 };
  const planes = (rev) => [
    { id: 10, width: 800, height: 608, target: '*RENDER_PLANE_EMISSIVE', revision: rev, operations: [] },
    {
      id: 15, width: 800, height: 608, target: '*lighting', lighting: true, revision: rev,
      filters: [{ type: 'mask', source: 10, inverse: true }],
      operations: [],
    },
    { id: 1, width: 800, height: 608, world: true, target: '*game', revision: rev, operations: [] },
    {
      id: 100, overlay: true, gameRelay: true, revision: rev,
      operations: [{
        type: 'relay', source: 1, enhance: true, lightSource: 15,
        width: 672, height: 480, x: 0, y: 0,
        uv: [64 / 800, 64 / 608, (64 + 672) / 800, (64 + 480) / 608],
      }],
    },
  ];
  graph.tryRender(planes(1), undefined, display);
  assert.equal(createdSizes.some(([w, h]) => w > 1500 || h > 1071), false,
    `overscan relay must crop before upscale instead of creating >1500x1071 FBOs: ${JSON.stringify(createdSizes)}`);
  const destroyedBefore = destroyed.length;
  for (let rev = 2; rev <= 6; rev++) graph.tryRender(planes(rev), undefined, display);
  assert.equal(destroyed.length, destroyedBefore, 'updating lighting/world planes reuses pooled surfaces without destroying 800x608 FBOs');
  graph.dispose();
});

test('GLCompositor canPresentFrame enforces WebGL2 fenceSync backpressure, timeout eviction, and dispose cleanup', t => {
  let now = 1000;
  t.mock.method(performance, 'now', () => now);
  const fences = [];
  const deleted = [];
  let flushes = 0;
  const gl = {
    SYNC_GPU_COMMANDS_COMPLETE: 1,
    SYNC_STATUS: 2,
    SIGNALED: 3,
    UNSIGNALED: 4,
    isContextLost: () => false,
    fenceSync: () => { const s = { signaled: false }; fences.push(s); return s; },
    getSyncParameter: (sync) => sync.signaled ? 3 : 4,
    deleteSync: (sync) => { deleted.push(sync); },
    flush: () => { flushes++; },
    deleteQuery() {}, deleteProgram() {}, deleteShader() {}, deleteSampler() {},
    deleteVertexArray() {}, deleteBuffer() {}, deleteTexture() {}, getExtension: () => null,
  };
  const makeGpu = (tier) => Object.assign(Object.create(GLCompositor.prototype), {
    gl,
    gpuInfo: { tier, backend: 'webgl', renderer: 'Test' },
    canvas: { width: 16, height: 16 },
    presentFences: [],
    trackPresentations: false,
    scratchPool: [],
    ultraPrograms: new Map(),
    programs: new Map(),
    drawPost() {},
    endFrame() {},
  });
  const src = surface(16, 16);
  const igpu = makeGpu('integrated');
  assert.equal(igpu.canPresentFrame(), true);
  igpu.present(src);
  assert.equal(igpu.canPresentFrame(), true);
  igpu.present(src);
  assert.equal(igpu.canPresentFrame(), true);
  igpu.present(src);
  assert.equal(igpu.canPresentFrame(), false, 'integrated tier pauses at 3 in-flight WebGL2 frames');
  assert.equal(flushes, 3);
  fences[0].signaled = true;
  assert.equal(igpu.canPresentFrame(), true, 'signaled fence re-opens integrated sliding window');
  assert.equal(deleted.length, 1);
  igpu.present(src);
  assert.equal(igpu.canPresentFrame(), false);
  now += 300;
  assert.equal(igpu.canPresentFrame(), true, '250ms timeout evicts stuck unsignaled fences');
  assert.equal(deleted.length, 4);

  const dgpu = makeGpu('discrete');
  assert.equal(dgpu.canPresentFrame(), true);
  dgpu.present(src);
  dgpu.present(src);
  dgpu.present(src);
  assert.equal(dgpu.canPresentFrame(), true, 'discrete tier allows 3 in-flight and accepts a 4th');
  dgpu.present(src);
  assert.equal(dgpu.canPresentFrame(), false, 'discrete tier pauses at 4 in-flight frames');
  const beforeDispose = deleted.length;
  dgpu.dispose();
  assert.equal(deleted.length - beforeDispose, 4, 'dispose cleans up all pending fences');
});

test('GLCompositor bloom and shadow use half-res scratch on large planes (>=480x360) and full-res on small planes', () => {
  const sampler = {};
  const makeCtx = () => {
    const draws = [];
    const pool = [];
    const ctx = {
      useComposite(kind) { assert.equal(kind, 1); },
      uniforms: {},
      linearSampler: sampler,
      gl: {
        uniform1f() {}, uniform1i() {}, uniform2f() {}, uniform4f() {},
        bindSampler() {},
      },
      takeScratch: (w, h) => ({ width: w, height: h, premultiplied: false }),
      releaseScratch: (s) => { pool.push(s); },
      draw(out, src, aux, op, mode, _space, flags) {
        draws.push({ out: [out.width, out.height], src: [src.width, src.height], op, mode, flags });
      },
    };
    return { ctx, draws, pool };
  };

  for (const fieldOnly of [false, true]) {
    const { ctx, draws, pool } = makeCtx();
    const big = surface(800, 608);
    GLCompositor.prototype.bloom.call(ctx, surface(800, 608), big, surface(800, 608), surface(800, 608), [0, 0, 0], 2, 1, 255, fieldOnly);
    assert.deepEqual(draws.map(d => [d.op, d.mode, d.flags, d.out]), [
      [8, 2, undefined, [400, 304]],
      [9, 0, 3, [400, 304]],
      [9, 1, 3, [400, 304]],
      [10, Number(fieldOnly), undefined, [800, 608]],
    ]);
    assert.equal(pool.length, 2, 'half-res bloom releases both scratch surfaces');
  }

  {
    const { ctx, draws } = makeCtx();
    const small = surface(64, 64);
    GLCompositor.prototype.bloom.call(ctx, surface(64, 64), small, surface(64, 64), surface(64, 64), [0, 0, 0], 2, 1, 255, false);
    assert.deepEqual(draws[0].out, [64, 64]);
    assert.equal(draws[0].mode, 1, 'small surface bloom stays full-res');
  }

  {
    const { ctx, draws, pool } = makeCtx();
    const big = surface(800, 608);
    GLCompositor.prototype.shadow.call(ctx, surface(800, 608), surface(800, 608), big, 4, 2, -2, [0, 0, 0, 0.5], 0, undefined, false);
    assert.deepEqual(draws.map(d => [d.op, d.mode, d.out]), [
      [11, 1, [400, 304]],
      [5, 0, [400, 304]],
      [6, 1, [400, 304]],
      [6, 2, [800, 608]],
    ]);
    assert.equal(pool.length, 2, 'half-res shadow releases both scratch surfaces');
  }
});

test('GLPlaneGraph keeps internal * non-world planes logical, defers SMAA past overscan crop, avoids Coverage on single HUD, and skips 1:1 Upscale', async () => {
  const { PostPass } = await import('../dist/gpu-types.js');
  const { qualityPreset } = await import('../dist/graphics-quality.js');
  const gpu = backend();
  const postCalls = [];
  const blendOpaqueCalls = [];
  const blendCalls = [];
  const presentCalls = [];
  gpu.post = (target, src, aux, pass, flags) => {
    postCalls.push({ tw: target.width, th: target.height, sw: src.width, sh: src.height, pass, flags });
  };
  gpu.color = () => {};
  gpu.mask = () => {};
  gpu.blendOpaque = (target, src, mode) => { blendOpaqueCalls.push({ tw: target.width, th: target.height, mode }); };
  gpu.blend = (...args) => { blendCalls.push(args); };
  gpu.present = (src, size, sharp, pass, flags) => { presentCalls.push({ sw: src.width, sh: src.height, size, pass, flags }); };

  const ultra = qualityPreset('ultra');
  const graph = new GLPlaneGraph(gpu, 672, 480, undefined, undefined, ultra);
  const display = { width: 1704, height: 1217 };
  const hudSprite = { image: surface(32, 32), x: 0, y: 0, width: 32, height: 32, alpha: 1, blend: 0 };
  const planes = [
    { id: 1, target: '*Space Parallax', revision: 1, operations: [{ type: 'sprites', sprites: [hudSprite] }] },
    { id: 2, width: 800, height: 608, world: true, target: '*game', revision: 1, operations: [{ type: 'relay', source: 1, x: 0, y: 0, width: 672, height: 480 }] },
    {
      id: 100, overlay: true, gameRelay: true, revision: 1,
      operations: [
        { type: 'relay', source: 2, enhance: true, width: 672, height: 480, x: 0, y: 0,
          uv: [64 / 800, 64 / 608, (64 + 672) / 800, (64 + 480) / 608] },
        { type: 'sprites', sprites: [hudSprite] },
      ],
    },
  ];
  const res = graph.tryRender(planes, undefined, display);
  assert.ok(res.ok);
  assert.deepEqual([graph.cache.get(1).surface.width, graph.cache.get(1).surface.height], [672, 480],
    'non-world * internal plane stays logical instead of supersampling to 1704x1217');
  const smaaEdges = postCalls.find(p => p.pass === PostPass.SmaaEdges);
  assert.deepEqual([smaaEdges.tw, smaaEdges.th], [672, 480], 'SMAA runs on cropped 672x480 viewport rather than 800x608 overscan');
  assert.equal(postCalls.some(p => p.pass === PostPass.Coverage), false, 'single HUD surface skips PostPass.Coverage');
  assert.equal(postCalls.some(p => p.pass === PostPass.Guard), true, 'single HUD surface still feeds PostPass.Guard');
  assert.equal(blendCalls.length, 0, 'Ultra root master composites directly onto opaque output without full-res blend FBO');
  assert.ok(blendOpaqueCalls.length >= 2, 'world and HUD blend directly onto output');

  postCalls.length = 0;
  graph.present(res.value, display);
  assert.equal(postCalls.some(p => p.pass === PostPass.Upscale), false, '1:1 present skips redundant PostPass.Upscale copy');
  assert.equal(presentCalls[0].pass, PostPass.Finish);
  graph.dispose();
});

test('UltraWorld reuses per-size scratch buffers across alternating world plate sizes without destroying FBOs', async () => {
  const { UltraWorld } = await import('../dist/ultra-pipeline.js');
  const { qualityPreset } = await import('../dist/graphics-quality.js');
  const gpu = backend();
  gpu.kind = 'webgl';
  gpu.post = () => {};
  const ultra = new UltraWorld(gpu);
  const q = qualityPreset('ultra');
  const big = surface(800, 608), small = surface(672, 480);
  ultra.beginFrame(0);
  ultra.shade(surface(800, 608), big, undefined, q);
  ultra.shade(surface(672, 480), small, undefined, q);
  const createsAfterWarmup = gpu.calls.filter(([op]) => op === 'create').length;
  const destroysAfterWarmup = gpu.calls.filter(([op]) => op === 'destroy').length;
  for (let i = 1; i <= 5; i++) {
    ultra.beginFrame(i);
    ultra.shade(surface(800, 608), big, undefined, q);
    ultra.shade(surface(672, 480), small, undefined, q);
  }
  assert.equal(gpu.calls.filter(([op]) => op === 'create').length, createsAfterWarmup, 'no new textures allocated after warmup');
  assert.equal(gpu.calls.filter(([op]) => op === 'destroy').length, destroysAfterWarmup, 'no textures destroyed across alternating sizes');
  ultra.dispose();
});

test('GLTextures uploads region=true DMI crops as flipped CPU RGBA bytes instead of HTMLCanvasElement', t => {
  class BigSheet { naturalWidth = 1024; naturalHeight = 1024; }
  const oldImg = globalThis.HTMLImageElement;
  const oldDoc = globalThis.document;
  globalThis.HTMLImageElement = BigSheet;
  const rgba = new Uint8ClampedArray(32 * 32 * 4);
  rgba[0] = 11; rgba[1] = 22; rgba[2] = 33; rgba[3] = 255; // top-left pixel
  globalThis.document = {
    createElement: () => ({
      width: 0, height: 0,
      getContext: () => ({
        clearRect() {},
        drawImage() {},
        getImageData: (_x, _y, w, h) => ({ data: rgba.subarray(0, w * h * 4) }),
      }),
    }),
  };
  t.after(() => {
    globalThis.HTMLImageElement = oldImg;
    if (oldDoc) globalThis.document = oldDoc; else delete globalThis.document;
  });
  const gpu = backend();
  const textures = new GLTextures(gpu, 64 * 1024 * 1024);
  textures.beginFrame();
  const region = textures.frame(new BigSheet(), null, 0, 0, 32, 32, [], 'giant-uncached.dmi');
  textures.endFrame();
  assert.ok(region);
  const uploads = gpu.calls.filter(([op]) => op === 'upload');
  const imageUploads = gpu.calls.filter(([op]) => op === 'uploadImage');
  assert.equal(uploads.length, 1, 'cropped frame uploads via CPU Uint8Array gpu.upload');
  assert.equal(imageUploads.length, 0, 'avoids HTMLCanvasElement texSubImage2D on busy dynamic atlas');
  const uploadedBytes = uploads[0][2];
  const bottomRow = 31 * 32 * 4;
  assert.deepEqual([...uploadedBytes.subarray(bottomRow, bottomRow + 4)], [11, 22, 33, 255], 'top row is Y-flipped to bottom row for WebGL');
  textures.dispose();
});

test('GLPlaneGraph zero-copy aliases 1:1 overscan relays, fuses clamping-safe RGB color filters, and direct-roots Original', () => {
  const gpu = backend();
  gpu.sprites = (t, s) => { t.premultiplied = true; gpu.calls.push(['sprites', t, s.length]); };
  gpu.color = (t, _s, m) => { t.premultiplied = false; gpu.calls.push(['color', t, m]); };
  gpu.blendOpaque = (t) => { gpu.calls.push(['blendOpaque', t]); };
  const graph = new GLPlaneGraph(gpu, 672, 480);
  const img = surface(32, 32);
  const half = [0.5,0,0,0, 0,0.5,0,0, 0,0,0.5,0, 0,0,0,1, 0,0,0,0];
  const shift = [0.5,0,0,0, 0,0.5,0,0, 0,0,0.5,0, 0,0,0,1, 0.25,0.25,0.25,0];
  const cutoff = [1.5,0,0,0, 0,1.5,0,0, 0,0,1.5,0, 0,0,0,1, -0.25,-0.25,-0.25,0];
  const planes = [
    { id: 1, target: '*emissive', width: 800, height: 608, operations: [{ type: 'sprites', sprites: [{ image: img, x: 0, y: 0, width: 32, height: 32, alpha: 1, blend: 0 }] }] },
    // Pure 1:1 overscan relay must zero-copy alias plane 1 without drawing sprites.
    { id: 2, target: '*emissive_mask', width: 800, height: 608, operations: [{ type: 'relay', source: 1, width: 800, height: 608, blend: 1, alpha: 1 }] },
    // Two clamping-safe RGB color filters fuse into 1 gpu.color pass.
    { id: 3, target: '*safe_color', width: 800, height: 608, operations: [{ type: 'relay', source: 2, width: 800, height: 608, blend: 1, alpha: 1 }],
      filters: [{ type: 'color', matrix: half, space: 0 }, { type: 'color', matrix: shift, space: 0 }] },
    // A cutoff color filter that can exceed [0,1] keeps 2 separate gpu.color passes.
    { id: 4, target: '*cutoff_color', width: 800, height: 608, operations: [{ type: 'relay', source: 2, width: 800, height: 608, blend: 1, alpha: 1 }],
      filters: [{ type: 'color', matrix: cutoff, space: 0 }, { type: 'color', matrix: shift, space: 0 }] },
    // Root visible plane on Original preset composites directly onto output (zero blendOpaque).
    { id: 5, operations: [{ type: 'relay', source: 3, width: 672, height: 480, blend: 1, alpha: 1 }, { type: 'relay', source: 4, width: 672, height: 480, blend: 1, alpha: 1 }] },
  ];
  const res = graph.tryRender(planes);
  assert.equal(res.ok, true);
  const spriteCalls = gpu.calls.filter(([op]) => op === 'sprites');
  const colorCalls = gpu.calls.filter(([op]) => op === 'color');
  const blendOpaqueCalls = gpu.calls.filter(([op]) => op === 'blendOpaque');
  // 1 sprite pass for plane 1 + 1 directRoot sprite pass for plane 5; plane 2 aliased zero-copy!
  assert.equal(spriteCalls.length, 2, 'overscan 1:1 relay aliases without allocating/blitting a duplicate FBO');
  // Plane 3 fused 2 -> 1 color pass; plane 4 preserved 2 cutoff color passes => 3 total.
  assert.equal(colorCalls.length, 3, 'safe RGB color pair fuses to 1 pass while clamping cutoff stays 2 passes');
  assert.equal(blendOpaqueCalls.length, 0, 'Original root plane composites directly into output without extra blendOpaque');
  graph.dispose();
});

test('WebGPUCompositor bloom and shadow use half-res scratch on large planes and dilated drop shadows (#247)', () => {
  const makeCtx = () => {
    const dispatches = [];
    const pool = [];
    const floats = new Float32Array(44);
    const ints = new Int32Array(floats.buffer);
    const ctx = {
      paramFloats: floats,
      paramInts: ints,
      takeScratch: (w, h) => ({ width: w, height: h, premultiplied: false }),
      releaseScratch: (s) => { pool.push(s); },
      computeSequence: (fn) => fn(),
      dispatchCompute(entry, src, aux, dst) {
        dispatches.push({
          entry,
          src: [src.width, src.height],
          aux: [aux.width, aux.height],
          dst: [dst.width, dst.height],
          radius: ints[12],
          mode: ints[13],
          fieldOnly: ints[15],
        });
      },
    };
    return { ctx, dispatches, pool };
  };

  for (const fieldOnly of [false, true]) {
    const { ctx, dispatches, pool } = makeCtx();
    const big = surface(800, 608);
    WebGPUCompositor.prototype.bloom.call(ctx, surface(800, 608), big, surface(800, 608), surface(800, 608), [0, 0, 0], 4, 1, 255, fieldOnly);
    assert.deepEqual(dispatches.map(d => [d.entry, d.dst]), [
      ['bloom_extract_half', [400, 304]],
      ['bloom_blur_h', [400, 304]],
      ['bloom_blur_v', [400, 304]],
      ['bloom_add_half', [800, 608]],
    ]);
    assert.equal(dispatches.at(-1).fieldOnly, Number(fieldOnly));
    assert.equal(pool.length, 2, 'half-res WebGPU bloom releases both scratch surfaces');
  }

  {
    const { ctx, dispatches } = makeCtx();
    const small = surface(64, 64);
    WebGPUCompositor.prototype.bloom.call(ctx, surface(64, 64), small, surface(64, 64), surface(64, 64), [0, 0, 0], 4, 1, 255, false);
    assert.equal(dispatches[0].entry, 'bloom_extract_cross', 'small surface WebGPU bloom stays full-res');
    assert.deepEqual(dispatches[0].dst, [64, 64]);
  }

  {
    const { ctx, dispatches, pool } = makeCtx();
    const big = surface(800, 608);
    WebGPUCompositor.prototype.shadow.call(ctx, surface(800, 608), surface(800, 608), big, 4, 2, -2, [0, 0, 0, 0.5], 0, undefined, false);
    assert.deepEqual(dispatches.map(d => [d.entry, d.dst]), [
      ['shadow_downsample_half', [400, 304]],
      ['shadow_alpha_grow_h', [400, 304]],
      ['shadow_comp_v', [400, 304]],
      ['shadow_upsample_comp', [800, 608]],
    ]);
    assert.equal(pool.length, 2, 'half-res WebGPU shadow releases both scratch surfaces');
  }

  {
    const { ctx, dispatches, pool } = makeCtx();
    const big = surface(800, 608);
    WebGPUCompositor.prototype.shadow.call(ctx, surface(800, 608), surface(800, 608), big, 2, 0, 0, [0, 0, 0, 0.5], 6, undefined, false);
    assert.deepEqual(dispatches.map(d => [d.entry, d.dst]), [
      ['shadow_downsample_half', [400, 304]],
      ['shadow_grow_alpha', [400, 304]],
      ['shadow_alpha_grow_h', [400, 304]],
      ['shadow_comp_v', [400, 304]],
      ['shadow_upsample_comp', [800, 608]],
    ]);
    assert.equal(dispatches[1].mode, 3, 'half-res dilation scales growOffset=6 down to radius=3');
    assert.equal(pool.length, 2);
  }

  {
    const { ctx, dispatches } = makeCtx();
    const med = surface(64, 64);
    WebGPUCompositor.prototype.shadow.call(ctx, surface(64, 64), surface(64, 64), med, 1, 0, 0, [0, 0, 0, 0.5], 6, undefined, false);
    assert.equal(dispatches[0].entry, 'shadow_downsample_half', 'growOffset > 2 routes through half-res');
    assert.deepEqual(dispatches[1].dst, [32, 32]);
    assert.equal(dispatches[1].mode, 3);
  }
});

test('GLCompositor dilated drop_shadow routes large surfaces and large radii through half-res scratch (#247)', () => {
  const sampler = {};
  const makeCtx = () => {
    const draws = [];
    const pool = [];
    let lastRadius = -1;
    const ctx = {
      useComposite(kind) { assert.equal(kind, 1); },
      uniforms: { radius: 'radius' },
      linearSampler: sampler,
      gl: {
        uniform1f() {},
        uniform1i(loc, v) { if (loc === 'radius') lastRadius = v; },
        uniform2f() {},
        uniform4f() {},
        bindSampler() {},
      },
      takeScratch: (w, h) => ({ width: w, height: h, premultiplied: false }),
      releaseScratch: (s) => { pool.push(s); },
      draw(out, src, _aux, op, mode, _space, flags) {
        draws.push({ out: [out.width, out.height], src: [src.width, src.height], op, mode, flags, radius: lastRadius });
      },
    };
    return { ctx, draws, pool };
  };

  {
    const { ctx, draws, pool } = makeCtx();
    const big = surface(800, 608);
    GLCompositor.prototype.shadow.call(ctx, surface(800, 608), surface(800, 608), big, 2, 0, 0, [0, 0, 0, 0.5], 2, undefined, false);
    assert.deepEqual(draws.map(d => [d.op, d.mode, d.out]), [
      [11, 1, [400, 304]],
      [11, 0, [400, 304]],
      [5, 0, [400, 304]],
      [6, 1, [400, 304]],
      [6, 2, [800, 608]],
    ]);
    assert.equal(draws[1].radius, 1, 'large surface dilation scales growOffset=2 to halfGrow=1');
    assert.equal(pool.length, 2);
  }

  {
    const { ctx, draws, pool } = makeCtx();
    const med = surface(64, 64);
    GLCompositor.prototype.shadow.call(ctx, surface(64, 64), surface(64, 64), med, 1, 0, 0, [0, 0, 0, 0.5], 6, undefined, true);
    assert.equal(draws[0].op, 11);
    assert.equal(draws[0].mode, 1);
    assert.deepEqual(draws[1].out, [32, 32]);
    assert.equal(draws[1].radius, 3, 'growOffset=6 (>2) routes through half-res with radius=3');
    assert.equal(draws.at(-1).flags, 1, 'fieldOnly propagates through half-res upsample pass');
    assert.equal(pool.length, 2);
  }

  {
    const { ctx, draws } = makeCtx();
    const small = surface(32, 32);
    GLCompositor.prototype.shadow.call(ctx, surface(32, 32), surface(32, 32), small, 1, 0, 0, [0, 0, 0, 0.5], 1, undefined, false);
    assert.equal(draws[0].op, 11);
    assert.equal(draws[0].mode, 0, 'small surface with offset=1 stays full-res');
    assert.deepEqual(draws[0].out, [32, 32]);
  }
});

test('GLCompositor scissors HiDPI outline and premultiply to contentBounds and isolates small scratch pool', () => {
  const clears = [];
  const draws = [];
  const ctx = {
    useComposite() {},
    uniforms: { effectColor: 'ec', radius: 'r' },
    gl: { uniform4f() {}, uniform1i() {} },
    scratchPool: [],
    smallScratchPool: [],
    create: (w, h) => ({ width: w, height: h, premultiplied: false }),
    destroy() {},
    clear(t, rgba = [0, 0, 0, 0]) {
      clears.push({ w: t.width, h: t.height, rgba });
      t.contentBounds = [0, 0, 0, 0];
    },
    draw(out, _src, _aux, op, mode, _space, _flags, _isPlane, damage) {
      draws.push({ out: [out.width, out.height], op, mode, damage });
      out.contentBounds = undefined;
    },
    takeScratch: GLCompositor.prototype.takeScratch,
    releaseScratch: GLCompositor.prototype.releaseScratch,
  };
  const src = { ...surface(1920, 1080), contentBounds: [700, 900, 900, 940] };
  const dst = surface(1920, 1080);
  GLCompositor.prototype.outline.call(ctx, dst, src, 2, true, [0, 0, 0, 1], false);
  assert.equal(draws.length, 2);
  assert.deepEqual(draws[0].damage, [698, 900, 902, 940], 'horizontal outline pass scissors to expanded X and source Y');
  assert.deepEqual(draws[1].damage, [698, 898, 902, 942], 'vertical outline pass scissors to expanded contentBounds');
  assert.deepEqual(dst.contentBounds, [698, 898, 902, 942], 'outline preserves expanded contentBounds');
  assert.deepEqual(clears[1].rgba, [0, 0, 0, 0], '2-pass square outline clears scratch to zero coverage (0x00000000)');

  // WebGPUCompositor.outline() must isolate its 2-pass scratch surface from both caller intermediate and scratchPool.
  const wgDispatches = [];
  const wgFloats = new Float32Array(44);
  const wgCtx = {
    paramFloats: wgFloats,
    paramInts: new Int32Array(wgFloats.buffer),
    scratchPool: [],
    outlineScratchPool: [],
    create: (w, h) => ({ tex: {}, width: w, height: h, premultiplied: false }),
    destroy() {},
    takeOutlineScratch: WebGPUCompositor.prototype.takeOutlineScratch,
    releaseOutlineScratch: WebGPUCompositor.prototype.releaseOutlineScratch,
    dispatchCompute(entry, _src, aux, out) {
      wgDispatches.push({ entry, mode: this.paramInts[13], aux, out });
    },
  };
  const wgSrc = { ...surface(640, 480), tex: {} };
  const wgDst = { ...surface(640, 480), tex: {} };
  const callerIntermediate = { ...surface(640, 480), tex: {} };
  WebGPUCompositor.prototype.outline.call(wgCtx, wgDst, wgSrc, 2, true, [0, 0, 0, 1], false, callerIntermediate);
  assert.equal(wgDispatches.length, 2);
  assert.equal(wgDispatches[0].mode, 2);
  assert.equal(wgDispatches[1].mode, 3);
  assert.notEqual(wgDispatches[0].out, callerIntermediate, 'WebGPU outline must not write packed coverage bytes into caller pooled surface');
  assert.equal(wgDispatches[1].aux, wgDispatches[0].out, 'WebGPU outline vertical pass reads horizontal scratch');
  assert.equal(wgCtx.scratchPool.length, 0, 'WebGPU outline scratch must stay isolated from shared scratchPool');
  assert.equal(wgCtx.outlineScratchPool.length, 1, 'WebGPU outline reuses dedicated outlineScratchPool');

  draws.length = 0;
  const pre = surface(1920, 1080);
  GLCompositor.prototype.premultiply.call(ctx, pre, dst);
  assert.equal(draws.length, 1);
  assert.deepEqual(draws[0].damage, [698, 898, 902, 942], 'premultiply scissors to source contentBounds');
  assert.deepEqual(pre.contentBounds, [698, 898, 902, 942], 'premultiply propagates contentBounds');

  // Small scratch surfaces stay in smallScratchPool so sprite shadows never evict full-screen FBOs.
  const big = ctx.takeScratch(1920, 1080);
  ctx.releaseScratch(big);
  for (let i = 0; i < 25; i++) {
    const s = ctx.takeScratch(64, 64);
    ctx.releaseScratch(s);
  }
  assert.equal(ctx.scratchPool.length, 1, 'plane-sized scratch FBO stays cached across small shadow bursts');
  assert.ok(ctx.smallScratchPool.length <= 20, 'small scratch pool stays bounded');
});

test('GLPlaneGraph WebGL2 adaptiveFast caps world backing, skips GI/SMAA and nearest upscale, and composites hiDpi root directly', async () => {
  const { PostPass } = await import('../dist/gpu-types.js');
  const { qualityPreset } = await import('../dist/graphics-quality.js');
  const gpu = backend();
  gpu.kind = 'webgl';
  const postCalls = [];
  const colorCalls = [];
  const blendCalls = [];
  const blendOpaqueCalls = [];
  gpu.post = (target, _src, _aux, pass) => { postCalls.push({ tw: target.width, th: target.height, pass }); };
  gpu.color = (target) => { colorCalls.push({ tw: target.width, th: target.height }); };
  gpu.blend = (...args) => { blendCalls.push(args); };
  gpu.blendOpaque = (target, src) => { blendOpaqueCalls.push({ tw: target.width, th: target.height, sw: src.width, sh: src.height }); };
  gpu.present = () => {};

  const graph = new GLPlaneGraph(gpu, 800, 544, undefined, undefined, qualityPreset('ultra'));
  graph.setAdaptiveFast(true);
  const display = { width: 1920, height: 1080 };
  const tile = { image: surface(32, 32), x: 0, y: 0, width: 32, height: 32, alpha: 1, blend: 0 };
  const planes = [
    { id: 1, target: '*world', world: true, revision: 1, operations: [{ type: 'sprites', sprites: [tile] }] },
    { id: 2, target: '*hud', overlay: true, hiDpi: true, revision: 1, operations: [{ type: 'sprites', sprites: [tile] }] },
    {
      id: 100, overlay: true, gameRelay: true, hiDpi: true, revision: 1,
      operations: [
        { type: 'relay', source: 1, enhance: true, blend: 0 },
        { type: 'relay', source: 2, blend: 0 },
      ],
    },
  ];
  const res = graph.tryRender(planes, undefined, display);
  assert.ok(res.ok);
  assert.deepEqual([graph.cache.get(1).surface.width, graph.cache.get(1).surface.height], [800, 544],
    'WebGL2 adaptiveFast keeps non-overscanned world planes at logical resolution');
  assert.equal(postCalls.some(p => p.pass === PostPass.Flood || p.pass === PostPass.Transport), false,
    'WebGL2 adaptiveFast skips GI2D flood/transport passes');
  assert.equal(postCalls.some(p => p.pass === PostPass.SmaaEdges), false,
    'WebGL2 adaptiveFast skips SMAA passes');
  assert.equal(colorCalls.length, 0,
    'nearest SMAA/Off upscale skips redundant full-display color() FBO copy');
  assert.equal(blendCalls.length, 0,
    'hiDpi root master composites directly onto output without intermediate combined FBO');
  assert.deepEqual(blendOpaqueCalls.map(c => [c.tw, c.th, c.sw, c.sh]), [
    [1920, 1080, 800, 544],
    [1920, 1080, 1920, 1080],
  ], 'blendOpaque scales logical world surface directly onto display output');
  graph.dispose();
});

test('WebGPUCompositor.ensureRecordCapacity flushes staged records into retiring buffer before mid-encoder growth', () => {
  globalThis.GPUBufferUsage ??= { STORAGE: 0x80, COPY_DST: 0x08 };
  const events = [];
  let nextBufId = 0;
  const makeBuf = (size) => {
    const buf = {
      id: ++nextBufId,
      size,
      destroyed: false,
      destroy() {
        this.destroyed = true;
        events.push({ type: 'destroy', id: this.id });
      },
    };
    return buf;
  };
  const oldBuf = makeBuf(40 * 4);
  const comp = Object.assign(Object.create(WebGPUCompositor.prototype), {
    device: {
      createBuffer: ({ size }) => makeBuf(size),
      queue: {
        writeBuffer(buf, offset, data, dataOffset, size) {
          events.push({
            type: 'write',
            id: buf.id,
            offset,
            floats: Array.from(data.subarray(dataOffset, dataOffset + size)),
          });
        },
        submit() {
          events.push({ type: 'submit' });
        },
      },
    },
    encoder: { finish: () => ({}) },
    computeBatchPass: undefined,
    recordBuffer: oldBuf,
    records: new Float32Array(40),
    recordFloats: 0,
    matrixIds: new Map(),
    vertexBuffer: makeBuf(64),
    vertexStaging: new Float32Array(16),
    vertexBytes: 0,
    uniformBuffer: makeBuf(256),
    uniformStaging: new Float32Array(64),
    uniformOffset: 0,
    encoderSurfaces: new Set(),
    pendingDestroy: [],
    spriteGroups: [{ cached: true }, { cached: true }],
  });

  // Fill initial 40 floats (2 records of 20 floats) while encoder is open.
  const m0 = Array.from({ length: 20 }, (_, i) => i + 1);
  const m1 = Array.from({ length: 20 }, (_, i) => i + 101);
  const m2 = Array.from({ length: 20 }, (_, i) => i + 201);
  assert.equal(comp.matrixRecord(m0), 0);
  assert.equal(comp.matrixRecord(m1), 1);
  assert.equal(comp.recordBuffer, oldBuf);
  assert.equal(events.length, 0);

  // 3rd record overflows 40 floats mid-encoder -> must flush 40 staged floats into oldBuf first!
  assert.equal(comp.matrixRecord(m2), 2);
  assert.notEqual(comp.recordBuffer, oldBuf, 'recordBuffer must grow to a fresh GPU buffer');
  assert.equal(oldBuf.destroyed, false, 'retiring recordBuffer must stay alive until after submit');
  assert.deepEqual(comp.pendingDestroy, [oldBuf], 'retiring recordBuffer must be queued in pendingDestroy');
  assert.equal(events.length, 1);
  assert.equal(events[0].type, 'write');
  assert.equal(events[0].id, oldBuf.id, 'pre-growth prefix must be uploaded to retiring buffer');
  assert.deepEqual(events[0].floats, [...m0, ...m1]);

  // Flushing uploads all 60 floats to the new recordBuffer, submits, then destroys oldBuf.
  comp.flush();
  assert.deepEqual(events.map(e => `${e.type}:${e.id ?? ''}`), [
    `write:${oldBuf.id}`,
    `write:${comp.recordBuffer.id}`,
    'submit:',
    `destroy:${oldBuf.id}`,
  ]);
  assert.deepEqual(events[1].floats, [...m0, ...m1, ...m2]);
  assert.equal(oldBuf.destroyed, true);

  // Subsequent flush reusing the same persistent color matrices skips recordBuffer upload completely,
  // and adding a new matrix uploads only the new delta slice at the tail offset.
  events.length = 0;
  comp.encoder = { finish: () => ({}) };
  assert.equal(comp.matrixRecord(m0), 0);
  assert.equal(comp.matrixRecord(m1), 1);
  assert.equal(comp.matrixRecord(m2), 2);
  comp.flush();
  assert.deepEqual(events.map(e => e.type), ['submit'], 'reused persistent color matrices must not re-upload recordBuffer');

  events.length = 0;
  comp.encoder = { finish: () => ({}) };
  const m3 = Array.from({ length: 20 }, (_, i) => i + 301);
  assert.equal(comp.matrixRecord(m3), 3);
  comp.flush();
  assert.equal(events.length, 2);
  assert.equal(events[0].type, 'write');
  assert.equal(events[0].offset, 60 * 4);
  assert.deepEqual(events[0].floats, m3);
  assert.equal(events[1].type, 'submit');
});

test('GLPlaneGraph culls alpha=0 planes, empty planes, and non-inverse empty-mask planes while preserving MASK_INVERSE and direct root fast paths (#298)', async () => {
  const { qualityPreset } = await import('../dist/graphics-quality.js');
  const { PostPass } = await import('../dist/gpu-types.js');
  const spriteImg = surface(32, 32);
  const oneSprite = [{ type: 'sprites', sprites: [{ image: spriteImg, x: 0, y: 0, width: 32, height: 32, alpha: 1, blend: 0 }] }];

  // 1) alpha=0, empty, relay-of-empty, and non-inverse empty-mask planes do zero GPU filter/sprite work,
  //    while MASK_INVERSE with empty emissive still draws and runs smoothLighting, and offset color materializes.
  {
    const gpu = backend();
    const calls = [];
    gpu.sprites = (t, sp) => calls.push(['sprites', t.width, t.height, sp.length]);
    gpu.blur = () => calls.push(['blur']);
    gpu.bloom = () => calls.push(['bloom']);
    gpu.shadow = () => calls.push(['shadow']);
    gpu.mask = () => calls.push(['mask']);
    gpu.color = () => calls.push(['color']);
    gpu.post = (_o, _s, _a, pass) => calls.push(['post', pass]);
    gpu.blendOpaque = () => calls.push(['blendOpaque']);
    const graph = new GLPlaneGraph(gpu, 64, 64, undefined, undefined, { ...qualityPreset('original'), smoothLighting: true });
    const res = graph.tryRender([
      // alpha=0 plane with sprites and expensive filters must be skipped completely.
      { id: 1, target: '*dead_alpha', alpha: 0, operations: oneSprite,
        filters: [{ type: 'shadow', blur: 4, x: 1, y: 1, color: [0, 0, 0, 1] }, { type: 'blur', size: 4 }] },
      // Empty mask plane.
      { id: 2, target: '*empty_mask', empty: true, operations: [] },
      // Non-inverse alpha mask referencing empty mask must skip sprites AND spatial filters.
      { id: 3, target: '*masked_out', operations: oneSprite,
        filters: [{ type: 'mask', source: 2, inverse: false }, { type: 'bloom', threshold: [100, 100, 100], size: 4, offset: 1, alpha: 128 }] },
      // Relay-only plane whose inputs are all culled/empty stays empty and skips bloom.
      { id: 4, target: '*dead_game', operations: [{ type: 'relay', source: 1, blend: 0 }, { type: 'relay', source: 3, blend: 0 }],
        filters: [{ type: 'blur', size: 3 }] },
      // Empty root relaying only dead_game must do zero work.
      { id: 5, operations: [{ type: 'relay', source: 4, blend: 0 }] },
      // Empty emissive + MASK_INVERSE lighting plane MUST still render sprites & run PostPass.Lighting.
      { id: 6, target: '*RENDER_PLANE_EMISSIVE', empty: true, operations: [] },
      { id: 7, lighting: true, operations: oneSprite, filters: [{ type: 'mask', source: 6, inverse: true }] },
      // Relay-of-empty plane with a non-zero-offset color matrix MUST still materialize.
      { id: 8, operations: [{ type: 'relay', source: 2, blend: 0 }],
        color: [1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1, 0.2,0.2,0.2,1] },
    ]);
    assert.ok(res.ok);
    assert.equal(calls.filter(([op]) => op === 'shadow' || op === 'blur' || op === 'bloom').length, 0,
      'culled alpha=0 / empty / empty-mask planes must skip shadow, blur, and bloom filters');
    assert.equal(calls.filter(([op]) => op === 'mask').length, 0,
      'empty non-inverse mask culls and empty MASK_INVERSE skips redundant mask shader');
    assert.equal(calls.filter(([op]) => op === 'post' && op !== undefined).some(([, pass]) => pass === PostPass.Lighting), true,
      'MASK_INVERSE lighting plane with empty emissive still runs smoothLighting');
    assert.equal(calls.filter(([op]) => op === 'sprites').length, 1,
      'only the live MASK_INVERSE lighting plane draws sprites (not dead_alpha or masked_out)');
    assert.equal(calls.filter(([op]) => op === 'color').length, 1,
      'non-zero-offset color matrix still materializes pixels over culled relays');
    graph.dispose();
  }

  // 2) An empty root plane BEFORE the active master must keep canDirectRoot (High without Guard)
  //    and canSplitHud direct-to-output (Ultra with Guard) active without allocating an extra combined FBO.
  for (const presetName of ['high', 'ultra']) {
    const gpu = backend();
    const blendCalls = [];
    const blendOpaqueCalls = [];
    const spriteCalls = [];
    gpu.sprites = (t, sp) => { t.premultiplied = true; spriteCalls.push({ tw: t.width, th: t.height, n: sp.length }); };
    gpu.blend = (t) => blendCalls.push([t.width, t.height]);
    gpu.blendOpaque = (t, s) => blendOpaqueCalls.push([t.width, t.height, s.width, s.height]);
    gpu.post = () => {};
    gpu.color = () => {};
    const q = presetName === 'high'
      ? { ...qualityPreset('high'), antiAliasing: 'off', sharpening: 0, atmosphere: false }
      : qualityPreset('ultra');
    const graph = new GLPlaneGraph(gpu, 320, 240, undefined, undefined, q);
    const display = { width: 640, height: 480 };
    const res = graph.tryRender([
      { id: -200, target: '*dead_game', empty: true, operations: [] },
      // Empty root plane with lower ID than the active master!
      { id: -100, overlay: true, operations: [{ type: 'relay', source: -200, blend: 0 }] },
      { id: -57, world: true, target: '*active_game', operations: oneSprite },
      { id: -52, overlay: true, target: '*active_hud', operations: oneSprite },
      {
        id: -50, overlay: true, gameRelay: true,
        operations: [
          { type: 'relay', source: -57, blend: 0, enhance: true },
          { type: 'relay', source: -52, blend: 0 },
        ],
      },
    ], undefined, display);
    assert.ok(res.ok);
    assert.equal(blendCalls.length, 0,
      `${presetName}: empty root before active master must keep direct-to-output fast path (no intermediate blend FBO)`);
    if (presetName === 'ultra') {
      assert.equal(blendOpaqueCalls.length, 2, 'ultra: direct canSplitHud blends world + HUD straight to output');
    } else {
      assert.ok(spriteCalls.some(c => c.tw === 640 && c.th === 480), 'high: canDirectRoot draws directly onto display output');
    }
    graph.dispose();
  }
});

test('UltraWorld keeps independent per-plane temporal GI priors without cross-plane thrashing (#298)', async () => {
  const { UltraWorld } = await import('../dist/ultra-pipeline.js');
  const { PostPass } = await import('../dist/gpu-types.js');
  const { qualityPreset } = await import('../dist/graphics-quality.js');
  const gpu = backend();
  const reprojects = [];
  gpu.post = (target, source, aux, pass, flags) => {
    assert.notEqual(target, source);
    assert.notEqual(target, aux);
    if (pass === PostPass.Reproject) reprojects.push({ plane: ultra.plane, target, source, aux });
  };
  const ultra = new UltraWorld(gpu);
  const q = qualityPreset('ultra');
  const worldA = surface(128, 128), worldB = surface(128, 128);
  const lightA = surface(128, 128), lightB = surface(128, 128);
  const walls = { grid: surface(4, 4), transform: [128, 128, 0, 0], version: 'w1' };
  ultra.walls = walls;

  // Frame 1: seed both plane 1 and plane 2.
  ultra.beginFrame(1.0);
  ultra.plane = 1;
  ultra.lighting = { origin: [0, 0], z: 1, transform: [128, 128, 0, 0] };
  ultra.shade(surface(128, 128), worldA, lightA, q);
  ultra.plane = 2;
  ultra.lighting = { origin: [0, 0], z: 1, transform: [128, 128, 0, 0] };
  ultra.shade(surface(128, 128), worldB, lightB, q);
  assert.equal(reprojects.length, 0, 'first frame seeds priors with no reprojection');

  // Frame 2: small camera move on BOTH planes must reproject from each plane's own prior surface.
  ultra.beginFrame(1.016);
  ultra.plane = 1;
  ultra.lighting = { origin: [4, 0], z: 1, transform: [128, 128, 0, 0] };
  ultra.shade(surface(128, 128), worldA, lightA, q);
  ultra.plane = 2;
  ultra.lighting = { origin: [4, 0], z: 1, transform: [128, 128, 0, 0] };
  ultra.shade(surface(128, 128), worldB, lightB, q);
  assert.equal(reprojects.length, 2, 'alternating two plane IDs must both hit temporal reprojection');
  assert.equal(reprojects[0].plane, 1);
  assert.equal(reprojects[1].plane, 2);
  assert.notEqual(reprojects[0].aux, reprojects[1].aux, 'plane 1 and plane 2 must own distinct prior field surfaces');

  // Advance >8 idle frames for plane 2 so its stale prior is pruned and destroyed.
  const destroysBeforePrune = gpu.calls.filter(([op]) => op === 'destroy').length;
  for (let i = 0; i < 10; i++) {
    ultra.beginFrame(2.0 + i * 0.016);
    ultra.plane = 1;
    ultra.lighting = { origin: [4 + i, 0], z: 1, transform: [128, 128, 0, 0] };
    ultra.shade(surface(128, 128), worldA, lightA, q);
  }
  assert.ok(gpu.calls.filter(([op]) => op === 'destroy').length > destroysBeforePrune,
    'stale per-plane prior surface must be pruned and destroyed after idle frames');

  ultra.dispose();
  assert.equal(gpu.calls.filter(([op]) => op === 'create').length, gpu.calls.filter(([op]) => op === 'destroy').length,
    'all UltraWorld surfaces including per-plane priors are destroyed on dispose');
});

test('hasCached verifies backing dimensions & hud split, and defensive guard prevents blank FBO caching (#314)', async () => {
  const { qualityPreset } = await import('../dist/graphics-quality.js');
  const gpu = backend();
  gpu.kind = 'webgl';
  let clearCount = 0;
  let spriteDraws = 0;
  const origClear = gpu.clear;
  const origSprites = gpu.sprites;
  gpu.clear = (target, color) => { clearCount++; return origClear(target, color); };
  gpu.sprites = (target, list, ...rest) => { spriteDraws += list.length; return origSprites(target, list, ...rest); };
  gpu.color = () => {};
  gpu.blend = () => {};
  gpu.blendOpaque = () => {};
  gpu.post = () => {};
  gpu.premultiply = () => {};
  gpu.unpremultiply = () => {};

  const graph = new GLPlaneGraph(gpu, 480, 480, undefined, undefined, qualityPreset('original'));
  const tex = surface(32, 32);
  const spriteOp = { type: 'sprites', sprites: [{ image: tex, x: 0, y: 0, width: 32, height: 32, alpha: 1, blend: 0 }] };
  const display2x = { width: 960, height: 960 };
  const display3x = { width: 1440, height: 1440 };

  // 1. Seed cached plane at logical 480x480 (`target` bypasses directSprites so renderPlane caches it).
  const basePlane = { id: 10, revision: 1, target: 'world', operations: [spriteOp] };
  assert.ok(graph.tryRender([basePlane], undefined, display2x).ok);
  assert.equal(graph.hasCached(basePlane, display2x), true);
  assert.equal(graph.hasCached(basePlane, display2x, true), false, 'requireHud rejects cache entry without split hud surface');
  assert.deepEqual([graph.cache.get(10).surface.width, graph.cache.get(10).surface.height], [480, 480]);

  // 2. Toggling displayBacking -> expectedBacking becomes 960x960 -> hasCached must return false.
  const displayBacked = { ...basePlane, displayBacking: true };
  assert.deepEqual(graph.expectedBacking(displayBacked, display2x), { width: 960, height: 960 });
  assert.equal(graph.hasCached(displayBacked, display2x), false, 'toggling displayBacking must invalidate hasCached');

  // Re-render with populated operations at displayBacking=true -> cached at 960x960.
  assert.ok(graph.tryRender([displayBacked], undefined, display2x).ok);
  assert.deepEqual([graph.cache.get(10).surface.width, graph.cache.get(10).surface.height], [960, 960]);
  assert.equal(graph.hasCached(displayBacked, display2x), true);

  // 3. Changing presentationSize while displayBacking=true -> hasCached must return false.
  assert.equal(graph.hasCached(displayBacked, display3x), false, 'changing presentationSize must invalidate hasCached');

  // 4. Toggling hiDpi on a logical cached plane -> hasCached must return false.
  assert.ok(graph.tryRender([basePlane], undefined, display2x).ok);
  assert.equal(graph.hasCached({ ...basePlane, hiDpi: true }, display2x), false, 'toggling hiDpi must invalidate hasCached');

  // 5. Toggling physicalMotion and adaptiveFast -> hasCached reflects expectedBacking changes.
  graph.physicalMotion = true;
  assert.equal(graph.hasCached(basePlane, display2x), false, 'enabling physicalMotion changes expectedBacking to 960x960');
  assert.ok(graph.tryRender([basePlane], undefined, display2x).ok);
  assert.deepEqual([graph.cache.get(10).surface.width, graph.cache.get(10).surface.height], [960, 960]);
  assert.equal(graph.hasCached(basePlane, display2x), true);

  graph.setAdaptiveFast(true);
  assert.equal(graph.hasCached(basePlane, display2x), false, 'enabling adaptiveFast reverts WebGL backing to 480x480');
  assert.ok(graph.tryRender([basePlane], undefined, display2x).ok);
  assert.deepEqual([graph.cache.get(10).surface.width, graph.cache.get(10).surface.height], [480, 480]);
  graph.setAdaptiveFast(false);
  graph.physicalMotion = false;

  // 6. Defensive guard: if a plane with operationsElided=true arrives even with mismatched backing,
  //    renderPrepared must NEVER evict the valid cached surface and cache a blank [] FBO.
  assert.ok(graph.tryRender([basePlane], undefined, display2x).ok);
  const validSurface = graph.cache.get(10).surface;
  spriteDraws = 0;
  clearCount = 0;
  const elidedMismatch = { id: 10, revision: 1, displayBacking: true, operationsElided: true, operations: [] };
  assert.ok(graph.tryRender([elidedMismatch], undefined, display2x).ok);
  assert.equal(graph.cache.get(10).surface, validSurface, 'defensive guard retains valid cached surface instead of replacing with blank FBO');

  // And if an uncached plane arrives with operationsElided=true, it must NOT cache a blank FBO under its revision.
  const elidedUncached = { id: 99, revision: 7, operationsElided: true, operations: [] };
  assert.ok(graph.tryRender([elidedUncached], undefined, display2x).ok);
  assert.equal(graph.cache.has(99), false, 'elided cache miss must never permanently cache a blank FBO');

  graph.dispose();
});

test('GLTextures protects active dynamic atlas pages from same-working-set wipes and spills overflow cleanly (FB-325)', async t => {
  const { rawPixelsRevision } = await import('../dist/sprites.js');
  class Sheet { constructor(w, h) { this.naturalWidth = w; this.naturalHeight = h; } }
  const previous = globalThis.HTMLImageElement;
  const previousNow = performance.now;
  globalThis.HTMLImageElement = Sheet;
  performance.now = () => 1000;
  t.after(() => { globalThis.HTMLImageElement = previous; performance.now = previousNow; });

  // 16 MiB limit => maxAtlasPages = 1 (one 2048x2048 dynamic atlas page = 64 slots of 256x256).
  const gpu = backend();
  const textures = new GLTextures(gpu, 16 * 1024 * 1024);
  const sheets = Array.from({ length: 64 }, () => new Sheet(256, 256));
  const extra = new Sheet(128, 128);
  const coldNew = new Sheet(128, 128);

  // Frame 1-2 (burst): fill the single 2048x2048 dynamic atlas page with 64 live 256x256 whole DMIs.
  textures.beginFrame(true);
  const regs1 = sheets.slice(0, 32).map((img, i) => textures.frame(img, null, 0, 0, 32, 32, [], `sheet-${i}.dmi`));
  textures.endFrame();
  textures.beginFrame(true);
  const regs2 = sheets.slice(32).map((img, i) => textures.frame(img, null, 0, 0, 32, 32, [], `sheet-${i + 32}.dmi`));
  // Keep first half warm on frame 2 as well so all 64 live sheets share epoch 2.
  for (let i = 0; i < 32; i++) textures.frame(sheets[i], null, 0, 0, 32, 32, [], `sheet-${i}.dmi`);
  textures.endFrame();
  const regs = [...regs1, ...regs2];
  assert.ok(regs.every(Boolean), 'all 64 sheets fit on the dynamic atlas page');
  const atlasPage = regs[0].image;
  assert.ok(regs.every(r => r.image === atlasPage), 'all 64 sheets share the 2048x2048 dynamic atlas page');

  // Frame 2: BEFORE the 64 live sheets from frame 1 are touched again in frame 2, an earlier plane
  // requests a new 128x128 bucket that cannot fit on the full page.
  // Regression FB-325: allocateAtlasSlot MUST NOT wipe the active page from frame 1; it must spill
  // cleanly to a standalone texture so every sheet from frame 1 stays alive with zero re-uploads.
  textures.beginFrame(false);
  const spilled = textures.frame(extra, null, 0, 0, 32, 32, [], 'extra.dmi');
  assert.ok(spilled, 'overflow allocation succeeds via standalone texture fallback');
  assert.notEqual(spilled.image, atlasPage, 'overflow spills to standalone texture instead of wiping active page');
  assert.equal(spilled.image.width, 128);
  assert.equal(spilled.image.height, 128);
  const uploadsBefore = gpu.calls.filter(([op]) => op === 'uploadImage').length;
  for (let i = 0; i < sheets.length; i++) {
    const r = textures.frame(sheets[i], null, 0, 0, 32, 32, [], `sheet-${i}.dmi`);
    assert.ok(r, `live sheet ${i} must never be deferred/dropped`);
    assert.equal(r.image, atlasPage, `live sheet ${i} must still reside on the intact atlas page`);
  }
  assert.equal(
    gpu.calls.filter(([op]) => op === 'uploadImage').length,
    uploadsBefore,
    'zero re-uploads for live working-set sheets after overflow spill',
  );
  textures.endFrame();

  // After 8 idle frames with no touches on atlasPage, the page is genuinely cold and recycles cleanly.
  for (let f = 0; f < 8; f++) {
    textures.beginFrame(false);
    textures.endFrame();
  }
  textures.beginFrame(false);
  const recycled = textures.frame(coldNew, null, 0, 0, 32, 32, [], 'cold-new.dmi');
  assert.ok(recycled);
  assert.equal(recycled.image, atlasPage, 'genuinely cold atlas page recycles after idle frames');
  textures.endFrame();
  textures.dispose();

  // Verify rawPixels promotes read entries to MRU without bumping rawPixelsRevision() (FB-325).
  const imgA = new Sheet(32, 32), imgB = new Sheet(32, 32);
  const pxA = { width: 32, height: 32, data: new Uint8Array(32 * 32 * 4) };
  const pxB = { width: 32, height: 32, data: new Uint8Array(32 * 32 * 4) };
  t.after(() => { rawPixels.delete(imgA); rawPixels.delete(imgB); });
  rawPixels.set(imgA, pxA);
  rawPixels.set(imgB, pxB);
  const revBefore = rawPixelsRevision();
  assert.equal(rawPixels.get(imgA), pxA);
  assert.equal(rawPixelsRevision(), revBefore, 'LRU read touch must not bump rawPixelsRevision');
  const keys = [...rawPixels.keys()];
  assert.ok(keys.indexOf(imgB) < keys.indexOf(imgA), 'reading imgA promotes it behind imgB in LRU order');
});

test('GLPlaneGraph.directSprites coalesces multi-segment sprite planes into one gpu.sprites draw call', () => {
  const gpu = backend();
  const submitted = [];
  gpu.sprites = (target, sprites) => {
    target.premultiplied = true;
    submitted.push(sprites.map(s => s.x));
  };
  const graph = new GLPlaneGraph(gpu, 64, 64);
  const tex = { ...surface(32, 32), binaryAlpha: true };
  const makeSp = x => ({ image: tex, x, y: 0, width: 8, height: 8, alpha: 1, blend: 0 });
  const p = {
    id: 0,
    operations: [
      { type: 'sprites', sprites: [makeSp(1), makeSp(2)] },
      { type: 'sprites', sprites: [] },
      { type: 'sprites', sprites: [makeSp(3)] },
      { type: 'sprites', sprites: [makeSp(4), makeSp(5)] },
    ],
  };
  const res = graph.tryRender([p]);
  assert.ok(res.ok);
  assert.equal(submitted.length, 1, 'all sprite segments coalesce into one gpu.sprites call');
  assert.deepEqual(submitted[0], [1, 2, 3, 4, 5], 'exact sprite draw order is preserved');
  graph.dispose();
});

test('GLPlaneGraph.groupCache bounds total entries and evicts stale idle group textures under continuous animation', () => {
  const gpu = backend();
  const graph = new GLPlaneGraph(gpu, 128, 128);
  const tex = surface(16, 16);
  const sp = { image: tex, x: 0, y: 0, width: 16, height: 16, alpha: 1, blend: 0 };
  const makeGroup = key => ({
    type: 'group',
    x: 0, y: 0, width: 24, height: 24,
    cacheKey: key,
    operations: [{ type: 'sprites', sprites: [sp] }],
  });

  // Render 300 distinct animated group keys across 30 frames (10/frame) plus 1 persistent bullet key.
  for (let frame = 0; frame < 30; frame++) {
    const ops = [makeGroup('persistent-bullet')];
    for (let i = 0; i < 10; i++) ops.push(makeGroup(`boom-${frame}-${i}`));
    assert.ok(graph.tryRender([{ id: 0, operations: ops }]).ok);
  }
  assert.ok(graph.groupCache.size <= 256, `expected groupCache <= 256, got ${graph.groupCache.size}`);
  assert.ok(graph.groupCache.has('persistent-bullet|24x24|false'), 'active bullet key remains cached');

  // After 65 idle frames without boom keys, stale entries are evicted cleanly.
  for (let frame = 0; frame < 65; frame++) {
    assert.ok(graph.tryRender([{ id: 0, operations: [makeGroup('persistent-bullet')] }]).ok);
  }
  assert.equal(graph.groupCache.size, 1, 'stale idle group entries evicted leaving only active bullet');
  assert.ok(graph.groupCache.has('persistent-bullet|24x24|false'));
  graph.dispose();
});

test('UltraWorld invalidates GI cadence cache and skips stale Reproject on dynamic lighting updates', async () => {
  const { UltraWorld } = await import('../dist/ultra-pipeline.js');
  const { PostPass } = await import('../dist/gpu-types.js');
  const { qualityPreset } = await import('../dist/graphics-quality.js');
  const gpu = backend();
  let transports = 0;
  let reprojects = 0;
  gpu.post = (target, source, aux, pass) => {
    assert.notEqual(target, source);
    assert.notEqual(target, aux);
    if (pass === PostPass.Transport) transports++;
    if (pass === PostPass.Reproject) reprojects++;
  };
  const ultra = new UltraWorld(gpu);
  const q = qualityPreset('ultra');
  const world = surface(128, 128);
  const light = surface(128, 128);
  ultra.walls = { grid: surface(4, 4), transform: [128, 128, 0, 0], version: 'w1' };
  ultra.plane = 1;
  ultra.rapidMotion = true;

  // Frame 1: seed GI cache at lightRevision=L1, lightsKey=k1.
  ultra.beginFrame(1.0);
  ultra.lighting = { origin: [0, 0], z: 1, lightsKey: 'k1', transform: [128, 128, 0, 0] };
  ultra.cachedShade(world, light, q, 'world-1', undefined, 'L1');
  assert.equal(transports, 1);

  // Frame 2 (+10ms, within 33ms cadence window): camera moves while lighting is unchanged -> cadenceHit reuses GI.
  ultra.beginFrame(1.010);
  ultra.lighting = { origin: [2, 0], z: 1, lightsKey: 'k1', transform: [128, 128, 0, 0] };
  ultra.cachedShade(world, light, q, 'world-2', undefined, 'L1');
  assert.equal(transports, 1, 'camera glide with unchanged lighting hits 33ms cadence cache');

  // Frame 3 (+16ms, still within 33ms window): LIGHTING_PLANE revision changes (L1 -> L2) -> MUST recompute GI and MUST NOT blend stale prior via Reproject.
  ultra.beginFrame(1.016);
  ultra.lighting = { origin: [4, 0], z: 1, lightsKey: 'k1', transform: [128, 128, 0, 0] };
  ultra.cachedShade(world, light, q, 'world-3', undefined, 'L2');
  assert.equal(transports, 2, 'lightRevision change must bypass cadenceHit so stale GI/Protect cannot flicker');
  assert.equal(reprojects, 0, 'lightRevision change must skip PostPass.Reproject temporal blend');

  // Frame 4 (+24ms): stationary camera with dynamic light move (k1 -> k2) -> MUST recompute GI immediately (matching native).
  ultra.beginFrame(1.024);
  ultra.lighting = { origin: [4, 0], z: 1, lightsKey: 'k2', transform: [128, 128, 0, 0] };
  ultra.cachedShade(world, light, q, 'world-4', undefined, 'L2');
  assert.equal(transports, 3, 'stationary dynamic light change must bypass cadenceHit immediately');
  assert.equal(reprojects, 0, 'lightsSig change must skip PostPass.Reproject temporal blend');

  // Frame 5 (+60ms): camera moves with unchanged lighting (L2, k2) -> Reproject resumes cleanly.
  ultra.beginFrame(1.060);
  ultra.lighting = { origin: [6, 0], z: 1, lightsKey: 'k2', transform: [128, 128, 0, 0] };
  ultra.cachedShade(world, light, q, 'world-5', undefined, 'L2');
  assert.equal(transports, 4);
  assert.equal(reprojects, 1, 'camera motion with stable lighting still uses temporal Reproject');

  ultra.dispose();
});

test('GLPlaneGraph single-consumer * plane inlining handles Case A, Case B, pure-relay wrappers, and preserves exclusions', () => {
  const gpu = backend();
  const spriteCalls = [];
  gpu.sprites = (t, sp, clear = true) => {
    t.premultiplied = true;
    spriteCalls.push({ target: t, clear, count: sp.length, xs: sp.map(s => s.x), blends: sp.map(s => s.blend) });
  };
  gpu.color = t => { t.premultiplied = false; };
  gpu.mask = t => { t.premultiplied = false; };
  gpu.blendOpaque = () => {};
  gpu.blendOpaqueBatch = (t, list) => {
    spriteCalls.push({ target: t, clear: false, count: list.length, batch: true, blends: list.map(s => s.blend) });
  };

  const graph = new GLPlaneGraph(gpu, 64, 64);
  const img = surface(16, 16);
  const sp = (x, blend = 0) => ({ image: img, x, y: 0, width: 16, height: 16, alpha: 1, blend });
  const tint = [0.8,0,0,0, 0,0.8,0,0, 0,0,0.8,0, 0,0,0,1, 0,0,0,0];

  // 1) Case A (associative blend<=1) + pure-relay wrapper + exclusion of cached static, multi-consumer, filtered, filter-referenced.
  const makeScene = (rev) => [
    // Cached static plane (revision stays 1): must cache on frame 1 and NOT inline on frame 2.
    { id: 1, target: '*static', revision: 1, operations: [{ type: 'sprites', sprites: [sp(1), sp(2)] }] },
    // Dirty dynamic plane (revision bumps on frame 2): must inline into consumer on frame 2!
    { id: 2, target: '*dynamic', revision: rev, operations: [{ type: 'sprites', sprites: [sp(10), sp(11)] }] },
    // Lightweight pure-relay wrapper over dirty plane 3 -> both inline!
    { id: 3, target: '*nested', revision: rev, operations: [{ type: 'sprites', sprites: [sp(20)] }] },
    { id: 4, target: '*wrap', revision: rev, operations: [{ type: 'relay', source: 3, blend: 0 }] },
    // Multi-consumer plane (relayed twice): must NOT inline!
    { id: 5, target: '*shared', operations: [{ type: 'sprites', sprites: [sp(30)] }] },
    // Filtered plane: must NOT inline!
    { id: 6, target: '*filtered', operations: [{ type: 'sprites', sprites: [sp(40)] }], filters: [{ type: 'color', matrix: tint }] },
    // Filter-referenced plane (mask source): must NOT inline!
    { id: 7, target: '*mask_src', operations: [{ type: 'sprites', sprites: [sp(50)] }] },
    // Consumer * plane with mask filter referencing plane 7 (prevents consumer itself from inlining)
    { id: 10, target: '*consumer', revision: rev, filters: [{ type: 'mask', source: 7, inverse: true }], operations: [
      { type: 'relay', source: 1, blend: 0 },
      { type: 'relay', source: 2, blend: 0 },
      { type: 'relay', source: 4, blend: 0 },
      { type: 'relay', source: 5, blend: 0 },
      { type: 'relay', source: 6, blend: 0 },
    ] },
    // Second consumer of *shared + consumer of *consumer
    { id: 20, operations: [{ type: 'relay', source: 10, blend: 0 }, { type: 'relay', source: 5, blend: 0 }] },
  ];

  // Frame 1 (warmup populates static cache for id=1).
  assert.ok(graph.tryRender(makeScene(1)).ok);
  assert.ok(graph.cache.has(1), 'static plane cached on frame 1');
  spriteCalls.length = 0;

  // Frame 2 (dynamic revisions bump; static plane 1 stays cached at rev=1).
  assert.ok(graph.tryRender(makeScene(2)).ok);
  // Expect sprite passes ONLY for: *shared (30), *filtered (40), *mask_src (50), *consumer (inlined 2+4+3 plus quads for 1,5,6), and root 20.
  const consumerCall = spriteCalls.find(c => c.xs?.includes(10) && c.xs?.includes(20));
  assert.ok(consumerCall, 'dirty *dynamic (10,11) and pure-relay *wrap->*nested (20) inlined into *consumer');
  assert.ok(!consumerCall.xs.includes(1), 'cached static plane 1 reused as single cached quad, not re-drawn inline');
  assert.ok(!consumerCall.xs.includes(30), 'multi-consumer plane 5 not inlined');
  assert.ok(!consumerCall.xs.includes(40), 'filtered plane 6 not inlined');
  assert.equal(spriteCalls.filter(c => c.xs?.includes(50)).length, 1, 'filter-referenced plane 7 rendered separately');

  // 2) Case B: first live op on fresh transparent * plane with relay.blend <= 2 inlines producer even when producer has blend === 4.
  spriteCalls.length = 0;
  const caseB = [
    { id: 100, target: '*lit_inner', operations: [{ type: 'sprites', sprites: [sp(7, 0), sp(8, 4)] }] },
    { id: 101, target: '*outer_star', filters: [{ type: 'color', matrix: tint }], operations: [
      { type: 'relay', source: 100, blend: 2 },
      { type: 'sprites', sprites: [sp(9, 0)] },
    ] },
    { id: 102, operations: [{ type: 'relay', source: 101, blend: 0 }] },
  ];
  assert.ok(graph.tryRender(caseB).ok);
  const outerStarCall = spriteCalls.find(c => c.xs?.includes(7) && c.xs?.includes(8) && c.xs?.includes(9));
  assert.ok(outerStarCall, 'Case B inlined producer with blend=4 into fresh transparent * plane as first live op (relay.blend=2)');
  assert.deepEqual(outerStarCall.xs, [7, 8, 9], 'exact Z-order preserved');
  assert.deepEqual(outerStarCall.blends, [0, 4, 0], 'exact blend modes preserved');
  graph.dispose();
});

test('GLPlaneGraph batches visible blendOpaque planes, relaxes canDirectRoot for blend=2/4, and culls empty groups unless filterCanMaterialize', () => {
  const gpu = backend();
  const batches = [];
  const directDraws = [];
  const effects = [];
  const colorCalls = [];
  const blurCalls = [];
  gpu.sprites = (t, list, clear = true) => {
    t.premultiplied = true;
    directDraws.push({ target: t, clear, count: list.length, blends: list.map(s => s.blend), alphas: list.map(s => s.alpha) });
  };
  gpu.blendOpaque = () => assert.fail('must use blendOpaqueBatch when available');
  gpu.blendOpaqueBatch = (t, list) => {
    batches.push({ target: t, count: list.length, blends: list.map(s => s.blend), alphas: list.map(s => s.alpha) });
  };
  gpu.effect = (t, _s, filter) => { t.premultiplied = false; effects.push(filter.type); };
  gpu.color = (t, _s, m) => { t.premultiplied = false; colorCalls.push(m); };
  gpu.blur = t => { t.premultiplied = false; blurCalls.push(true); };

  const graph = new GLPlaneGraph(gpu, 64, 64);
  const img = surface(16, 16);
  const sp = (blend = 0) => ({ image: img, x: 0, y: 0, width: 16, height: 16, alpha: 1, blend });

  // 1) Relaxed canDirectRoot handles blend=2 and blend=4 directly onto fresh opaque black output,
  //    and consecutive visible planes (including unreferenced plane.alpha !== 1) batch into 1 blendOpaqueBatch!
  const res1 = graph.tryRender([
    { id: 1, operations: [{ type: 'sprites', sprites: [sp(0), sp(4), sp(2)] }] }, // directRoot on black!
    { id: 2, target: 'hudA', operations: [{ type: 'sprites', sprites: [sp(0)] }] }, // visible cached/target -> blendOpaqueBatch
    { id: 3, target: 'hudB', blend: 2, operations: [{ type: 'sprites', sprites: [sp(0)] }] }, // batched with hudA
    { id: 4, alpha: 0.5, operations: [{ type: 'sprites', sprites: [sp(0)] }] }, // alpha folded into blendOpaqueBatch (zero ALPHA_MATRIX!)
  ]);
  assert.ok(res1.ok);
  assert.ok(directDraws.some(d => d.target === res1.value && d.clear === false && d.blends.join(',') === '0,4,2'),
    'canDirectRoot composites blend 0, 4, 2 directly onto fresh black output');
  assert.equal(batches.length, 1, 'consecutive visible planes batch into 1 blendOpaqueBatch RenderPass');
  assert.equal(batches[0].count, 3);
  assert.deepEqual(batches[0].blends, [0, 2, 0]);
  assert.deepEqual(batches[0].alphas, [1, 1, 0.5]);
  assert.equal(colorCalls.length, 0, 'unreferenced visible plane.alpha=0.5 folded without ALPHA_MATRIX color pass');

  // 2) Empty groups (operations: []) are culled unless filterCanMaterialize (rays or offset color).
  directDraws.length = 0;
  batches.length = 0;
  effects.length = 0;
  colorCalls.length = 0;
  blurCalls.length = 0;
  const offsetColor = [1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1, 0,0,0,0.5];
  const raysFilter = { type: 'rays', x: 0, y: 0, size: 16, color: [1, 1, 0, 1], offset: 0, density: 10, threshold: 0.5, factor: 0, flags: 3 };
  const res2 = graph.tryRender([
    { id: 10, target: 'host', operations: [
      { type: 'group', x: 0, y: 0, width: 32, height: 32, operations: [] },
      { type: 'group', x: 0, y: 0, width: 32, height: 32, operations: [], filters: [{ type: 'blur', size: 2 }] },
      { type: 'group', x: 0, y: 0, width: 32, height: 32, operations: [], filters: [raysFilter] },
      { type: 'group', x: 0, y: 0, width: 32, height: 32, operations: [], filters: [{ type: 'color', matrix: offsetColor, space: 0 }] },
    ] },
  ]);
  assert.ok(res2.ok);
  assert.equal(blurCalls.length, 0, 'empty group with non-materializing blur filter is culled completely');
  assert.deepEqual(effects, ['rays'], 'empty group with rays filter materializes');
  assert.equal(colorCalls.length, 1, 'empty group with non-zero alpha offset color filter materializes');
  const hostDraw = directDraws.find(d => d.count === 2);
  assert.ok(hostDraw, 'only the 2 materializing groups emit sprites into host plane');
  graph.dispose();
});

test('GLPlaneGraph fuses 2-stage color filters & multi-matrix relays via colorPair and skips redundant unpremultiply', () => {
  const gpu = backend();
  const colorCalls = [];
  const colorPairCalls = [];
  let unpremCalls = 0;
  gpu.color = (t, _s, values, _b, preserve, space) => {
    t.premultiplied = false;
    colorCalls.push({ values, preserve, space });
  };
  gpu.colorPair = (t, _s, first, second) => {
    t.premultiplied = false;
    colorPairCalls.push({ first, second });
  };
  gpu.unpremultiply = () => { unpremCalls++; };

  const graph = new GLPlaneGraph(gpu, 32, 32);
  const img = surface(16, 16);
  const sp = [{ type: 'sprites', sprites: [{ image: img, x: 0, y: 0, width: 16, height: 16, alpha: 1, blend: 0 }] }];
  const cutoff1 = [1.5,0,0,0, 0,1.5,0,0, 0,0,1.5,0, 0,0,0,1, -0.25,-0.25,-0.25,0];
  const cutoff2 = [1.2,0,0,0, 0,1.2,0,0, 0,0,1.2,0, 0,0,0,1, 0.1,0.1,0.1,0];
  const hsv = [1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1, 0.25,0,0,0];

  // 1) plane.color + non-composable color filter -> 1 colorPair call.
  // 2) HSV + RGB color filters -> 1 colorPair call.
  // 3) Multi-matrix non-composable relay -> 1 colorPair call.
  // 4) layer filter + plane.transform -> 0 unpremultiply calls!
  const res = graph.tryRender([
    { id: 1, target: '*src', operations: sp },
    { id: 2, target: '*plane_plus_filter', color: cutoff1, filters: [{ type: 'color', matrix: cutoff2, space: 0 }], operations: sp },
    { id: 3, target: '*hsv_pair', filters: [{ type: 'color', matrix: hsv, space: 1 }, { type: 'color', matrix: cutoff2, space: 0 }], operations: sp },
    { id: 4, target: '*layer_xf', transform: [1, 0, 2, 0, 1, 0], filters: [{ type: 'layer', source: 1, x: 0, y: 0, underlay: false, blend: 0 }], operations: sp },
    { id: 5, operations: [
      { type: 'relay', source: 1, blend: 0, colors: [cutoff1, cutoff2] },
      { type: 'relay', source: 2, blend: 0 },
      { type: 'relay', source: 3, blend: 0 },
      { type: 'relay', source: 4, blend: 0 },
    ] },
  ]);
  assert.ok(res.ok);
  assert.equal(colorCalls.length, 0, 'all 3 non-composable color pairs fuse without falling back to separate color() passes');
  assert.equal(colorPairCalls.length, 3, 'plane.color+filter, HSV+RGB filter, and 2-matrix relay each invoke colorPair once');
  assert.equal(colorPairCalls[0].first.preserveTransparent, true);
  assert.equal(colorPairCalls[0].second.preserveTransparent, false);
  assert.equal(colorPairCalls[2].first.space, 1);
  assert.equal(colorPairCalls[2].second.space, 0);
  assert.equal(unpremCalls, 0, 'layer filter and plane.transform skip redundant fullscreen unpremultiply');
  graph.dispose();
});

test('WebGPUCompositor batches 16 texture slots, keeps clipRecord isolated from persistent matrices, and batches ComputePasses', () => {
  globalThis.GPUBufferUsage ??= { STORAGE: 0x80, COPY_DST: 0x08 };
  const drawCalls = [];
  const pass = {
    setPipeline() {}, setBindGroup() {}, setScissorRect() {},
    draw(v, inst) { drawCalls.push({ v, inst }); }, end() {},
  };
  const writeEvents = [];
  const comp = Object.assign(Object.create(WebGPUCompositor.prototype), {
    device: {
      createCommandEncoder: () => ({ beginRenderPass: () => pass, finish: () => ({}) }),
      createBindGroup: () => ({}),
      createBuffer: ({ size }) => ({ size, destroy() {} }),
      queue: {
        writeBuffer(_b, offset, _d, _do, size) { writeEvents.push({ offset, floats: size }); },
        submit() {},
      },
    },
    spriteSlots: 16,
    spriteGroups: [{}, {}],
    slots: [],
    vertexBuffer: { size: 16384 * 80, destroy() {} },
    vertexStaging: new Float32Array(16384 * 20),
    vertexBytes: 0,
    recordBuffer: { size: 8192 * 40 * 4, destroy() {} },
    records: new Float32Array(8192 * 40),
    recordFloats: 0,
    persistentRecordFloats: 0,
    clipRecordFloats: 4096 * 20,
    uploadedRecordFloats: 0,
    matrixIds: new Map(),
    uniformBuffer: { size: 1024 * 256 },
    uniformStaging: new Float32Array(1024 * 64),
    uniformOffset: 0,
    spritePipelines: new Map([[0, {}]]),
    spriteBgl: {},
    nearestSampler: {},
    linearSampler: {},
    dummyView: {},
    encoderSurfaces: new Set(),
    pendingDestroy: [],
    regionLighting: false,
    writes: new WeakMap(),
    nextContentRevision: 0,
    scissor: [0, 0, 0, 0],
    timestampWrites: () => undefined,
  });

  // 16 distinct textures draw in ONE single instanced draw call!
  const target = { tex: { id: 't' }, view: { id: 'vt' }, width: 256, height: 256, premultiplied: true };
  const m1 = Array(20).fill(0.25), m2 = Array(20).fill(0.75);
  const orientedClip = [0, 0, 32, 32, 0, 0, 32, 0, 0, 32];
  const sprites = Array.from({ length: 16 }, (_, i) => ({
    image: { tex: { id: i }, view: { id: 'v' + i }, width: 16, height: 16, premultiplied: false },
    x: i * 16, y: 0, width: 16, height: 16, alpha: 1, blend: 0,
    matrix: i === 0 ? m1 : i === 2 ? m2 : undefined,
    clip: i === 1 ? orientedClip : undefined,
  }));
  // Draw 16 sprites with NO clip first -> 1 draw call for all 16 distinct textures!
  comp.sprites(target, sprites.map(s => ({ ...s, clip: undefined })), true);
  assert.equal(drawCalls.length, 1, '16 distinct textures batch into 1 WebGPU draw call');
  assert.equal(drawCalls[0].inst, 16);

  // Now verify clipRecord does NOT demote subsequent persistent matrixRecord!
  comp.matrixIds.clear();
  comp.persistentRecordFloats = 0;
  comp.uploadedRecordFloats = 0;
  comp.clipRecordFloats = 4096 * 20;
  comp.recordFloats = 0;
  const idx1 = comp.matrixRecord(m1);
  const clipIdx = comp.clipRecord(orientedClip, 1, 1);
  const idx2 = comp.matrixRecord(m2);
  assert.equal(idx1, 0);
  assert.equal(clipIdx, 4096, 'clipRecord allocates in dedicated upper clip tail');
  assert.equal(idx2, 1, 'matrixRecord after clipRecord stays persistent at index 1');
  assert.equal(comp.matrixIds.get(m2), 1, 'm2 retained in persistent matrixIds');

  // Verify blur() and shadow() batch consecutive dispatches inside computeSequence.
  let sequences = 0;
  const dispatches = [];
  const floats = new Float32Array(64);
  const batchCtx = {
    paramFloats: floats,
    paramInts: new Int32Array(floats.buffer),
    efficientPostFX: true,
    computeSequence(fn) { sequences++; fn(); },
    dispatchCompute(entry) { dispatches.push(entry); },
  };
  WebGPUCompositor.prototype.blur.call(batchCtx, surface(64, 64), surface(64, 64), surface(64, 64), 6);
  assert.equal(sequences, 1, 'general blur wraps H+V dispatches in one computeSequence');
  assert.deepEqual(dispatches, ['blur_rgba_h', 'blur_rgba_v']);
});

test('GLCompositor isolates oriented clips in rotating tail without re-uploading persistent matrices, caches GL state, and pairs blur taps', t => {
  const recordUploads = [];
  let useProgramCalls = 0;
  let bindFboCalls = 0;
  const samplerBinds = [];
  const gl = new Proxy({
    TEXTURE0: 100, MAX_TEXTURE_IMAGE_UNITS: 200, ARRAY_BUFFER: 300, TRIANGLE_STRIP: 303,
    FRAMEBUFFER_COMPLETE: 36053,
    getParameter: key => key === 200 ? 32 : 'Test adapter',
    getExtension: () => null, isContextLost: () => false,
    checkFramebufferStatus: () => 36053,
    createTexture: () => ({ id: Math.random() }),
    createFramebuffer: () => ({ id: Math.random() }),
    createProgram: () => ({ id: Math.random() }),
    useProgram: () => { useProgramCalls++; },
    bindFramebuffer: () => { bindFboCalls++; },
    bindSampler: (unit, sampler) => { if (unit === 0) samplerBinds.push(sampler); },
    texSubImage2D: (_target, _level, xoff, yoff, width, height) => {
      recordUploads.push({ xoff, yoff, width, height });
    },
  }, { get: (obj, key) => obj[key] ?? (() => ({})) });
  const old = globalThis.document;
  globalThis.document = { createElement: () => ({ getContext: () => gl }) };
  t.after(() => { if (old) globalThis.document = old; else delete globalThis.document; });
  const gpu = new GLCompositor();
  const src = gpu.create(64, 64), dst = gpu.create(64, 64), scratch = gpu.create(64, 64);
  const m1 = Array(20).fill(0.5);
  const clip10 = [0, 0, 32, 32, 0, 0, 32, 0, 0, 32];

  // Frame 1: upload persistent matrix m1 + 1 oriented clip.
  gpu.beginFrame(false);
  gpu.sprites(dst, [
    { image: src, x: 0, y: 0, width: 16, height: 16, alpha: 1, blend: 0, matrix: m1 },
    { image: src, x: 16, y: 0, width: 16, height: 16, alpha: 1, blend: 0, clip: clip10 },
  ]);
  gpu.endFrame();

  // Frame 2 & Frame 3: same persistent m1 + active oriented clip -> MUST upload ONLY the 1 clip row (yoff >= 128), NEVER row 0!
  recordUploads.length = 0;
  gpu.beginFrame(false);
  gpu.sprites(dst, [
    { image: src, x: 0, y: 0, width: 16, height: 16, alpha: 1, blend: 0, matrix: m1 },
    { image: src, x: 16, y: 0, width: 16, height: 16, alpha: 1, blend: 0, clip: clip10 },
  ]);
  gpu.endFrame();
  assert.equal(recordUploads.length, 1, 'only clip band uploads when persistent matrix m1 is unchanged');
  assert.ok(recordUploads[0].yoff >= 128, `clip uploaded to rotating tail row >=128, got yoff=${recordUploads[0].yoff}`);
  const bandFrame2 = recordUploads[0].yoff;

  recordUploads.length = 0;
  gpu.beginFrame(false);
  gpu.sprites(dst, [
    { image: src, x: 0, y: 0, width: 16, height: 16, alpha: 1, blend: 0, matrix: m1 },
    { image: src, x: 16, y: 0, width: 16, height: 16, alpha: 1, blend: 0, clip: clip10 },
  ]);
  gpu.endFrame();
  assert.equal(recordUploads.length, 1);
  assert.notEqual(recordUploads[0].yoff, bandFrame2, 'consecutive frames rotate across disjoint clip bands');

  // Verify GL state caching: two consecutive color() calls to same target reuse program & FBO with 0 redundant binds.
  gpu.color(dst, src, m1);
  useProgramCalls = 0;
  bindFboCalls = 0;
  gpu.color(dst, src, m1);
  assert.equal(useProgramCalls, 0, 'cached GL program skips duplicate useProgram inside color/draw');
  assert.equal(bindFboCalls, 0, 'cached GL FBO skips duplicate bindFramebuffer');

  // Verify paired linear-tap blur binds linearSampler on unit 0 and unbinds cleanly.
  samplerBinds.length = 0;
  src.premultiplied = true;
  gpu.blur(dst, scratch, src, 4);
  assert.equal(samplerBinds.length, 2);
  assert.ok(samplerBinds[0] !== null && samplerBinds[1] === null, 'blur binds linearSampler for paired taps and unbinds');

  // Verify GLTextures.tintRegion crops atlas UV directly and fuses 2 matrices via colorPair!
  const pairCalls = [];
  const fakeGpu = {
    create: (w, h) => surface(w, h),
    destroy() {},
    colorPair: (t, s, first, second, bounds) => { pairCalls.push({ w: t.width, h: t.height, s, first, second, bounds }); },
    color() { assert.fail('2-matrix tintRegion must use colorPair when available'); },
  };
  const textures = new GLTextures(fakeGpu);
  textures.beginFrame();
  const atlas = surface(2048, 2048);
  const uv = [0, 0, 32 / 2048, 32 / 2048];
  const tinted = textures.tintRegion({ image: atlas, uv }, 32, 32, [m1, m1]);
  assert.deepEqual([tinted.width, tinted.height], [32, 32]);
  assert.equal(pairCalls.length, 1);
  assert.deepEqual(pairCalls[0].bounds, uv, 'tintRegion passes atlas UV directly to colorPair without slate() copy');
  textures.endFrame();
  textures.dispose();
  gpu.dispose();
});

test('coalesceNonOverlappingSpriteBlends collapses flooded liquid+shine runs and preserves overlap Z-order', () => {
  const img = surface(32, 32);
  const flooded = [];
  for (let i = 0; i < 200; i++) {
    const x = (i % 20) * 32;
    const y = Math.floor(i / 20) * 32;
    flooded.push({ image: img, x, y, width: 32, height: 32, alpha: 1, blend: 0 });
    flooded.push({ image: img, x, y, width: 32, height: 32, alpha: 0.125, blend: 2 });
  }
  const compacted = coalesceNonOverlappingSpriteBlends(flooded);
  assert.equal(compacted.length, 400);
  let runs = 1;
  for (let i = 1; i < compacted.length; i++) {
    if (compacted[i].blend !== compacted[i - 1].blend) runs++;
  }
  assert.equal(runs, 2, '400 alternating non-overlapping liquid+shine sprites must collapse to 2 blend runs');
  assert.equal(compacted[0].blend, 0);
  assert.equal(compacted[199].blend, 0);
  assert.equal(compacted[200].blend, 2);
  assert.equal(compacted[399].blend, 2);

  // Overlapping sprite on tile A after tile A's BLEND_ADD shine must remain after shine!
  const a0 = { image: img, x: 0, y: 0, width: 32, height: 32, alpha: 1, blend: 0 };
  const a1 = { image: img, x: 0, y: 0, width: 32, height: 32, alpha: 0.2, blend: 2 };
  const b0 = { image: img, x: 32, y: 0, width: 32, height: 32, alpha: 1, blend: 0 };
  const b1 = { image: img, x: 32, y: 0, width: 32, height: 32, alpha: 0.2, blend: 2 };
  const aTop = { image: img, x: 0, y: 0, width: 32, height: 32, alpha: 1, blend: 0 };
  const ordered = coalesceNonOverlappingSpriteBlends([a0, a1, b0, b1, aTop]);
  assert.deepEqual(ordered, [a0, b0, a1, b1, aTop]);

  // Oversized sprite (> 16 cells) must act as a full Z-order barrier: `c0` (blend 0) cannot
  // move before `big` (blend 2), while disjoint `c1` (blend 2) can safely append after `big`,
  // and overlapping `c1Overlap` (at `c0`'s tile) must stay strictly after `c0`.
  const big = { image: img, x: 0, y: 0, width: 512, height: 512, alpha: 0.2, blend: 2 };
  const c0 = { image: img, x: 256, y: 0, width: 32, height: 32, alpha: 1, blend: 0 };
  const c1 = { image: img, x: 288, y: 0, width: 32, height: 32, alpha: 0.2, blend: 2 };
  const barrierOut = coalesceNonOverlappingSpriteBlends([a0, big, c0, c1]);
  assert.deepEqual(barrierOut, [a0, big, c1, c0], 'c0 must stay after oversized big while disjoint c1 batches after big');

  const c1Overlap = { image: img, x: 256, y: 0, width: 32, height: 32, alpha: 0.2, blend: 2 };
  const overlapBarrierIn = [a0, big, c0, c1Overlap];
  assert.equal(
    coalesceNonOverlappingSpriteBlends(overlapBarrierIn),
    overlapBarrierIn,
    'overlapping sprites behind an oversized barrier must preserve exact order',
  );
});

test('WebGPUCompositor.sprites stores unaliased per-surface contentBounds so later planes never clobber earlier planes', () => {
  globalThis.GPUBufferUsage ??= { STORAGE: 0x80, COPY_DST: 0x08 };
  const pass = {
    setPipeline() {}, setBindGroup() {}, setScissorRect() {},
    draw() {}, end() {},
  };
  const comp = Object.assign(Object.create(WebGPUCompositor.prototype), {
    device: {
      createCommandEncoder: () => ({ beginRenderPass: () => pass, finish: () => ({}) }),
      createBindGroup: () => ({}),
      createBuffer: ({ size }) => ({ size, destroy() {} }),
      queue: { writeBuffer() {}, submit() {} },
    },
    spriteSlots: 16,
    spriteGroups: [{}, {}],
    slots: [],
    vertexBuffer: { size: 16384 * 80, destroy() {} },
    vertexStaging: new Float32Array(16384 * 20),
    vertexBytes: 0,
    recordBuffer: { size: 8192 * 40 * 4, destroy() {} },
    records: new Float32Array(8192 * 40),
    recordFloats: 0,
    persistentRecordFloats: 0,
    clipRecordFloats: 4096 * 20,
    uploadedRecordFloats: 0,
    matrixIds: new Map(),
    uniformBuffer: { size: 1024 * 256 },
    uniformStaging: new Float32Array(1024 * 64),
    uniformOffset: 0,
    spritePipelines: new Map([[0, {}]]),
    spriteBgl: {},
    nearestSampler: {},
    linearSampler: {},
    dummyView: {},
    encoderSurfaces: new Set(),
    pendingDestroy: [],
    regionLighting: false,
    writes: new WeakMap(),
    nextContentRevision: 0,
    scissor: [0, 0, 0, 0],
    timestampWrites: () => undefined,
  });

  const tex = { tex: { id: 's' }, view: { id: 'vs' }, width: 32, height: 32, premultiplied: false };
  const planeA = { tex: { id: 'a' }, view: { id: 'va' }, width: 512, height: 512, premultiplied: true };
  const planeB = { tex: { id: 'b' }, view: { id: 'vb' }, width: 512, height: 512, premultiplied: true };
  const planeC = { tex: { id: 'c' }, view: { id: 'vc' }, width: 512, height: 512, premultiplied: true };

  comp.sprites(planeA, [{ image: tex, x: 32, y: 64, width: 128, height: 96, alpha: 1, blend: 0 }], true);
  assert.deepEqual(planeA.contentBounds, [31, 63, 161, 161]);

  // Drawing a disjoint partial plane B and a non-clearing pass on C must never mutate planeA.contentBounds.
  comp.sprites(planeB, [{ image: tex, x: 400, y: 400, width: 32, height: 32, alpha: 1, blend: 0 }], true);
  assert.deepEqual(planeB.contentBounds, [399, 399, 433, 433]);
  assert.deepEqual(planeA.contentBounds, [31, 63, 161, 161], 'planeB must not overwrite planeA.contentBounds');
  assert.notEqual(planeA.contentBounds, planeB.contentBounds);

  comp.sprites(planeC, [{ image: tex, x: 0, y: 0, width: 32, height: 32, alpha: 1, blend: 0 }], false);
  assert.deepEqual(planeA.contentBounds, [31, 63, 161, 161], 'non-clear pass on planeC must not zero planeA.contentBounds');
  assert.deepEqual(planeB.contentBounds, [399, 399, 433, 433], 'non-clear pass on planeC must not zero planeB.contentBounds');
});

test('WebGPUCompositor.sprites canonicalizes texture slot order so permuted batches reuse one GPUBindGroup', () => {
  globalThis.GPUBufferUsage ??= { STORAGE: 0x80, COPY_DST: 0x08 };
  const createdGroups = [];
  const boundGroups = [];
  const pass = {
    setPipeline() {},
    setBindGroup(_idx, bg) { boundGroups.push(bg); },
    setScissorRect() {},
    draw() {},
    end() {},
  };
  const comp = Object.assign(Object.create(WebGPUCompositor.prototype), {
    device: {
      createCommandEncoder: () => ({ beginRenderPass: () => pass, finish: () => ({}) }),
      createBindGroup: desc => {
        const bg = { id: createdGroups.length, entries: desc.entries };
        createdGroups.push(bg);
        return bg;
      },
      createBuffer: ({ size }) => ({ size, destroy() {} }),
      queue: { writeBuffer() {}, submit() {} },
    },
    spriteSlots: 16,
    spriteGroups: [{}, {}],
    slots: [],
    vertexBuffer: { size: 16384 * 80, destroy() {} },
    vertexStaging: new Float32Array(16384 * 20),
    vertexBytes: 0,
    recordBuffer: { size: 8192 * 40 * 4, destroy() {} },
    records: new Float32Array(8192 * 40),
    recordFloats: 0,
    persistentRecordFloats: 0,
    clipRecordFloats: 4096 * 20,
    uploadedRecordFloats: 0,
    matrixIds: new Map(),
    uniformBuffer: { size: 1024 * 256 },
    uniformStaging: new Float32Array(1024 * 64),
    uniformOffset: 0,
    spritePipelines: new Map([[0, {}]]),
    spriteBgl: {},
    nearestSampler: {},
    linearSampler: {},
    dummyView: { id: 'dummy' },
    encoderSurfaces: new Set(),
    pendingDestroy: [],
    regionLighting: false,
    writes: new WeakMap(),
    nextContentRevision: 0,
    scissor: [0, 0, 0, 0],
    timestampWrites: () => undefined,
  });

  const tA = { tex: { id: 'a' }, view: { id: 'va' }, width: 32, height: 32, premultiplied: false };
  const tB = { tex: { id: 'b' }, view: { id: 'vb' }, width: 32, height: 32, premultiplied: true };
  const tC = { tex: { id: 'c' }, view: { id: 'vc' }, width: 32, height: 32, premultiplied: false };
  const dst = { tex: { id: 'dst' }, view: { id: 'vdst' }, width: 256, height: 256, premultiplied: true };
  const mat = colorMatrix('#ff8844');

  // Batch 1 encounters [tA, tB, tC].
  comp.sprites(dst, [
    { image: tA, x: 0, y: 0, width: 32, height: 32, alpha: 1, blend: 0 },
    { image: tB, x: 32, y: 0, width: 32, height: 32, alpha: 1, blend: 0 },
    { image: tC, x: 64, y: 0, width: 32, height: 32, alpha: 1, blend: 0, matrix: mat },
  ], true);
  // Batch 2 encounters the exact same textures in reversed order [tC, tA, tB].
  const start2 = comp.vertexBytes >> 2;
  comp.sprites(dst, [
    { image: tC, x: 0, y: 0, width: 32, height: 32, alpha: 1, blend: 0, matrix: mat },
    { image: tA, x: 32, y: 0, width: 32, height: 32, alpha: 1, blend: 0 },
    { image: tB, x: 64, y: 0, width: 32, height: 32, alpha: 1, blend: 0 },
  ], true);

  assert.equal(createdGroups.length, 1, 'permuted texture orders must share one cached GPUBindGroup');
  assert.equal(boundGroups.length, 2);
  assert.equal(boundGroups[0], boundGroups[1]);
  // Verify canonical slot order [va, vb, vc] and remapped instance flags in batch 2:
  // inst 0 = tC (slot 2, coloredFlag = 1 -> 2*4 + 1 = 9)
  // inst 1 = tA (slot 0, coloredFlag = 0 -> 0*4 + 0 = 0)
  // inst 2 = tB (slot 1, coloredFlag = 2 (premul) -> 1*4 + 2 = 6)
  assert.equal(comp.vertexStaging[start2 + 17], 9, 'tC remapped to canonical slot 2 with matrix bit');
  assert.equal(comp.vertexStaging[start2 + 20 + 17], 0, 'tA remapped to canonical slot 0');
  assert.equal(comp.vertexStaging[start2 + 40 + 17], 6, 'tB remapped to canonical slot 1 with premul bit');
});

test('GLPlaneGraph passes through empty-sibling additive relays zero-copy and preserves per-plane surfaces across revisions', () => {
  const spritesCalls = [];
  const colorTargets = new Map();
  let nextId = 1;
  const gpu = {
    kind: 'webgpu',
    create(width, height, hdr = false) { return { id: nextId++, width, height, hdr, premultiplied: false }; },
    destroy() {},
    clear(s) { s.premultiplied = false; },
    upload() {},
    sprites(target, list) {
      spritesCalls.push({ target, count: list.length, blends: list.map(s => s.blend) });
      target.premultiplied = true;
    },
    color(target, source) {
      colorTargets.set(target, source);
      target.premultiplied = false;
    },
    blend(target) { target.premultiplied = false; },
    blendOpaque() {},
    premultiply(target) { target.premultiplied = true; },
    unpremultiply(target) { target.premultiplied = false; },
    mask(target) { target.premultiplied = false; },
    displace(target) { target.premultiplied = false; },
    blur(target) { target.premultiplied = false; },
    shadow(target) { target.premultiplied = false; },
    bloom(target) { target.premultiplied = false; },
    outline(target) { target.premultiplied = false; },
    effect(target) { target.premultiplied = false; },
    post(target) { target.premultiplied = false; },
    present() {},
  };
  const graph = new GLPlaneGraph(gpu, 128, 128);
  const icon = gpu.create(32, 32);
  const redTint = colorMatrix('#ff0000');
  const blueTint = colorMatrix('#0000ff');
  const makePlanes = rev => [
    { id: 11, target: '*Empty', empty: true, revision: rev, operations: [] },
    { id: 15, target: '*Emissive', revision: rev, operations: [{ type: 'sprites', sprites: [{ image: icon, x: 0, y: 0, width: 32, height: 32, alpha: 1, blend: 0 }] }], filters: [{ type: 'color', matrix: redTint }] },
    { id: 16, target: '*RENDER_PLANE_EMISSIVE_OVERLIGHT', revision: rev, operations: [{ type: 'sprites', sprites: [{ image: icon, x: 32, y: 0, width: 32, height: 32, alpha: 1, blend: 0 }] }] },
    { id: 21, target: '*OverlightPlate', revision: rev, operations: [{ type: 'relay', source: 11, blend: 2 }, { type: 'relay', source: 16, blend: 2 }] },
    { id: 0, operations: [{ type: 'relay', source: 15, blend: 0 }, { type: 'relay', source: 21, blend: 2 }] },
  ];

  graph.render(makePlanes(1));
  const surf15Rev1 = graph.cache.get(15)?.surface;
  const surf16Rev1 = graph.cache.get(16)?.surface;
  const surf21Rev1 = graph.cache.get(21)?.surface;
  assert.ok(surf15Rev1 && surf16Rev1);
  assert.equal(surf21Rev1, surf16Rev1, 'empty-sibling [R(empty,b=2), R(16,b=2)] must pass through plane 16 zero-copy');
  const drawsFrame1 = spritesCalls.length;
  // Expected sprites() draws: plane 15 sprites, plane 16 sprites, plane 0 composite (NO extra draw for plane 21!).
  assert.equal(drawsFrame1, 3, 'plane 21 empty-sibling relay must not allocate an extra sprites() pass');

  // Re-render with bumped revisions on all planes simultaneously.
  graph.render(makePlanes(2));
  const surf15Rev2 = graph.cache.get(15)?.surface;
  const surf16Rev2 = graph.cache.get(16)?.surface;
  const surf21Rev2 = graph.cache.get(21)?.surface;
  assert.equal(surf15Rev2, surf15Rev1, 'plane 15 must retain its exact GPUSurface identity across revisions');
  assert.equal(surf16Rev2, surf16Rev1, 'plane 16 must retain its exact GPUSurface identity across revisions');
  assert.equal(surf21Rev2, surf16Rev2, 'plane 21 must keep passing through plane 16 zero-copy across revisions');
  assert.equal(spritesCalls.length - drawsFrame1, 3);
  graph.dispose();
});

test('GLPlaneGraph.cacheSurface overwrite releases prior surface/hud refcounts without leaks (FB-390)', async () => {
  const { qualityPreset } = await import('../dist/graphics-quality.js');
  const created = new Set();
  const destroyed = new Set();
  let nextId = 1;
  const gpu = {
    kind: 'webgpu',
    deviceLost: false,
    efficientPostFX: true,
    create(width, height, hdr = false) {
      const s = { id: nextId++, width, height, hdr, premultiplied: false };
      created.add(s);
      return s;
    },
    destroy(s) {
      assert.ok(created.has(s), 'must only destroy surfaces created by this backend');
      assert.ok(!destroyed.has(s), `surface ${s.id} must never be double-destroyed`);
      destroyed.add(s);
    },
    clear(t) { t.premultiplied = false; },
    upload() {},
    sprites(t) { t.premultiplied = true; },
    color(t) { t.premultiplied = false; },
    blend(t) { t.premultiplied = false; },
    blendOpaque() {},
    premultiply(t) { t.premultiplied = true; },
    unpremultiply(t) { t.premultiplied = false; },
    mask(t) { t.premultiplied = false; },
    displace(t) { t.premultiplied = false; },
    blur(t) { t.premultiplied = false; },
    shadow(t) { t.premultiplied = false; },
    bloom(t) { t.premultiplied = false; },
    outline(t) { t.premultiplied = false; },
    effect(t) { t.premultiplied = false; },
    post(t) { t.premultiplied = false; },
    present() {},
  };

  const assertAccountingExact = (graph, label) => {
    const expectedRefs = new Map();
    for (const entry of graph.cache.values()) {
      if (entry.surface) expectedRefs.set(entry.surface, (expectedRefs.get(entry.surface) ?? 0) + 1);
      if (entry.hud && entry.hud !== entry.surface) expectedRefs.set(entry.hud, (expectedRefs.get(entry.hud) ?? 0) + 1);
    }
    assert.equal(graph.references.size, expectedRefs.size, `${label}: references.size must match live cache surfaces`);
    let expectedBytes = 0;
    for (const [surf, count] of expectedRefs) {
      assert.equal(graph.references.get(surf), count, `${label}: refcount mismatch for surface ${surf.id}`);
      expectedBytes += surf.width * surf.height * 4;
    }
    assert.equal(graph.cacheBytes, expectedBytes, `${label}: cacheBytes must equal exact retained bytes`);
  };

  // 1) Direct cacheSurface overwrites: distinct surfaces, shared surface retention, and null overwrite.
  const directGraph = new GLPlaneGraph(gpu, 128, 128);
  const sA = gpu.create(128, 128);
  const sB = gpu.create(128, 128);
  const sHud1 = gpu.create(128, 128);
  const sHud2 = gpu.create(128, 128);
  directGraph.cacheSurface(42, 1, sA);
  assertAccountingExact(directGraph, 'initial cacheSurface');

  // Overwrite with distinct surface + hud: sA must leave references and return to pool.
  directGraph.cacheSurface(42, 1, sB, sHud1);
  assert.equal(directGraph.references.has(sA), false, 'replaced surface sA must not stay referenced');
  assert.ok(directGraph.pool.includes(sA), 'replaced surface sA must return to pool');
  assertAccountingExact(directGraph, 'distinct overwrite');

  // Overwrite with shared surface sB + new sHud2: sB must remain referenced (never prematurely pooled).
  directGraph.cacheSurface(42, 1, sB, sHud2);
  assert.equal(directGraph.references.get(sB), 1, 'shared surface sB must keep refcount 1');
  assert.ok(!directGraph.pool.includes(sB), 'shared surface sB must never be recycled into pool while retained');
  assert.equal(directGraph.references.has(sHud1), false, 'replaced hud sHud1 must not stay referenced');
  assert.ok(directGraph.pool.includes(sHud1), 'replaced hud sHud1 must return to pool');
  assertAccountingExact(directGraph, 'shared surface overwrite');

  // Overwrite with null/null clears both references cleanly.
  directGraph.cacheSurface(42, 1, null, null);
  assert.equal(directGraph.references.size, 0);
  assert.equal(directGraph.cacheBytes, 0);
  assertAccountingExact(directGraph, 'null overwrite');
  directGraph.dispose();
  assert.equal(destroyed.size, created.size, 'directGraph.dispose() must destroy 100% of created surfaces');

  // 2) End-to-end canSplitHud transition from cached (hud: undefined) -> split HUD at identical revision.
  created.clear();
  destroyed.clear();
  const splitGraph = new GLPlaneGraph(gpu, 128, 128, undefined, undefined, {
    ...qualityPreset('ultra'),
    gi2d: false,
    volumetric: false,
    bloom: 0,
    antiAliasing: 'off',
  });
  const icon = { id: 0, width: 32, height: 32, premultiplied: false };
  const worldPlane = {
    id: 1, target: '*game', world: true, revision: 7,
    operations: [{ type: 'sprites', sprites: [{ image: icon, x: 0, y: 0, width: 32, height: 32, alpha: 1, blend: 0 }] }],
  };
  const hudPlane = {
    id: 2, target: '*hud', overlay: true, revision: 7,
    operations: [{ type: 'sprites', sprites: [{ image: icon, x: 32, y: 0, width: 32, height: 32, alpha: 1, blend: 0 }] }],
  };
  const backdropPlane = {
    id: 5, revision: 7,
    operations: [{ type: 'sprites', sprites: [{ image: icon, x: 64, y: 0, width: 32, height: 32, alpha: 1, blend: 0 }] }],
  };
  const mixedRoot = {
    id: 100, overlay: true, gameRelay: true, revision: 7,
    operations: [
      { type: 'relay', source: 1, blend: 0, enhance: true },
      { type: 'relay', source: 2, blend: 0 },
    ],
  };
  // Frame 1: visible plane 10 (< 100) forces renderPlane(100) first -> caches plane 100 with hud: undefined.
  const preConsumer = {
    id: 10, revision: 7,
    operations: [{ type: 'relay', source: 100, blend: 0 }],
  };
  assert.ok(splitGraph.tryRender([worldPlane, hudPlane, backdropPlane, preConsumer, mixedRoot], () => null).ok);
  const beforeSplit = splitGraph.cache.get(100);
  assert.ok(beforeSplit?.surface, 'plane 100 cached on Frame 1');
  assert.equal(beforeSplit.hud, undefined, 'Frame 1 cached plane 100 via renderPlane without split hud');
  const priorRootSurface = beforeSplit.surface;
  assertAccountingExact(splitGraph, 'before canSplitHud transition');

  // Frame 2: remove preConsumer (id 10); backdropPlane keeps black=false so canSplitHud takes the cacheSurface branch
  // at identical revision 7 and overwrites plane 100's entry with (raw, hudSurface).
  assert.ok(splitGraph.tryRender([worldPlane, hudPlane, backdropPlane, mixedRoot], () => null).ok);
  const afterSplit = splitGraph.cache.get(100);
  assert.ok(afterSplit?.surface, 'plane 100 remains cached after canSplitHud overwrite');
  assert.notEqual(afterSplit.hud, undefined, 'Frame 2 populated split hud on plane 100');
  if (afterSplit.surface !== priorRootSurface && afterSplit.hud !== priorRootSurface) {
    assert.equal(splitGraph.references.has(priorRootSurface), false, 'overwritten prior root surface must not leak in references');
  }
  assertAccountingExact(splitGraph, 'after canSplitHud overwrite');

  // Repeat multiple transitions to prove zero cumulative refcount or cacheBytes drift.
  for (let i = 0; i < 4; i++) {
    assert.ok(splitGraph.tryRender([worldPlane, hudPlane, backdropPlane, preConsumer, mixedRoot], () => null).ok);
    assertAccountingExact(splitGraph, `cycle ${i} preConsumer`);
    assert.ok(splitGraph.tryRender([worldPlane, hudPlane, backdropPlane, mixedRoot], () => null).ok);
    assertAccountingExact(splitGraph, `cycle ${i} splitHud`);
  }
  splitGraph.dispose();
  assert.equal(destroyed.size, created.size, 'splitGraph.dispose() must destroy 100% of created surfaces');
});

test('GLPlaneGraph allowRelayFastPath rejects retainedSurfaces and straight-alpha BLEND_ADD, and worldOrigin cz breaks shadowDependencies (FB-390)', () => {
  // 1) Straight-alpha (premultiplied: false) producer under BLEND_ADD (blend=2) must NOT zero-copy passthrough.
  const gpu = backend();
  gpu.color = target => { target.premultiplied = false; };
  const blueTint = colorMatrix('#0000ff');
  const graph = new GLPlaneGraph(gpu, 128, 128);
  const icon = surface(32, 32);
  const straightAddPlanes = [
    { id: 11, target: '*Empty', empty: true, revision: 1, operations: [] },
    {
      id: 16, target: '*StraightSrc', revision: 1,
      operations: [{ type: 'sprites', sprites: [{ image: icon, x: 0, y: 0, width: 32, height: 32, alpha: 1, blend: 0 }] }],
      filters: [{ type: 'color', matrix: blueTint }],
    },
    { id: 21, target: '*AddPlate', revision: 1, operations: [{ type: 'relay', source: 11, blend: 2 }, { type: 'relay', source: 16, blend: 2 }] },
    { id: 0, operations: [{ type: 'relay', source: 21, blend: 0 }] },
  ];
  graph.render(straightAddPlanes);
  const surf16 = graph.cache.get(16)?.surface;
  const surf21 = graph.cache.get(21)?.surface;
  assert.ok(surf16 && surf21);
  assert.equal(surf16.premultiplied, false, 'color-filtered producer is straight-alpha');
  assert.notEqual(surf21, surf16, 'allowRelayFastPath must NOT zero-copy alias straight-alpha BLEND_ADD surface');
  assert.equal(surf21.premultiplied, true, 'BLEND_ADD relay must composite into a premultiplied surface');
  graph.dispose();

  // 2) Region-retained producer in retainedSurfaces must NOT be zero-copy aliased by a consumer relay.
  const regGpu = backend();
  regGpu.regionLighting = true;
  regGpu.surfaceWrite = () => ({ revision: 1, previous: 0 });
  regGpu.surfaceBounds = () => undefined;
  const regGraph = new GLPlaneGraph(regGpu, 256, 256);
  const regPlanes = [
    { id: 11, target: '*Empty', empty: true, revision: 1, operations: [] },
    {
      id: 16, target: '*RegionProducer', revision: 1,
      operations: [{ type: 'sprites', sprites: [{ image: icon, x: 16, y: 16, width: 32, height: 32, alpha: 1, blend: 0 }] }],
    },
    {
      id: 21, target: '*RegionConsumer', revision: 1,
      operations: [{ type: 'relay', source: 11, blend: 0 }, { type: 'relay', source: 16, blend: 0 }],
    },
    { id: 0, operations: [{ type: 'relay', source: 21, blend: 0 }] },
  ];
  regGraph.render(regPlanes);
  const regSurf16 = regGraph.cache.get(16)?.surface;
  const regSurf21 = regGraph.cache.get(21)?.surface;
  assert.ok(regSurf16 && regSurf21);
  assert.equal(regGraph.retainedSurfaces.has(regSurf16), true, 'producer plane 16 must reside in retainedSurfaces');
  assert.notEqual(regSurf21, regSurf16, 'allowRelayFastPath must NOT zero-copy alias a retainedSurfaces entry');
  regGraph.dispose();

  // 3) Pure Z-level change in worldOrigin ([x, y, cz]) with identical (x, y) must break stationary shadowDependencies.
  const zGraph = new GLPlaneGraph(backend(), 672, 480);
  const shadowPlanes = [
    { id: 1, filters: [{ type: 'shadow', blur: 4, x: 0, y: 0, color: [0, 0, 0, 1] }],
      operations: [{ type: 'relay', source: 2, blend: 1 }] },
    { id: 2, operations: [{ type: 'relay', source: 3, blend: 1 }] },
    { id: 3, operations: [] },
  ];
  zGraph.worldOrigin = [512, 320, 1];
  assert.deepEqual([...zGraph.shadowDependencies(shadowPlanes)], [], 'first frame establishes priorRasterOrigin');
  assert.deepEqual([...zGraph.shadowDependencies(shadowPlanes)], [1, 2, 3], 'stationary on Z=1 enables shadowDependencies');
  zGraph.worldOrigin = [512, 320, 2];
  assert.deepEqual([...zGraph.shadowDependencies(shadowPlanes)], [], 'pure Z-switch at identical (cx, cy) must invalidate stationary shadowDependencies');
  assert.deepEqual([...zGraph.shadowDependencies(shadowPlanes)], [1, 2, 3], 'stationary on Z=2 re-enables shadowDependencies');
  zGraph.dispose();
});
