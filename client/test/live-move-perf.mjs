import assert from 'node:assert/strict';
import { test } from 'node:test';
import { expandSpriteBounds, finishSpriteBounds } from '../dist/gpu-sprite-bounds.js';
import { packSpriteInstance, packSpriteVertices } from '../dist/gpu-types.js';
import { GLTextures } from '../dist/gl-textures.js';
import { WebGPUCompositor } from '../dist/wgpu-compositor.js';
import { SIDE_MAP } from '../dist/layer.js';
import { icons, invalidateSpriteFrame, rawPixels } from '../dist/sprites.js';

function referencePackInstance(out, pos, sprite, coloredFlag, invW2, invH2, texSlot, scaleX, scaleY, matrixIndex, clipIndex) {
  const uv = sprite.uv;
  const u0 = uv ? uv[0] : 0, v0 = uv ? uv[1] : 0, u1 = uv ? uv[2] : 1, v1 = uv ? uv[3] : 1;
  let x0, y0, w0, x1, y1, w1, x2, y2, w2, x3, y3, w3;
  const corners = sprite.corners;
  if (corners && corners.length === 12) {
    w0 = corners[2]; x0 = corners[0] * scaleX * invW2 - w0; y0 = corners[1] * scaleY * invH2 - w0;
    w1 = corners[5]; x1 = corners[3] * scaleX * invW2 - w1; y1 = corners[4] * scaleY * invH2 - w1;
    w2 = corners[8]; x2 = corners[6] * scaleX * invW2 - w2; y2 = corners[7] * scaleY * invH2 - w2;
    w3 = corners[11]; x3 = corners[9] * scaleX * invW2 - w3; y3 = corners[10] * scaleY * invH2 - w3;
  } else {
    const xf = sprite.transform;
    const sx = sprite.x * scaleX, sy = sprite.y * scaleY;
    const sw = sprite.width * scaleX, sh = sprite.height * scaleY;
    if (xf) {
      const a = xf[0], b = xf[1] * scaleX / scaleY, c = xf[2] * scaleX;
      const d = xf[3] * scaleY / scaleX, e = xf[4], f = xf[5] * scaleY;
      const pivot = sprite.pivot;
      const px = pivot ? pivot[0] * scaleX : sx + sw * 0.5;
      const py = pivot ? pivot[1] * scaleY : sy + sh * 0.5;
      const lx0 = sx - px, lx1 = lx0 + sw, ly0 = sy - py, ly1 = ly0 + sh;
      x0 = (px + a * lx0 + b * ly0 + c) * invW2 - 1; y0 = (py + d * lx0 + e * ly0 + f) * invH2 - 1;
      x1 = (px + a * lx1 + b * ly0 + c) * invW2 - 1; y1 = (py + d * lx1 + e * ly0 + f) * invH2 - 1;
      x2 = (px + a * lx0 + b * ly1 + c) * invW2 - 1; y2 = (py + d * lx0 + e * ly1 + f) * invH2 - 1;
      x3 = (px + a * lx1 + b * ly1 + c) * invW2 - 1; y3 = (py + d * lx1 + e * ly1 + f) * invH2 - 1;
    } else {
      x0 = x2 = sx * invW2 - 1;
      x1 = x3 = (sx + sw) * invW2 - 1;
      y0 = y1 = sy * invH2 - 1;
      y2 = y3 = (sy + sh) * invH2 - 1;
    }
    w0 = w1 = w2 = w3 = 1;
  }
  out[pos] = x0; out[pos + 1] = y0; out[pos + 2] = w0;
  out[pos + 3] = x1; out[pos + 4] = y1; out[pos + 5] = w1;
  out[pos + 6] = x2; out[pos + 7] = y2; out[pos + 8] = w2;
  out[pos + 9] = x3; out[pos + 10] = y3; out[pos + 11] = w3;
  out[pos + 12] = u0; out[pos + 13] = v0; out[pos + 14] = u1; out[pos + 15] = v1;
  out[pos + 16] = sprite.alpha; out[pos + 17] = (texSlot ?? 0) * 4 + coloredFlag;
  out[pos + 18] = matrixIndex; out[pos + 19] = clipIndex;
  return pos + 20;
}

