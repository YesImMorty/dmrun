import assert from 'node:assert/strict';
import { test } from 'node:test';
import { JSDOM } from 'jsdom';
import {
  decodeReplay,
  encodeReplay,
  FLAG_FULL_WORLD,
  streamReplay,
} from '../dist/replay-format.js';
import {
  classifyReplayIconPath,
  classifyReplayMobs,
  ICON_CLASS_AUX_LIGHTING,
  ICON_CLASS_LIGHTING_OVERLAY,
  ICON_CLASS_MASK_ONLY,
  ICON_CLASS_OVERLAY_LIGHTING,
  ICON_CLASS_UNDERFLOOR_PIPE,
  replayIconClassCacheSize,
  ReplayPlayer,
} from '../dist/replay-player.js';
import { replayHUD } from '../dist/replay-ui.js';
import { icons } from '../dist/sprites.js';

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
      toggle: (name, force) => (force ? classes.add(name) : classes.delete(name)),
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
  getContext() {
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
    return {
      left: this.offsetLeft, top: this.offsetTop, width: this.offsetWidth, height: this.offsetHeight,
      right: this.offsetLeft + this.offsetWidth, bottom: this.offsetTop + this.offsetHeight,
    };
  }
}

function setupMainDom(t) {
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
    createElement: tag => (tag === 'input' ? new Input(doc, tag) : tag === 'button' ? new Button(doc, tag) : new FakeElement(doc, tag)),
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
    location: new URL('http://localhost/?autologin=ReplayPerfTester'), ResizeObserver: Observer, MutationObserver: Observer,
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
    t.after(() => (original ? Object.defineProperty(globalThis, key, original) : delete globalThis[key]));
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
  return { win, doc, sockets };
}

