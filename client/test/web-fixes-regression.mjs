import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { icons } from '../dist/sprites.js';
import { SEE_MOBS, SEE_OBJS, SEE_TURFS } from '../dist/sight-shade.js';
import { COMPOSITE_WGSL } from '../dist/wgpu-shaders.js';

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
      this.width = 96;
      this.height = 96;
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
  getContext(kind) {
    assert.equal(kind, '2d');
    return {
      canvas: this,
      globalAlpha: 1,
      globalCompositeOperation: 'source-over',
      imageSmoothingEnabled: false,
      fillStyle: '#000',
      clearRect() {},
      fillRect() {},
      drawImage() {},
      save() {},
      restore() {},
      scale() {},
      resetTransform() {},
      setTransform() {},
      translate() {},
      transform() {},
      beginPath() {},
      rect() {},
      moveTo() {},
      lineTo() {},
      closePath() {},
      clip() {},
      createImageData: (w, h) => ({ data: new Uint8ClampedArray(w * h * 4), width: w, height: h }),
      getImageData: (_x, _y, w, h) => ({ data: new Uint8ClampedArray(w * h * 4), width: w, height: h }),
      putImageData() {},
    };
  }
  get offsetLeft() { return parseFloat(this.style.left) || 0; }
  get offsetTop() { return parseFloat(this.style.top) || 0; }
  get offsetWidth() { return parseFloat(this.style.width) || 300; }
  get offsetHeight() { return parseFloat(this.style.height) || 150; }
  getBoundingClientRect() {
    return { left: this.offsetLeft, top: this.offsetTop, width: this.offsetWidth, height: this.offsetHeight,
      right: this.offsetLeft + this.offsetWidth, bottom: this.offsetTop + this.offsetHeight };
  }
}

function setupDom(t) {
  const win = new EventTarget();
  const doc = new EventTarget();
  const elements = new Map();
  class Input extends FakeElement {}
  class Button extends FakeElement {}
  class FakeImage {}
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
    querySelector: () => null,
    querySelectorAll: () => [],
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
  // Keep track of timers created by Game so the test exits immediately instead of hanging the event loop.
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
    location: new URL('http://localhost/?autologin=Tester'), ResizeObserver: Observer, MutationObserver: Observer,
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
  return { win, doc, get, sockets };
}

function makeMockGpu(kind, doc, opts = {}) {
  const spriteCalls = [];
  const uploads = [];
  const fogCalls = [];
  const destroyed = [];
  let nextId = 1;
  const backend = {
    kind,
    hardware: true,
    deviceLost: false,
    canvas: new FakeElement(doc, 'canvas'),
    spriteCalls,
    uploads,
    fogCalls,
    destroyed,
    create(width, height) {
      return { id: nextId++, kind, width, height };
    },
    uploadImage(image) {
      return { id: nextId++, kind, width: image?.width || 32, height: image?.height || 32 };
    },
    upload(surface, pixels) {
      uploads.push({ surface, pixels: new Uint8Array(pixels) });
    },
    clear() {},
    sprites(target, sprites) {
      // Snapshot x/y at submission time so any in-place cross-plane mutation is caught!
      spriteCalls.push({
        target,
        sprites: sprites.map(s => ({ image: s.image, x: s.x, y: s.y, width: s.width, height: s.height })),
      });
    },
    blend() {},
    unpremultiply() {},
    color() {},
    fogOfWar(target, source, fog) {
      fogCalls.push({ target, source, fog });
    },
    present() {
      if (opts.failPresent) throw new Error('Simulated trial failure');
    },
    destroy(surface) {
      destroyed.push(surface);
    },
    dispose() {},
  };
  return backend;
}