test('expandSpriteBounds early-exits once saturated to [0, 0, w, h] and preserves exact bounds before saturation', () => {
  const img = { width: 32, height: 32, premultiplied: false };
  const w = 672, h = 480;
  const bounds = [w, h, 0, 0];
  assert.equal(expandSpriteBounds(bounds, { image: img, x: 10, y: 20, width: 32, height: 32, alpha: 1, blend: 0 }, 1, 1, undefined, w, h), true);
  assert.deepEqual(bounds, [9, 19, 43, 53]);

  // Before saturation, transform / negative dims / NaN still return false.
  assert.equal(expandSpriteBounds([...bounds], { image: img, x: 0, y: 0, width: 32, height: 32, alpha: 1, blend: 0, transform: [1, 0, 0, 0, 1, 0] }, 1, 1, undefined, w, h), false);
  assert.equal(expandSpriteBounds([...bounds], { image: img, x: NaN, y: 0, width: 32, height: 32, alpha: 1, blend: 0 }, 1, 1, undefined, w, h), false);

  // Saturate the full [0, 0, w, h] surface.
  assert.equal(expandSpriteBounds(bounds, { image: img, x: 0, y: 0, width: w, height: h, alpha: 1, blend: 0 }, 1, 1, undefined, w, h), true);
  assert.ok(bounds[0] <= 0 && bounds[1] <= 0 && bounds[2] >= w && bounds[3] >= h);

  // Once saturated, early-exit returns true immediately without inspecting or mutating bounds.
  const snap = [...bounds];
  let touched = false;
  const proxySprite = new Proxy({ image: img, x: 5, y: 5, width: 32, height: 32, alpha: 1, blend: 0 }, {
    get(target, prop) {
      touched = true;
      return target[prop];
    },
  });
  assert.equal(expandSpriteBounds(bounds, proxySprite, 1, 1, undefined, w, h), true);
  assert.equal(touched, false, 'early-exit must not read sprite geometry once bounds saturate [0, 0, w, h]');
  assert.deepEqual(bounds, snap);
  assert.deepEqual(finishSpriteBounds(bounds, w, h), [0, 0, w, h]);
});

test('packSpriteInstance and packSpriteVertices axis-aligned fast path matches general path bit-for-bit', () => {
  const img = { width: 2048, height: 2048, premultiplied: false };
  const mat = [1, 0, 0, 0, 0, 0.8, 0, 0, 0, 0, 0.6, 0, 0, 0, 0, 1, 0.1, 0, 0, 0];
  const cases = [
    { sprite: { image: img, x: 0, y: 0, width: 32, height: 32, alpha: 1, blend: 0 }, flag: 0, sx: 1, sy: 1, slot: 0, mi: -1, ci: -1 },
    { sprite: { image: img, x: -17.5, y: 123.25, width: 64, height: 48, alpha: 0.75, blend: 2, uv: [0.125, 0.25, 0.375, 0.5], matrix: mat }, flag: 3, sx: 1, sy: 1, slot: 5, mi: 12, ci: 2 },
    { sprite: { image: img, x: 64, y: 96, width: 32, height: 32, alpha: 0.5, blend: 0, uv: [0, 0.5, 0.25, 0.75] }, flag: 2, sx: 1.4583333333, sy: 1.4583333333, slot: 7, mi: -1, ci: -1 },
    { sprite: { image: img, x: 40, y: 80, width: 32, height: 32, alpha: 1, blend: 0, transform: [0.866, -0.5, 3, 0.5, 0.866, -4], pivot: [50, 90] }, flag: 0, sx: 2, sy: 1.5, slot: 2, mi: -1, ci: -1 },
    { sprite: { image: img, x: 0, y: 0, width: 32, height: 32, alpha: 0.9, blend: 0, corners: [10, 20, 1.1, 42, 22, 1.2, 12, 54, 0.9, 44, 56, 1.0] }, flag: 1, sx: 1.25, sy: 1.25, slot: 3, mi: 4, ci: -1 },
  ];
  const invW2 = 2 / 800, invH2 = 2 / 608;
  for (const c of cases) {
    const refBuf = new Float32Array(20);
    const fastBuf = new Float32Array(20);
    const viaVertsBuf = new Float32Array(20);
    const rEnd = referencePackInstance(refBuf, 0, c.sprite, c.flag, invW2, invH2, c.slot, c.sx, c.sy, c.mi, c.ci);
    const fEnd = packSpriteInstance(fastBuf, 0, c.sprite, c.flag, invW2, invH2, c.slot, c.sx, c.sy, c.mi, c.ci);
    const vEnd = packSpriteVertices(viaVertsBuf, 0, c.sprite, c.flag, invW2, invH2, c.slot, c.sx, c.sy, false, c.mi, c.ci);
    assert.equal(fEnd, rEnd);
    assert.equal(vEnd, rEnd);
    assert.deepEqual(new Uint32Array(fastBuf.buffer), new Uint32Array(refBuf.buffer), 'packSpriteInstance must be bit-for-bit identical');
    assert.deepEqual(new Uint32Array(viaVertsBuf.buffer), new Uint32Array(refBuf.buffer), 'packSpriteVertices must be bit-for-bit identical');
  }
  assert.throws(() => packSpriteInstance(new Float32Array(20), 0, { image: img, x: 0, y: 0, width: 32, height: 32, alpha: 1, blend: 0, matrix: [1, 2, 3] }, 1, invW2, invH2, 0, 1, 1, 0, -1), /Invalid sprite color matrix/);
});