test('paused replay freezes DMI animation clock and 165 Hz static-skip short-circuits animatedOps via nextDmiFrameAt', async t => {
  const { win, sockets } = setupMainDom(t);
  await import('../dist/main.js');
  await new Promise(r => setTimeout(r, 20));
  const game = win.dmrun;
  assert.ok(game, 'Game instance initialized');

  const animPath = 'perf-test-anim.dmi';
  icons.set(animPath, {
    img: { tag: 'anim', width: 64, height: 32 },
    meta: { w: 32, h: 32, cols: 2, states: { blink: { o: 0, d: 1, f: 2, delays: [1, 2] } } },
  });
  t.after(() => {
    icons.delete(animPath);
    game.disposeGpu();
    clearTimeout(game.webgpuGrace);
    game.webgpuGrace = undefined;
    sockets[0]?.close();
  });

  // Disable WebGPU startup grace so draw() proceeds synchronously.
  clearTimeout(game.webgpuGrace);
  game.webgpuGrace = undefined;
  const drawCalls = [];
  t.mock.method(game, 'drawGPUPipeline', (now) => {
    drawCalls.push(now);
    return true;
  });

  // 1) Live mode 165 Hz static-skip: animated icon has delays [100ms, 200ms].
  game.replayMode = false;
  game.onMessage({
    t: 'view', cx: 5, cy: 5, cz: 1, rx: 1, ry: 1, wt: 10, tl: 0.5, pipeline: true,
    atoms: [[1, 5, 5, 1, 'console', { i: animPath, s: 'blink', p: 0 }]],
    screen: [],
  });

  game.animatedOpScans = 0;
  drawCalls.length = 0;

  // First frame at t=0 scans animatedOps and draws.
  game.draw(0);
  assert.equal(drawCalls.length, 1);
  assert.equal(game.animatedOpScans, 1);
  assert.equal(game.nextDmiFrameAt, 100);

  // 15 ticks at 165 Hz (~6 ms each) before t=100 must skip BOTH animatedOps scan AND GPU draw!
  for (let ms = 6; ms < 100; ms += 6) {
    game.draw(ms);
  }
  assert.equal(game.animatedOpScans, 1, '165 Hz static-skip must not rescan animatedOps before nextDmiFrameAt');
  assert.equal(drawCalls.length, 1, 'stationary frames between DMI frame boundaries must skip drawing');

  // Crossing t=100 rescans, flips frame 0 -> 1, schedules nextDmiFrameAt=300 (200ms delay), and draws once.
  game.draw(102);
  assert.equal(game.animatedOpScans, 2);
  assert.equal(drawCalls.length, 2);
  assert.equal(game.nextDmiFrameAt, 300);

  // 30 ticks at 165 Hz before t=300 must again skip animatedOps scan and draw!
  for (let ms = 108; ms < 298; ms += 6) {
    game.draw(ms);
  }
  assert.equal(game.animatedOpScans, 2, 'must skip animatedOps throughout 200ms second frame');
  assert.equal(drawCalls.length, 2);

  // Crossing t=300 flips frame 1 -> 0 and schedules nextDmiFrameAt=400.
  game.draw(300);
  assert.equal(game.animatedOpScans, 3);
  assert.equal(drawCalls.length, 3);
  assert.equal(game.nextDmiFrameAt, 400);

  // 2) Paused replay mode: animation clock freezes at replay timestamp (wt=50 -> 5000ms).
  game.resetPlayback();
  game.replayMode = true;
  game.replayRate = 0;
  game.animatedOpScans = 0;
  drawCalls.length = 0;

  game.onMessage({
    t: 'view', cx: 5, cy: 5, cz: 1, rx: 1, ry: 1, wt: 50, tl: 0.5, pipeline: true,
    atoms: [[1, 5, 5, 1, 'console', { i: animPath, s: 'blink', p: 0 }]],
    screen: [],
  });

  game.draw(1000);
  assert.equal(drawCalls.length, 1, 'initial paused replay frame renders once');
  assert.equal(game.animatedOpScans, 1);

  // Advance wall clock by 10 full seconds across 165 Hz ticks while paused (replayRate === 0):
  // ZERO extra draws and ZERO extra animatedOps scans!
  for (let ms = 1006; ms <= 11000; ms += 50) {
    game.draw(ms);
  }
  assert.equal(drawCalls.length, 1, 'paused replay must hit stationary skip across arbitrary wall-clock time');
  assert.equal(game.animatedOpScans, 1, 'paused replay must not re-scan animatedOps on every rAF');

  // Seeking while paused (new wt=52 -> 5200ms) redraws once and immediately re-freezes.
  game.onMessage({
    t: 'view', cx: 5, cy: 5, cz: 1, rx: 1, ry: 1, wt: 52, tl: 0.5, pipeline: true,
    atoms: [[1, 5, 5, 1, 'console', { i: animPath, s: 'blink', p: 0 }]],
    screen: [],
  });
  game.draw(11050);
  assert.equal(drawCalls.length, 2, 'seeking while paused updates to the new replay timestamp');
  assert.equal(game.animatedOpScans, 2);
  for (let ms = 11100; ms <= 21000; ms += 100) {
    game.draw(ms);
  }
  assert.equal(drawCalls.length, 2, 'must stay frozen after seek while paused');
  assert.equal(game.animatedOpScans, 2);

  // Unpausing (replayRate = 1) after 10s pause must re-anchor cleanly without jumping!
  // At wt=52 (5200ms), delays=[100,200] (cycle 300ms): 5200 % 300 = 100ms -> frame 1, next boundary at 5400ms (+200ms).
  game.replayRate = 1;
  game.draw(21000);
  // Re-anchored at 21000 -> animNow is still 5200ms (no jump!), frame unchanged, next boundary at 5400ms.
  assert.equal(drawCalls.length, 2, 'unpausing at exact anchor must not jump across pause duration');
  game.draw(21150); // +150ms -> 5350ms < 5400ms -> still frame 1, no draw!
  assert.equal(drawCalls.length, 2);
  game.draw(21210); // +210ms -> 5410ms >= 5400ms -> advances cleanly to frame 0!
  assert.equal(drawCalls.length, 3, 'unpaused replay resumes advancing DMI frames at exact elapsed offset');
});