test('web client fixes #194 drone flicker, smoke FoW protocol/shaders/fallback, and 60-144Hz zero-layout particles', async t => {
  const { win, doc, get, sockets } = setupDom(t);
  await import('../dist/main.js');
  await new Promise(r => setTimeout(r, 20));
  const game = win.dmrun;
  assert.ok(game, 'Game instance initialized');
  const ws = sockets[0];
  assert.ok(ws, 'WebSocket opened');

  // Fix 2: WS query URL negotiates sight_turf=1 alongside sight=shade.
  const wsUrl = new URL(ws.url);
  assert.equal(wsUrl.searchParams.get('sight'), 'shade');
  assert.equal(wsUrl.searchParams.get('sight_turf'), '1');

  const spritePath = 'fix-regression-sprite.dmi';
  const mobImg = { tag: 'mob', width: 32, height: 32 };
  const objImg = { tag: 'obj', width: 32, height: 32 };
  const objPath = 'fix-regression-obj.dmi';
  icons.set(spritePath, { img: mobImg, meta: { w: 32, h: 32, cols: 1, states: { '': { o: 0, d: 1, f: 1 } } } });
  icons.set(objPath, { img: objImg, meta: { w: 32, h: 32, cols: 1, states: { '': { o: 0, d: 1, f: 1 } } } });
  t.after(() => {
    icons.delete(spritePath);
    icons.delete(objPath);
    game.disposeGpu();
    clearTimeout(game.webgpuGrace);
    game.webgpuGrace = undefined;
    ws.close();
  });

  const gamePlate = '*Game rendering plate #0: AUTOGENERATED RENDER TGT #0';
  const nonGamePlate = '*Non-Game rendering plate #0: AUTOGENERATED RENDER TGT #0';
  const entityTarget = '*Entity plane';
  const baseScreen = [
    [100, 'CENTER,CENTER', 'entity_master', { p: 0, rt: entityTarget, f: 128 }],
    [101, 'CENTER,CENTER', 'game_plate', { p: 50, rt: gamePlate, f: 128 }],
    [102, 'CENTER,CENTER', 'entity_relay', { p: 50, rs: entityTarget }],
    [105, 'CENTER,CENTER', 'non_game_plate', { p: 51, rt: nonGamePlate, f: 128 }],
    [103, 'CENTER,CENTER', 'master', { p: 57, f: 128 }],
    [104, 'CENTER,CENTER', 'game_relay', { p: 57, rs: gamePlate }],
    [106, 'CENTER,CENTER', 'non_game_relay', { p: 57, rs: nonGamePlate }],
  ];

  await t.test('Fix 1 (#194): stableWorldSprites never mutates across overscanned entity plane and xrayRootOps', st => {
    st.mock.property(game, 'departingAtoms', []);
    st.mock.property(game, 'glides', new Map());
    st.mock.property(game, 'cameraOffset', [0, 0]);
    st.mock.property(game, 'gpuMode', 'webgl');
    game.disposeGpu();
    const gl = makeMockGpu('webgl', doc);
    game.attachGpu(gl);
    const mobSurface = { tag: 'mob-tex', width: 32, height: 32 };
    st.mock.method(game.gpuTextures, 'frame', () => ({ image: mobSurface, uv: [0, 0, 1, 1] }));
    st.mock.method(game.gpuTextures, 'pin', () => true);

    // Cell (0,0) = (cx-1, cy-1) is sight-shaded ('100'); mob (rank=2) sits at (9, 9) under SEE_MOBS.
    const view = {
      t: 'view', cx: 10, cy: 10, cz: 1, rx: 1, ry: 1, mobId: 1, eyeId: 1, pipeline: true,
      sightFlags: SEE_MOBS, sightShade: '100', sightOpaque: '000',
      atoms: [
        [10, 10, 10, 0, 'floor', { i: objPath, p: 0 }],
        [20, 9, 9, 2, 'target_mob', { i: spritePath, p: 0 }],
      ],
      screen: baseScreen,
    };
    game.view = view;
    game.layout(view);

    // Frame 1 populates stableWorldSprites; Frame 2 reuses it. Both frames must keep overscan vs screen x/y intact!
    for (let frame = 0; frame < 2; frame++) {
      gl.spriteCalls.length = 0;
      game.animationRevisions.set(0, frame + 1);
      game.animationRevisions.set(57, frame + 1);
      assert.equal(game.drawGPUPipeline(100 + frame * 16), true);

      const overscanDraws = gl.spriteCalls.filter(c => c.target.width === 96 + 128);
      const screenDraws = gl.spriteCalls.filter(c => c.target.width === 96);
      const overscanMobDraws = overscanDraws.flatMap(c => c.sprites).filter(s => s.image === mobSurface);
      const screenMobDraws = screenDraws.flatMap(c => c.sprites).filter(s => s.image === mobSurface);
      // Overscanned entity plane (2-tile overscan = 64 px) draws mob at (0 + 64, 0 + 64) = (64, 64).
      const mobOnOverscan = overscanMobDraws.find(s => s.x === 64 && s.y === 64);
      // Non-overscanned master xrayRootOps draws mob at screen (0, 0) WITHOUT corrupting overscan's (64, 64)!
      const mobOnMaster = screenMobDraws.find(s => s.x === 0 && s.y === 0);
      assert.ok(mobOnOverscan, `frame ${frame}: overscanned entity plane sprite must remain at (64, 64)`);
      assert.ok(mobOnMaster, `frame ${frame}: xrayRootOps sprite must render at screen (0, 0)`);
      // Verify overscanned entity plane was NEVER corrupted to (0, 0)!
      assert.equal(overscanMobDraws.some(s => s.x === 0 && s.y === 0), false,
        `frame ${frame}: overscanned entity plane sprite was mutated in-place by xrayRootOps!`);
    }
  });

  await t.test('Fix 1 (#194): fogMode=1 (drone SEE_TURFS|SEE_OBJS) skips redundant fullbright SEE_OBJS xrayRootOps', st => {
    st.mock.property(game, 'departingAtoms', []);
    st.mock.property(game, 'glides', new Map());
    st.mock.property(game, 'cameraOffset', [0, 0]);
    st.mock.property(game, 'gpuMode', 'webgl');
    game.disposeGpu();
    const gl = makeMockGpu('webgl', doc);
    game.attachGpu(gl);
    const texFor = new Map([[objImg, { tag: 'obj-tex', width: 32, height: 32 }], [mobImg, { tag: 'mob-tex', width: 32, height: 32 }]]);
    st.mock.method(game.gpuTextures, 'frame', img => ({ image: texFor.get(img) ?? { width: 32, height: 32 }, uv: [0, 0, 1, 1] }));
    st.mock.method(game.gpuTextures, 'pin', () => true);

    const atoms = [
      [10, 10, 10, 0, 'floor', { i: objPath, p: 0 }],
      [21, 9, 9, 1, 'occluded_obj', { i: objPath, p: 0 }],
      [22, 9, 9, 2, 'occluded_mob', { i: spritePath, p: 0 }],
    ];

    // 1) Drone (SEE_TURFS | SEE_OBJS): fogMode === 1, ZERO fullbright xray draws on master plane!
    const droneView = {
      t: 'view', cx: 10, cy: 10, cz: 1, rx: 1, ry: 1, mobId: 1, eyeId: 1, pipeline: true,
      sightFlags: SEE_TURFS | SEE_OBJS, sightShade: '100', sightOpaque: '200', sightTurfOpaque: '200',
      atoms, screen: baseScreen,
    };
    game.view = droneView;
    game.layout(droneView);
    gl.spriteCalls.length = 0;
    gl.fogCalls.length = 0;
    assert.equal(game.drawGPUPipeline(200), true);
    assert.equal(gl.fogCalls.length, 1);
    assert.equal(gl.fogCalls[0].fog.mode, 1);
    const masterXrayDrone = gl.spriteCalls
      .filter(c => c.target.width === 96)
      .flatMap(c => c.sprites)
      .filter(s => s.image.tag === 'obj-tex' || s.image.tag === 'mob-tex');
    assert.equal(masterXrayDrone.length, 0, 'drone SEE_TURFS|SEE_OBJS must not draw redundant fullbright SEE_OBJS over fogMode=1');

    // 2) Thermals + Mesons (SEE_TURFS | SEE_MOBS): fogMode === 1, ONLY mob pops through, NOT obj!
    const thermalMesonView = { ...droneView, sightFlags: SEE_TURFS | SEE_MOBS };
    game.view = thermalMesonView;
    game.layout(thermalMesonView);
    gl.spriteCalls.length = 0;
    assert.equal(game.drawGPUPipeline(216), true);
    const masterXrayThermal = gl.spriteCalls
      .filter(c => c.target.width === 96)
      .flatMap(c => c.sprites)
      .filter(s => s.image.tag === 'obj-tex' || s.image.tag === 'mob-tex');
    assert.deepEqual(masterXrayThermal.map(s => s.image.tag), ['mob-tex'],
      'SEE_TURFS|SEE_MOBS must pop through only SEE_MOBS thermals');

    // 3) Material scanner without SEE_TURFS (SEE_OBJS only): fogMode === 0, obj DOES pop through over black!
    const objScannerView = { ...droneView, sightFlags: SEE_OBJS };
    game.view = objScannerView;
    game.layout(objScannerView);
    gl.spriteCalls.length = 0;
    assert.equal(game.drawGPUPipeline(232), true);
    const masterXrayObj = gl.spriteCalls
      .filter(c => c.target.width === 96)
      .flatMap(c => c.sprites)
      .filter(s => s.image.tag === 'obj-tex' || s.image.tag === 'mob-tex');
    assert.deepEqual(masterXrayObj.map(s => s.image.tag), ['obj-tex'],
      'SEE_OBJS without SEE_TURFS (fogMode=0) must keep SEE_OBJS xray pop-through');
  });

  await t.test('Fix 1 (#194): promoteWebGPU stashes, clears, destroys on success, and restores fogGridSurface on failure', st => {
    st.mock.property(game, 'departingAtoms', []);
    st.mock.property(game, 'glides', new Map());
    st.mock.property(game, 'cameraOffset', [0, 0]);
    st.mock.property(game, 'gpuMode', 'auto');
    game.disposeGpu();
    const gl = makeMockGpu('webgl', doc);
    game.attachGpu(gl);
    st.mock.method(game.gpuTextures, 'frame', () => ({ image: { width: 32, height: 32 }, uv: [0, 0, 1, 1] }));

    const view = {
      t: 'view', cx: 10, cy: 10, cz: 1, rx: 1, ry: 1, mobId: 1, eyeId: 1, pipeline: true,
      sightFlags: 0, sightShade: '100', sightOpaque: '200', sightTurfOpaque: '000',
      atoms: [[10, 10, 10, 0, 'floor', { i: objPath, p: 0 }]],
      screen: baseScreen,
    };
    game.view = view;
    game.layout(view);
    assert.equal(game.drawGPUPipeline(300), true);
    const glFogSurf = game.fogGridSurface;
    const glFogKey = game.fogGridKey;
    assert.equal(glFogSurf?.kind, 'webgl');
    assert.ok(glFogKey.length > 0);

    // Failed trial promotion must destroy the temporary WebGPU fog surface and restore the WebGL2 one.
    const failingWgpu = makeMockGpu('webgpu', doc, { failPresent: true });
    game.pendingWebGPU = failingWgpu;
    assert.equal(game.drawGPUPipeline(316), true);
    assert.ok(game.gpu === gl, 'failed promotion must keep WebGL2 backend');
    assert.ok(game.fogGridSurface === glFogSurf, 'failed promotion must restore WebGL2 fogGridSurface');
    assert.equal(game.fogGridKey, glFogKey);
    assert.equal(gl.destroyed.includes(glFogSurf), false);

    // Successful promotion must allocate a fresh WebGPU fogGridSurface and destroy the old WebGL2 surface.
    const goodWgpu = makeMockGpu('webgpu', doc);
    game.pendingWebGPU = goodWgpu;
    assert.equal(game.drawGPUPipeline(332), true);
    assert.ok(game.gpu === goodWgpu, 'successful promotion must switch to WebGPU backend');
    assert.equal(game.fogGridSurface?.kind, 'webgpu');
    assert.ok(game.fogGridSurface !== glFogSurf, 'successful promotion must allocate fresh fogGridSurface');
    assert.equal(gl.destroyed.includes(glFogSurf), true);
    assert.ok(goodWgpu.uploads.some(u => u.surface === game.fogGridSurface));
  });

  await t.test('Fix 2 (Smoke FoW): view_delta forwards sightTurfOpaque, GPU uploads R/G/B channels, Canvas keeps sightShadePlane, shaders match', st => {
    st.mock.property(game, 'departingAtoms', []);
    st.mock.property(game, 'glides', new Map());
    st.mock.property(game, 'cameraOffset', [0, 0]);
    st.mock.property(game, 'gpuMode', 'webgl');
    game.disposeGpu();
    const gl = makeMockGpu('webgl', doc);
    game.attachGpu(gl);
    st.mock.method(game.gpuTextures, 'frame', () => ({ image: { width: 32, height: 32 }, uv: [0, 0, 1, 1] }));

    const baseView = {
      t: 'view', cx: 10, cy: 10, cz: 1, rx: 1, ry: 1, mobId: 1, eyeId: 1, pipeline: true,
      sightFlags: 0, sightShade: '100', sightOpaque: '200', sightTurfOpaque: '200',
      atoms: [[10, 10, 10, 0, 'floor', { i: objPath, p: 0 }]],
      screen: baseScreen,
    };
    ws.receive(baseView);
    assert.equal(game.drawGPUPipeline(400), true);
    assert.equal(gl.uploads.length, 1);
    // Cell 1 is a solid wall: R=255, G=255, B=0, A=255
    assert.deepEqual([...gl.uploads[0].pixels.slice(4, 8)], [255, 255, 0, 255]);

    // Delta adds a smoke tile at cell 0 (sightOpaque bit 0 = 1, sightTurfOpaque bit 0 = 0).
    ws.receive({
      t: 'view_delta', cx: 10, cy: 10, cz: 1, rx: 1, ry: 1, mobId: 1, eyeId: 1, pipeline: true,
      sightFlags: 0, sightShade: '100', sightOpaque: '300', sightTurfOpaque: '200',
      atoms: [], atom_order: [10], screen: [], screen_order: [100, 101, 102, 105, 103, 104, 106],
    });
    assert.equal(game.view.sightTurfOpaque, '200');
    assert.equal(game.drawGPUPipeline(416), true);
    assert.equal(gl.uploads.length, 2, 'changing sightOpaque/sightTurfOpaque must re-upload fogGridSurface');
    // Cell 0 is movable-only smoke: R=255, G=0, B=255, A=255; Cell 1 is solid wall: R=255, G=255, B=0, A=255
    assert.deepEqual([...gl.uploads[1].pixels.slice(0, 8)], [255, 0, 255, 255, 255, 255, 0, 255]);

    // Canvas fallback (?renderer=canvas) must NOT skip sightShadePlane when view.sightOpaque is set!
    game.gpuMode = 'canvas';
    const scene = game.sceneIndex();
    const { nodes } = game.renderNodes(scene, n => `plane:${scene.targets.get(n)}`, () => null);
    const canvasShade = game.sightShadePlane(scene.targets, scene.checks, nodes);
    assert.ok(canvasShade && canvasShade.cells.length > 0, 'Canvas fallback must still compute sightShadePlane cells');

    // Both WebGPU (WGSL) and WebGL2 (GLSL) FoW shaders distinguish G (turfOpaque) vs R (anyOpaque)
    // and use spec-safe 1.0 - smoothstep(0.0, 0.95, distBehind) (never undefined smoothstep(0.95, 0.0, ...)).
    const glSource = readFileSync(new URL('../src/gl-compositor.ts', import.meta.url), 'utf8');
    for (const [label, src] of [['WGSL', COMPOSITE_WGSL], ['GLSL', glSource]]) {
      assert.ok(src.includes('cell.g > 0.5'), `${label} FoW shader must test solid turfOpaque (cell.g)`);
      assert.ok(src.includes('1.0 - smoothstep(0.0, 0.95, distBehind)'),
        `${label} FoW shader must apply spec-safe soft penumbra behind movable blockers`);
      assert.equal(src.includes('smoothstep(0.95, 0.0'), false,
        `${label} FoW shader must never use undefined reversed smoothstep(0.95, 0.0, ...)`);
    }
  });

  await t.test('Fix 3: smooth 60-144Hz particles update in-place without layout rebuilds and raise GPU maxLive to 2000', st => {
    let now = 2000;
    st.mock.method(performance, 'now', () => now);
    st.mock.property(game, 'departingAtoms', []);
    st.mock.property(game, 'glides', new Map());
    st.mock.property(game, 'cameraOffset', [0, 0]);
    st.mock.property(game, 'webgpuStartup', undefined);
    st.mock.property(game, 'hoverPoint', undefined);
    st.mock.property(game, 'gpuMode', 'webgl');
    st.mock.property(game, 'gpuDisabled', false);
    get('view').dataset.renderer = 'webgl';

    const particlePath = 'ash-particle.dmi';
    icons.set(particlePath, { img: { tag: 'ash' }, meta: { w: 2, h: 2, cols: 1, states: { '': { o: 0, d: 1, f: 1 } } } });
    st.after(() => icons.delete(particlePath));

    const weatherSpec = { id: 7, icon: particlePath, spawning: 1, count: 5, lifespan: 3, velocity: [10, 0] };
    const staticOverlayCarrier = [201, 'CENTER,CENTER', 'static_weather_overlay', { f: 128, p: 21, o: [{ i: objPath, p: 21 }] }];
    const view = {
      t: 'view', cx: 5, cy: 5, cz: 1, rx: 1, ry: 1, mobId: 1, eyeId: 1, pipeline: true,
      atoms: [[10, 5, 5, 0, 'floor', { i: objPath, p: 0 }]],
      screen: [
        [200, 'CENTER,CENTER', 'ash_storm', { f: 128, p: 20, o: [{ p: 20, particles: weatherSpec }] }],
        staticOverlayCarrier,
      ],
    };
    st.mock.property(game, 'view', view);
    st.mock.method(game, 'drawGPUPipeline', () => true);

    game.layout(view, now);
    const firstStaticOp = game.ops.find(op => op.plane === 21);
    assert.ok(firstStaticOp, 'static plane master carrier overlay op emitted');
    game.layout(view, now);
    assert.equal(game.ops.find(op => op.plane === 21), firstStaticOp,
      'plane master weather carrier must reuse cached screenRows/staticRows identity across layouts');

    const emitter = game.emitters.get('200:7');
    assert.ok(emitter, 'weather emitter created');
    assert.equal(emitter.maxLive, 2000, 'GPU pipeline raises particle maxLive to 2000');

    // Index the scene once so we verify planeOps stays synchronized in-place!
    const scene = game.sceneIndex();
    const layoutSpy = st.mock.method(game, 'layout');

    // Tick 1 (+100ms): spawns particle #1 (0 -> 1) WITHOUT calling layout(v).
    now += 100;
    game.draw(now);
    assert.equal(layoutSpy.mock.callCount(), 0, 'spawn 0->1 must not rebuild layout');
    assert.equal(game.ops.filter(op => op.plane === 20).length, 1);
    assert.equal(scene.planeOps.get(20)?.length, 1);

    // Tick 2 (+100ms): particle #1 steps 0->10, particle #2 spawns (1 -> 2) WITHOUT calling layout(v).
    now += 100;
    game.draw(now);
    assert.equal(layoutSpy.mock.callCount(), 0, 'spawn 1->2 must not rebuild layout');
    assert.equal(game.ops.filter(op => op.plane === 20).length, 2);
    assert.equal(scene.planeOps.get(20)?.length, 2);
    const p1At200 = game.ops.filter(op => op.plane === 20)[0].px;

    // Smooth mid-tick frames (+20ms, +50ms, +80ms) advance particle #1 smoothly WITHOUT calling layout(v)!
    const midPositions = [];
    let prevRev = game.animationRevisions.get(20) ?? 0;
    for (const dt of [20, 30, 30]) {
      now += dt;
      game.draw(now);
      assert.equal(layoutSpy.mock.callCount(), 0, `mid-tick dt=${dt} must not rebuild layout`);
      const rev = game.animationRevisions.get(20) ?? 0;
      assert.ok(rev > prevRev, 'particle plane revision must advance on every mid-tick rAF');
      prevRev = rev;
      assert.equal(game.animationRevisions.get(0), undefined, 'static world plane must stay un-invalidated');
      midPositions.push(game.ops.filter(op => op.plane === 20)[0].px);
    }
    assert.deepEqual(midPositions, [p1At200 + 2, p1At200 + 5, p1At200 + 8],
      'mid-tick frames must linearly interpolate particle position at 60-144Hz');

    // Stop spawning and run through all expiries (2 -> 3 -> 2 -> 1 -> 0) WITHOUT a single layout(v) call!
    weatherSpec.spawning = 0;
    for (let step = 0; step < 25; step++) {
      now += 20;
      game.draw(now);
    }
    assert.equal(layoutSpy.mock.callCount(), 0, 'particle expiries down to 0 must never rebuild layout');
    assert.equal(game.ops.filter(op => op.plane === 20).length, 0);
    assert.equal(scene.planeOps.get(20)?.length, 0);

    // Canvas fallback drops maxLive back to 1000.
    game.gpuMode = 'canvas';
    now += 100;
    game.draw(now);
    assert.equal(emitter.maxLive, 1000, 'Canvas fallback keeps particle maxLive at 1000');
  });

  await t.test('Web parity: reducePlaneFilters skips cosmetic plane filters while keeping alpha masks, and sightShade toggles FoW live', st => {
    st.mock.property(game, 'departingAtoms', []);
    st.mock.property(game, 'glides', new Map());
    st.mock.property(game, 'cameraOffset', [0, 0]);
    st.mock.property(game, 'gpuMode', 'webgl');
    game.disposeGpu();
    const gl = makeMockGpu('webgl', doc);
    const filterCalls = [];
    gl.blur = (...args) => filterCalls.push(['blur', args]);
    gl.bloom = (...args) => filterCalls.push(['bloom', args]);
    gl.outline = (...args) => filterCalls.push(['outline', args]);
    gl.mask = (...args) => filterCalls.push(['mask', args]);
    game.attachGpu(gl);
    const mobSurface = { tag: 'mob-tex', width: 32, height: 32 };
    st.mock.method(game.gpuTextures, 'frame', () => ({ image: mobSurface, uv: [0, 0, 1, 1] }));
    st.mock.method(game.gpuTextures, 'pin', () => true);

    const maskTarget = '*Mask plane';
    const view = {
      t: 'view', cx: 10, cy: 10, cz: 1, rx: 1, ry: 1, mobId: 1, eyeId: 1, pipeline: true,
      sightFlags: 0, sightShade: '100', sightOpaque: '200',
      atoms: [
        [10, 10, 10, 0, 'floor', { i: objPath, p: 0 }],
        [11, 10, 10, 0, 'mask_tile', { i: objPath, p: 2 }],
      ],
      screen: [
        [200, 'CENTER,CENTER', 'mask_master', { p: 2, rt: maskTarget, f: 128 }],
        [100, 'CENTER,CENTER', 'entity_master', {
          p: 0, rt: entityTarget, f: 128,
          filters: [
            { type: 'alpha', render_source: maskTarget },
            { type: 'outline', size: 1, color: '#ffffff' },
            { type: 'blur', size: 2 },
            { type: 'bloom', size: 4, offset: 1, alpha: 200 },
          ],
        }],
        [101, 'CENTER,CENTER', 'game_plate', { p: 50, rt: gamePlate, f: 128 }],
        [102, 'CENTER,CENTER', 'entity_relay', { p: 50, rs: entityTarget }],
        [105, 'CENTER,CENTER', 'non_game_plate', { p: 51, rt: nonGamePlate, f: 128 }],
        [103, 'CENTER,CENTER', 'master', { p: 57, f: 128 }],
        [104, 'CENTER,CENTER', 'game_relay', { p: 57, rs: gamePlate }],
        [106, 'CENTER,CENTER', 'non_game_relay', { p: 57, rs: nonGamePlate }],
      ],
    };
    game.view = view;
    game.layout(view);

    // Baseline: sightShade=true and reducePlaneFilters=false -> GPU fog runs and blur/bloom filters run alongside alpha mask.
    gl.fogCalls.length = 0;
    filterCalls.length = 0;
    assert.equal(game.drawGPUPipeline(500), true);
    assert.ok(gl.fogCalls.length >= 1, 'FoW runs when sightShade=true');
    assert.ok(filterCalls.some(([kind]) => kind === 'mask'), 'gameplay alpha mask runs');
    assert.ok(filterCalls.some(([kind]) => kind === 'outline'), 'gameplay outline filter runs');
    assert.ok(filterCalls.some(([kind]) => kind === 'blur'), 'cosmetic blur/bloom runs when reducePlaneFilters=false');

    // Enable performance reducePlaneFilters + disable sightShade live.
    const prevSettings = game.settings;
    game.applySettings({
      ...prevSettings,
      display: { ...prevSettings.display, sightShade: false },
      quality: { ...prevSettings.quality, preset: 'performance', reducePlaneFilters: true },
    });
    gl.fogCalls.length = 0;
    filterCalls.length = 0;
    assert.equal(game.drawGPUPipeline(516), true);
    assert.equal(gl.fogCalls.length, 0, 'FoW skipped when sightShade=false');
    assert.ok(filterCalls.some(([kind]) => kind === 'mask'), 'gameplay alpha mask preserved under reducePlaneFilters');
    assert.ok(filterCalls.some(([kind]) => kind === 'outline'), 'gameplay outline filter preserved under reducePlaneFilters');
    assert.equal(filterCalls.some(([kind]) => kind === 'blur'), false, 'cosmetic blur/bloom skipped under reducePlaneFilters');

    // Restore settings cleanly.
    game.applySettings(prevSettings);
  });

  await t.test('Fix 6 (Web Movement Hitch & 2-Pass FoW): living eye disables phaseRelay, 2-tile overscan avoids cache thrash, FoW uses 2-pass early-out', st => {
    st.mock.property(game, 'departingAtoms', []);
    st.mock.property(game, 'glides', new Map());
    st.mock.property(game, 'gpuMode', 'webgl');
    st.mock.property(game, 'gpuDisabled', false);
    get('view').dataset.renderer = 'webgl';
    game.disposeGpu();
    const gl = makeMockGpu('webgl', doc);
    game.attachGpu(gl);
    st.mock.method(game.gpuTextures, 'frame', () => ({ image: { width: 32, height: 32 }, uv: [0, 0, 1, 1] }));
    st.mock.method(game.gpuTextures, 'pin', () => true);

    // 1) Living eye drawn on world plate (eyeId === 1 present in atoms): drawsEye=true must disable phaseRelay
    // so fractional cameraPhase never shifts the integer-aligned player sprite backward on pixel crossings.
    const livingView = {
      t: 'view', cx: 10, cy: 10, cz: 1, rx: 1, ry: 1, mobId: 1, eyeId: 1, pipeline: true,
      atoms: [
        [10, 10, 10, 0, 'floor', { i: objPath, p: 0 }],
        [1, 10, 10, 2, 'player', { i: spritePath, p: 0 }],
      ],
      screen: baseScreen,
    };
    game.view = livingView;
    game.layout(livingView);
    assert.equal(game.drawsEye, true, 'living eye must set drawsEye=true');
    game.cameraOffset = [48.35, 0];
    game.frameNow = 600;
    assert.equal(game.drawGPUPipeline(600), true);
    // 2-tile overscan (64 px) must remain active across the entire 1.5*TILE (48 px) glide span!
    assert.ok(gl.spriteCalls.some(c => c.target.width === 96 + 128),
      '2-tile overscan (64 px) must stay active at |cameraOffset|=48 px without cache thrashing');

    // Verify draw() keeps phaseRelay disabled for living eye and enabled for detached observer.
    const detachedView = {
      ...livingView,
      eyeId: 99,
      atoms: [[10, 10, 10, 0, 'floor', { i: objPath, p: 0 }]],
    };
    game.view = detachedView;
    game.layout(detachedView);
    assert.equal(game.drawsEye, false, 'detached observer without drawn eye must set drawsEye=false');

    // 2) Both WebGPU (WGSL) and WebGL2 (GLSL) FoW shaders use noise-free zero-array analytical-CDF
    //    1D transverse quadrature with 3-probe early-out, tiered mask resolution, Pass-1 caching, and smoothstep-UV Pass 2.
    const glSource = readFileSync(new URL('../src/gl-compositor.ts', import.meta.url), 'utf8');
    const wgpuCompSource = readFileSync(new URL('../src/wgpu-compositor.ts', import.meta.url), 'utf8');
    assert.ok(COMPOSITE_WGSL.includes('if (mode == 1)'), 'WGSL FoW must support Pass 2 smoothstep-UV bilinear composite (mode == 1)');
    assert.ok(COMPOSITE_WGSL.includes('textureSampleLevel(dstTex, linSamp, visUv, 0.0).r'), 'WGSL FoW Pass 2 must smoothstep-UV bilinearly sample visibility mask');
    assert.ok(COMPOSITE_WGSL.includes('v0 >= 0.999 && v2 >= 0.999 && v4 >= 0.999'), 'WGSL FoW must early-out fully lit pixels in 3 rays');
    assert.ok(COMPOSITE_WGSL.includes('fn fog_bell_cdf('), 'WGSL FoW must use zero-array analytical-CDF quadrature');
    assert.ok(!COMPOSITE_WGSL.includes('fog_ign_world'), 'WGSL FoW must not inject stochastic IGN noise into penumbras');
    assert.ok(wgpuCompSource.includes('this.fogVisKey !== nextVisKey'), 'WebGPUCompositor.fogOfWar must cache Pass 1 when camera & grid are unchanged');
    assert.ok(glSource.includes('if (mode == 1)'), 'GLSL FoW must support Pass 2 smoothstep-UV bilinear composite (mode == 1)');
    assert.ok(glSource.includes('v0 >= 0.999 && v2 >= 0.999 && v4 >= 0.999'), 'GLSL FoW must early-out fully lit pixels in 3 rays');
    assert.ok(glSource.includes('float fogBellCdf('), 'GLSL FoW must use zero-array analytical-CDF quadrature');
    assert.ok(!glSource.includes('fogIgnWorld'), 'GLSL FoW must not inject stochastic IGN noise into penumbras');
    assert.ok(glSource.includes('this.fogVisKey !== nextVisKey'), 'GLCompositor.fogOfWar must cache Pass 1 when camera & grid are unchanged');
  });

  await t.test('Fix 7 (Feedback #206 SIDE_MAP Depth Sorting): explicit map_format and TOPDOWN_LAYER inference sort southern structures in front of northern mobs', () => {
    const mobAtom = [501, 10, 11, 2, 'Naga', {
      i: spritePath, s: 'mob_body', p: 0, l: 4.0, f: 32,
      o: [{ i: spritePath, s: 'naga_tail', l: -170, y: -12 }],
    }];
    const airlockAtom = [502, 10, 10, 1, 'Glass Airlock', { i: objPath, s: 'airlock', p: 0, l: 3.1 }];
    const floorAtom = [503, 10, 10, 0, 'Floor', { i: objPath, s: 'floor', p: -4, l: 10002 }];

    // 1) Explicit server map_format = 2 (SIDE_MAP) without any TOPDOWN_LAYER atoms present.
    game.mapFormat = undefined;
    game.onMessage({ t: 'map_format', format: 2 });
    const explicitView = {
      t: 'view', cx: 10, cy: 10, cz: 1, rx: 2, ry: 2, mobId: 501, eyeId: 501, pipeline: true,
      atoms: [mobAtom, airlockAtom],
      screen: baseScreen,
    };
    game.view = explicitView;
    game.layout(explicitView);
    const plane0Ids = game.ops.filter(op => op.plane === 0 && !op.groupAnchor).map(op => op.id);
    assert.deepEqual(plane0Ids, [501, 501, 502],
      'explicit map_format=2 must draw northern mob & tail BEFORE southern closed airlock');

    // 2) Live-server fallback: when map_format has NOT been sent yet, TOPDOWN_LAYER (10000..19999) infers SIDE_MAP.
    game.mapFormat = undefined;
    const inferredView = {
      t: 'view', cx: 10, cy: 10, cz: 1, rx: 2, ry: 2, mobId: 501, eyeId: 501, pipeline: true,
      atoms: [floorAtom, mobAtom, airlockAtom],
      screen: baseScreen,
    };
    game.view = inferredView;
    game.layout(inferredView);
    const inferredIds = game.ops.filter(op => op.plane === 0 && !op.groupAnchor).map(op => op.id);
    assert.deepEqual(inferredIds, [501, 501, 502],
      'TOPDOWN_LAYER fallback must auto-enable SIDE_MAP sorting even before server emits map_format');

    // 3) Explicit map_format = 0 (TOPDOWN_MAP) restores layer-only ordering (airlock 3.1 before mob 4.0).
    game.onMessage({ t: 'map_format', format: 0 });
    game.layout(inferredView);
    const topdownIds = game.ops.filter(op => op.plane === 0 && !op.groupAnchor).map(op => op.id);
    assert.deepEqual(topdownIds, [502, 501, 501],
      'explicit map_format=0 must keep traditional TOPDOWN_MAP layer-only order');
    game.mapFormat = undefined;
  });

  await t.test('Fix 8 (Batch 3 FoW 1px eye quantization & airlock doorframe wall-corner lighting)', () => {
    const mainSource = readFileSync(new URL('../src/main.ts', import.meta.url), 'utf8');
    const glSource = readFileSync(new URL('../src/gl-compositor.ts', import.meta.url), 'utf8');
    assert.ok(mainSource.includes('Math.round((curView.rx + 0.5 + (esx + egx) / TILE) * 32) / 32'),
      'Web FoW eyeX must quantize at 1/32 tile (1px) rather than 1/8 tile (4px)');
    assert.ok(mainSource.includes('Math.round((curView.ry + 0.5 + (esy + egy) / TILE) * 32) / 32'),
      'Web FoW eyeY must quantize at 1/32 tile (1px) rather than 1/8 tile (4px)');
    assert.ok(glSource.includes('bool hasClearFace = (openX && nxData.r <= 0.5) || (openY && nyData.r <= 0.5);'),
      'GLSL FoW must distinguish clear cardinal faces from opaque-movable neighbors');
    assert.ok(glSource.includes('if (!hasClearFace && sx != 0 && sy != 0 && wVis < 0.999)'),
      'GLSL FoW must allow diagonal corner fallback for walls flanking closed opaque airlocks');
    assert.ok(COMPOSITE_WGSL.includes('let hasClearFace = (openX && nxData.r <= 0.5) || (openY && nyData.r <= 0.5);'),
      'WGSL FoW must distinguish clear cardinal faces from opaque-movable neighbors');
    assert.ok(COMPOSITE_WGSL.includes('if (!hasClearFace && sx != 0 && sy != 0 && wVis < 0.999)'),
      'WGSL FoW must allow diagonal corner fallback for walls flanking closed opaque airlocks');
  });
});