test('WebGPU uploadImageRegion bypasses cropCtx.getImageData and preserves WebGL2 fallback', t => {
  class BigSheet { naturalWidth = 1024; naturalHeight = 1024; }
  const oldImg = globalThis.HTMLImageElement;
  const oldDoc = globalThis.document;
  let getImageDataCalls = 0;
  let canvasCreates = 0;
  globalThis.HTMLImageElement = BigSheet;
  globalThis.document = {
    createElement: () => {
      canvasCreates++;
      return {
        width: 0, height: 0,
        getContext: () => ({
          clearRect() {},
          drawImage() {},
          getImageData: (_x, _y, w, h) => {
            getImageDataCalls++;
            return { data: new Uint8ClampedArray(w * h * 4) };
          },
        }),
      };
    },
  };
  t.after(() => {
    globalThis.HTMLImageElement = oldImg;
    if (oldDoc) globalThis.document = oldDoc; else delete globalThis.document;
  });

  // 1) WebGPUCompositor.uploadImageRegion copies [sx, sy, sw, sh] directly with flipY: true.
  const copyCalls = [];
  const fakeWgpu = Object.assign(Object.create(WebGPUCompositor.prototype), {
    device: {
      queue: {
        copyExternalImageToTexture(src, dst, size) { copyCalls.push({ src, dst, size }); },
        writeTexture() {},
      },
    },
    encoderSurfaces: new Set(),
    regionLighting: false,
    writes: new WeakMap(),
    nextContentRevision: 0,
  });
  const atlasSurf = { tex: { id: 'atlas' }, view: {}, width: 2048, height: 2048, premultiplied: false };
  const sheet = new BigSheet();
  // Large 1024x1024 sheet crops a 32x32 cell via the tiny reusable uploadCanvas (zero getImageData, avoids Dawn full-sheet staging).
  fakeWgpu.uploadImageRegion(atlasSurf, sheet, [64, 96, 32, 32], false, [128, 256]);
  assert.equal(copyCalls.length, 1);
  assert.equal(copyCalls[0].src.flipY, true);
  assert.notEqual(copyCalls[0].src.source, sheet, 'large spritesheet sub-rect must stage only the 32x32 crop canvas');
  assert.deepEqual(copyCalls[0].dst, { texture: atlasSurf.tex, origin: [128, 256, 0], premultipliedAlpha: false });
  assert.deepEqual(copyCalls[0].size, [32, 32, 1]);
  assert.equal(getImageDataCalls, 0);
  assert.equal(canvasCreates, 1);
  // Small sheet (<= 4x crop area) copies directly from the HTMLImageElement with zero extra canvas allocation.
  const smallSheet = new BigSheet();
  smallSheet.naturalWidth = 64;
  smallSheet.naturalHeight = 64;
  fakeWgpu.uploadImageRegion(atlasSurf, smallSheet, [0, 32, 32, 32], false, [160, 256]);
  assert.equal(copyCalls.length, 2);
  assert.deepEqual(copyCalls[1], {
    src: { source: smallSheet, origin: [0, 32], flipY: true },
    dst: { texture: atlasSurf.tex, origin: [160, 256, 0], premultipliedAlpha: false },
    size: [32, 32, 1],
  });
  assert.equal(getImageDataCalls, 0);
  assert.equal(canvasCreates, 1);

  // 2) GLTextures uses uploadImageRegion when present and skips cropCanvas/getImageData completely.
  canvasCreates = 0;
  const regionCalls = [];
  const wgpuBackend = {
    kind: 'webgpu',
    create: (width, height) => ({ width, height, premultiplied: false }),
    destroy() {},
    upload() { throw new Error('unexpected CPU upload on WebGPU region crop'); },
    uploadImage() { throw new Error('unexpected full uploadImage on WebGPU region crop'); },
    uploadImageRegion(surface, image, sourceRect, premultiply, origin) {
      regionCalls.push({ surface, image, sourceRect, premultiply, origin });
    },
  };
  const textures = new GLTextures(wgpuBackend, 64 * 1024 * 1024);
  textures.beginFrame();
  const reg = textures.frame(sheet, null, 64, 96, 32, 32, [], 'big-webgpu.dmi');
  assert.ok(reg);
  assert.equal(regionCalls.length, 1);
  assert.deepEqual(regionCalls[0].sourceRect, [64, 96, 32, 32]);
  assert.deepEqual(regionCalls[0].origin, [0, 0]);
  assert.equal(getImageDataCalls, 0);
  assert.equal(canvasCreates, 0);

  // PinToken tracks liveness and invalidates cleanly on dispose().
  const token = textures.getPinToken(reg.image, reg.uv);
  assert.ok(token && token.alive);
  assert.equal(textures.touchPinToken(token), true);
  assert.equal(textures.touchPinTokens([token]), true);
  textures.endFrame();
  textures.dispose();
  assert.equal(token.alive, false);
  assert.equal(textures.touchPinToken(token), false);
});