test('classifyReplayIconPath memoizes bitmask flags and avoids repeated allocations', () => {
  const before = replayIconClassCacheSize();
  assert.equal(classifyReplayIconPath('icons/effects/lighting_object.dmi'), ICON_CLASS_LIGHTING_OVERLAY);
  assert.equal(classifyReplayIconPath('icons\\effects\\lighting_overlay.dmi'), ICON_CLASS_LIGHTING_OVERLAY);
  assert.equal(classifyReplayIconPath('icons/obj/lighting_overlay.dmi'), 0);
  assert.equal(classifyReplayIconPath('icons/turf/floors/lava_mask.dmi'), ICON_CLASS_AUX_LIGHTING);
  assert.equal(classifyReplayIconPath('icons/effects/light_overlays/light_160.dmi'), ICON_CLASS_OVERLAY_LIGHTING);
  assert.equal(classifyReplayIconPath('icons/effects/gravity_pulse.dmi'), ICON_CLASS_MASK_ONLY);
  assert.equal(classifyReplayIconPath('icons/obj/pipes_n_cables/layer_cable.dmi'), ICON_CLASS_UNDERFLOOR_PIPE);
  assert.equal(classifyReplayIconPath('icons/turf/floors.dmi'), 0);
  assert.equal(classifyReplayIconPath(undefined), 0);

  const afterFirst = replayIconClassCacheSize();
  assert.ok(afterFirst >= before);

  // Repeat lookups hit the cache without adding entries or changing results.
  for (let i = 0; i < 1000; i++) {
    assert.equal(classifyReplayIconPath('icons/effects/lighting_object.dmi'), ICON_CLASS_LIGHTING_OVERLAY);
    assert.equal(classifyReplayIconPath('icons/obj/pipes_n_cables/layer_cable.dmi'), ICON_CLASS_UNDERFLOOR_PIPE);
  }
  assert.equal(replayIconClassCacheSize(), afterFirst);
});

test('classifyReplayMobs memoizes by snapshot identity and replayHUD keeps DOM bounded during pan loops and 4x playback', (t) => {
  const mobs = [];
  for (let i = 1; i <= 40; i++) {
    mobs.push({ id: i, name: `Player ${String(i).padStart(2, '0')}`, key: `ckey${i}`, player: true, area: 'Bridge', x: 50, y: 50, z: 2 });
  }
  for (let i = 41; i <= 1200; i++) {
    mobs.push({ id: i, name: `mouse`, area: 'Maintenance', x: 30, y: 30, z: 2 });
  }
  const c1 = classifyReplayMobs(mobs);
  const c2 = classifyReplayMobs(mobs);
  assert.strictEqual(c1, c2, 'classifyReplayMobs must return cached reference for identical mobs array');
  assert.equal(c1.players.length, 40);
  assert.equal(c1.npcs.length, 1160);

  const c3 = classifyReplayMobs([...mobs]);
  assert.notStrictEqual(c3, c1, 'distinct mobs array snapshot computes fresh classification');

  const dom = new JSDOM(
    '<!doctype html><html><body><div id="stage"></div><aside id="side"><section id="stat-pane"></section><section id="chat-pane"></section></aside></body></html>',
    { pretendToBeVisual: true },
  );
  const { window } = dom;
  const { document } = window;
  const prevAbort = Object.getOwnPropertyDescriptor(globalThis, 'AbortController');
  Object.defineProperty(globalThis, 'AbortController', { configurable: true, writable: true, value: window.AbortController });

  const statPane = document.getElementById('stat-pane');
  const chatPane = document.getElementById('chat-pane');
  const hud = replayHUD(document, () => {}, 'zh-Hans', undefined, {
    statContainer: statPane,
    chatContainer: chatPane,
  });
  t.after(() => {
    hud.dispose();
    if (prevAbort) Object.defineProperty(globalThis, 'AbortController', prevAbort);
    else delete globalThis.AbortController;
    dom.window.close();
  });

  // 1,500 markers, 1,200 mobs, 200 initial chat lines, and status panels.
  const markers = Array.from({ length: 1500 }, (_, i) => ({
    tick: i * 2,
    kind: i % 50 === 0 ? 'death' : i % 20 === 0 ? 'explosion' : 'bookmark',
    label: `Event ${i}`,
    x: 40, y: 40, z: 2,
  }));
  let chat = Array.from({ length: 110 }, (_, i) => ({ tick: i, text: `Line ${i}`, cat: 'say' }));
  const statpanels = {
    active: 'Status',
    panels: [{ name: 'Status', lines: [['Round', '#77'], ['Time', '10:00'], ['Players', '40']] }],
  };
  const baseState = {
    tick: 110, first: 0, last: 3000, playing: true, speed: 4,
    x: 50, y: 50, z: 2, max_x: 255, max_y: 255, max_z: 6,
    camera: [50, 50, 2], pov: false,
    mobs, markers, chat, statpanels,
  };
  hud.update(baseState);

  // Verify bounded DOM caps: <= 200 timeline markers, <= 151 compat options, <= 120 chat rows.
  assert.ok(document.querySelectorAll('#replay-hud .marks button').length <= 200, 'timeline markers must be bounded');
  assert.ok(document.querySelectorAll('#replay-hud select.compat-select option').length <= 151, 'hidden followCompat must be bounded');
  assert.equal(chatPane.querySelectorAll('.log-item').length, 110);

  // Capture existing DOM node identities before pan loop + incremental 4x playback updates.
  const filterBtnBefore = chatPane.querySelector('.chat-filters button[data-chat-filter="all"]');
  const statRowBefore = statPane.querySelector('.stat-row');
  const chatRow50Before = chatPane.querySelectorAll('.log-item')[50];

  // Pure pan loop (60 fractional camera ticks): must NOT rebuild stat/chat/marker DOM nodes!
  for (let i = 1; i <= 60; i++) {
    hud.update({ ...baseState, x: 50 + i * 0.16, y: 50 - i * 0.08, camera: [50 + i * 0.16, 50 - i * 0.08, 2] });
  }
  assert.strictEqual(chatPane.querySelector('.chat-filters button[data-chat-filter="all"]'), filterBtnBefore);
  assert.strictEqual(statPane.querySelector('.stat-row'), statRowBefore);
  assert.strictEqual(chatPane.querySelectorAll('.log-item')[50], chatRow50Before);

  // Simulate 4x playback pushing 250 more chat messages (crossing the 120-row DOM window cap!).
  let trackedRow = chatPane.querySelectorAll('.log-item')[109];
  for (let i = 110; i < 360; i++) {
    chat = [...chat, { tick: i, text: `4x Line ${i}`, cat: i % 3 === 0 ? 'radio' : 'say' }].slice(-500);
    hud.update({
      ...baseState,
      tick: i,
      chat,
      statpanels: { active: 'Status', panels: [{ name: 'Status', lines: [['Round', '#77'], ['Time', `10:${i}`], ['Players', '40']] }] },
    });
    if (i === 115) {
      // Existing row at index 109 must still be the exact same DOM node (incremental append, no replaceChildren!).
      assert.strictEqual(chatPane.querySelectorAll('.log-item')[109], trackedRow, 'incremental chat append must preserve existing row DOM nodes');
    }
  }

  assert.strictEqual(chatPane.querySelector('.chat-filters button[data-chat-filter="all"]'), filterBtnBefore, 'chat filter buttons must be reused in place');
  assert.strictEqual(statPane.querySelector('.stat-row'), statRowBefore, 'stat rows must be updated in place');
  assert.equal(chatPane.querySelectorAll('.log-item').length, 120, 'chat list must stay bounded to 120 visible rows');

  // Total DOM node count across HUD + docked sidebar must remain well under 2,000!
  const totalNodes = document.querySelectorAll('*').length;
  assert.ok(totalNodes < 1500, `expected bounded DOM nodes (<1500), got ${totalNodes}`);
});