test('WebGPUCompositor.sprites single-pass handles target guard, slot/matrix dedup, and saturated bounds', () => {
  const drawCalls = [];
  const bindGroupCreates = [];
  const targetTex = { id: 'target' };
  const texA = { id: 'a' }, texB = { id: 'b' };
  const viewA = { id: 'va' }, viewB = { id: 'vb' };
  const surfA = { tex: texA, view: viewA, width: 2048, height: 2048, premultiplied: false };
  const surfB = { tex: texB, view: viewB, width: 2048, height: 2048, premultiplied: false };
  const target = { tex: targetTex, view: { id: 'vt' }, width: 672, height: 480, premultiplied: true };
  const pass = {
    setPipeline() {},
    setBindGroup() {},
    setScissorRect() {},
    draw(v, inst, fv, fi) { drawCalls.push({ v, inst, fv, fi }); },
    end() {},
  };
  const fakeWgpu = Object.assign(Object.create(WebGPUCompositor.prototype), {
    device: {
      createCommandEncoder: () => ({ beginRenderPass: () => pass, finish: () => ({}) }),
      createBindGroup: (desc) => { bindGroupCreates.push(desc); return { id: bindGroupCreates.length }; },
      queue: { writeBuffer() {}, submit() {} },
    },
    vertexBuffer: { size: 4096 * 80, destroy() {} },
    vertexStaging: new Float32Array(4096 * 20),
    vertexBytes: 0,
    recordBuffer: { size: 4096 * 80, destroy() {} },
    records: new Float32Array(4096 * 20),
    recordFloats: 0,
    matrixIds: new Map(),
    spritePipelines: new Map([[0, {}], [2, {}]]),
    spriteBgl: {},
    nearestSampler: {},
    linearSampler: {},
    dummyView: { id: 'dummy' },
    spriteGroups: [{}, {}],
    slots: [],
    scissor: [0, 0, 0, 0],
    encoder: null,
    encoderSurfaces: new Set(),
    pendingDestroy: [],
    regionLighting: false,
    writes: new WeakMap(),
    nextContentRevision: 0,
    measureFrame: false,
    timestampQuery: null,
  });

  // Self-sampling guard throws even when hidden after valid sprites.
  assert.throws(() => fakeWgpu.sprites(target, [
    { image: surfA, x: 0, y: 0, width: 32, height: 32, alpha: 1, blend: 0 },
    { image: target, x: 0, y: 0, width: 32, height: 32, alpha: 1, blend: 0 },
  ]), /Cannot sample the render target/);

  const mat = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0];
  fakeWgpu.sprites(target, [
    { image: surfA, x: 0, y: 0, width: 672, height: 480, alpha: 1, blend: 0, matrix: mat },
    { image: surfA, x: 32, y: 32, width: 32, height: 32, alpha: 1, blend: 0, matrix: mat },
    { image: surfB, x: 64, y: 64, width: 32, height: 32, alpha: 1, blend: 0, matrix: mat },
  ]);
  assert.equal(drawCalls.length, 1);
  assert.equal(drawCalls[0].inst, 3);
  assert.equal(fakeWgpu.recordFloats, 20, 'shared matrix uploaded once via lastMatrix dedup');
  assert.deepEqual(target.contentBounds, [0, 0, 672, 480], 'saturated bounds clamped cleanly');
});

class FakeElement extends EventTarget {
  constructor(doc, tag) {
    super();
    this.ownerDocument = doc;
    this.tagName = tag.toUpperCase();
    this.style = { display: '', visibility: '' };
    this.dataset = {};
    this.children = [];
    this.attributes = new Map();
    const classes = new Set();
    this.classList = {
      add: name => classes.add(name),
      remove: name => classes.delete(name),
      contains: name => classes.has(name),
      toggle: (name, force) => force ? classes.add(name) : classes.delete(name),
    };
    if (tag === 'canvas') {
      this.width = 256;
      this.height = 256;
    }
  }
  append(...nodes) {
    for (const node of nodes) {
      node.remove();
      node.parentElement = this;
      this.children.push(node);
    }
  }
  before(node) { this.parentElement?.append(node); }
  after(node) { this.parentElement?.append(node); }
  remove() {
    if (this.parentElement) this.parentElement.children = this.parentElement.children.filter(n => n !== this);
    this.parentElement = null;
  }
  get parentNode() { return this.parentElement ?? null; }
  contains(node) { return node === this || this.children.some(c => c.contains(node)); }
  replaceChildren(...nodes) { this.children = []; this.append(...nodes); }
  setAttribute(name, value) { this.attributes.set(name, value); }
  getAttribute(name) { return this.attributes.has(name) ? this.attributes.get(name) : null; }
  hasAttribute(name) { return this.attributes.has(name); }
  removeAttribute(name) { this.attributes.delete(name); }
  closest() { return null; }
  querySelector() { return null; }
  querySelectorAll() { return []; }
  focus() { this.ownerDocument.activeElement = this; }
  getContext() {
    return {
      canvas: this, globalAlpha: 1, globalCompositeOperation: 'source-over', imageSmoothingEnabled: false,
      fillStyle: '#000', clearRect() {}, fillRect() {}, drawImage() {}, save() {}, restore() {},
      scale() {}, resetTransform() {}, setTransform() {}, translate() {}, transform() {},
      beginPath() {}, rect() {}, moveTo() {}, lineTo() {}, closePath() {}, clip() {},
      createImageData: (w, h) => ({ data: new Uint8ClampedArray(w * h * 4), width: w, height: h }),
      getImageData: (_x, _y, w, h) => ({ data: new Uint8ClampedArray(w * h * 4), width: w, height: h }),
      putImageData() {},
    };
  }
  get offsetLeft() { return parseFloat(this.style.left) || 0; }
  get offsetTop() { return parseFloat(this.style.top) || 0; }
  get offsetWidth() { return parseFloat(this.style.width) || 256; }
  get offsetHeight() { return parseFloat(this.style.height) || 256; }
  getBoundingClientRect() {
    return { left: 0, top: 0, width: this.width || 256, height: this.height || 256, right: this.width || 256, bottom: this.height || 256 };
  }
}

function setupGameDom(t) {
  const win = new EventTarget();
  const doc = new EventTarget();
  const elements = new Map();
  class Input extends FakeElement {}
  class Button extends FakeElement {}
  class FakeImage {
    constructor(w = 64, h = 64) { this.naturalWidth = w; this.naturalHeight = h; }
  }
  const get = id => {
    if (!elements.has(id)) {
      const e = new FakeElement(doc, id === 'view' ? 'canvas' : 'div');
      e.id = id;
      elements.set(id, e);
    }
    return elements.get(id);
  };
  Object.assign(doc, {
    defaultView: win, body: get('body'), head: get('head'), documentElement: get('html'),
    getElementById: get, hasFocus: () => true,
    createElement: tag => tag === 'input' ? new Input(doc, tag) : tag === 'button' ? new Button(doc, tag) : new FakeElement(doc, tag),
    querySelector: () => null, querySelectorAll: () => [],
  });
  const data = new Map([['dmrun-settings.display', '{"renderer":"webgl","scaling":"fit","cameraSmoothing":true}']]);
  const storage = { getItem: k => data.get(k) ?? null, setItem: (k, v) => data.set(k, v), removeItem: k => data.delete(k) };
  const sockets = [];
  class Socket {
    static OPEN = 1;
    readyState = 1;
    sent = [];
    constructor(url) { this.url = url; sockets.push(this); }
    send(text) { this.sent.push(JSON.parse(text)); }
    receive(m) { this.onmessage({ data: JSON.stringify(m) }); }
    close() { this.readyState = 3; }
  }
  class Observer { observe() {} }
  const activeTimers = new Set();
  const realSetTimeout = globalThis.setTimeout;
  const realClearTimeout = globalThis.clearTimeout;
  const trackedSetTimeout = (fn, ms, ...args) => {
    const id = realSetTimeout(() => { activeTimers.delete(id); fn(...args); }, ms);
    id.unref?.();
    activeTimers.add(id);
    return id;
  };
  const trackedClearTimeout = id => { activeTimers.delete(id); realClearTimeout(id); };
  const globals = {
    window: win, document: doc, Element: FakeElement, HTMLElement: FakeElement,
    HTMLInputElement: Input, HTMLButtonElement: Button, HTMLImageElement: FakeImage, WebSocket: Socket,
    localStorage: storage, sessionStorage: storage, innerWidth: 800, innerHeight: 600,
    location: new URL('http://localhost/?autologin=PerfTester'), ResizeObserver: Observer, MutationObserver: Observer,
    requestAnimationFrame: () => 1, setInterval: () => 1, clearInterval: () => {},
    setTimeout: trackedSetTimeout, clearTimeout: trackedClearTimeout,
    fetch: async url => {
      if (url === '/auth/config') return Response.json({ mode: 'legacy' });
      if (url === '/skin') return Response.json({ windows: {} });
      return Response.json({ boot: 1 });
    },
  };
  win.setInterval = globals.setInterval;
  win.setTimeout = globals.setTimeout;
  win.clearTimeout = globals.clearTimeout;
  t.after(() => { for (const id of activeTimers) realClearTimeout(id); activeTimers.clear(); });
  for (const [key, value] of Object.entries(globals)) {
    const original = Object.getOwnPropertyDescriptor(globalThis, key);
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value });
    t.after(() => original ? Object.defineProperty(globalThis, key, original) : delete globalThis[key]);
  }
  get('stage').append(get('view-wrap'));
  get('game').append(get('stage'), get('side'));
  get('side').append(get('side-head'), get('side-tabs'), get('side-panes'));
  get('side-head').append(get('side-toggle'));
  get('side-panes').append(get('stat-pane'), get('chat-pane'));
  get('stat-pane').append(get('verbs'));
  get('chat-pane').append(get('out'));
  get('view-wrap').append(get('view'), get('maptext'));
  Object.assign(get('stage'), { clientWidth: 256, clientHeight: 256 });
  Object.assign(get('view'), { width: 96, height: 96 });
  return { win, doc, get, sockets, FakeImage };
}