test('streamReplay parallelizes footer and initial 64 KiB prefix fetches, validates ETag, and aborts prefix on 200', async () => {
  const header = {
    round_id: 'par-open', world_name: 'Station', map_name: 'Meta',
    record_hz: 10, tick_lag: 0.5, max_x: 32, max_y: 32, max_z: 2, icon_size: 32, started_unix_ms: 1,
  };
  const bytes = await encodeReplay(header, FLAG_FULL_WORLD, [{
    keyframe: true, world_time_start: 0,
    ticks: [{ tick: 0, wt: 0, chunks: [{ z: 1, cx: 0, cy: 0, base: true, rows: [[1, 5, 5, 0, 'floor', {}]] }] }],
  }], true);

  // 1) Parallel launch check: both bytes=-52 and bytes=0-65535 are issued before either resolves.
  const launched = [];
  const resolvers = [];
  const openPromise = streamReplay('/replay.dmrec', (_url, opts) => {
    const range = new Headers(opts?.headers).get('Range');
    launched.push(range);
    if (launched.length <= 2) {
      return new Promise(resolve => {
        resolvers.push(() => {
          const [lo, hi] = range.slice(6).split('-');
          const a = lo ? +lo : bytes.length - 52;
          const b = lo ? Math.min(+hi, bytes.length - 1) : bytes.length - 1;
          resolve(new Response(bytes.slice(a, b + 1), {
            status: 206,
            headers: { 'Content-Range': `bytes ${a}-${b}/${bytes.length}`, ETag: '"v1"' },
          }));
        });
      });
    }
    const [lo, hi] = range.slice(6).split('-');
    const a = +lo, b = +hi;
    return Promise.resolve(new Response(bytes.slice(a, b + 1), {
      status: 206,
      headers: { 'Content-Range': `bytes ${a}-${b}/${bytes.length}`, ETag: '"v1"' },
    }));
  });
  assert.deepEqual(launched, ['bytes=-52', 'bytes=0-65535'], 'footer and prefix Range requests must launch in parallel');
  for (const r of resolvers) r();
  const arc = await openPromise;
  assert.equal(launched.length, 3, 'open must complete in 3 Range requests (2 RTTs)');
  assert.equal(arc.header.round_id, 'par-open');

  // 2) ETag mismatch on speculative prefix falls back cleanly to pinned If-Range header reads.
  const etagReads = [];
  const arcMismatch = await streamReplay('/replay-rotate.dmrec', async (_url, opts) => {
    const h = new Headers(opts?.headers);
    const range = h.get('Range');
    etagReads.push({ range, ifRange: h.get('If-Range') });
    const [lo, hi] = range.slice(6).split('-');
    const a = lo ? +lo : bytes.length - 52;
    const b = lo ? Math.min(+hi, bytes.length - 1) : bytes.length - 1;
    // Simulate stale ETag on speculative prefix request #2.
    const etag = etagReads.length === 2 ? '"stale-v0"' : '"v2"';
    return new Response(bytes.slice(a, b + 1), {
      status: 206,
      headers: { 'Content-Range': `bytes ${a}-${b}/${bytes.length}`, ETag: etag },
    });
  });
  assert.equal(arcMismatch.header.round_id, 'par-open');
  assert.ok(etagReads.some(r => r.range === 'bytes=0-19' && r.ifRange === '"v2"'), 'mismatched prefix must fall back to pinned If-Range read');

  // 3) HTTP 200 full response aborts speculative prefix request cleanly.
  let prefixAborted = false;
  const arc200 = await streamReplay('/replay-200.dmrec', (_url, opts) => {
    const range = new Headers(opts?.headers).get('Range');
    if (range === 'bytes=-52') {
      return Promise.resolve(new Response(bytes, { status: 200 }));
    }
    return new Promise((_resolve, reject) => {
      opts?.signal?.addEventListener('abort', () => {
        prefixAborted = true;
        reject(new Error('aborted'));
      });
    });
  });
  assert.equal(prefixAborted, true, 'HTTP 200 footer response must abort speculative prefix request');
  assert.equal(arc200.header.round_id, 'par-open');
});