function makeMockGpu(doc) {
  const spriteCalls = [];
  let nextId = 1;
  return {
    kind: 'webgpu',
    hardware: true,
    deviceLost: false,
    gpuInfo: { backend: 'webgpu', renderer: 'Mock RTX', tier: 'discrete' },
    canvas: new FakeElement(doc, 'canvas'),
    spriteCalls,
    create(width, height) { return { id: nextId++, width, height, premultiplied: false }; },
    uploadImage(surface) { surface.premultiplied = false; },
    uploadImageRegion(surface) { surface.premultiplied = false; },
    upload(surface) { surface.premultiplied = false; },
    clear(surface) { surface.premultiplied = false; },
    sprites(target, sprites) {
      target.premultiplied = true;
      spriteCalls.push({
        target,
        sprites: sprites.map(s => ({
          image: s.image, uv: s.uv ? [...s.uv] : undefined,
          x: s.x, y: s.y, width: s.width, height: s.height,
          alpha: s.alpha, blend: s.blend, matrix: s.matrix ? [...s.matrix] : undefined,
        })),
      });
    },
    blend(target) { target.premultiplied = false; },
    blendOpaque() {},
    unpremultiply(target) { target.premultiplied = false; },
    premultiply(target) { target.premultiplied = true; },
    color(target) { target.premultiplied = false; },
    blur(target) { target.premultiplied = false; },
    shadow(target) { target.premultiplied = false; },
    bloom(target) { target.premultiplied = false; },
    outline(target) { target.premultiplied = false; },
    mask(target) { target.premultiplied = false; },
    displace(target) { target.premultiplied = false; },
    effect(target) { target.premultiplied = false; },
    post(target) { target.premultiplied = false; },
    present() {},
    destroy() {},
    dispose() {},
  };
}

test('lazy mouseOps on SIDE_MAP avoids duplicate orderOps when unused and matches eager hit order', async t => {
  const { win, doc, sockets, FakeImage } = setupGameDom(t);
  await import('../dist/main.js');
  await new Promise(r => setTimeout(r, 20));
  const game = win.dmrun;
  const ws = sockets[0];
  ws.receive({ t: 'skin', skin: { windows: {} } });

  const sheetPath = 'icons/perf-sidemap.dmi';
  const sheetImg = new FakeImage(128, 32);
  icons.set(sheetPath, {
    img: sheetImg,
    meta: {
      w: 32, h: 32, cols: 4,
      states: {
        floor: { o: 0, d: 1, f: 1, delays: [1] },
        mob: { o: 1, d: 1, f: 1, delays: [1] },
        blink: { o: 1, d: 1, f: 3, delays: [1, 1, 1] },
      },
    },
  });
  t.after(() => { icons.delete(sheetPath); rawPixels.delete(sheetImg); });

  const sideView = (cx) => ({
    t: 'view', cx, cy: 5, rx: 2, ry: 2, tl: 0.5, pipeline: true, mf: SIDE_MAP,
    mobId: 20, eyeId: 20,
    atoms: [
      [1, cx, 5, 0, 'floor', { i: sheetPath, s: 'floor', p: 0, l: 2, m: 0 }],
      // Invisible mouse_opacity=2 carrier with overlay so hitBoxes is non-empty on SIDE_MAP.
      [20, cx, 5, 2, 'north-mob', { p: 0, l: 4, m: 2, y: 12, o: [{ i: sheetPath, s: 'mob' }] }],
      [21, cx, 4, 1, 'south-counter', { p: 0, l: 3.5, m: 2, y: 4, o: [{ i: sheetPath, s: 'mob' }] }],
      // KEEP_TOGETHER group to exercise orderGroupedDrawOps + resolveSideMapOverlaps.
      [22, cx, 5, 2, 'grouped', { p: 0, l: 4, f: 32, m: 2, a: 200, o: [{ i: sheetPath, s: 'mob' }] }],
    ],
    screen: [
      [900, 'CENTER', 'world master', { p: 0, f: 128, rt: '*Game rendering plate' }],
      [901, '1,1', 'screen relay', { p: 1, rs: '*Game rendering plate' }],
    ],
  });

  const orderSpy = t.mock.method(game, 'orderOps');
  ws.receive(sideView(5));
  game.ensureLayout(1000);
  assert.equal(orderSpy.mock.callCount(), 1, 'SIDE_MAP layout calls orderOps only once when mouseOps is unread');

  // Receiving another view while painted captures priorPick lazily without materializing mouseOps.
  game.painted = true;
  ws.receive(sideView(6));
  game.ensureLayout(1050);
  assert.equal(orderSpy.mock.callCount(), 2, 'second SIDE_MAP layout + lazy priorPick still calls orderOps only once per layout');

  // Now eagerly compute expected order from pending inputs for exact parity check.
  const pending = game.pendingMouseOps;
  assert.ok(pending, 'pendingMouseOps should still be deferred on SIDE_MAP');
  const expected = game.orderOps([...pending.ops, ...pending.hitBoxes], pending.previous, pending.previousOrder);
  const callsBeforeRead = orderSpy.mock.callCount();

  // First getMouseOps() materializes once and caches; second call reuses cached array.
  const materialized = game.getMouseOps();
  assert.equal(orderSpy.mock.callCount(), callsBeforeRead + 1);
  assert.equal(game.getMouseOps(), materialized, 'subsequent getMouseOps() reuses cached array');
  assert.equal(orderSpy.mock.callCount(), callsBeforeRead + 1);
  assert.equal(materialized.length, expected.length);
  for (let i = 0; i < expected.length; i++) {
    assert.equal(materialized[i], expected[i], `lazy SIDE_MAP mouseOps[${i}] must match eager build identically`);
  }

  // Verify priorPick lazy resolution works before next draw() when hit() runs.
  assert.ok(game.priorPick && !game.priorPick.ops && typeof game.priorPick.resolveOps === 'function');
  game.hit({ clientX: 80, clientY: 80 });
  assert.ok(Array.isArray(game.priorPick.ops) && game.priorPick.ops.length > 0, 'hit() lazily resolves priorPick.ops');

  // --- Per-plane incremental GPUSprite[] cache + renderNodes frameIndices reuse ---
  const gpu = makeMockGpu(doc);
  game.attachGpu(gpu);
  game.priorPick = undefined;
  game.planeSpriteCacheBuilds = 0;
  game.planeSpriteCacheHits = 0;

  const bobAnim = [{ s: 0, l: -1, st: [
    { t: 1, e: 0, v: [['y', 0, 6], ['a', 255, 180], ['c', '#ffffff', '#ff8040']] },
    { t: 1, e: 0, v: [['y', 6, 0], ['a', 180, 255], ['c', '#ff8040', '#ffffff']] },
  ] }];
  const makeWorldView = (cx, mobTx) => ({
    t: 'view', cx, cy: 5, rx: 2, ry: 2, tl: 0.5, pipeline: true, mf: SIDE_MAP,
    mobId: 20, eyeId: 20, wt: 0,
    atoms: [
      [1, cx - 1, 5, 0, 'floorA', { i: sheetPath, s: 'floor', p: 0, l: 2, m: 0 }],
      [2, cx, 5, 0, 'floorB', { i: sheetPath, s: 'floor', p: 0, l: 2, m: 0, c: '#aabbcc' }],
      [3, cx + 1, 5, 0, 'floorC', { i: sheetPath, s: 'floor', p: 0, l: 2, m: 0 }],
      // Animated multi-frame DMI sprite (blink: 3 frames, 100ms each)
      [10, cx, 6, 1, 'console', { i: sheetPath, s: 'blink', p: 0, l: 3, m: 0 }],
      // Gliding mob
      [20, mobTx, 5, 2, 'mob', { i: sheetPath, s: 'mob', p: 0, l: 4, m: 1 }, 8],
      // In-place animate() bobbing + alpha sprite
      [30, cx + 1, 6, 1, 'bobber', { i: sheetPath, s: 'mob', p: 0, l: 4, m: 0, an: bobAnim }],
      // KEEP_TOGETHER filtered group on the SAME plane to verify segmented caching never mutates static batch!
      [40, cx - 1, 6, 1, 'filtered-group', { i: sheetPath, s: 'mob', p: 0, l: 4, f: 32, m: 0, filters: [{ type: 'blur', size: 1 }] }],
    ],
    screen: [
      [900, 'CENTER', 'world master', { p: 0, f: 128, rt: '*Game rendering plate: AUTOGENERATED RENDER TGT' }],
      [901, 'CENTER', 'hud master', { p: 2, f: 128, rt: '*Non-Game rendering plate: AUTOGENERATED RENDER TGT' }],
      [902, '1,1', 'screen relay', { p: 1, rs: '*Game rendering plate: AUTOGENERATED RENDER TGT' }],
      [903, '1,1', 'hud relay', { p: 1, rs: '*Non-Game rendering plate: AUTOGENERATED RENDER TGT' }],
    ],
  });

  const t0 = Math.ceil(performance.now()) + 10;
  ws.receive({ t: 'clock', wt: 0 });
  ws.receive(makeWorldView(5, 5));
  game.draw(t0);
  assert.equal(game.planeSpriteCacheBuilds, 1, 'first frame builds plane 0 sprite cache once');
  assert.equal(game.planeSpriteCacheHits, 0);

  // Start a glide on atom 20 (same scene — test mid-glide + animated console frame advance + bobbing anim).
  ws.receive(makeWorldView(6, 6));
  const mobGlide = game.glides.get(20);
  assert.ok(mobGlide, 'mob 20 should have an active step glide');
  // Pin glide duration/start to deterministic test timestamps.
  mobGlide.t0 = t0 + 10;
  mobGlide.ms = 400;
  game.clock = { wt: 0, at: t0 + 10 };
  game.draw(t0 + 30);
  const buildsAfterGlideStart = game.planeSpriteCacheBuilds;
  const plane0Cache = game.planeSpriteCache.get(0);
  assert.ok(plane0Cache, 'plane 0 should be cached in planeSpriteCache');
  assert.equal(plane0Cache.os, true, 'plane 0 should be overscanned during camera glide');

  const findPlane0Sprites = () => {
    const call = [...gpu.spriteCalls].reverse().find(c => c.target.width >= game.canvas.width + 128 && c.sprites.length >= 7);
    assert.ok(call, 'expected overscanned plane 0 sprite draw call');
    return call.sprites;
  };
  // Under SIDE_MAP, northern row (ty=6: console, bobber, filtered-group) sorts before southern row (ty=5: floors, mob).
  // That also exercises multi-segment caching: [static-batch(console, bobber), dynamic-range(filtered-group), static-batch(floors, mob)].
  assert.equal(plane0Cache.segments.length, 3, 'filtered group splits plane 0 into 3 segments (2 static batches + 1 dynamic range)');
  const seg0LenBefore = plane0Cache.segments[0].batch.sprites.length;
  const seg2LenBefore = plane0Cache.segments[2].batch.sprites.length;
  const frame1Sprites = findPlane0Sprites();
  const consoleFrame1Uv = frame1Sprites[0].uv;
  const bobFrame1Y = frame1Sprites[1].y;
  const bobFrame1Matrix = frame1Sprites[1].matrix;
  const floorAFrame1 = frame1Sprites[3];
  const mobFrame1X = frame1Sprites[6].x;

  // Advance time by 120ms (same scene!): console advances from frame 0 -> frame 1, mob glides, bobber moves, fades & tints.
  gpu.spriteCalls.length = 0;
  const stampBefore = game.opFrameStamp;
  game.draw(t0 + 150);
  assert.equal(game.planeSpriteCacheBuilds, buildsAfterGlideStart, 'animation+glide frame must NOT rebuild plane 0 cache');
  assert.equal(game.planeSpriteCacheHits, 1, 'animation+glide frame hits plane 0 incremental sprite cache');
  assert.equal(game.opFrameStamp, stampBefore + 1, 'drawGPUPipeline must not double-increment opFrameStamp after draw() scan');
  assert.equal(plane0Cache.segments[0].batch.sprites.length, seg0LenBefore, 'segment 0 batch.sprites must not grow across frames');
  assert.equal(plane0Cache.segments[2].batch.sprites.length, seg2LenBefore, 'segment 2 batch.sprites must not grow across frames');

  const frame2Sprites = findPlane0Sprites();
  assert.equal(frame2Sprites.length, frame1Sprites.length, 'sprite count stays identical on cache hit');
  assert.notDeepEqual(frame2Sprites[0].uv, consoleFrame1Uv, 'animated DMI sprite UV patched in place');
  assert.notEqual(frame2Sprites[1].y, bobFrame1Y, 'boundAnim bobbing sprite Y patched in place');
  assert.ok(frame2Sprites[1].alpha < 1, 'boundAnim alpha patched in place');
  assert.notDeepEqual(frame2Sprites[1].matrix, bobFrame1Matrix, 'boundAnim color matrix patched in place');
  assert.deepEqual(frame2Sprites[3], floorAFrame1, 'static floor sprite remains completely unchanged');
  assert.notEqual(frame2Sprites[6].x, mobFrame1X, 'gliding mob X patched in place');

  // Asset invalidation cleanly invalidates plane sprite cache and forces rebuild.
  invalidateSpriteFrame(sheetPath);
  game.draw(t0 + 160);
  assert.equal(game.planeSpriteCacheBuilds, buildsAfterGlideStart + 1, 'asset revision bump invalidates plane sprite cache');

  // rawPixels update cleanly invalidates plane sprite cache.
  rawPixels.set(sheetImg, { width: 128, height: 32, data: new Uint8Array(128 * 32 * 4).fill(255) });
  game.draw(t0 + 170);
  assert.equal(game.planeSpriteCacheBuilds, buildsAfterGlideStart + 2, 'rawPixels mutation invalidates plane sprite cache');

  // BoundAnim op acquiring a filter triggers cache bailout and clean plane cache rebuild.
  const bobOp = game.ops.find(op => op.id === 30);
  assert.ok(bobOp);
  bobOp.filters = [{ type: 'blur', size: 2 }];
  game.animationRevisions.set(0, (game.animationRevisions.get(0) ?? 0) + 1);
  game.drawGPUPipeline(t0 + 175);
  assert.equal(game.planeSpriteCacheBuilds, buildsAfterGlideStart + 3, 'boundAnim op acquiring filter triggers clean plane cache rebuild');

  // New view / layout cleanly invalidates plane sprite cache.
  ws.receive(makeWorldView(7, 7));
  game.draw(t0 + 190);
  assert.equal(game.planeSpriteCacheBuilds, buildsAfterGlideStart + 4, 'new view/layout invalidates plane sprite cache');

  // Evicting texture tokens cleanly invalidates plane sprite cache without stale textures.
  game.gpuTextures.dispose();
  game.draw(t0 + 200);
  assert.equal(game.planeSpriteCacheBuilds, buildsAfterGlideStart + 5, 'evicted texture tokens invalidate plane sprite cache');
});