test('ReplayArchive & ReplayPlayer lazily hydrate only the active Z-level, yield between segments, bound LRU cache, and hydrate on Z/mob switch', async () => {
  const header = {
    round_id: 'multi-z-lazy',
    world_name: 'Station',
    map_name: 'BigStation',
    max_x: 64,
    max_y: 64,
    max_z: 10,
    icon_size: 32,
    tick_lag: 0.5,
    record_hz: 2,
    started_unix_ms: 1700000000000,
    z_levels: Array.from({ length: 10 }, (_, idx) => ({
      z: idx + 1,
      name: idx + 1 === 2 ? 'BigStation' : `Level ${idx + 1}`,
      is_station: idx + 1 === 2,
      recorded: true,
    })),
  };

  // Segment 0: station Z=2 initial base chunk.
  // Segments 1..8: base chunks introduced separately on Z=3..Z=10 (1 Z-level per segment!).
  // Segment 9: from_base keyframe at tick 20 with a delta on Z=5 and a mob on Z=7!
  const bodies = [
    {
      keyframe: true,
      world_time_start: 0,
      ticks: [{
        tick: 0, wt: 0,
        chunks: [{ z: 2, cx: 1, cy: 1, base: true, rows: [[200, 20, 20, 0, 'floor', { i: 'icons/turf/floors.dmi', s: 'floor' }]] }],
        mobs: [
          { id: 10, name: 'Captain', player: true, x: 20, y: 20, z: 2 },
          { id: 70, name: 'Miner', player: true, x: 20, y: 20, z: 7 },
        ],
      }],
    },
  ];
  for (let z = 3; z <= 10; z++) {
    const tick = z - 2;
    bodies.push({
      keyframe: false,
      world_time_start: tick * 5,
      ticks: [{
        tick, wt: tick * 5,
        chunks: [{
          z, cx: 1, cy: 1, base: true,
          rows: [
            [z * 100, 20, 20, 0, 'floor', { i: 'icons/turf/floors.dmi', s: 'floor' }],
            [z * 100 + 1, 21, 20, 1, `crate-z${z}`, { i: 'icons/obj/storage.dmi' }],
          ],
        }],
      }],
    });
  }
  // Segment 9 (tick 20): from_base keyframe patching Z=5 (del 501, put 502) and keeping Miner on Z=7.
  bodies.push({
    keyframe: true,
    from_base: true,
    world_time_start: 100,
    ticks: [{
      tick: 20, wt: 100,
      chunks: [{
        z: 5, cx: 1, cy: 1,
        del: [501],
        put: [[502, 22, 20, 1, 'upgraded-z5', { i: 'icons/obj/storage.dmi' }]],
      }],
      mobs: [
        { id: 10, name: 'Captain', player: true, x: 20, y: 20, z: 2 },
        { id: 70, name: 'Miner', player: true, x: 20, y: 20, z: 7 },
      ],
    }],
  });

  const bytes = await encodeReplay(header, FLAG_FULL_WORLD, bodies, true);
  const fetchedSegIds = [];
  const archive = await streamReplay('/multi-z.dmrec', async (_url, opts) => {
    const range = new Headers(opts?.headers).get('Range');
    const [lo, hi] = range.slice(6).split('-');
    const a = lo ? +lo : bytes.length - 52;
    const b = lo ? Math.min(+hi, bytes.length - 1) : bytes.length - 1;
    // Track which segment offsets get fetched after open.
    if (lo && +lo >= 20) {
      fetchedSegIds.push([a, b]);
    }
    return new Response(bytes.slice(a, b + 1), {
      status: 206,
      headers: { 'Content-Range': `bytes ${a}-${b}/${bytes.length}` },
    });
  });

  // Verify base_zs metadata is encoded on each has_base segment.
  assert.deepEqual(archive.index.segments[0].base_zs, [2]);
  assert.deepEqual(archive.index.segments[3].base_zs, [5]);
  assert.deepEqual(archive.index.segments[5].base_zs, [7]);

  const segsForRanges = (ranges) => {
    const hit = new Set();
    for (const [a, b] of ranges) {
      for (const s of archive.index.segments) {
        if (s.offset >= a && s.offset + s.byte_len - 1 <= b) hit.add(s.id);
      }
    }
    return [...hit].sort((x, y) => x - y);
  };

  fetchedSegIds.length = 0;
  const views = [];
  const player = new ReplayPlayer(archive, m => { if (m.t === 'view') views.push(m); });

  // 1) Initial open at tick 0 on station Z=2 must fetch ONLY segment 0 (NO 10-Z range-request storm!).
  await player.seek(0);
  await new Promise(r => setTimeout(r, 20));
  assert.equal(player.state.z, 2);
  assert.deepEqual(segsForRanges(fetchedSegIds), [0], 'initial open must not eagerly fetch other Z-levels');

  // 2) Seek to from_base keyframe (tick 20, segment 9) while viewing Z=2:
  // must fetch ONLY segment 9 (and segment 0 if not cached), NEVER segments 1..8 (Z=3..Z=10)!
  fetchedSegIds.length = 0;
  await player.seek(20);
  const segsOnSeekZ2 = segsForRanges(fetchedSegIds);
  assert.ok(segsOnSeekZ2.includes(9));
  assert.ok(!segsOnSeekZ2.some(id => id >= 1 && id <= 8), `expected no Z=3..10 segments fetched, got ${segsOnSeekZ2}`);
  assert.ok(views.at(-1).atoms.some(a => a[0] === 200), 'Z=2 base floor must be visible at keyframe');

  // 3) Switching to Z=5 lazily hydrates ONLY segment 3 (Z=5) and replays segment 9's put/del delta!
  fetchedSegIds.length = 0;
  await player.control({ action: 'z', z: 5 });
  assert.deepEqual(segsForRanges(fetchedSegIds), [3], 'switching to Z=5 must hydrate only Z=5 base segment');
  const z5Ids = views.at(-1).atoms.map(a => a[0]).sort((a, b) => a - b);
  assert.deepEqual(z5Ids, [500, 502], 'Z=5 must have base floor #500 + keyframe delta #502 (with #501 deleted)');

  // 4) Following a mob on Z=7 seamlessly hydrates ONLY segment 5 (Z=7)!
  fetchedSegIds.length = 0;
  await player.control({ action: 'follow', mob_id: 70 });
  assert.equal(player.state.z, 7);
  assert.deepEqual(segsForRanges(fetchedSegIds), [5], 'following mob on Z=7 must hydrate only Z=7 base segment');
  const z7Ids = views.at(-1).atoms.map(a => a[0]).sort((a, b) => a - b);
  assert.deepEqual(z7Ids, [700, 701], 'Z=7 must render hydrated base chunks immediately');

  // 5) Cooperative yielding & LRU cap verification on ReplayArchive.baseChunks.
  let tickFiredBetweenSegments = false;
  setTimeout(() => { tickFiredBetweenSegments = true; }, 0);
  const allBase = await archive.baseChunks(9, { yieldBetweenSegments: true, yieldThresholdMs: 0 });
  assert.equal(tickFiredBetweenSegments, true, 'yieldBetweenSegments must yield to the event loop between decodes');
  assert.ok(allBase.has('10/1/1'));
  assert.ok(archive.baseCacheStats.entries <= 32, 'baseCache entries must remain bounded by LRU cap');

  // 6) Legacy archive without base_zs metadata or header.z_levels still lazily backfills on Z switch!
  const legacyArc = await decodeReplay(bytes);
  delete legacyArc.header.z_levels;
  for (const s of legacyArc.index.segments) delete s.base_zs;
  // Clear learned Z metadata from constructor to simulate a pre-base_zs archive on disk.
  const freshLegacyArc = new legacyArc.constructor(legacyArc.header, legacyArc.flags, legacyArc.index, (o, n) => Promise.resolve(bytes.subarray(o, o + n)));
  const legacyViews = [];
  const legacyPlayer = new ReplayPlayer(freshLegacyArc, m => { if (m.t === 'view') legacyViews.push(m); });
  await legacyPlayer.seek(0);
  assert.equal(legacyPlayer.state.z, 2);
  await legacyPlayer.control({ action: 'z', z: 4 });
  await new Promise(r => setTimeout(r, 30));
  assert.ok(legacyViews.at(-1).atoms.some(a => a[0] === 400), 'legacy archive without base_zs must still lazily backfill Z=4 on switch');
});

test('switching Z during playback or a step hydrates the level even when its segment loads slowly', async () => {
  const header = {
    round_id: 'z-switch', world_name: 'S', map_name: 'B', max_x: 64, max_y: 64, max_z: 3,
    icon_size: 32, tick_lag: 0.5, record_hz: 2, started_unix_ms: 1700000000000,
    z_levels: [1, 2, 3].map(z => ({ z, name: `L${z}`, is_station: z === 2, recorded: true })),
  };
  const floor = (z, id, x) => ({ z, cx: Math.floor((x - 1) / 16), cy: 1, base: true, rows: [[id, x, 20, 0, 'floor', { i: 'f.dmi', s: 'floor' }]] });
  const mobs = [{ id: 10, name: 'Captain', player: true, x: 20, y: 20, z: 2 }];
  const tick = (t, chunks = []) => ({ tick: t, wt: t * 5, chunks, mobs });
  const bodies = [
    { keyframe: true, world_time_start: 0, ticks: [tick(0, [floor(2, 200, 20)])] },
    { keyframe: false, world_time_start: 5, ticks: [tick(1, [floor(3, 300, 50)])] },
    { keyframe: true, from_base: true, world_time_start: 50, ticks: Array.from({ length: 60 }, (_, i) => tick(10 + i)) },
  ];
  const bytes = await encodeReplay(header, FLAG_FULL_WORLD, bodies, true);
  const settle = () => new Promise(r => setTimeout(r, 20));

  for (const interrupt of ['advance', 'step']) {
    let gate = Promise.resolve();
    let reads = 0;
    const archive = await streamReplay('/z-switch.dmrec', async (_url, opts) => {
      reads++;
      await gate;
      const [lo, hi] = new Headers(opts?.headers).get('Range').slice(6).split('-');
      const a = lo ? +lo : bytes.length - 52;
      const b = lo ? Math.min(+hi, bytes.length - 1) : bytes.length - 1;
      return new Response(bytes.slice(a, b + 1), { status: 206, headers: { 'Content-Range': `bytes ${a}-${b}/${bytes.length}` } });
    });
    let view;
    const player = new ReplayPlayer(archive, m => { if (m.t === 'view') view = m; });
    await player.seek(10);
    if (interrupt === 'advance') await player.control({ action: 'play' });

    let open;
    gate = new Promise(r => { open = r; });
    reads = 0;
    const pending = [player.control({ action: 'z', z: 3 })];
    for (let i = 0; i < 5; i++) {
      pending.push(interrupt === 'advance' ? player.advance(1000 / player.rate) : player.control({ action: 'step', delta: 1 }));
      await settle();
    }
    assert.equal(reads, 1, `${interrupt}: ticks must not repeat a fetch in flight`);
    open();
    await Promise.all(pending);
    assert.equal(player.state.z, 3);
    assert.deepEqual(view.atoms.map(a => a[0]), [300], `${interrupt}: Z=3 must be seeded`);
    if (interrupt === 'advance') {
      assert.equal(player.x, 50, 'the camera must land on the loaded level');
      const before = player.state.tick;
      await player.advance(1000 / player.rate);
      assert.ok(player.state.tick > before, 'playback must continue after the level loads');
    }
  }
});

test('ReplayPlayer caches backfill planes incrementally and never rescans backfill rows during seek or playback', async () => {
  const { ReplayPlayer, ReplayWorld } = await import('../dist/replay-player.js');
  const { encodeReplay, decodeReplay, FLAG_FULL_WORLD } = await import('../dist/replay-format.js');

  const header = {
    map_name: 'BackfillStation',
    max_x: 64,
    max_y: 64,
    max_z: 2,
    icon_size: 32,
    tick_lag: 0.5,
    record_hz: 2,
    started_unix_ms: 1700000000000,
    z_levels: [
      { z: 1, name: 'Deck 1', is_station: true, recorded: true },
      { z: 2, name: 'Deck 2', is_station: false, recorded: true },
    ],
  };
  const lightingAtom = [101, 20, 20, 1, 'light', { i: 'icons/effects/lighting.dmi', s: 'glow', p: 15, ap: 16384 }];
  const floorAtom = [102, 20, 20, 0, 'floor', { i: 'icons/turf/floors.dmi', s: 'floor', p: -2 }];
  const mobAt = (x) => ({ id: 1, name: 'Crew', player: true, x, y: 20, z: 1 });

  const bodies = [
    // Segment 0: non-base keyframe missing static turf chunk (triggers lazy backfill from segment 1).
    {
      keyframe: true,
      world_time_start: 0,
      ticks: [
        { tick: 0, wt: 0, chunks: [], mobs: [mobAt(20)] },
        { tick: 1, wt: 5, chunks: [], mobs: [mobAt(21)] },
        { tick: 2, wt: 10, chunks: [], mobs: [mobAt(22)] },
      ],
    },
    // Segment 1: has_base chunk containing floor + plane-15 lighting atom.
    {
      keyframe: true,
      world_time_start: 15,
      ticks: [
        { tick: 3, wt: 15, chunks: [{ z: 1, cx: 1, cy: 1, base: true, rows: [floorAtom, lightingAtom] }], mobs: [mobAt(23)] },
        { tick: 4, wt: 20, chunks: [], mobs: [mobAt(24)] },
        { tick: 5, wt: 25, chunks: [], mobs: [mobAt(25)] },
        { tick: 6, wt: 30, chunks: [], mobs: [mobAt(26)] },
      ],
    },
  ];

  const bytes = await encodeReplay(header, FLAG_FULL_WORLD, bodies, true);
  const archive = await decodeReplay(bytes);
  const views = [];
  const player = new ReplayPlayer(archive, m => { if (m.t === 'view') views.push(m); });

  // Wait for initial seek + lazy backfill of Z=1 from segment 1.
  await player.seek(0);
  await new Promise(r => setTimeout(r, 30));
  assert.ok(views.at(-1).atoms.some(a => a[0] === 101), 'backfilled lighting atom should be visible');

  // Spy on ReplayWorld.prototype.scanBackfillRows across incremental ticks & full rebuild seeks.
  const origScan = ReplayWorld.prototype.scanBackfillRows;
  let scanCalls = 0;
  ReplayWorld.prototype.scanBackfillRows = function (...args) {
    scanCalls++;
    return origScan.apply(this, args);
  };
  try {
    // Incremental advance ticks (1x / 4x playback path)
    await player.seek(1, true);
    await player.seek(2, true);
    // Cross keyframe boundary while advancing
    await player.seek(3, true);
    await player.seek(4, true);
    // Full rebuild seeks (scrubbing backward/forward)
    await player.seek(0, false);
    await player.seek(5, false);
    await player.seek(2, false);
  } finally {
    ReplayWorld.prototype.scanBackfillRows = origScan;
  }

  assert.equal(scanCalls, 0, 'seek() and playback must never rescan backfillStaticChunks via scanBackfillRows');
  const lastView = views.at(-1);
  assert.ok(lastView.atoms.some(a => a[0] === 101), 'backfilled atom remains rendered after rebuild seek');
  assert.ok(player.world.usedPlanes.has(15), 'cached backfill plane 15 must be preserved after world rebuild');
});
