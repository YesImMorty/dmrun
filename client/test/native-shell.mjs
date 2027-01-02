import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { JSDOM } from 'jsdom';
import { NativeBridge, bridgeWsUrl, readBridgeToken } from '../dist/native-bridge.js';
import {
  NativeShell,
  computeTitlebarTopInset,
  defaultSplurtChatState,
  isCorruptedTguiGeometry,
  sanitizeTguiStorageValue,
} from '../dist/native-shell.js';
import { flatten, flattenState, icons } from '../dist/sprites.js';
import { SettingsOverlay } from '../dist/settings-overlay.js';
import { SUPPORTED_LOCALES } from '../dist/i18n-locales.js';

const testDir = dirname(fileURLToPath(import.meta.url));
const clientDir = resolve(testDir, '..');
const shellHtml = readFileSync(resolve(clientDir, 'src/native-shell.html'), 'utf8');
const shellCss = readFileSync(resolve(clientDir, 'src/native-shell.css'), 'utf8');

class MockSocket {
  static OPEN = 1;
  readyState = 0;
  sent = [];
  closed = false;
  onopen = null;
  onclose = null;
  onerror = null;
  onmessage = null;
  constructor(url) {
    this.url = url;
  }
  send(data) {
    this.sent.push(JSON.parse(data));
  }
  open() {
    this.readyState = 1;
    this.onopen?.({});
  }
  receive(obj) {
    this.onmessage?.({ data: typeof obj === 'string' ? obj : JSON.stringify(obj) });
  }
  close() {
    this.readyState = 3;
    this.closed = true;
    this.onclose?.({});
  }
}

function createHarness(t, { width = 1280, height = 720, stageWidth = 820, stageHeight = 720, dpr = 1.5 } = {}) {
  globalThis.__DMRUN_NATIVE_SHELL_NO_AUTO_BOOT__ = true;
  globalThis.__DMRUN_LAUNCHER_NO_AUTO_BOOT__ = true;
  // Strip external stylesheet/script tags when constructing jsdom to avoid network fetches.
  const cleanHtml = shellHtml
    .replace(/<link\b[^>]*rel="stylesheet"[^>]*>/gi, '')
    .replace(/<script\b[^>]*src="[^"]*"[^>]*><\/script>/gi, '');
  const dom = new JSDOM(cleanHtml, {
    url: 'http://127.0.0.1:43123/native-shell.html?token=testtok123',
    pretendToBeVisual: true,
  });
  const { window } = dom;
  const { document } = window;
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: width });
  Object.defineProperty(window, 'innerHeight', { configurable: true, value: height });
  Object.defineProperty(window, 'devicePixelRatio', { configurable: true, value: dpr });

  const stage = document.getElementById('stage');
  Object.defineProperty(stage, 'clientWidth', { configurable: true, get: () => stageWidth });
  Object.defineProperty(stage, 'clientHeight', { configurable: true, get: () => stageHeight });
  stage.getBoundingClientRect = () => ({
    left: 0, top: 0, width: stageWidth, height: stageHeight, right: stageWidth, bottom: stageHeight, x: 0, y: 0, toJSON() {},
  });

  // Track frame postMessages cleanly without spinning real nested iframe contexts.
  const origCreateElement = document.createElement.bind(document);
  const frameMessages = new WeakMap();
  const canvasDraws = new WeakMap();
  document.createElement = (tag, opts) => {
    const el = origCreateElement(tag, opts);
    if (String(tag).toLowerCase() === 'iframe') {
      const inbox = [];
      const mockContentWindow = { postMessage: (data) => inbox.push(data) };
      frameMessages.set(el, inbox);
      Object.defineProperty(el, 'contentWindow', { configurable: true, get: () => mockContentWindow });
    } else if (String(tag).toLowerCase() === 'canvas') {
      const draws = [];
      canvasDraws.set(el, draws);
      el.getContext = () => ({
        canvas: el,
        globalAlpha: 1,
        globalCompositeOperation: 'source-over',
        imageSmoothingEnabled: false,
        clearRect: () => {},
        save: () => {},
        restore: () => {},
        translate: () => {},
        transform: () => {},
        setTransform: () => {},
        beginPath: () => {},
        moveTo: () => {},
        lineTo: () => {},
        stroke: () => {},
        rect: () => {},
        clip: () => {},
        drawImage: (...args) => draws.push(args),
        getImageData: (_x, _y, w, h) => ({ data: new Uint8ClampedArray(Math.max(1, w * h * 4)) }),
        putImageData: () => {},
      });
      el.toDataURL = () => 'data:image/png;base64,iVBORw0KGgo=';
    }
    return el;
  };

  let roCallback = null;
  class MockResizeObserver {
    constructor(cb) { roCallback = cb; }
    observe() {}
    disconnect() {}
  }

  const globals = {
    window,
    document,
    Element: window.Element,
    HTMLElement: window.HTMLElement,
    HTMLInputElement: window.HTMLInputElement,
    HTMLButtonElement: window.HTMLButtonElement,
    HTMLIFrameElement: window.HTMLIFrameElement,
    HTMLCanvasElement: window.HTMLCanvasElement,
    HTMLMediaElement: window.HTMLMediaElement,
    Node: window.Node,
    Event: window.Event,
    CustomEvent: window.CustomEvent,
    AbortController: window.AbortController,
    AbortSignal: window.AbortSignal,
    KeyboardEvent: window.KeyboardEvent,
    MouseEvent: window.MouseEvent,
    MessageEvent: window.MessageEvent,
    localStorage: window.localStorage,
    sessionStorage: window.sessionStorage,
    location: window.location,
    innerWidth: width,
    innerHeight: height,
    devicePixelRatio: dpr,
    ResizeObserver: MockResizeObserver,
    requestAnimationFrame: (fn) => setTimeout(() => fn(performance.now()), 0),
    cancelAnimationFrame: (id) => clearTimeout(id),
    getComputedStyle: window.getComputedStyle.bind(window),
  };
  const saved = [];
  for (const [k, v] of Object.entries(globals)) {
    saved.push([k, Object.getOwnPropertyDescriptor(globalThis, k)]);
    Object.defineProperty(globalThis, k, { configurable: true, writable: true, value: v });
  }
  const sent = [];
  const shell = new NativeShell({ doc: document, send: (msg) => sent.push(msg), autoConnect: false });

  t.after(() => {
    shell.dispose();
    dom.window.close();
    for (const [k, desc] of saved.reverse()) {
      if (desc) Object.defineProperty(globalThis, k, desc);
      else delete globalThis[k];
    }
  });

  const postFromFrame = (frame, data) => {
    window.dispatchEvent(new window.MessageEvent('message', { data, source: frame.contentWindow }));
  };

  return {
    dom,
    window,
    document,
    shell,
    sent,
    frameMessages,
    canvasDraws,
    postFromFrame,
    setStageSize(w, h) {
      stageWidth = w;
      stageHeight = h;
      roCallback?.();
    },
  };
}

const NOVA_SKIN = {
  windows: {
    mapwindow: {
      elems: [
        { id: 'mapwindow', type: 'MAIN', size: '640x480', macro: 'hotkeymode' },
        { id: 'map', type: 'MAP', pos: '0,0', size: '640x480', anchor1: '0,0', anchor2: '100,100', 'is-default': 'true' },
        {
          id: 'nova_title_browser',
          type: 'BROWSER',
          pos: '0,0',
          size: '640x480',
          anchor1: '0,0',
          anchor2: '100,100',
          'is-visible': 'true',
          'background-color': 'none',
        },
        {
          id: 'escape_menu',
          type: 'BROWSER',
          pos: '0,0',
          size: '640x480',
          anchor1: '0,0',
          anchor2: '100,100',
          'is-visible': 'false',
        },
      ],
    },
    outputwindow: {
      elems: [
        { id: 'outputwindow', type: 'MAIN' },
        { id: 'browseroutput', type: 'BROWSER', 'is-visible': 'true' },
      ],
    },
    statwindow: {
      elems: [
        { id: 'statwindow', type: 'MAIN' },
        { id: 'statbrowser', type: 'BROWSER', 'is-visible': 'false' },
      ],
    },
    tgui_window: {
      elems: [
        { id: 'tgui_window', type: 'MAIN', size: '400x600', titlebar: 'false', 'can-resize': 'true' },
        { id: 'browser', type: 'BROWSER' },
      ],
    },
    tgui_say: {
      elems: [
        { id: 'tgui_say', type: 'MAIN', size: '231x30', titlebar: 'false', 'is-visible': 'false' },
        { id: 'browser', type: 'BROWSER' },
      ],
    },
    tooltip: {
      elems: [
        { id: 'tooltip', type: 'MAIN', size: '1x1', titlebar: 'false', 'is-visible': 'false', 'is-disabled': 'true' },
        { id: 'browser', type: 'BROWSER' },
      ],
    },
    quickpanel: {
      elems: [
        { id: 'quickpanel', type: 'MAIN', title: 'Quick Panel', size: '220x120', 'is-visible': 'false' },
        { id: 'pingbtn', type: 'BUTTON', text: 'Ping', pos: '8,8', size: '80x28', command: 'say hello' },
      ],
    },
  },
  macros: {
    hotkeymode: {
      elems: [
        { id: 'macro_any', name: 'Any', command: 'KeyDown "[[*]]"' },
        { id: 'macro_esc', name: 'Escape', command: 'OpenEscapeMenu' },
      ],
    },
  },
  fonts: [],
};

test('HTML and CSS enforce transparent #stage hole and NativeBridge asset routes', () => {
  assert.match(shellHtml, /<link\s+rel="stylesheet"\s+href="\/native-shell\.css">/);
  assert.match(shellHtml, /<script\s+type="module"\s+src="\/native-shell\.js"><\/script>/);
  assert.match(shellHtml, /data-native-mode="ingame"/);
  assert.match(shellCss, /html,\s*body\s*\{[^}]*background:\s*transparent\s*!important/);
  assert.match(shellCss, /#game\s*\{[^}]*background:\s*transparent\s*!important/);
  assert.match(shellCss, /#stage\s*\{[^}]*background:\s*transparent\s*!important/);
  assert.match(shellCss, /#view\s*\{[^}]*background:\s*transparent\s*!important/);
  assert.match(shellCss, /\.overlay\s+iframe\s*\{[^}]*background:\s*transparent;\s*color-scheme:\s*light/);
  assert.match(shellCss, /\.win:not\(\.framed\)\s+iframe\s*\{[^}]*background:\s*transparent/);
});

test('NativeBridge resolves token, buffers pre-open sends, coalesces stage_rect, and reconnects', async () => {
  assert.equal(readBridgeToken('?token=abc123', ''), 'abc123');
  assert.equal(readBridgeToken('', 'foo=1; dmrun_tok=cookieTok%2B1; bar=2'), 'cookieTok+1');
  assert.equal(
    bridgeWsUrl({ protocol: 'http:', host: '127.0.0.1:9999', search: '?token=sec' }, ''),
    'ws://127.0.0.1:9999/ws?token=sec',
  );
  assert.equal(
    bridgeWsUrl({ protocol: 'https:', host: '127.0.0.1:9999', search: '' }, 'dmrun_tok=tok2'),
    'wss://127.0.0.1:9999/ws?token=tok2',
  );

  const sockets = [];
  const received = [];
  const bridge = new NativeBridge({
    url: 'ws://127.0.0.1:5000/ws?token=t1',
    reconnectDelayMs: 10,
    maxReconnectDelayMs: 30,
    createSocket: (url) => {
      const sock = new MockSocket(url);
      sockets.push(sock);
      return sock;
    },
    onMessage: (m) => received.push(m),
  });
  bridge.connect();
  assert.equal(sockets.length, 1);

  bridge.send({ t: 'stage_rect', x: 0, y: 0, w: 600, h: 400, dpr: 1, physX: 0, physY: 0, physW: 600, physH: 400 });
  bridge.send({ t: 'stage_rect', x: 0, y: 0, w: 900, h: 700, dpr: 1, physX: 0, physY: 0, physW: 900, physH: 700 });
  bridge.send({ t: 'command', text: 'say hi' });
  assert.equal(sockets[0].sent.length, 0);

  sockets[0].open();
  assert.deepEqual(
    sockets[0].sent.map((m) => m.t),
    ['shell_ready', 'stage_rect', 'command'],
  );
  assert.equal(sockets[0].sent[1].w, 900);

  sockets[0].receive('{not json');
  sockets[0].receive({ t: 'native_mode', mode: 'launcher' });
  assert.equal(received.length, 1);
  assert.equal(received[0].mode, 'launcher');

  sockets[0].close();
  await new Promise((r) => setTimeout(r, 30));
  assert.equal(sockets.length, 2);
  bridge.dispose();
  assert.equal(sockets[1].closed, true);
});

test('native_init, native_status, native_mode, stage_rect, header actions and sidebar collapse', (t) => {
  const { document, shell, sent, setStageSize } = createHarness(t, { stageWidth: 800, stageHeight: 600, dpr: 2 });

  // Initial stage_rect emitted on startup.
  const firstRect = sent.find((m) => m.t === 'stage_rect');
  assert.deepEqual(firstRect, {
    t: 'stage_rect', x: 0, y: 0, w: 800, h: 600, dpr: 2, vw: 1280, vh: 720, physX: 0, physY: 0, physW: 1600, physH: 1200,
  });

  sent.length = 0;
  shell.handleHostMessage({
    t: 'native_init',
    serverName: 'NovaSector CN',
    playerKey: 'Tester',
    locale: 'zh-Hans',
    storage: { 'custom-key': 'hello' },
  });
  assert.equal(document.getElementById('who').textContent, 'Tester');
  assert.equal(document.title, 'NovaSector CN · DMRun');
  assert.ok(sent.some((m) => m.t === 'stage_rect'));

  shell.handleHostMessage({
    t: 'native_status',
    connected: true,
    fps: 240,
    gpu: 'NVIDIA GeForce RTX 4070',
    backend: 'Dx12',
    frameMs: 0.8,
    pingMs: 14,
    protocol: 'DMRB',
  });
  assert.equal(document.getElementById('conn').className, 'dot ok');
  assert.equal(document.getElementById('gtb-metrics').hidden, true, '#gtb-metrics hidden by default when developerMode is false');
  assert.equal(document.getElementById('player-rtt').textContent, '14ms');
  assert.match(document.getElementById('player-rtt').className, /\bgood\b/);
  assert.equal(document.getElementById('gtb-settings').title, '游戏设置');

  // Enable developerMode -> #gtb-metrics reveals and renders live GPU metrics.
  shell.handleHostMessage({
    t: 'native_settings_state',
    themeMode: 'dark',
    uiScale: 1.0,
    locale: 'zh-Hans',
    playerName: 'Tester',
    preferBinaryView: true,
    developerMode: true,
    render: { preset: 'crisp_pixel', resolutionScale: 1.0, smoothCamera: true, antiAliasing: false, fogOfWar: true, radianceCascades: false, giIntensity: 1.0, vsync: true, maxFps: 60 },
    audio: { muted: false, master: 0.85, music: 0.7, sfx: 0.9, ambience: 0.65, spatialAcoustics: true, occlusionStrength: 1.0, reverbAmount: 0.35 },
    directoryMirrors: ['https://dmrun.org/api/v1/servers'],
    ssoProviders: [],
    backends: { audio: 'Rodio', webview: 'WebView2', gpu: 'NVIDIA GeForce RTX 4070', gpuBackend: 'Dx12', gpuDeviceType: 'DiscreteGpu' },
  });
  // Native shell stays unified on flat style even if an older host sends themeStyle: 'default'.
  for (const state of [{ themeStyle: 'flat' }, {}, { themeStyle: 'default' }, { themeStyle: 'neon' }]) {
    shell.handleHostMessage({ t: 'native_settings_state', ...state });
    assert.equal(document.documentElement.dataset.style, 'flat');
  }
  assert.equal(document.getElementById('gtb-metrics').hidden, false);
  assert.match(document.getElementById('gtb-metrics').textContent, /Dx12 · 240 fps · 0\.8ms/);

  // Deduplicated toolbar: #side-head must NOT repeat the 4 titlebar buttons or metrics pill.
  for (const removedId of ['btn-launcher', 'btn-reconnect', 'btn-settings', 'btn-fullscreen', 'native-metrics']) {
    assert.equal(document.getElementById(removedId), null, `#${removedId} must not be duplicated in #side-head`);
  }
  const sidePrimary = document.getElementById('side-primary');
  assert.ok(sidePrimary.querySelector('#conn'));
  assert.ok(sidePrimary.querySelector('#who'));
  assert.ok(sidePrimary.querySelector('#player-rtt'));
  assert.ok(sidePrimary.querySelector('#input-mode'));
  assert.ok(sidePrimary.querySelector('#side-toggle'));

  sent.length = 0;
  setStageSize(960, 700);
  assert.deepEqual(sent.find((m) => m.t === 'stage_rect'), {
    t: 'stage_rect', x: 0, y: 0, w: 960, h: 700, dpr: 2, vw: 1280, vh: 720, physX: 0, physY: 0, physW: 1920, physH: 1400,
  });

  // Titlebar buttons -> native_action (Settings opens WebView drawer, NEVER legacy egui toggle_settings).
  sent.length = 0;
  document.getElementById('gtb-launcher').click();
  document.getElementById('gtb-reconnect').click();
  document.getElementById('gtb-fullscreen').click();
  document.getElementById('gtb-metrics').click();
  document.getElementById('gtb-settings').click();
  assert.deepEqual(
    sent.filter((m) => m.t === 'native_action').map((m) => m.action),
    ['open_launcher_window', 'reconnect', 'fullscreen', 'toggle_f3', 'set_telemetry_stream'],
  );
  assert.equal(sent.some((m) => m.t === 'native_action' && m.action === 'toggle_settings'), false);
  assert.equal(shell.settingsOverlay.isOpen, true);
  assert.equal(document.getElementById('performance-hud').hidden, false);

  // Fullscreen hover reveal shows #game-titlebar.fs-reveal and F11 exits fullscreen cleanly.
  assert.equal(document.body.dataset.windowFullscreen, 'true');
  document.getElementById('fullscreen-hotzone').dispatchEvent(new document.defaultView.MouseEvent('mouseenter'));
  assert.equal(document.getElementById('game-titlebar').classList.contains('fs-reveal'), true);
  document.getElementById('game-titlebar').dispatchEvent(new document.defaultView.MouseEvent('mouseleave'));
  assert.equal(document.getElementById('game-titlebar').classList.contains('fs-reveal'), false);

  // Closing settings overlay stops telemetry streaming.
  sent.length = 0;
  shell.settingsOverlay.close();
  assert.deepEqual(
    sent.filter((m) => m.t === 'native_action'),
    [{ t: 'native_action', action: 'set_telemetry_stream', payload: { enabled: false } }],
  );

  // F11 keyboard shortcut toggles fullscreen back off.
  sent.length = 0;
  document.defaultView.dispatchEvent(new document.defaultView.KeyboardEvent('keydown', { code: 'F11', key: 'F11', bubbles: true }));
  assert.equal(document.body.dataset.windowFullscreen, 'false');
  assert.equal(sent.some((m) => m.t === 'native_action' && m.action === 'fullscreen'), true);

  // Sidebar collapse triggers fresh stage_rect.
  sent.length = 0;
  document.getElementById('side-toggle').click();
  assert.equal(document.getElementById('side').classList.contains('collapsed'), true);
  assert.ok(sent.some((m) => m.t === 'stage_rect'));

  // Launcher mode hides shell.
  shell.handleHostMessage({ t: 'native_mode', mode: 'launcher' });
  assert.equal(document.body.dataset.nativeMode, 'launcher');
  shell.handleHostMessage({ t: 'native_mode', mode: 'ingame' });
  assert.equal(document.body.dataset.nativeMode, 'ingame');
});

test('skin installs nova_title_browser & escape_menu overlays with controlBox and blur', (t) => {
  const { document, shell, sent, postFromFrame } = createHarness(t, { stageWidth: 820, stageHeight: 720 });
  shell.handleHostMessage({ t: 'native_status', connected: true, backend: 'Dx12', fps: 144 });
  shell.handleHostMessage({ t: 'skin', skin: NOVA_SKIN });
  shell.handleHostMessage({ t: 'cache_scope', id: '11111111-2222-3333-4444-555555555555' });

  // Macro mode comes from the skin's ANY macro, independent of the host locale.
  shell.handleHostMessage({ t: 'locale', locale: 'en' });
  assert.equal(document.getElementById('input-mode').textContent, 'Game macros');
  shell.handleHostMessage({ t: 'locale', locale: 'zh-Hans' });
  assert.equal(document.getElementById('input-mode').textContent, '游戏宏');

  shell.handleHostMessage({
    t: 'browse',
    options: 'window=nova_title_browser',
    html: '<html><body><div id="lobby">TG_LOBBY</div></body></html>',
  });
  const lobby = shell.windows.get('nova_title_browser');
  assert.ok(lobby);
  assert.equal(lobby.box.parentElement, document.getElementById('overlays'));
  assert.equal(lobby.box.style.width, '820px');
  assert.equal(lobby.box.style.height, '720px');
  assert.equal(lobby.box.classList.contains('overlay-blur'), true);
  assert.match(lobby.frame.srcdoc, /\/cache\/11111111-2222-3333-4444-555555555555\//);

  // Escape menu overlay triggers ESCAPE skin macro via dmrunEscape.
  shell.handleHostMessage({
    t: 'browse',
    options: 'window=escape_menu',
    html: '<html><body>Escape Menu</body></html>',
  });
  shell.handleHostMessage({ t: 'winset', control: 'escape_menu', params: 'is-visible=true' });
  const escWin = shell.windows.get('escape_menu');
  assert.ok(escWin);
  assert.equal(shell.shown(escWin), true);
  assert.equal(escWin.box.classList.contains('overlay-blur'), true);
  shell.handleHostMessage({ t: 'native_disconnected', intentional: true });
  assert.equal(escWin.box.classList.contains('overlay-blur'), false);
  shell.handleHostMessage({ t: 'native_session_connected' });
  assert.equal(escWin.box.classList.contains('overlay-blur'), true);

  sent.length = 0;
  postFromFrame(escWin.frame, { dmrunDocumentLoaded: 1 });
  postFromFrame(escWin.frame, { dmrunEscape: true, generation: 1 });
  assert.deepEqual(sent.find((m) => m.t === 'command'), { t: 'command', text: 'OpenEscapeMenu' });

  // Hiding overlay removes blur & hides box.
  shell.handleHostMessage({ t: 'winset', control: 'nova_title_browser', params: 'is-visible=false' });
  assert.equal(shell.shown(lobby), false);
  assert.equal(lobby.box.classList.contains('overlay-blur'), false);
});

test('docked browseroutput and statbrowser handshake, output queue, and cmdbar hiding', (t) => {
  const { document, shell, frameMessages, postFromFrame } = createHarness(t);
  shell.handleHostMessage({ t: 'skin', skin: NOVA_SKIN });

  shell.handleHostMessage({ t: 'browse', options: 'window=browseroutput', html: '<html><body>tgui-chat</body></html>' });
  shell.handleHostMessage({ t: 'browse', options: 'window=statbrowser', html: '<html><body>tgui-stat</body></html>' });

  const chat = shell.windows.get('browseroutput');
  const stat = shell.windows.get('statbrowser');
  assert.equal(chat.docked, 'chat');
  assert.equal(stat.docked, 'stat');
  assert.equal(shell.shown(chat), false);
  assert.equal(shell.shown(stat), false);

  // Queue output before document loads.
  shell.handleHostMessage({ t: 'output', control: 'browseroutput:output', text: 'Welcome aboard' });
  assert.equal(frameMessages.get(chat.frame).length, 0);

  // Loaded: flushes queued outputs.
  postFromFrame(chat.frame, { dmrunDocumentLoaded: 1 });
  assert.ok(frameMessages.get(chat.frame).some((m) => m.dmrunOutput?.func === 'output' && m.dmrunOutput.text === 'Welcome aboard'));

  // Statbrowser becomes visible immediately on document load, hiding fallback #verbs.
  postFromFrame(stat.frame, { dmrunDocumentLoaded: 1 });
  assert.equal(shell.shown(stat), true);
  assert.equal(document.getElementById('verbs').style.display, 'none');

  // Chat becomes visible on ready topic, and hides #cmdbar when reporting own input.
  postFromFrame(chat.frame, { dmrunTopic: '?tgui=1&type=ready', generation: 1 });
  assert.equal(shell.shown(chat), true);
  assert.equal(document.getElementById('out').style.display, 'none');

  assert.equal(document.getElementById('cmdbar').hidden, false);
  postFromFrame(chat.frame, { dmrunCommandInput: true, generation: 1 });
  assert.equal(document.getElementById('cmdbar').hidden, true);
});

test('back-to-back statbrowser/browseroutput browse reloads replace iframe so gen 2 commits cleanly', (t) => {
  const { document, shell, sent, frameMessages, postFromFrame } = createHarness(t);
  shell.handleHostMessage({ t: 'skin', skin: NOVA_SKIN });
  shell.handleHostMessage({ t: 'verbs', list: ['abandon_mob', 'say_verb', 'vote'] });

  // Simulate TG/SPLURT initial flush: refresh_tgui sends blank gen 1 shells, then
  // stat_panel.initialize() and tgui_panel.initialize() immediately send gen 2.
  shell.handleHostMessage({
    t: 'browse',
    options: 'window=statbrowser;file=statbrowser.html;titlebar=0',
    html: '<html><body>blank-stat-1</body></html>',
  });
  shell.handleHostMessage({
    t: 'browse',
    options: 'window=browseroutput;file=browseroutput.html;titlebar=0',
    html: '<html><body>blank-chat-1</body></html>',
  });
  const stat = shell.windows.get('statbrowser');
  const chat = shell.windows.get('browseroutput');
  const statFrame1 = stat.frame;
  const chatFrame1 = chat.frame;

  shell.handleHostMessage({
    t: 'browse',
    options: 'window=statbrowser;file=statbrowser.html;titlebar=0',
    html: '<html><body><div class="stat-container">real-stat-2</div></body></html>',
  });
  shell.handleHostMessage({
    t: 'browse',
    options: 'window=browseroutput;file=browseroutput.html;titlebar=0',
    html: '<html><body><div id="react-root">real-chat-2</div></body></html>',
  });

  // Old iframes must be detached and replaced so Chromium cannot commit gen 1 over gen 2.
  assert.notEqual(stat.frame, statFrame1);
  assert.notEqual(chat.frame, chatFrame1);
  assert.equal(statFrame1.parentElement, null);
  assert.equal(chatFrame1.parentElement, null);
  assert.equal(stat.frame.parentElement, stat.box);
  assert.equal(chat.frame.parentElement, chat.box);
  assert.equal(chat.frame.getAttribute('allow'), 'focus-without-user-activation *');
  assert.match(stat.frame.srcdoc, /window\.__dmrunDocument=2/);
  assert.match(stat.frame.srcdoc, /real-stat-2/);
  assert.match(chat.frame.srcdoc, /window\.__dmrunDocument=2/);
  assert.match(chat.frame.srcdoc, /real-chat-2/);

  // Stale messages from superseded gen 1 frames are ignored.
  sent.length = 0;
  postFromFrame(statFrame1, { dmrunCall: 'byond://?type=ready&tgui=1&window_id=statbrowser', generation: 1 });
  postFromFrame(statFrame1, { dmrunDocumentLoaded: 1 });
  assert.equal(shell.shown(stat), false);
  assert.equal(document.getElementById('verbs').style.display, '');
  assert.equal(sent.filter((m) => m.t === 'topic').length, 0);

  // Queue output before gen 2 loads, then confirm gen 2 ready + load hides #verbs and flushes.
  shell.handleHostMessage({ t: 'output', control: 'statbrowser:update', text: 'init_verbs_payload' });
  assert.equal(frameMessages.get(stat.frame).length, 0);

  postFromFrame(stat.frame, { dmrunCall: 'byond://?type=ready&payload=&tgui=1&window_id=statbrowser', generation: 2 });
  assert.equal(shell.shown(stat), true);
  assert.equal(document.getElementById('verbs').style.display, 'none');
  assert.ok(sent.some((m) => m.t === 'topic' && m.href.includes('window_id=statbrowser') && m.href.includes('type=ready')));

  postFromFrame(stat.frame, { dmrunDocumentLoaded: 2 });
  assert.ok(frameMessages.get(stat.frame).some((m) => m.dmrunOutput?.func === 'update' && m.dmrunOutput.text === 'init_verbs_payload'));

  postFromFrame(chat.frame, { dmrunCall: 'byond://?type=ready&payload=&tgui=1&window_id=browseroutput', generation: 2 });
  postFromFrame(chat.frame, { dmrunDocumentLoaded: 2 });
  assert.equal(shell.shown(chat), true);
  assert.equal(document.getElementById('out').style.display, 'none');

  // Floating window restoreButton focuses the replaced frame after reload.
  shell.handleHostMessage({ t: 'browse', options: 'window=reloaded_win;size=300x200', html: '<p>v1</p>' });
  const rw = shell.windows.get('reloaded_win');
  const rwFrame1 = rw.frame;
  shell.handleHostMessage({ t: 'browse', options: 'window=reloaded_win;size=300x200', html: '<p>v2</p>' });
  assert.notEqual(rw.frame, rwFrame1);
  assert.equal(rw.frame.style.width, rwFrame1.style.width);
  shell.handleHostMessage({ t: 'winset', control: 'reloaded_win', params: 'is-minimized=true' });
  let focused = false;
  rw.frame.focus = () => { focused = true; };
  rw.restoreButton.click();
  assert.equal(focused, true);
});

test('asset_cache_browser probe, passive Tooltip, tgui-window clone/winset/winget, and hubStorage', (t) => {
  const { shell, sent, frameMessages, postFromFrame } = createHarness(t);
  shell.handleHostMessage({ t: 'skin', skin: NOVA_SKIN });
  shell.handleHostMessage({
    t: 'native_init',
    storage: { 'corrupt-win': '{"pos":[999999,10],"size":[300,200]}', 'saved-pref': '"ok"' },
  });

  // asset_cache arrival probe confirms immediately without creating a visible window.
  sent.length = 0;
  shell.handleHostMessage({
    t: 'browse',
    options: 'window=asset_cache_browser',
    html: '<script>window.location="byond://?asset_cache_confirm_arrival=77";</script>',
  });
  assert.deepEqual(sent, [{ t: 'topic', href: '?asset_cache_confirm_arrival=77', window: 'asset_cache_browser' }]);
  assert.equal(shell.windows.has('asset_cache_browser'), false);

  // Passive Tooltip never intercepts pointer events and gets tooltip fonts on load.
  shell.handleHostMessage({ t: 'browse', options: 'window=tooltip;size=220x80', html: '<div id="wrap" class="wrap"><div id="content" class="content">Tip</div></div>' });
  shell.handleHostMessage({ t: 'winset', control: 'tooltip', params: 'is-visible=true;pos=40,50' });
  const tip = shell.windows.get('tooltip');
  assert.ok(tip);
  assert.equal(tip.box.inert, true);
  assert.equal(tip.box.style.pointerEvents, 'none');
  assert.equal(tip.box.style.width, '220px');
  assert.equal(tip.box.style.height, '80px');
  assert.equal(tip.box.style.overflow, 'hidden');
  assert.equal(tip.frame.style.width, '999px');
  assert.equal(tip.frame.style.height, '999px');
  shell.handleHostMessage({ t: 'winset', control: 'tooltip', params: 'size=75x30' });
  assert.equal(tip.box.style.width, '75px');
  assert.equal(tip.box.style.height, '30px');
  assert.equal(tip.frame.style.width, '999px');
  assert.equal(tip.frame.style.height, '999px');
  shell.handleHostMessage({ t: 'winset', control: 'tooltip', params: 'size=1100x400' });
  assert.equal(tip.box.style.width, '1100px');
  assert.equal(tip.box.style.height, '400px');
  assert.equal(tip.frame.style.width, '1100px');
  assert.equal(tip.frame.style.height, '999px');
  postFromFrame(tip.frame, { dmrunDocumentLoaded: 1 });
  assert.ok(frameMessages.get(tip.frame).some((m) => typeof m.dmrunTooltipFonts === 'string'));

  // Floating TGUI window pool via winclone + browse + byond://winset/winget.
  shell.handleHostMessage({ t: 'winclone', src: 'tgui_window', id: 'tgui-window-1' });
  shell.handleHostMessage({ t: 'browse', options: 'window=tgui-window-1;file=tgui.html;size=500x400', html: '<html><body>TGUI</body></html>' });
  const tgui = shell.windows.get('tgui-window-1');
  assert.ok(tgui);
  assert.equal(tgui.selfManaged, true);
  assert.equal(shell.shown(tgui), false);

  postFromFrame(tgui.frame, { dmrunDocumentLoaded: 1 });
  sent.length = 0;
  postFromFrame(tgui.frame, { dmrunCall: 'byond://winset?id=tgui-window-1&is-visible=true&pos=120,90&size=520x410', generation: 1, geometrySequence: 2 });
  assert.equal(shell.shown(tgui), true);
  assert.ok(sent.some((m) => m.t === 'winset_sync' && m.control === 'tgui-window-1'));

  // Out-of-order stale geometrySequence is ignored.
  const beforePos = tgui.box.style.transform;
  postFromFrame(tgui.frame, { dmrunCall: 'byond://winset?id=tgui-window-1&pos=10,10', generation: 1, geometrySequence: 1 });
  assert.equal(tgui.box.style.transform, beforePos);

  // byond://winget replies via dmrunCallback; server winget replies via winget_reply.
  postFromFrame(tgui.frame, { dmrunCall: 'byond://winget?id=&property=hwmode,dpi&callback=cb1', generation: 1 });
  const cbMsg = frameMessages.get(tgui.frame).find((m) => m.dmrunCallback?.name === 'cb1');
  assert.deepEqual(cbMsg?.dmrunCallback?.value, { hwmode: true, dpi: 1 });

  sent.length = 0;
  shell.handleHostMessage({ t: 'winget', id: 55, controls: ['tgui-window-1', ''], props: ['is-visible', 'hwmode'] });
  const wgReply = sent.find((m) => m.t === 'winget_reply' && m.id === 55);
  assert.equal(wgReply.values['tgui-window-1.is-visible'], 'true');
  assert.equal(wgReply.values['.hwmode'], 'true');

  // hubStorage: SPLURT v5 chat-state seed, corrupt geometry cleanup, and persistence messages.
  sent.length = 0;
  postFromFrame(tgui.frame, { dmrunStorage: { id: 1, op: 'get', key: 'panel-chat-state' }, generation: 1 });
  const chatSeedReply = frameMessages.get(tgui.frame).find((m) => m.dmrunStorageReply?.id === 1);
  const parsedSeed = JSON.parse(chatSeedReply.dmrunStorageReply.value);
  assert.equal(parsedSeed.version, 5);
  assert.equal(parsedSeed.pageById.main.acceptedTypes.localchat, true);

  postFromFrame(tgui.frame, { dmrunStorage: { id: 2, op: 'get', key: 'corrupt-win' }, generation: 1 });
  const corruptReply = frameMessages.get(tgui.frame).find((m) => m.dmrunStorageReply?.id === 2);
  assert.equal(corruptReply.dmrunStorageReply.value, null);
  assert.ok(sent.some((m) => m.t === 'storage_remove' && m.key === 'corrupt-win'));

  postFromFrame(tgui.frame, { dmrunStorage: { id: 3, op: 'set', key: 'win-geom', value: '{"pos":[50,60],"size":[300,250]}' }, generation: 1 });
  assert.ok(sent.some((m) => m.t === 'storage_set' && m.key === 'win-geom'));

  postFromFrame(tgui.frame, { dmrunStorage: { id: 4, op: 'clear' }, generation: 1 });
  assert.ok(sent.some((m) => m.t === 'storage_clear'));

  assert.equal(isCorruptedTguiGeometry('{"pos":[50000,0]}'), true);
  assert.equal(isCorruptedTguiGeometry('{"pos":[50,60],"size":[300,250]}'), false);
  const clamped = JSON.parse(sanitizeTguiStorageValue('{"pos":[5000,5000],"size":[300,200]}', 1000, 800));
  assert.deepEqual(clamped, { pos: [700, 600], size: [300, 200] });
  assert.equal(JSON.parse(defaultSplurtChatState()).version, 5);
});

test('secondary map (<ByondUi type=map> / character_preview_map) mounts canvas and draws native_submap_ops', (t) => {
  const { shell, canvasDraws } = createHarness(t);
  shell.handleHostMessage({ t: 'skin', skin: NOVA_SKIN });
  shell.handleHostMessage({ t: 'winclone', src: 'tgui_window', id: 'tgui-window-2' });
  shell.handleHostMessage({ t: 'browse', options: 'window=tgui-window-2;file=tgui.html', html: '<html><body>Prefs</body></html>' });
  shell.handleHostMessage({ t: 'winset', control: 'tgui-window-2', params: 'is-visible=true' });

  shell.handleHostMessage({
    t: 'winset',
    control: 'character_preview_map',
    params: 'parent=tgui-window-2;type=map;pos=16,32;size=192x192;is-visible=true',
  });
  const sub = shell.subMaps.get('character_preview_map');
  assert.ok(sub);
  assert.equal(sub.canvas.className, 'submap');
  assert.equal(sub.canvas.width, 192);
  assert.equal(sub.canvas.height, 192);
  assert.equal(sub.canvas.style.left, '16px');
  assert.equal(sub.canvas.style.top, '32px');

  // Seed mock loaded icon so drawSubMaps renders synchronously.
  const iconPath = 'icons/mob/human_test_preview.dmi';
  const mockImg = { width: 32, height: 32, naturalWidth: 32, naturalHeight: 32 };
  icons.set(iconPath, {
    img: mockImg,
    meta: { w: 32, h: 32, cols: 1, states: { body: { i: 0, d: 1, f: 1, delays: [1] } } },
  });
  t.after(() => icons.delete(iconPath));

  shell.handleHostMessage({
    t: 'native_submap_ops',
    maps: {
      character_preview_map: {
        width: 32,
        height: 32,
        iconSize: 32,
        ops: [
          {
            id: 1001,
            icon: iconPath,
            state: 'body',
            dir: 2,
            plane: 0,
            layer: 4,
            sub: 0,
            seq: 0,
            tx: 0,
            ty: 0,
            px: 0,
            py: 0,
            alpha: 1,
            colors: [],
            blend: 1,
            abs: [0, 0],
            mo: 1,
            screen: true,
          },
        ],
      },
    },
  });
  shell.drawSubMaps(performance.now());
  assert.ok(canvasDraws.get(sub.canvas).length >= 1);

  // Detach removes canvas cleanly.
  shell.handleHostMessage({ t: 'winset', control: 'character_preview_map', params: 'parent=' });
  assert.equal(shell.subMaps.has('character_preview_map'), false);
});

test('native submaps fit loaded canvas frames through repeated size changes (#213)', (t) => {
  const { shell } = createHarness(t);
  shell.handleHostMessage({ t: 'skin', skin: NOVA_SKIN });
  shell.handleHostMessage({ t: 'winclone', src: 'tgui_window', id: 'prefs' });
  shell.handleHostMessage({ t: 'browse', options: 'window=prefs;file=tgui.html', html: '<html><body>Prefs</body></html>' });
  shell.handleHostMessage({ t: 'winset', control: 'prefs', params: 'is-visible=true' });
  shell.handleHostMessage({ t: 'winset', control: 'avatar', params: 'parent=prefs;type=map;pos=10,12;size=192x192;is-visible=true' });
  const { canvas } = shell.subMaps.get('avatar');
  const ctx = canvas.getContext('2d');
  canvas.getContext = () => ctx;
  const base = { id: 23, dir: 2, state: '', plane: 0, layer: 0, sub: 0, tx: 0, ty: 0, px: 0, py: 0,
    alpha: 1, colors: [], blend: 1, abs: [0, 0], mo: 1, screen: true };
  for (const size of [32, 64, 96, 64, 32]) {
    const path = 'icons/test/canvas' + size + '.dmi';
    icons.set(path, { img: {}, meta: { w: size, h: size, cols: 1, states: { '': { o: 0, f: 1, d: 1 } } } });
    t.after(() => icons.delete(path));
    const transforms = [], clips = [];
    ctx.setTransform = (...m) => transforms.push(m);
    ctx.rect = (...rect) => clips.push(rect);
    shell.handleHostMessage({ t: 'native_submap_ops', maps: { avatar: { width: 32, height: 32, iconSize: 32,
      ops: [{ ...base, icon: path, submapRoot: true, seq: 1 },
        { ...base, icon: 'icons/test/canvas32.dmi', px: (size - 32) / 2, seq: 2 }] } } });
    shell.drawSubMaps(performance.now());
    assert.ok(transforms.some(m => m[0] === 192 / size && m[3] === 192 / size));
    assert.deepEqual(clips, [[0, 0, size, size]]);
  }
});

test('character_preview_map stays aligned across reopen cycles, reflow/scroll dmrunSubmap sync, and frame reload (#178)', (t) => {
  const { window, shell } = createHarness(t);
  shell.handleHostMessage({ t: 'skin', skin: NOVA_SKIN });
  shell.handleHostMessage({ t: 'winclone', src: 'tgui_window', id: 'tgui-window-9' });
  shell.handleHostMessage({ t: 'browse', options: 'window=tgui-window-9;file=tgui.html', html: '<html><body>Prefs</body></html>' });
  const win = shell.windows.get('tgui-window-9');
  assert.ok(win);

  // Repeated open -> reflow -> scroll clip -> close cycles must never accumulate downward offset.
  for (let cycle = 0; cycle < 3; cycle++) {
    const id = `character_preview_[0x2000100${cycle}]`;
    shell.handleHostMessage({ t: 'winset', control: 'tgui-window-9', params: 'is-visible=true;size=920x780' });
    shell.handleHostMessage({
      t: 'winset',
      control: id,
      params: 'parent=tgui-window-9.browser;type=map;pos=12,180;size=272x272;is-visible=true',
    });
    const sub = shell.subMaps.get(id);
    assert.ok(sub, `cycle ${cycle} must mount submap`);
    assert.equal(sub.parent, 'tgui-window-9');
    assert.equal(sub.canvas.style.left, '12px');
    assert.equal(sub.canvas.style.top, '180px');

    // Simulate iframe BRIDGE reporting layout shift + scroll clip via dmrunSubmap.
    const gen = 1;
    window.dispatchEvent(new window.MessageEvent('message', {
      source: win.frame.contentWindow,
      data: {
        generation: gen,
        dmrunSubmap: { id, pos: [12, 164], size: [272, 272], visible: true, clip: [14, 0, 0, 0] },
      },
    }));
    assert.equal(sub.canvas.style.top, '164px');
    assert.equal(sub.canvas.style.clipPath, 'inset(14px 0px 0px 0px)');
    assert.equal(sub.canvas.hidden, false);

    // Detach on close.
    shell.handleHostMessage({ t: 'winset', control: id, params: 'parent=' });
    assert.equal(shell.subMaps.has(id), false);
    assert.equal(sub.canvas.isConnected, false);
    shell.handleHostMessage({ t: 'winset', control: 'tgui-window-9', params: 'is-visible=false' });
  }

  // Reloading window HTML clears any stale submaps attached to that window.
  shell.handleHostMessage({
    t: 'winset',
    control: 'character_preview_stale',
    params: 'parent=tgui-window-9;type=map;pos=10,20;size=100x100',
  });
  assert.equal(shell.subMaps.has('character_preview_stale'), true);
  shell.handleHostMessage({ t: 'browse', options: 'window=tgui-window-9;file=tgui.html', html: '<html><body>Fresh</body></html>' });
  assert.equal(shell.subMaps.has('character_preview_stale'), false);
});

test('native shell :map right-click parity ignores secondary MAP defaults (#179) and allows 160px sidebar (#181)', (t) => {
  const { document, shell } = createHarness(t);
  shell.handleHostMessage({
    t: 'skin',
    skin: {
      windows: {
        map_screen: {
          elems: [
            { id: 'map_screen', type: 'MAIN', size: '640x480' },
            { id: 'map', type: 'MAP', 'is-default': 'true', 'right-click': 'true' },
          ],
        },
        preferences_window: {
          elems: [
            { id: 'preferences_window', type: 'MAIN', size: '960x780' },
            { id: 'map', type: 'MAP', 'right-click': 'false' },
          ],
        },
      },
    },
  });
  assert.equal(shell.skinWinget('map', 'right-click'), 'true');
  assert.equal(shell.skinWinget(':map', 'right-click'), 'true');
  assert.equal(shell.skinWinget('map_screen.map', 'right-click'), 'true');
  shell.handleHostMessage({ t: 'winset', control: '', params: ':map.right-click=false' });
  assert.equal(shell.skinWinget('map', 'right-click'), 'false');
  shell.handleHostMessage({ t: 'winset', control: ':map', params: 'right-click=true' });
  assert.equal(shell.skinWinget('map_screen.map', 'right-click'), 'true');

  // Sidebar shrinks cleanly down to 160px.
  const vsplit = document.getElementById('vsplit');
  assert.equal(vsplit.getAttribute('aria-valuemin'), '160');
  shell.setSidebarWidth(160);
  assert.equal(document.getElementById('side').style.width, '160px');
  shell.setSidebarWidth(100);
  assert.equal(document.getElementById('side').style.width, '160px');
});

test('focusing chat releases initial body-targeted movement before the first map click', (t) => {
  const { window, document, sent } = createHarness(t);
  for (const [code, key] of [['AltLeft', 'Alt'], ['KeyW', 'w']]) {
    document.body.dispatchEvent(new window.KeyboardEvent('keydown', { code, key, altKey: true, bubbles: true }));
  }
  document.getElementById('cmd').focus();
  assert.deepEqual(sent.filter(m => m.t === 'map_key').map(m => [m.kind, m.code]), [
    ['down', 'AltLeft'], ['down', 'KeyW'], ['up', 'AltLeft'], ['up', 'KeyW'],
  ]);
});

test('map walking forwards Alt + physical WASD, releases on blur and excludes unbound AltGr and Meta', (t) => {
  const { window, document, shell, sent } = createHarness(t);
  const view = document.getElementById('view');
  view.focus();
  const press = (code, key, modifiers, altGraph = false) => {
    const event = new window.KeyboardEvent('keydown', { code, key, bubbles: true, ...modifiers });
    if (altGraph) Object.defineProperty(event, 'getModifierState', { value: name => name === 'AltGraph' });
    view.dispatchEvent(event);
  };
  const keys = () => sent.filter(m => m.t === 'map_key').map(m => [m.kind, m.code, m.alt]);
  press('AltRight', 'AltGraph', { altKey: true });
  press('KeyW', 'ł', { altKey: true }, true);
  press('KeyA', 'æ', {}, true);
  press('KeyD', 'd', { metaKey: true });
  press('ArrowUp', 'ArrowUp', { metaKey: true });
  assert.deepEqual(keys(), []);

  press('AltLeft', 'Alt', { altKey: true });
  press('KeyW', 'Dead', { altKey: true });
  window.dispatchEvent(new window.Event('blur'));
  view.dispatchEvent(new window.KeyboardEvent('keyup', { code: 'KeyW', key: 'w', bubbles: true }));
  assert.deepEqual(keys(), [
    ['down', 'AltLeft', true], ['down', 'KeyW', true],
    ['up', 'AltLeft', false], ['up', 'KeyW', false],
  ]);

  shell.handleHostMessage({ t: 'skin', skin: NOVA_SKIN });
  sent.length = 0;
  press('KeyW', 'ł', { altKey: true }, true);
  assert.deepEqual(keys(), [['down', 'KeyW', true]], 'Any macro still receives the key');
});

test('only a live, focused self-managed TGUI bridges Alt, leaving direction commands to the frame', (t) => {
  const { window, document, shell, sent, postFromFrame } = createHarness(t);
  shell.handleHostMessage({ t: 'skin', skin: NOVA_SKIN });
  const open = (id) => {
    shell.browse('window=' + id + ';is-visible=true', '<div>game</div>');
    const w = shell.windows.get(id);
    postFromFrame(w.frame, { dmrunDocumentLoaded: 1 });
    return w;
  };
  const plain = open('other');
  const w = open('tgui-window-1');
  const second = open('tgui-window-2');
  const down = { dmrunWalk: true, generation: 1 };
  const up = { dmrunWalk: false, generation: 1 };
  const keys = () => sent.filter(m => m.t === 'map_key' || m.t === 'command');
  sent.length = 0;
  w.frame.focus();
  postFromFrame(w.frame, down); // no session
  shell.handleHostMessage({ t: 'native_status', connected: true });
  plain.frame.focus();
  postFromFrame(plain.frame, down);
  postFromFrame(w.frame, down);
  w.frame.focus();
  postFromFrame(document.createElement('iframe'), down);
  postFromFrame(w.frame, { dmrunWalk: true });
  postFromFrame(w.frame, { ...down, generation: 2 });
  postFromFrame(w.frame, { ...down, dmrunWalk: 'true' });
  postFromFrame(w.frame, { ...down, dmrunCall: 'byond://winset?command=malformed' });
  const modal = document.createElement('dialog');
  modal.open = true;
  document.body.append(modal);
  postFromFrame(w.frame, down);
  modal.remove();
  w.frame.inert = true;
  postFromFrame(w.frame, down);
  w.frame.inert = false;
  w.box.inert = true;
  postFromFrame(w.frame, down);
  w.box.inert = false;
  document.getElementById('cmd').dispatchEvent(new window.CompositionEvent('compositionstart'));
  postFromFrame(w.frame, down);
  document.dispatchEvent(new window.CompositionEvent('compositionend'));
  assert.deepEqual(keys(), []);

  postFromFrame(w.frame, down);
  postFromFrame(w.frame, down);
  postFromFrame(second.frame, up);
  postFromFrame(w.frame, { ...up, generation: 0 });
  postFromFrame(w.frame, { dmrunCall: 'byond://winset?command=KeyDown%20%22A%22%200%200%200%200', generation: 1 });
  w.box.classList.add('win-hidden');
  postFromFrame(w.frame, up); // releases are valid even after hiding
  postFromFrame(w.frame, up);
  postFromFrame(w.frame, down);
  assert.deepEqual(keys(), [
    { t: 'map_key', kind: 'down', code: 'AltLeft', key: 'Alt', shift: false, ctrl: false, alt: true, repeat: false },
    { t: 'command', text: 'KeyDown "A" 0 0 0 0' },
    { t: 'map_key', kind: 'up', code: 'AltLeft', key: 'Alt', shift: false, ctrl: false, alt: false, repeat: false },
  ]);
});

test('held TGUI directions end once, before a frame is closed or replaced, never in the next session', t => {
  const { shell, sent, postFromFrame } = createHarness(t);
  const send = command => ({ dmrunCall: 'byond://winset?command=' + encodeURIComponent(command), generation: 1 });
  const open = (id, generation = 1) => {
    shell.browse('window=' + id + ';is-visible=true', '<div>Panel</div>');
    const frame = shell.windows.get(id).frame;
    postFromFrame(frame, { dmrunDocumentLoaded: generation });
    frame.focus();
    return frame;
  };
  shell.handleHostMessage({ t: 'native_session_connected' });
  const args = ' [[*]] [[map.mouse-pos]] [[map.size]]';
  shell.macros.set('ANY', { control: 'down', command: 'KeyDown' + args });
  shell.macros.set('ANY+UP', { control: 'up', command: 'KeyUp' + args });
  const commands = () => sent.filter(m => m.t === 'command').map(m => m.text);
  const id = 'tgui-window-1';
  const down = 'KeyDown "A" 0 0 0 0', up = 'KeyUp "A" 0 0 0 0';
  const first = open(id);
  postFromFrame(first, send(down));
  postFromFrame(first, { dmrunReleaseDirections: true, generation: 2 });
  assert.deepEqual(commands(), [down]);
  const next = open(id, 2);
  assert.deepEqual(commands(), [down, up]);
  postFromFrame(first, send(up));
  const post = command => postFromFrame(next, { ...send(command), generation: 2 });
  post(down);
  postFromFrame(next, { dmrunReleaseDirections: true, generation: 2 });
  post(up); // tgui-core's delayed window-blur release
  post(down);
  post(up); // normal TGUI input-focus release, before teardown
  post('KeyDown F 0 0 0 0');
  post('KeyDown W 1 2 3 4');
  post('KeyDown D 0 0 0 0');
  shell.closeWindow(id);
  assert.deepEqual(commands(), [down, up, down, up, down, up, 'KeyDown F 0 0 0 0',
    'KeyDown W 1 2 3 4', 'KeyDown D 0 0 0 0', 'KeyUp D 0 0 0 0']);
  const old = open(id);
  postFromFrame(old, send(down));
  shell.handleHostMessage({ t: 'native_disconnected', intentional: true });
  shell.handleHostMessage({ t: 'native_session_connected' });
  postFromFrame(old, send(up));
  shell.closeWindow(id);
  assert.equal(commands().at(-1), down);
  const other = open(id);
  shell.macros.set('ANY+UP', { control: 'up', command: 'Other [[*]]' });
  postFromFrame(other, send(down));
  shell.closeWindow(id);
  assert.deepEqual(commands().slice(-2), [down, down], 'custom verbs receive no fabricated release');
});

test('TGUI walk ownership ends on focus loss, replacement, hide, disconnect, session reset or disposal', (t) => {
  const { window, document, shell, sent, postFromFrame } = createHarness(t);
  const id = 'tgui-window-1';
  const open = () => {
    shell.browse('window=' + id + ';is-visible=true', '<div>game</div>');
    return shell.windows.get(id);
  };
  const status = connected => shell.handleHostMessage({ t: 'native_status', connected });
  status(true);
  const w = open();
  const first = w.frame;
  postFromFrame(first, { dmrunDocumentLoaded: 1 });
  const keys = () => sent.filter(m => m.t === 'map_key').map(m => m.kind);
  const hold = (frame, end, generation = 1) => {
    sent.length = 0;
    frame.focus();
    postFromFrame(frame, { dmrunWalk: true, generation });
    assert.deepEqual(keys(), ['down']);
    end();
    assert.deepEqual(keys(), ['down', 'up']);
    postFromFrame(frame, { dmrunWalk: false, generation });
    assert.deepEqual(keys(), ['down', 'up']);
  };
  hold(first, () => document.getElementById('cmd').focus());
  hold(first, () => window.dispatchEvent(new window.Event('blur')));
  hold(first, () => shell.focusMap());
  const visibility = hidden => {
    Object.defineProperty(document, 'hidden', { value: hidden, configurable: true });
    document.dispatchEvent(new window.Event('visibilitychange'));
  };
  hold(first, () => visibility(true));
  postFromFrame(first, { dmrunWalk: true, generation: 1 });
  assert.deepEqual(keys(), ['down', 'up']);
  visibility(false);
  hold(first, () => shell.toggleSettingsDrawer());
  shell.toggleSettingsDrawer();
  hold(first, () => shell.show(w, false));
  shell.show(w, true);
  hold(first, () => status(false));
  status(true);
  hold(first, () => shell.handleHostMessage({ t: 'native_mode', mode: 'launcher' }));
  shell.handleHostMessage({ t: 'native_mode', mode: 'ingame' });
  hold(first, () => open());
  postFromFrame(w.frame, { dmrunDocumentLoaded: 2 });
  hold(w.frame, () => {
    postFromFrame(first, { dmrunWalk: false, generation: 1 });
    assert.deepEqual(keys(), ['down']);
    shell.closeWindow(id);
  }, 2);
  const next = open();
  postFromFrame(next.frame, { dmrunDocumentLoaded: 1 });
  hold(next.frame, () => shell.resetSessionUi());
  status(true);
  const last = open();
  postFromFrame(last.frame, { dmrunDocumentLoaded: 1 });
  hold(last.frame, () => shell.dispose());
});

test('MeasureText uses font metrics by default and keeps explicit line heights', async (t) => {
  const { document, shell, sent } = createHarness(t);
  const layer = document.getElementById('maptext');
  layer.style.lineHeight = '1';
  layer.style.zoom = '2';
  const boxes = [];
  for (const [id, style, text] of [
    [81, '', 'first<br>second'],
    [82, 'line-height:20px', 'first<br>second'],
    [83, '', '<span style="font-family:monospace">other family</span>'],
  ]) {
    shell.handleHostMessage({ t: 'measure', id, text, style, width: 112 });
    boxes.push(layer.lastElementChild);
  }
  // Resize before the pending measurements finish.
  layer.style.zoom = '2.5';
  await new Promise(setImmediate);
  for (const box of boxes) assert.equal(Number(box.style.zoom), 0.4);
  assert.equal(boxes[0].firstElementChild.style.lineHeight, 'normal');
  assert.equal(boxes[1].firstElementChild.style.lineHeight, '20px');
  assert.equal(boxes[2].firstElementChild.style.lineHeight, '');
  assert.deepEqual(sent.filter(m => m.t === 'measure_reply').map(m => m.id).sort(), [81, 82, 83]);
  assert.equal(layer.style.lineHeight, '1');
  assert.equal(layer.style.zoom, '2.5');
  assert.equal(layer.childElementCount, 0);
});

test('IME-guarded map_key, map_pointer, SkinWindows, context_menu, prompt, link, measure, and render_icon', async (t) => {
  const { window, document, shell, sent } = createHarness(t);
  shell.handleHostMessage({ t: 'skin', skin: NOVA_SKIN });
  const view = document.getElementById('view');
  view.focus();

  // Pointer forwarding on transparent #view.
  sent.length = 0;
  view.dispatchEvent(new window.MouseEvent('pointerdown', { clientX: 120, clientY: 240, button: 0, buttons: 1, shiftKey: true, bubbles: true }));
  view.dispatchEvent(new window.MouseEvent('pointermove', { clientX: 130, clientY: 250, button: 0, buttons: 1, bubbles: true }));
  view.dispatchEvent(new window.MouseEvent('pointerup', { clientX: 130, clientY: 250, button: 0, buttons: 0, bubbles: true }));
  const ptrs = sent.filter((m) => m.t === 'map_pointer');
  assert.deepEqual(ptrs.map((p) => p.kind), ['down', 'move', 'up']);
  assert.equal(ptrs[0].x, 120);
  assert.equal(ptrs[0].y, 240);
  assert.equal(ptrs[0].shift, true);

  // pointercancel must forward kind='cancel' (never synthesizing 'up' / Click).
  sent.length = 0;
  view.dispatchEvent(new window.MouseEvent('pointerdown', { clientX: 120, clientY: 240, button: 0, buttons: 1, bubbles: true }));
  view.dispatchEvent(new window.MouseEvent('pointercancel', { clientX: 120, clientY: 240, button: 0, buttons: 0, bubbles: true }));
  assert.deepEqual(sent.filter((m) => m.t === 'map_pointer').map((p) => p.kind), ['down', 'cancel']);

  // Keyboard forwarding + IME guard.
  sent.length = 0;
  view.dispatchEvent(new window.KeyboardEvent('keydown', { code: 'KeyW', key: 'w', bubbles: true }));
  view.dispatchEvent(new window.KeyboardEvent('keyup', { code: 'KeyW', key: 'w', bubbles: true }));
  assert.deepEqual(
    sent.filter((m) => m.t === 'map_key').map((m) => [m.kind, m.code]),
    [['down', 'KeyW'], ['up', 'KeyW']],
  );

  // While IME composing inside an editable input (#cmd), map_key is suppressed & held keys released;
  // on the non-editable map stage (#view), physical e.code still forwards so CJK IME does not break hotkeys.
  sent.length = 0;
  const cmdInput = document.getElementById('cmd');
  view.dispatchEvent(new window.KeyboardEvent('keydown', { code: 'KeyA', key: 'a', bubbles: true }));
  cmdInput.dispatchEvent(new window.Event('compositionstart', { bubbles: true }));
  cmdInput.dispatchEvent(new window.KeyboardEvent('keydown', { code: 'KeyB', key: 'b', bubbles: true }));
  cmdInput.dispatchEvent(new window.KeyboardEvent('keydown', { code: 'KeyC', key: 'c', isComposing: true, bubbles: true }));
  cmdInput.dispatchEvent(new window.Event('compositionend', { bubbles: true }));
  assert.deepEqual(
    sent.filter((m) => m.t === 'map_key').map((m) => [m.kind, m.code]),
    [['down', 'KeyA'], ['up', 'KeyA']],
  );

  sent.length = 0;
  view.dispatchEvent(new window.KeyboardEvent('keydown', { code: 'Semicolon', key: '；', isComposing: true, bubbles: true }));
  view.dispatchEvent(new window.KeyboardEvent('keyup', { code: 'Semicolon', key: '；', bubbles: true }));
  assert.deepEqual(
    sent.filter((m) => m.t === 'map_key').map((m) => [m.kind, m.code]),
    [['down', 'Semicolon'], ['up', 'Semicolon']],
  );

  // SkinWindows button dispatches command.
  sent.length = 0;
  shell.handleHostMessage({ t: 'winset', control: 'quickpanel', params: 'is-visible=true' });
  const skinBtn = document.querySelector('button[data-skin-control="quickpanel.pingbtn"]');
  assert.ok(skinBtn);
  skinBtn.click();
  assert.deepEqual(sent.find((m) => m.t === 'command'), { t: 'command', text: 'say hello' });

  // tgui_say opens frameless and claims focus on load + winset focus=true.
  shell.handleHostMessage({ t: 'browse', options: 'window=tgui_say;size=231x30', html: '<html><body><input id="say"/></body></html>' });
  const tguiSay = shell.windows.get('tgui_say');
  assert.ok(tguiSay);
  assert.equal(shell.shown(tguiSay), false);
  shell.handleHostMessage({ t: 'winset', control: 'tgui_say', params: 'is-visible=true;focus=true' });
  assert.equal(shell.shown(tguiSay), true);
  assert.equal(tguiSay.box.classList.contains('framed'), false);

  // Legacy statpanels, verbs, and chat print fallback work before docked TGUI takes over.
  sent.length = 0;
  shell.handleHostMessage({
    t: 'statpanels',
    active: 'Status',
    panels: [
      { name: 'Status', lines: [['Time', '12:00'], ['Mob', 'ClickMe', 777]] },
      { name: 'Admin', lines: [['Mode', 'Normal']] },
    ],
  });
  const statLink = document.querySelector('#stat-body a');
  assert.ok(statLink);
  statLink.click();
  assert.deepEqual(sent.find((m) => m.t === 'stat_click'), { t: 'stat_click', id: 777 });
  const adminTab = [...document.querySelectorAll('#stat-tabs button')].find((b) => b.textContent === 'Admin');
  assert.ok(adminTab);
  adminTab.click();
  assert.deepEqual(sent.find((m) => m.t === 'statpanel'), { t: 'statpanel', name: 'Admin' });
  shell.handleHostMessage({ t: 'chat', text: '<span class="notice">Hello <a href="?ping=1">world</a></span>' });
  assert.match(document.getElementById('out').textContent, /Hello world/);
  document.querySelector('#out a').click();
  assert.deepEqual(sent.find((m) => m.t === 'topic'), { t: 'topic', href: '?ping=1' });

  // Context menu emits context_menu_select with id/proc/holder + verb/target.
  sent.length = 0;
  shell.handleHostMessage({
    t: 'context_menu',
    request: 7,
    x: 200,
    y: 180,
    items: [{ id: 42, name: 'Table', verbs: [{ proc: 'examine', holder: 9, name: 'Examine', cat: 'Object' }] }],
  });
  const menuBtn = document.querySelector('.map-context button');
  assert.ok(menuBtn);
  menuBtn.click();
  assert.deepEqual(sent.find((m) => m.t === 'context_menu_select'), {
    t: 'context_menu_select', id: 42, proc: 'examine', holder: 9, verb: 'examine', target: '42',
  });

  // Prompt modal emits prompt_reply.
  sent.length = 0;
  shell.handleHostMessage({
    t: 'prompt',
    id: 88,
    kind: 'alert',
    title: 'Confirm',
    message: 'Join round?',
    choices: ['Yes', 'No'],
    cancelable: true,
  });
  const choiceBtn = document.querySelector('.modal-choices button');
  assert.ok(choiceBtn);
  choiceBtn.click();
  assert.deepEqual(sent.find((m) => m.t === 'prompt_reply'), { t: 'prompt_reply', id: 88, value: 'Yes' });

  // External link vs byond topic link.
  sent.length = 0;
  shell.handleHostMessage({ t: 'link', url: 'https://wiki.novasector.example/Guide' });
  shell.handleHostMessage({ t: 'link', url: 'byond://?action=join' });
  assert.deepEqual(sent, [
    { t: 'open_external', url: 'https://wiki.novasector.example/Guide' },
    { t: 'topic', href: '?action=join' },
  ]);

  // MeasureText replies via measure_reply.
  sent.length = 0;
  shell.handleHostMessage({ t: 'measure', id: 91, text: '<span>Hello</span>', style: 'font-size: 12px', width: 200 });
  await new Promise((r) => setTimeout(r, 20));
  const measureReply = sent.find((m) => m.t === 'measure_reply' && m.id === 91);
  assert.ok(measureReply);
  assert.equal(typeof measureReply.width, 'number');
  assert.equal(typeof measureReply.height, 'number');

  // RenderIcon replies via render_icon_reply with dataUrl and raw png base64.
  sent.length = 0;
  shell.handleHostMessage({ t: 'render_icon', id: 92, app: {} });
  await new Promise((r) => setTimeout(r, 20));
  const renderReply = sent.find((m) => m.t === 'render_icon_reply' && m.id === 92);
  assert.ok(renderReply);
  assert.match(renderReply.dataUrl, /^data:image\/png;base64,/);
  assert.equal(renderReply.png, renderReply.dataUrl.split(',')[1]);
});

test('frameless titlebar, resize strips, window_state, WebView SettingsOverlay telemetry, and native launcher mode', (t) => {
  const { window, document, shell, sent } = createHarness(t, { stageWidth: 820, stageHeight: 690, dpr: 1 });

  // Frameless game titlebar drag (>=4px with LMB held), maximize, minimize, close, and resize strips.
  sent.length = 0;
  const drag = document.getElementById('gtb-drag');
  // Single click and double-click on drag region must NOT emit window_drag (fb-340).
  drag.dispatchEvent(new window.MouseEvent('mousedown', { button: 0, buttons: 1, clientX: 100, clientY: 14, bubbles: true }));
  window.dispatchEvent(new window.MouseEvent('mousemove', { button: 0, buttons: 1, clientX: 102, clientY: 14, bubbles: true }));
  window.dispatchEvent(new window.MouseEvent('mouseup', { button: 0, buttons: 0, clientX: 102, clientY: 14, bubbles: true }));
  drag.dispatchEvent(new window.MouseEvent('dblclick', { bubbles: true }));
  assert.deepEqual(
    sent.filter((m) => m.t === 'native_action'),
    [{ t: 'native_action', action: 'window_toggle_maximize' }],
  );

  // Moving >= 4px with LMB held emits window_drag once; moving after LMB release does not.
  sent.length = 0;
  drag.dispatchEvent(new window.MouseEvent('mousedown', { button: 0, buttons: 1, clientX: 100, clientY: 14, bubbles: true }));
  window.dispatchEvent(new window.MouseEvent('mousemove', { button: 0, buttons: 0, clientX: 120, clientY: 14, bubbles: true }));
  assert.equal(sent.some((m) => m.t === 'native_action' && m.action === 'window_drag'), false);

  drag.dispatchEvent(new window.MouseEvent('mousedown', { button: 0, buttons: 1, clientX: 100, clientY: 14, bubbles: true }));
  window.dispatchEvent(new window.MouseEvent('mousemove', { button: 0, buttons: 1, clientX: 105, clientY: 14, bubbles: true }));
  window.dispatchEvent(new window.MouseEvent('mousemove', { button: 0, buttons: 1, clientX: 125, clientY: 14, bubbles: true }));
  window.dispatchEvent(new window.MouseEvent('mouseup', { button: 0, buttons: 0, clientX: 125, clientY: 14, bubbles: true }));
  drag.dispatchEvent(new window.MouseEvent('dblclick', { bubbles: true }));
  document.getElementById('gtb-win-min').click();
  document.getElementById('gtb-win-max').click();
  document.getElementById('gtb-win-close').click();
  document.querySelector('[data-resize-dir="se"]').dispatchEvent(new window.MouseEvent('mousedown', { button: 0, bubbles: true }));
  assert.deepEqual(
    sent.filter((m) => m.t === 'native_action'),
    [
      { t: 'native_action', action: 'window_drag' },
      { t: 'native_action', action: 'window_toggle_maximize' },
      { t: 'native_action', action: 'window_minimize' },
      { t: 'native_action', action: 'window_toggle_maximize' },
      { t: 'native_action', action: 'window_close' },
      { t: 'native_action', action: 'window_resize', payload: { dir: 'se' } },
    ],
  );

  // window_state maximized/fullscreen suppresses both outer resize strips and titlebar window_drag.
  sent.length = 0;
  shell.handleHostMessage({
    t: 'window_state',
    maximized: true,
    fullscreen: false,
    frameless: true,
    isGameWindow: true,
    platform: 'windows',
  });
  assert.equal(document.body.dataset.windowMaximized, 'true');
  assert.equal(document.body.dataset.windowPlatform, 'windows');
  assert.ok(sent.some((m) => m.t === 'stage_rect'));
  sent.length = 0;
  document.querySelector('[data-resize-dir="e"]').dispatchEvent(new window.MouseEvent('mousedown', { button: 0, bubbles: true }));
  drag.dispatchEvent(new window.MouseEvent('mousedown', { button: 0, buttons: 1, clientX: 100, clientY: 14, bubbles: true }));
  window.dispatchEvent(new window.MouseEvent('mousemove', { button: 0, buttons: 1, clientX: 120, clientY: 14, bubbles: true }));
  window.dispatchEvent(new window.MouseEvent('mouseup', { button: 0, buttons: 0, clientX: 120, clientY: 14, bubbles: true }));
  assert.equal(sent.some((m) => m.t === 'native_action' && m.action === 'window_resize'), false);
  assert.equal(sent.some((m) => m.t === 'native_action' && m.action === 'window_drag'), false);

  shell.handleHostMessage({
    t: 'window_state',
    maximized: false,
    fullscreen: true,
    frameless: true,
    isGameWindow: true,
    platform: 'windows',
  });
  sent.length = 0;
  drag.dispatchEvent(new window.MouseEvent('mousedown', { button: 0, buttons: 1, clientX: 100, clientY: 14, bubbles: true }));
  window.dispatchEvent(new window.MouseEvent('mousemove', { button: 0, buttons: 1, clientX: 120, clientY: 14, bubbles: true }));
  window.dispatchEvent(new window.MouseEvent('mouseup', { button: 0, buttons: 0, clientX: 120, clientY: 14, bubbles: true }));
  assert.equal(sent.some((m) => m.t === 'native_action' && m.action === 'window_drag'), false);

  // Opening SettingsOverlay blocks map_key forwarding; developerMode=false hides telemetry & backend readouts.
  const baseSettings = {
    t: 'native_settings_state',
    themeMode: 'dark',
    uiScale: 1.0,
    locale: 'zh-Hans',
    playerName: 'Pilot',
    preferBinaryView: true,
    developerMode: false,
    render: {
      preset: 'ultra',
      resolutionScale: 1.0,
      smoothCamera: true,
      antiAliasing: false,
      fogOfWar: true,
      radianceCascades: true,
      giIntensity: 1.2,
      vsync: true,
      maxFps: 120,
    },
    audio: {
      muted: false,
      master: 0.8,
      music: 0.6,
      sfx: 0.9,
      ambience: 0.5,
      spatialAcoustics: true,
      occlusionStrength: 0.9,
      reverbAmount: 0.4,
    },
    directoryMirrors: ['https://dmrun.org/api/v1/servers'],
    ssoProviders: [],
    backends: {
      audio: 'Rodio',
      webview: 'WebView2',
      gpu: 'NVIDIA RTX 4070',
      gpuBackend: 'Dx12',
      gpuDeviceType: 'DiscreteGpu',
    },
  };
  shell.handleHostMessage(baseSettings);
  document.getElementById('gtb-settings').click();
  assert.equal(shell.settingsOverlay.isOpen, true);
  assert.equal(document.getElementById('gtb-metrics').hidden, true);
  assert.equal(document.querySelector('[data-settings-tab="telemetry"]').hidden, true);
  assert.equal(document.querySelector('.dm-acoustic-box').hidden, true);
  assert.equal(document.querySelector('.dm-dev-backends').hidden, true);
  assert.equal(document.querySelector('[data-section="telemetry"]').hidden, true);

  // Enabling developerMode reveals #gtb-metrics, telemetry tab/section, acoustics box, and backend readouts.
  shell.handleHostMessage({ ...baseSettings, developerMode: true });
  assert.equal(document.getElementById('gtb-metrics').hidden, false);
  assert.equal(document.querySelector('[data-settings-tab="telemetry"]').hidden, false);
  assert.equal(document.querySelector('.dm-acoustic-box').hidden, false);
  assert.equal(document.querySelector('.dm-dev-backends').hidden, false);
  assert.equal(document.querySelector('[data-section="telemetry"]').hidden, false);

  shell.handleHostMessage({
    t: 'native_telemetry',
    fps: 180,
    avgFrameMs: 5.4,
    p99FrameMs: 7.9,
    frameHistoryMs: [5.2, 5.4, 5.5, 5.3, 6.1],
    gpu: 'NVIDIA RTX 4070',
    backend: 'Dx12',
    deviceType: 'DiscreteGpu',
    drawCalls: 42,
    spriteInstances: 3120,
    uploadedTextures: 18,
    activePlanes: 9,
    gpuParticlesActive: 240,
    radianceCascadesEnabled: true,
    radianceCascadesMs: 0.45,
    megaAtlas: { activeLayers: 3, maxLayers: 64, entries: 1240, utilization: 0.37, evictions: 0 },
    acoustic: {
      inVacuum: false,
      listenerInVacuum: false,
      wallsOccluded: 2,
      lowpassCutoffHz: 1850,
      reverbMix: 0.32,
      vacuumAttenuation: 1,
      pan: -0.25,
      occludedCuesTotal: 14,
      spatialCuesTotal: 90,
    },
  });
  const drawerText = document.getElementById('dm-settings-overlay').textContent;
  assert.match(drawerText, /180 FPS/);
  assert.match(drawerText, /Mega-Atlas 3 \/ 64/);
  assert.match(drawerText, /1850 Hz/);

  // Turning developerMode back off via Settings checkbox hides #gtb-metrics and resets F3 HUD.
  document.getElementById('gtb-metrics').click();
  assert.equal(document.getElementById('performance-hud').hidden, false);
  const devChk = document.getElementById('dm-opt-dev-mode');
  devChk.checked = false;
  devChk.dispatchEvent(new window.Event('change'));
  assert.equal(document.getElementById('gtb-metrics').hidden, true);
  assert.equal(document.getElementById('performance-hud').hidden, true);
  assert.equal(document.querySelector('[data-settings-tab="telemetry"]').hidden, true);
  assert.equal(document.querySelector('.dm-acoustic-box').hidden, true);
  assert.equal(document.querySelector('.dm-dev-backends').hidden, true);
  assert.equal(document.querySelector('[data-section="telemetry"]').hidden, true);

  // Synced maxFps & vsync from native_settings_state reflect in SettingsOverlay and emit coordinated patches.
  // Because maxFps=120 is active (fixed cap), VSync toggle is mutually exclusive (unchecked) until switched to 'vsync'.
  assert.equal(document.getElementById('dm-opt-vsync').checked, false);
  const maxFpsSel = document.getElementById('dm-opt-max-fps');
  assert.equal(maxFpsSel.value, '120');
  sent.length = 0;
  maxFpsSel.value = '60';
  maxFpsSel.dispatchEvent(new window.Event('change'));
  assert.deepEqual(
    sent.find((m) => m.t === 'native_action' && m.action === 'update_settings')?.payload,
    { render: { preset: 'custom', vsync: false, maxFps: 60 } },
  );
  // Toggling VSync ON switches FPS Limit to Match Display Refresh ('vsync') and emits { vsync: true, maxFps: 0 }.
  sent.length = 0;
  const vsyncChk = document.getElementById('dm-opt-vsync');
  vsyncChk.checked = true;
  vsyncChk.dispatchEvent(new window.Event('change'));
  assert.deepEqual(
    sent.find((m) => m.t === 'native_action' && m.action === 'update_settings')?.payload,
    { render: { preset: 'custom', vsync: true, maxFps: 0 } },
  );
  assert.equal(document.getElementById('dm-opt-max-fps').value, 'vsync');

  // In-game launcher_toast with action button dispatches native_action and hides the toast on click.
  sent.length = 0;
  shell.handleHostMessage({
    t: 'launcher_toast',
    message: 'Binary view protocol updated. Reconnect to apply.',
    severity: 'info',
    action: 'reconnect',
    actionLabel: 'Reconnect',
    ttlMs: 8000,
  });
  const toastActionBtn = document.getElementById('toast-action');
  assert.equal(toastActionBtn.hidden, false);
  assert.equal(toastActionBtn.textContent, 'Reconnect');
  toastActionBtn.click();
  assert.deepEqual(
    sent.find((m) => m.t === 'native_action' && m.action === 'reconnect'),
    { t: 'native_action', action: 'reconnect' },
  );

  // Map keys must NOT leak while SettingsOverlay is open.
  sent.length = 0;
  document.getElementById('view').dispatchEvent(new window.KeyboardEvent('keydown', { code: 'KeyW', key: 'w', bubbles: true }));
  assert.equal(sent.some((m) => m.t === 'map_key'), false);

  shell.settingsOverlay.close();

  // Settings button uses distinct 3-knob horizontal sliders SVG (never sun/gear lookalike).
  assert.equal(document.querySelectorAll('#gtb-settings svg circle').length, 3);
  assert.equal(document.getElementById('btn-settings'), null);

  // Native Launcher mode renders LauncherApp, honors initialTab & updater_state, and dispatches launcher_launch_game / check_update / install_update.
  shell.handleHostMessage({ t: 'native_mode', mode: 'launcher' });
  shell.handleHostMessage({
    t: 'launcher_state',
    version: '0.9.0',
    initialTab: 'studio',
    favorites: [{ name: 'Orbital Alpha', address: 'https://alpha.example', description: 'Station Alpha', featured: true }],
    recentAddresses: [],
    directory: { loading: false, activeMirror: 'https://dmrun.org/api/v1/servers', error: null, servers: [], discoveredMirrors: [] },
    probes: { 'https://alpha.example': { online: true, players: 42, rttMs: 18 } },
    sessions: {},
    local: { dir: '', entries: [], error: null, runningDme: null },
    studio: {
      workspace: '',
      remoteUrl: '',
      remoteTokenSet: false,
      detectedWorkspaces: [],
      assetCounts: null,
      engineAvailable: true,
      enginePath: '/usr/bin/dmrun',
      studioDistAvailable: true,
      vscodeExtPath: null,
      fleet: { remote: false, loading: false, error: null, instances: [] },
    },
  });
  assert.equal(shell.launcher.getTab(), 'studio');
  shell.launcher.selectTab('home');
  assert.match(document.getElementById('launcher-root').textContent, /Orbital Alpha/);
  sent.length = 0;
  document.getElementById('dm-hero-play').click();
  assert.deepEqual(
    sent.find((m) => m.t === 'native_action' && m.action === 'launcher_launch_game'),
    { t: 'native_action', action: 'launcher_launch_game', payload: { address: 'https://alpha.example', title: 'Orbital Alpha' } },
  );

  // Inbound updater_state updates both Launcher top banner and SettingsOverlay updater card.
  shell.handleHostMessage({
    t: 'updater_state',
    status: 'available',
    currentVersion: '0.9.0',
    latestVersion: '0.9.1',
    assetName: 'DMRun-Client-Setup-x86_64.exe',
    totalBytes: 25 * 1024 * 1024,
    releaseNotes: 'Native updater test',
  });
  assert.equal(document.getElementById('dm-update-banner').hidden, false);
  sent.length = 0;
  document.getElementById('dm-update-install-btn').click();
  assert.deepEqual(
    sent.find((m) => m.t === 'native_action' && m.action === 'install_update'),
    { t: 'native_action', action: 'install_update' },
  );
  shell.settingsOverlay.open('update');
  sent.length = 0;
  document.getElementById('dm-updater-check-btn').click();
  assert.deepEqual(
    sent.find((m) => m.t === 'native_action' && m.action === 'check_update'),
    { t: 'native_action', action: 'check_update' },
  );
  shell.settingsOverlay.close();

  // Inbound studio_embed_open renders Studio directly INSIDE the Native App (no browser URL bar or external jump!).
  shell.handleHostMessage({
    t: 'studio_embed_open',
    url: 'http://127.0.0.1:43123/studio-proxy/?persona=dmi&tool=dmi#atelier',
    persona: 'dmi',
    title: 'DMI 像素工坊 · tgstation',
    rawUrl: 'http://127.0.0.1:8394/?persona=dmi#atelier',
  });
  const embed = document.getElementById('dm-studio-embed');
  assert.equal(embed.hidden, false);
  assert.equal(document.getElementById('dm-studio-embed-ext'), null);
  assert.equal(document.getElementById('dm-studio-embed-url'), null);
  const frame = document.getElementById('dm-studio-embed-frame');
  assert.ok(frame);
  assert.equal(frame.className, 'dm-studio-frame');
  assert.equal(frame.getAttribute('sandbox'), null, 'iframe must preserve same-origin cookies for /studio-proxy/');
  const dmiUrl = new URL(frame.src);
  assert.equal(dmiUrl.pathname, '/studio-proxy/');
  assert.equal(dmiUrl.searchParams.get('persona'), 'dmi');
  assert.equal(dmiUrl.searchParams.get('tool'), 'dmi');
  assert.equal(dmiUrl.searchParams.get('embed'), '1');
  assert.equal(dmiUrl.searchParams.get('dmrun_tok'), 'testtok123');
  assert.equal(dmiUrl.hash, '#atelier');
  assert.match(document.getElementById('dm-studio-embed-back').textContent, /返回工坊/);

  // Operator Console opens in the same embedded view with "返回服主台" and embed=1.
  shell.handleHostMessage({
    t: 'studio_embed_open',
    url: 'http://127.0.0.1:43123/studio-proxy/?persona=operator#operator',
    persona: 'operator',
    title: 'Operator Console',
    rawUrl: 'http://127.0.0.1:8394/?persona=operator#operator',
  });
  assert.match(document.getElementById('dm-studio-embed-back').textContent, /返回服主台/);
  const opUrl = new URL(document.getElementById('dm-studio-embed-frame').src);
  assert.equal(opUrl.searchParams.get('persona'), 'operator');
  assert.equal(opUrl.searchParams.get('embed'), '1');
  assert.equal(opUrl.hash, '#operator');

  // Inbound studio_embed_close tears down the embedded Studio cleanly.
  shell.handleHostMessage({ t: 'studio_embed_close' });
  assert.equal(document.getElementById('dm-studio-embed').hidden, true);
  assert.equal(document.getElementById('dm-studio-embed-frame'), null);
});

test('stale view stays marked while paused and clears on return, reset or replacement', t => {
  const { shell, document } = createHarness(t);
  t.mock.timers.enable({ apis: ['setTimeout', 'setInterval', 'Date'] });
  t.mock.method(globalThis, 'fetch', async () => Response.json({ boot: 7 }));
  const emit = t => shell.handleHostMessage({ t });
  const lastFrame = () => document.documentElement.classList.contains('dm-last-frame');
  emit('native_disconnected');
  const el = id => document.getElementById(id);
  shell.applyLocale('zh-Hans');
  el('toast-cancel').click();
  assert.match(el('toast-text').textContent, /未进入游戏.*自动重试已取消/);
  assert.equal(lastFrame(), false, 'no previous frame during an initial failure');
  emit('native_session_connected');
  assert.equal(lastFrame(), false);
  shell.handleHostMessage({ t: 'native_mode', mode: 'launcher' });
  shell.handleHostMessage({ t: 'native_mode', mode: 'ingame' });
  emit('native_disconnected');
  assert.equal(lastFrame(), true);
  el('toast-cancel').click();
  assert.equal(lastFrame(), true);
  assert.match(el('toast-text').textContent, /已断开.*自动重试已取消/);
  shell.applyLocale('en');
  assert.match(el('toast-text').textContent, /Disconnected.*cancelled/);
  emit('native_session_reset');
  assert.ok(!el('toast').classList.contains('on'));
  assert.equal(lastFrame(), false);
  emit('native_session_connected');
  emit('reboot');
  assert.equal(lastFrame(), true);
  emit('native_session_connected');
  assert.equal(lastFrame(), false);
  emit('reboot');
  emit('replaced');
  assert.equal(lastFrame(), false);
  emit('reboot');
  emit('native_session_reset');
  assert.equal(lastFrame(), false);
  emit('reboot');
  assert.equal(lastFrame(), false);
});

test('a final connected telemetry sample from the old round cannot end reboot recovery', async t => {
  const { shell, document, sent } = createHarness(t);
  t.mock.timers.enable({ apis: ['setTimeout', 'setInterval', 'Date'] });
  const emit = (type, fields = {}) => shell.handleHostMessage({ t: type, ...fields });
  const reconnects = () => sent.filter(m => m.t === 'native_action' && m.action === 'reconnect').length;
  const frame = () => document.documentElement.classList.contains('dm-last-frame');
  let status = { boot: 7 };
  const fetches = t.mock.method(globalThis, 'fetch', async () => Response.json(status));
  const tick = async ms => {
    t.mock.timers.tick(ms);
    await new Promise(resolve => setImmediate(resolve));
  };
  emit('native_session_connected');
  await tick(0);
  // Recorded GTK host order, relative to the reboot packet. The old
  // socket still exists for a short time after world.Reboot().
  emit('reboot');
  await tick(167);
  emit('native_status', { connected: true });
  assert.ok(frame());
  assert.equal(document.getElementById('cmd-send').disabled, true);
  await tick(331);
  emit('native_disconnected', { suppressed: true });
  await tick(166);
  emit('native_status', { connected: false });
  assert.equal(fetches.mock.callCount(), 1, 'no false join or recapture of the boot id');
  status = { boot: 8, admission_open: false, admission_phase: 'booting' };
  await tick(2336);
  assert.ok(frame());
  assert.equal(reconnects(), 0);
  assert.equal(fetches.mock.callCount(), 2);
  status = { boot: 8 };
  await tick(3000);
  assert.equal(reconnects(), 1);
  emit('native_session_connected');
  assert.equal(frame(), false);
  assert.equal(document.getElementById('cmd-send').disabled, false);
  await tick(6000);
  assert.equal(reconnects(), 1);
});

test('late telemetry cannot replace cancel, replaced or denied states and reset accepts a new session', async t => {
  const { shell, document, sent } = createHarness(t);
  t.mock.timers.enable({ apis: ['setTimeout', 'setInterval', 'Date'] });
  t.mock.method(globalThis, 'fetch', async () => Response.json({ boot: 7 }));
  const emit = (type, fields = {}) => shell.handleHostMessage({ t: type, ...fields });
  const el = id => document.getElementById(id);
  for (const end of ['reboot', 'replaced', 'denied']) {
    emit('native_session_connected');
    emit(end, { message: 'Denied' });
    if (end === 'reboot') el('toast-cancel').click();
    const message = el('toast-text').textContent;
    emit('native_status', { connected: true });
    assert.equal(el('cmd-send').disabled, true);
    assert.ok(el('toast').classList.contains('on'));
    assert.equal(el('toast-text').textContent, message);
    emit('native_disconnected', { suppressed: true });
    t.mock.timers.tick(6000);
    await new Promise(resolve => setImmediate(resolve));
    assert.ok(!sent.some(m => m.t === 'native_action' && m.action === 'reconnect'));
    emit('native_session_connected');
    assert.equal(el('cmd-send').disabled, false);
    assert.ok(!el('toast').classList.contains('on'));
  }
  emit('reboot');
  emit('native_session_reset');
  emit('native_status', { connected: true });
  assert.equal(el('cmd-send').disabled, false);
});

test('manual checks after cancel respect a closed world without restarting the clock', async t => {
  const { shell, sent, document } = createHarness(t);
  t.mock.timers.enable({ apis: ['setTimeout', 'setInterval', 'Date'] });
  const el = id => document.getElementById(id);
  const tick = async ms => {
    t.mock.timers.tick(ms);
    await new Promise(resolve => setImmediate(resolve));
  };
  const attempts = () => sent.filter(m => m.action === 'reconnect').length;
  let status = { boot: 7 };
  const probes = t.mock.method(globalThis, 'fetch', async () => Response.json(status));
  shell.applyLocale('zh-Hans');
  shell.handleHostMessage({ t: 'native_session_connected' });
  await tick(0);
  status = { boot: 8, admission_open: false, admission_phase: 'verifying' };
  shell.handleHostMessage({ t: 'reboot' });
  await tick(3000);
  el('toast-cancel').click();
  assert.equal(document.activeElement, el('toast-action'));
  assert.equal(el('toast-countdown').textContent, '');
  assert.doesNotMatch(el('toast-text').textContent, /正在校验|等待/);
  el('toast-action').click();
  el('gtb-reconnect').click();
  await tick(0);
  assert.match(el('toast-text').textContent, /自动重试已取消.*正在校验/);
  status = { boot: 8 };
  await tick(30000);
  assert.deepEqual([probes.mock.callCount(), attempts()], [3, 0]);
  el('gtb-reconnect').click();
  await tick(0);
  assert.deepEqual([probes.mock.callCount(), attempts()], [4, 1]);
  shell.handleHostMessage({ t: 'native_session_connected' });
  assert.ok(!el('toast').classList.contains('on'));
});

test('native reboot waits for admission even with a changed boot and a manual retry', async t => {
  const { shell, sent, document } = createHarness(t);
  t.mock.timers.enable({ apis: ['setTimeout', 'setInterval', 'Date'] });
  let open = false;
  let probes = 0;
  t.mock.method(globalThis, 'fetch', async () => {
    probes++;
    if (probes === 3) throw new Error('offline');
    return Response.json({ boot: 9, admission_open: open, admission_phase: probes === 1 ? 'shutting_down' : 'verifying' });
  });
  shell.joinedBoot = 8;
  shell.handleHostMessage({ t: 'locale', locale: 'zh-Hans' });
  shell.handleHostMessage({ t: 'reboot' });
  const count = () => sent.filter(m => m.t === 'native_action' && m.action === 'reconnect').length;
  t.mock.timers.tick(3000);
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual([probes, count()], [1, 0]);
  const label = document.getElementById('toast-text');
  assert.match(label.textContent, /本轮正在结束/);
  document.getElementById('toast-action').click();
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual([probes, count()], [2, 0]);
  assert.match(label.textContent, /正在校验/);
  t.mock.timers.tick(3000);
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual([probes, count()], [3, 0]);
  assert.match(label.textContent, /服务器暂未开放/);
  document.getElementById('toast-action').click();
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual([probes, count()], [4, 0]);
  open = true;
  t.mock.timers.tick(3000);
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual([probes, count()], [5, 1]);
  assert.doesNotMatch(label.textContent, /正在校验|暂未开放/);
  t.mock.timers.tick(6000);
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual([probes, count()], [5, 1]);
});

test('in-game launcher_toast auto-dismisses & hides launcher button; blocking reboot/replaced/denied banners keep actions and close', async (t) => {
  const { document, shell, sent } = createHarness(t);

  const toast = document.getElementById('toast');
  const toastText = document.getElementById('toast-text');
  const toastAction = document.getElementById('toast-action');
  const toastLauncher = document.getElementById('toast-launcher');
  const toastClose = document.getElementById('toast-close');

  // Non-blocking in-game launcher_toast hides #toast-launcher, shows #toast-close, dismisses on click.
  shell.handleHostMessage({
    t: 'launcher_toast',
    message: '已更新站点目录镜像源。',
    severity: 'success',
    ttlMs: 4000,
  });
  assert.equal(toast.classList.contains('on'), true);
  assert.equal(toast.dataset.severity, 'success');
  assert.equal(toastText.textContent, '已更新站点目录镜像源。');
  assert.equal(toastAction.hidden, true);
  assert.equal(toastLauncher.hidden, true);
  assert.equal(toastClose.hidden, false);

  toastClose.click();
  assert.equal(toast.classList.contains('on'), false);

  // Auto-dismisses after ttlMs.
  shell.handleHostMessage({
    t: 'launcher_toast',
    message: '已更新站点目录镜像源。',
    severity: 'info',
    ttlMs: 30,
  });
  assert.equal(toast.classList.contains('on'), true);
  await new Promise((r) => setTimeout(r, 60));
  assert.equal(toast.classList.contains('on'), false);

  // Blocking reboot, replaced, and denied banners show #toast-launcher, #toast-action, and #toast-close.
  for (const [msg, expectedSeverity] of [
    [{ t: 'reboot' }, 'warning'],
    [{ t: 'replaced' }, 'warning'],
    [{ t: 'denied', message: 'Access denied' }, 'error'],
  ]) {
    shell.handleHostMessage(msg);
    assert.equal(toast.classList.contains('on'), true);
    assert.equal(toast.dataset.severity, expectedSeverity);
    assert.equal(toastAction.hidden, false);
    assert.equal(toastLauncher.hidden, false);
    assert.equal(toastClose.hidden, false);
    sent.length = 0;
    toastAction.click();
    assert.equal(sent.some((m) => m.t === 'native_action' && m.action === 'reconnect'), true);
    toastClose.click();
    assert.equal(toast.classList.contains('on'), false);
  }
});

test('KeyComboModal auto-focus, winget default.* "*", global shortcut shield, F3 gating, dmrunHotkey, and pointermove rAF coalescing', async (t) => {
  const { window, document, shell, sent, frameMessages, postFromFrame } = createHarness(t);
  shell.handleHostMessage({ t: 'skin', skin: NOVA_SKIN });

  // 1) Hidden -> visible floating TGUI window auto-focuses & posts dmrunRestoreFocus; focus=false and tooltip stay unfocused.
  const view = document.getElementById('view');
  view.focus();
  shell.handleHostMessage({ t: 'winclone', src: 'tgui_window', id: 'tgui-window-keybind' });
  shell.handleHostMessage({ t: 'browse', options: 'window=tgui-window-keybind;file=tgui.html;titlebar=0', html: '<html><body><div tabindex="-1"></div></body></html>' });
  const kb = shell.windows.get('tgui-window-keybind');
  assert.ok(kb);
  postFromFrame(kb.frame, { dmrunDocumentLoaded: 1 });
  frameMessages.get(kb.frame).length = 0;
  shell.handleHostMessage({ t: 'winset', control: 'tgui-window-keybind', params: 'is-visible=true' });
  await new Promise((r) => setTimeout(r, 10));
  assert.equal(document.activeElement, kb.frame);
  assert.ok(frameMessages.get(kb.frame).some((m) => m.dmrunRestoreFocus === true && m.generation === 1));

  // focus=false preserves non-focusing behavior.
  view.focus();
  shell.handleHostMessage({ t: 'winset', control: 'tgui-window-keybind', params: 'is-visible=false' });
  frameMessages.get(kb.frame).length = 0;
  shell.handleHostMessage({ t: 'winset', control: 'tgui-window-keybind', params: 'focus=false;is-visible=true' });
  await new Promise((r) => setTimeout(r, 10));
  assert.equal(document.activeElement, view);
  assert.equal(frameMessages.get(kb.frame).some((m) => m.dmrunRestoreFocus === true), false);

  // Passive tooltip stays unfocused on reveal.
  shell.handleHostMessage({ t: 'browse', options: 'window=tooltip;size=160x40', html: '<div>Tip</div>' });
  const tip = shell.windows.get('tooltip');
  postFromFrame(tip.frame, { dmrunDocumentLoaded: 1 });
  shell.handleHostMessage({ t: 'winset', control: 'tooltip', params: 'is-visible=true' });
  await new Promise((r) => setTimeout(r, 10));
  assert.equal(document.activeElement, view);

  // 2) winget("default.*", ["*"]) via byond://winget expands quoted flat keys.
  shell.handleHostMessage({ t: 'winset', control: 'default.f3skill', params: 'parent=default;name=F3;command="Cast \\"Fireball\\""' });
  frameMessages.get(kb.frame).length = 0;
  postFromFrame(kb.frame, { dmrunCall: 'byond://winget?id=default.*&property=*&callback=hk_cb', generation: 1 });
  const hkReply = frameMessages.get(kb.frame).find((m) => m.dmrunCallback?.name === 'hk_cb');
  assert.equal(hkReply?.dmrunCallback?.value['default.f3skill.name'], '"F3"');
  assert.equal(hkReply?.dmrunCallback?.value['default.f3skill.command'], '"Cast \\"Fireball\\""');

  // 3) F3 HUD is gated by developerMode && !macros.has('F3') && !macros.has('ANY').
  //    NOVA_SKIN has ANY macro -> F3 sends map_key instead of toggling performance HUD.
  view.focus();
  sent.length = 0;
  const f3Ev = new window.KeyboardEvent('keydown', { code: 'F3', key: 'F3', bubbles: true, cancelable: true });
  view.dispatchEvent(f3Ev);
  assert.equal(f3Ev.defaultPrevented, true);
  assert.equal(document.getElementById('performance-hud').hidden, true);
  assert.ok(sent.some((m) => m.t === 'map_key' && m.kind === 'down' && m.code === 'F3'));
  view.dispatchEvent(new window.KeyboardEvent('keyup', { code: 'F3', key: 'F3', bubbles: true, cancelable: true }));

  // 4) F1-F12 pressed while focus is in #cmd forwards map_key and prevents browser default.
  const cmd = document.getElementById('cmd');
  cmd.focus();
  sent.length = 0;
  const cmdF3 = new window.KeyboardEvent('keydown', { code: 'F3', key: 'F3', bubbles: true, cancelable: true });
  cmd.dispatchEvent(cmdF3);
  assert.equal(cmdF3.defaultPrevented, true);
  assert.ok(sent.some((m) => m.t === 'map_key' && m.kind === 'down' && m.code === 'F3'));
  cmd.dispatchEvent(new window.KeyboardEvent('keyup', { code: 'F3', key: 'F3', bubbles: true, cancelable: true }));
  assert.ok(sent.some((m) => m.t === 'map_key' && m.kind === 'up' && m.code === 'F3'));

  // Ctrl+S inside #cmd is prevented by shortcut shield (never leaks Save Page), while Ctrl+C is allowed.
  const cmdCtrlS = new window.KeyboardEvent('keydown', { code: 'KeyS', key: 's', ctrlKey: true, bubbles: true, cancelable: true });
  cmd.dispatchEvent(cmdCtrlS);
  assert.equal(cmdCtrlS.defaultPrevented, true);
  const cmdCtrlC = new window.KeyboardEvent('keydown', { code: 'KeyC', key: 'c', ctrlKey: true, bubbles: true, cancelable: true });
  cmd.dispatchEvent(cmdCtrlC);
  assert.equal(cmdCtrlC.defaultPrevented, false);

  // Global shortcut shield also protects Launcher mode (while preserving Ctrl+K quick connect).
  shell.handleHostMessage({ t: 'native_mode', mode: 'launcher' });
  const launcherF5 = new window.KeyboardEvent('keydown', { code: 'F5', key: 'F5', bubbles: true, cancelable: true });
  window.dispatchEvent(launcherF5);
  assert.equal(launcherF5.defaultPrevented, true);
  const launcherCtrlS = new window.KeyboardEvent('keydown', { code: 'KeyS', key: 's', ctrlKey: true, bubbles: true, cancelable: true });
  document.getElementById('launcher-root').dispatchEvent(launcherCtrlS);
  assert.equal(launcherCtrlS.defaultPrevented, true);
  shell.handleHostMessage({ t: 'native_mode', mode: 'ingame' });

  // Middle mousedown, auxclick, dragover, drop are all prevented.
  const midDown = new window.MouseEvent('mousedown', { button: 1, bubbles: true, cancelable: true });
  document.body.dispatchEvent(midDown);
  assert.equal(midDown.defaultPrevented, true);
  const auxEv = new window.MouseEvent('auxclick', { button: 3, bubbles: true, cancelable: true });
  document.body.dispatchEvent(auxEv);
  assert.equal(auxEv.defaultPrevented, true);
  const dragEv = new window.Event('dragover', { bubbles: true, cancelable: true });
  document.body.dispatchEvent(dragEv);
  assert.equal(dragEv.defaultPrevented, true);
  const dropEv = new window.Event('drop', { bubbles: true, cancelable: true });
  document.body.dispatchEvent(dropEv);
  assert.equal(dropEv.defaultPrevented, true);

  // 5) { dmrunHotkey } from an iframe forwards map_key down & up to Rust.
  sent.length = 0;
  postFromFrame(kb.frame, { dmrunHotkey: { kind: 'down', code: 'F5', key: 'F5', shift: false, ctrl: false, alt: false, repeat: false }, generation: 1 });
  postFromFrame(kb.frame, { dmrunHotkey: { kind: 'up', code: 'F5', key: 'F5', shift: false, ctrl: false, alt: false, repeat: false }, generation: 1 });
  assert.deepEqual(
    sent.filter((m) => m.t === 'map_key').map((m) => [m.kind, m.code]),
    [['down', 'F5'], ['up', 'F5']],
  );

  // 6) pointermove timer coalescing: 5 rapid moves emit 1 latest move on the coalescing timer
  //    without calling requestAnimationFrame (avoids waking WebKitGTK's full-window SHM compositor);
  //    rapid moves followed by pointerdown/wheel flush latest move synchronously BEFORE down/wheel!
  sent.length = 0;
  let pointerMoveRafCalls = 0;
  const origRaf = globalThis.requestAnimationFrame;
  globalThis.requestAnimationFrame = (fn) => {
    pointerMoveRafCalls++;
    return origRaf(fn);
  };
  try {
    for (let i = 1; i <= 5; i++) {
      view.dispatchEvent(new window.MouseEvent('pointermove', { clientX: i * 10, clientY: i * 20, bubbles: true }));
    }
    assert.equal(pointerMoveRafCalls, 0, 'pointermove must not call requestAnimationFrame');
    assert.equal(sent.filter((m) => m.t === 'map_pointer').length, 0, 'moves must wait for coalescing timer');
    await new Promise((r) => setTimeout(r, 35));
    const coalesced = sent.filter((m) => m.t === 'map_pointer');
    assert.equal(coalesced.length, 1);
    assert.equal(coalesced[0].kind, 'move');
    assert.equal(coalesced[0].x, 50);
    assert.equal(coalesced[0].y, 100);

    sent.length = 0;
    view.dispatchEvent(new window.MouseEvent('pointermove', { clientX: 11, clientY: 22, bubbles: true }));
    view.dispatchEvent(new window.MouseEvent('pointermove', { clientX: 77, clientY: 88, bubbles: true }));
    view.dispatchEvent(new window.MouseEvent('pointerdown', { clientX: 77, clientY: 88, button: 0, buttons: 1, bubbles: true }));
    assert.equal(pointerMoveRafCalls, 0, 'flushed pointermove+pointerdown must not call requestAnimationFrame');
    const clickSeq = sent.filter((m) => m.t === 'map_pointer');
    assert.deepEqual(clickSeq.map((m) => [m.kind, m.x, m.y]), [['move', 77, 88], ['down', 77, 88]]);
    // Ensure no duplicate stale timer move fires after synchronous flush.
    await new Promise((r) => setTimeout(r, 35));
    assert.equal(sent.filter((m) => m.t === 'map_pointer').length, 2);
  } finally {
    globalThis.requestAnimationFrame = origRaf;
  }
});

test('native_session_reset clears stale statbrowser/TGUI windows, mounts replacement iframe before srcdoc, and input.focus=false blurs cmd', (t) => {
  const { shell, document, postFromFrame } = createHarness(t);
  shell.handleHostMessage({ t: 'skin', skin: NOVA_SKIN });
  shell.handleHostMessage({ t: 'browse', options: 'window=statbrowser;file=statbrowser.html', html: '<div>old stat</div>' });
  shell.handleHostMessage({ t: 'browse', options: 'window=tgui-window-1;file=tgui.html;size=400x300', html: '<div>old tgui</div>' });
  const oldStat = shell.windows.get('statbrowser');
  assert.ok(oldStat);
  postFromFrame(oldStat.frame, { dmrunDocumentLoaded: 1 });
  assert.equal(oldStat.box.style.display, '');

  // Reloading statbrowser mounts the replacement iframe into the live DOM BEFORE srcdoc is assigned.
  let wasConnectedOnSrcdoc = null;
  const origCreateElement = document.createElement.bind(document);
  document.createElement = (tag, ...rest) => {
    const el = origCreateElement(tag, ...rest);
    if (String(tag).toLowerCase() === 'iframe') {
      const desc = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el), 'srcdoc');
      if (desc?.set) {
        Object.defineProperty(el, 'srcdoc', {
          configurable: true,
          get() { return desc.get.call(this); },
          set(v) {
            wasConnectedOnSrcdoc = this.isConnected;
            return desc.set.call(this, v);
          },
        });
      }
    }
    return el;
  };
  try {
    shell.handleHostMessage({ t: 'browse', options: 'window=statbrowser;file=statbrowser.html', html: '<div>reloaded stat</div>' });
  } finally {
    document.createElement = origCreateElement;
  }
  assert.equal(wasConnectedOnSrcdoc, true, 'replacement iframe must be attached to DOM before srcdoc assignment');

  // Reconnect session reset tears down all stale windows/iframes and overrides so the new session starts clean.
  shell.handleHostMessage({ t: 'native_session_reset' });
  assert.equal(shell.windows.size, 0);
  assert.equal(document.querySelector('[data-control-id="statbrowser"]'), null);
  assert.equal(document.querySelector('[data-control-id="tgui-window-1"]'), null);

  // Fresh statbrowser after reset starts hidden (via `.win-hidden`, never `display: none` so
  // WebKitGTK preserves DPI page-zoom on docked iframes) until its own new document reports ready.
  shell.handleHostMessage({ t: 'browse', options: 'window=statbrowser;file=statbrowser.html', html: '<div>fresh stat</div>' });
  const freshStat = shell.windows.get('statbrowser');
  assert.ok(freshStat);
  assert.equal(shell.shown(freshStat), false, 'fresh statbrowser after reset must not inherit stale dockReady');
  assert.equal(freshStat.box.classList.contains('win-hidden'), true);
  assert.notEqual(freshStat.box.style.display, 'none', 'docked iframe must stay laid out while hidden');
  postFromFrame(freshStat.frame, { dmrunDocumentLoaded: 1 });
  assert.equal(shell.shown(freshStat), true);
  assert.equal(freshStat.box.classList.contains('win-hidden'), false);
  assert.equal(freshStat.box.style.display, '');

  // winset input.focus=false blurs #cmd and restores map focus.
  const cmd = document.getElementById('cmd');
  shell.handleHostMessage({ t: 'winset', control: 'mainwindow.input', params: 'focus=true' });
  assert.equal(document.activeElement, cmd);
  shell.handleHostMessage({ t: 'winset', control: 'mainwindow.input', params: 'focus=false' });
  assert.notEqual(document.activeElement, cmd);

  // Error boundary prevents malformed host packets from crashing the shell loop.
  assert.doesNotThrow(() => shell.handleHostMessage(null));
});

test('fallback status keeps focus and refreshed actions while chat history stays local to this world', (t) => {
  const { shell, sent, document, window } = createHarness(t);
  const key = (el, key, options = {}) => el.dispatchEvent(new window.KeyboardEvent('keydown', {
    key, code: key, cancelable: true, bubbles: true, ...options,
  }));
  const update = (time, id) => shell.handleHostMessage({
    t: 'statpanels', active: 'Station', panels: [
      { name: 'Station', lines: [['Time', time], ['Here', 'Location', id]] },
      { name: 'Other', lines: [['Updated', time]] },
    ],
  });
  update('10:00', 7);
  const action = document.querySelector('#stat-body a');
  action.focus();
  update('10:01', 7);
  assert.equal(document.activeElement, action);
  key(action, 'Enter');
  key(action, 'Enter', { repeat: true });
  assert.deepEqual(sent.filter(m => m.t === 'stat_click'), [{ t: 'stat_click', id: 7 }]);
  update('10:02', 9);
  assert.equal(action.isConnected, false);
  key(document.querySelector('#stat-body a'), ' ');
  assert.equal(sent.findLast(m => m.t === 'stat_click').id, 9);
  const tabs = document.querySelectorAll('#stat-tabs button');
  tabs[0].focus();
  key(tabs[0], 'ArrowRight');
  assert.equal(document.activeElement, tabs[1]);
  tabs[1].click();
  assert.equal(tabs[1].getAttribute('aria-pressed'), 'true');
  assert.match(document.querySelector('#stat-body').textContent, /10:02/);
  shell.handleHostMessage({ t: 'native_status', connected: true });
  shell.handleHostMessage({ t: 'verbs', list: ['run'] });
  const cmd = document.querySelector('#cmd');
  cmd.focus();
  cmd.value = '测试';
  key(cmd, 'Enter');
  cmd.value = 'run example';
  key(cmd, 'Enter');
  cmd.value = '草稿';
  key(cmd, 'ArrowUp', { isComposing: true });
  key(cmd, 'ArrowUp', { shiftKey: true });
  assert.equal(cmd.value, '草稿');
  key(cmd, 'ArrowUp');
  assert.equal(cmd.value, '测试');
  key(cmd, 'ArrowDown');
  assert.equal(cmd.value, '草稿');
  assert.equal(sent.some(m => m.t === 'map_key'), false);
  shell.handleHostMessage({ t: 'native_session_reset' });
  assert.equal(document.querySelector('#stat-tabs,#stat-body'), null);
  key(cmd, 'ArrowUp');
  assert.equal(cmd.value, '');
});

test('settings respects composing Escape, restores its trigger and splitters expose keyboard bounds', t => {
  const { document, window, shell } = createHarness(t);
  const button = document.getElementById('gtb-settings');
  button.focus();
  button.click();
  assert.equal(document.activeElement.id, 'dm-settings-close');
  const escape = () => document.activeElement.dispatchEvent(new window.KeyboardEvent('keydown', {
    key: 'Escape', code: 'Escape', bubbles: true,
  }));
  document.activeElement.dispatchEvent(new window.Event('compositionstart', { bubbles: true }));
  escape();
  assert.equal(shell.settingsOverlay.isOpen, true);
  document.activeElement.dispatchEvent(new window.Event('compositionend', { bubbles: true }));
  escape();
  assert.equal(document.activeElement, button);
  const split = document.getElementById('hsplit');
  for (const [key, value] of [['Home', '12'], ['End', '80'], ['ArrowUp', '76']]) {
    split.dispatchEvent(new window.KeyboardEvent('keydown', { key, code: key, bubbles: true }));
    assert.equal(split.getAttribute('aria-valuenow'), value);
    assert.equal(window.localStorage.getItem('dmrun-native:statSplit'), value);
  }
});

test('native verb search survives host refreshes, locale changes and composing keys without map input', t => {
  const { shell, sent, document, window } = createHarness(t);
  const deliver = list => shell.handleHostMessage({ t: 'verbs', list });
  const list = ['Alpha', 'Beta', 'find', 'status', 'me', 'who', 'inspect', 'say', '查看'];
  deliver(list.slice(0, 8));
  assert.equal(document.querySelector('.verb-search'), null);
  deliver(list);
  const search = document.querySelector('.verb-search');
  const cmd = document.querySelector('#cmd');
  const key = (key, options = {}) => search.dispatchEvent(new window.KeyboardEvent('keydown', {
    key, code: key, bubbles: true, cancelable: true, ...options,
  }));
  search.focus();
  search.value = '查';
  search.dispatchEvent(new window.Event('input'));
  const matched = document.querySelector('#verbs button:not([hidden])');
  deliver(list.slice());
  assert.equal(document.querySelector('#verbs button:not([hidden])'), matched);
  search.dispatchEvent(new window.Event('compositionstart', { bubbles: true }));
  deliver([...list, 'settings']);
  assert.equal(document.activeElement, search);
  assert.equal(search.value, '查');
  key('Enter');
  key('Escape');
  assert.equal(search.value, '查');
  assert.equal(document.activeElement, search);
  search.dispatchEvent(new window.Event('compositionend', { bubbles: true }));
  key('Enter', { keyCode: 229 });
  key('Enter', { repeat: true });
  assert.equal(cmd.value, '');
  shell.handleHostMessage({ t: 'locale', locale: 'en' });
  assert.equal(search.getAttribute('aria-label'), 'Search verbs');
  assert.equal(document.querySelector('#cmd-send').getAttribute('aria-label'), 'Send message or command');
  key('Enter');
  assert.equal(cmd.value, '查看 ');
  assert.equal(document.activeElement, cmd);
  search.focus();
  key('Escape');
  assert.equal(search.value, '');
  assert.equal(document.querySelectorAll('#verbs button:not([hidden])').length, 10);
  key('Escape');
  assert.equal(document.activeElement.id, 'view');
  assert.equal(sent.filter(m => m.t === 'map_key' || m.t === 'command').length, 0);
  shell.handleHostMessage({ t: 'native_session_reset' });
  deliver(list);
  assert.notEqual(document.querySelector('.verb-search'), search);
});

test('click and Enter share native submission, protecting IME, recovery drafts, skin input and game focus', t => {
  const { shell, sent, document, window } = createHarness(t);
  const cmd = document.querySelector('#cmd');
  const button = document.querySelector('#cmd-send');
  const delivered = () => sent.filter(m => m.t === 'command').map(m => m.text);
  const key = (key, options = {}) => cmd.dispatchEvent(new window.KeyboardEvent('keydown', {
    key, code: key, bubbles: true, cancelable: true, ...options,
  }));
  assert.equal(button.disabled, true);
  shell.handleHostMessage({ t: 'native_session_connected' });
  assert.equal(button.disabled, false);
  cmd.focus();
  cmd.value = '草稿';
  cmd.dispatchEvent(new window.Event('compositionstart', { bubbles: true }));
  key('Enter');
  key('Escape');
  assert.equal(document.activeElement, cmd);
  button.dispatchEvent(new window.Event('pointerdown'));
  cmd.dispatchEvent(new window.Event('compositionend', { bubbles: true }));
  button.click();
  assert.equal(cmd.value, '草稿');
  key('Enter', { repeat: true });
  assert.deepEqual(delivered(), []);
  button.click();
  assert.deepEqual(delivered(), ['say 草稿']);
  assert.equal(cmd.value, '');
  assert.equal(document.activeElement, cmd);
  shell.handleHostMessage({ t: 'verbs', list: ['bytes'] });
  cmd.value = 'bytes proof';
  shell.handleHostMessage({ t: 'native_disconnected', intentional: true });
  key('Enter');
  button.click();
  assert.equal(button.disabled, true);
  assert.equal(cmd.value, 'bytes proof');
  shell.handleHostMessage({ t: 'native_status', connected: true });
  assert.deepEqual(delivered(), ['say 草稿']);
  button.click();
  assert.deepEqual(delivered(), ['say 草稿', 'bytes proof']);
  shell.winset('input', { command: 'custom' });
  cmd.value = 'private';
  button.click();
  assert.equal(delivered().at(-1), 'custom private');
  shell.winset('input', { command: '' });
  key('ArrowUp');
  assert.equal(cmd.value, '草稿');
  key('ArrowDown');
  assert.equal(cmd.value, '');
  assert.equal(sent.some(m => m.t === 'map_key'), false);
  cmd.value = 'keep';
  shell.handleHostMessage({ t: 'replaced' });
  button.click();
  assert.equal(cmd.value, 'keep');
  shell.handleHostMessage({ t: 'native_session_reset' });
  assert.equal(cmd.value, '');
});

test('chat follow state survives docked TGUI and respects the game-owned command input', t => {
  const { document, shell, postFromFrame, sent, window } = createHarness(t);
  shell.handleHostMessage({ t: 'native_status', connected: true });
  shell.handleHostMessage({ t: 'skin', skin: NOVA_SKIN });
  const out = document.querySelector('#out'), jump = document.querySelector('#jump-latest');
  const cmd = document.querySelector('#cmd'), send = document.querySelector('#cmd-send');
  let top = 0;
  Object.defineProperties(out, {
    clientHeight: { get: () => out.style.display === 'none' ? 0 : 80 },
    scrollHeight: { get: () => out.style.display === 'none' ? 0 : out.children.length * 20 },
    scrollTop: { get: () => top, set: value => { top = Math.max(0, Math.min(value, out.scrollHeight - out.clientHeight)); } },
  });
  for (let i = 0; i < 12; i++) shell.print('line ' + i);
  assert.equal(top, 160);
  out.scrollTop = 20;
  out.dispatchEvent(new window.Event('scroll'));
  shell.print('new');
  assert.equal(top, 20);
  assert.equal(jump.hidden, false);
  shell.handleHostMessage({ t: 'browse', options: 'window=browseroutput', html: '<p>game-owned chat</p>' });
  const chat = shell.windows.get('browseroutput');
  postFromFrame(chat.frame, { dmrunDocumentLoaded: 1 });
  postFromFrame(chat.frame, { dmrunTopic: '?tgui=1&type=ready', generation: 1 });
  assert.equal(jump.hidden, true);
  send.focus();
  postFromFrame(chat.frame, { dmrunCommandInput: true, generation: 1 });
  assert.equal(document.activeElement.id, 'view');
  cmd.value = 'hidden draft';
  send.click();
  assert.equal(cmd.value, 'hidden draft');
  assert.equal(sent.some(m => m.t === 'command'), false);
  shell.print('arrival while hidden');
  shell.show(chat, false);
  assert.equal(top, 20);
  assert.equal(jump.hidden, false);
  jump.click();
  assert.equal(top, out.scrollHeight - out.clientHeight);
  assert.equal(jump.hidden, true);
  assert.equal(document.activeElement, cmd);
  shell.show(chat, true);
  shell.print('another hidden arrival');
  shell.show(chat, false);
  assert.equal(top, out.scrollHeight - out.clientHeight);
  assert.equal(jump.hidden, true);
});

test('DMF infobuttons render in #skin-actions, honor live winset updates, and route .reconnect locally', (t) => {
  const { window, document, shell, sent } = createHarness(t);
  const skin = {
    windows: {
      ...NOVA_SKIN.windows,
      mainwindow: {
        elems: [
          { id: 'mainwindow', type: 'MAIN', 'is-default': 'true' },
          { id: 'mainvsplit', type: 'CHILD', left: 'mapwindow', right: 'info_and_buttons' },
        ],
      },
      info_and_buttons: {
        elems: [
          { id: 'info_and_buttons', type: 'MAIN', 'is-pane': 'true' },
          { id: 'split', type: 'CHILD', left: 'infobuttons', right: 'infowindow' },
        ],
      },
      infobuttons: {
        elems: [
          { id: 'infobuttons', type: 'MAIN', 'is-pane': 'true' },
          { id: 'options', type: 'BUTTON', text: 'Menu', command: '.winset "mapwindow.escape_menu.is-visible=true"' },
          { id: 'emotes', type: 'BUTTON', text: 'Emotes', command: 'Emote-Panel' },
          { id: 'reconnect', type: 'BUTTON', text: 'Reconnect', command: '.reconnect' },
          { id: 'relay', type: 'BUTTON', text: 'Use Relay', command: 'connect-to-relay' },
        ],
      },
    },
  };
  shell.handleHostMessage({ t: 'skin', skin });
  const bar = document.getElementById('skin-actions');
  assert.ok(bar);
  const labels = () => [...bar.querySelectorAll('button')].map((b) => b.textContent);
  assert.deepEqual(labels(), ['Menu', 'Emotes', 'Reconnect', 'Use Relay']);

  // Clicking Emotes sends game verb command; clicking Reconnect dispatches native_action reconnect (NOT server command).
  sent.length = 0;
  bar.querySelector('[data-skin-action-id="infobuttons.emotes"]').click();
  assert.deepEqual(sent.filter((m) => m.t === 'command').map((m) => m.text), ['Emote-Panel']);

  sent.length = 0;
  bar.querySelector('[data-skin-action-id="infobuttons.reconnect"]').click();
  assert.deepEqual(sent.filter((m) => m.t === 'command'), [], '.reconnect must not be sent as a server verb');
  assert.deepEqual(
    sent.filter((m) => m.t === 'native_action').map((m) => m.action),
    ['reconnect'],
  );

  // Live winset hides relay button even though SkinWindows tracks infobuttons.
  shell.handleHostMessage({ t: 'winset', control: 'infobuttons.relay', params: 'is-visible=false' });
  assert.deepEqual(labels(), ['Menu', 'Emotes', 'Reconnect']);

  // Overflow menu blocks game keys and Ctrl+, even if focus leaves buttons, and closes on launcher switch without swallowing Escape.
  const more = document.getElementById('skin-more');
  const barRow = bar.parentElement;
  Object.defineProperty(bar, 'scrollWidth', { configurable: true, get: () => 400 });
  Object.defineProperty(barRow, 'clientWidth', { configurable: true, get: () => 120 });
  bar.getBoundingClientRect = () => ({ left: 0, top: 0, right: 120, bottom: 20, width: 120, height: 20 });
  const origBtnRect = window.HTMLButtonElement.prototype.getBoundingClientRect;
  window.HTMLButtonElement.prototype.getBoundingClientRect = function () {
    if (this.parentElement === bar) {
      const i = [...bar.children].indexOf(this);
      return { left: i * 80, top: 0, right: (i + 1) * 80, bottom: 20, width: 80, height: 20 };
    }
    return origBtnRect.call(this);
  };
  t.after(() => { window.HTMLButtonElement.prototype.getBoundingClientRect = origBtnRect; });
  shell.handleHostMessage({ t: 'winset', control: 'infobuttons.relay', params: 'is-visible=true' });
  assert.equal(more.hidden, false);
  more.click();
  const popup = document.querySelector('.map-context');
  assert.ok(popup, 'overflow .map-context should be open');
  assert.equal(more.getAttribute('aria-expanded'), 'true');
  const padDown = new window.MouseEvent('mousedown', { bubbles: true, cancelable: true });
  popup.dispatchEvent(padDown);
  assert.equal(padDown.defaultPrevented, true, 'clicking non-button .map-context padding should prevent blur');
  // Even if focus moves to body while .map-context is open, map keys and Ctrl+, remain blocked.
  document.body.focus();
  sent.length = 0;
  window.dispatchEvent(new window.KeyboardEvent('keydown', { key: 'w', code: 'KeyW', bubbles: true, cancelable: true }));
  window.dispatchEvent(new window.KeyboardEvent('keydown', { key: 'ArrowDown', code: 'ArrowDown', bubbles: true, cancelable: true }));
  assert.deepEqual(sent.filter((m) => m.t === 'map_key'), [], '.map-context must block map_key packets');
  document.dispatchEvent(new window.KeyboardEvent('keydown', { key: ',', code: 'Comma', ctrlKey: true, bubbles: true, cancelable: true }));
  assert.equal(shell.settingsOverlay.isOpen, false, 'Ctrl+, must not open settings over open .map-context');
  // Switching to launcher mode closes the overflow menu and does not swallow the next Escape.
  shell.handleHostMessage({ t: 'native_mode', mode: 'launcher' });
  assert.equal(document.querySelector('.map-context'), null);
  assert.equal(more.getAttribute('aria-expanded'), 'false');
  const launcherEsc = new window.KeyboardEvent('keydown', { key: 'Escape', code: 'Escape', bubbles: true, cancelable: true });
  document.body.dispatchEvent(launcherEsc);
  assert.equal(launcherEsc.defaultPrevented, false, 'Escape in launcher mode must not be swallowed after overflow menu closed');
  shell.handleHostMessage({ t: 'native_mode', mode: 'ingame' });

  // Session reset clears #skin-actions.
  shell.handleHostMessage({ t: 'native_session_reset' });
  assert.deepEqual(labels(), []);
});

test('controls help follows the macro set of the game while it is open', t => {
  const { document, shell } = createHarness(t);
  shell.handleHostMessage({ t: 'skin', skin: {
    windows: { mainwindow: { elems: [{ id: 'mainwindow', type: 'MAIN', 'is-default': 'true', macro: 'walk' }] } },
    macros: { walk: { elems: [{ name: 'T', command: 'say' }] }, type: { elems: [{ name: 'W', command: 'write' }, { name: 'F1', command: 'help' }] } },
  } });
  document.getElementById('help-toggle').click();
  const game = () => [...document.querySelectorAll('#controls-macros .controls-row')].map(row => row.textContent);
  const own = () => [...document.querySelectorAll('[data-own-key]')].filter(row => !row.hidden).map(row => row.dataset.ownKey);
  assert.deepEqual(game(), ['sayT']);
  assert.deepEqual(own(), ['F1', 'F11']);
  shell.handleHostMessage({ t: 'winset', control: 'mainwindow', params: 'macro=type' });
  assert.deepEqual(game(), ['writeW', 'helpF1']);
  assert.deepEqual(own(), ['F11']);
  assert.equal(document.querySelector('#controls-move kbd').textContent, 'ASD');
  // Live developerMode, map right-click, and popup_mode updates refresh open Controls Help without applyLocale.
  shell.handleHostMessage({ t: 'native_settings_state', developerMode: true });
  assert.deepEqual(own(), ['F11', 'F3', 'F4']);
  assert.equal(document.getElementById('controls-popup').hidden, false);
  assert.equal(document.getElementById('controls-popup-shift').hidden, true);
  shell.handleHostMessage({ t: 'winset', control: 'map', params: 'right-click=true' });
  assert.equal(document.getElementById('controls-popup-shift').hidden, false);
  shell.handleHostMessage({ t: 'popup_mode', enabled: false });
  assert.equal(document.getElementById('controls-popup').hidden, true);
  shell.handleHostMessage({ t: 'popup_mode', enabled: true });
  assert.equal(document.getElementById('controls-popup').hidden, false);
  // Malformed +UP macros, quoted-empty commands, and F3+ALT+F3 conflicts stay safe and accurate.
  shell.handleHostMessage({ t: 'skin', skin: {
    windows: { mainwindow: { elems: [{ id: 'mainwindow', type: 'MAIN', 'is-default': 'true', macro: 'edge' }] } },
    macros: { edge: { elems: [
      { name: '+UP', command: 'boom' },
      { name: 'X', command: '""' },
      { name: 'X+UP', command: 'release-x' },
      { name: 'F3', command: 'who' },
      { name: 'ALT+F3', command: 'hud' },
    ] } },
  } });
  assert.deepEqual(own(), ['F1', 'F11', 'F4']);
  assert.ok(game().some(row => row.startsWith('release-xX')));
  assert.ok(!game().some(row => row === 'X'));
  shell.applyLocale('ru');
  assert.match(document.getElementById('controls-help').textContent, /Клавиши этой игры/);
});

test('native F4 inspector uses the shared drawer and consumes live plane and atom replies', t => {
  const {window, document, sent, shell} = createHarness(t);
  shell.handleHostMessage({t:'native_mode',mode:'ingame'});
  shell.handleHostMessage({t:'native_settings_state',developerMode:true});
  const view = document.getElementById('view');
  view.focus();
  const f4 = () => view.dispatchEvent(new window.KeyboardEvent('keydown',{key:'F4',code:'F4',bubbles:true,cancelable:true}));
  f4();
  const panel = document.getElementById('inspector');
  assert.equal(panel.hidden, false);
  assert.ok(sent.some(m => m.t === 'inspect' && m.id === 0));
  shell.handleHostMessage({t:'inspect_planes',id:7,graph:[{id:17,plane:5,blend:4,source:'*map',target:'lighting_plane',filters:null},
    {id:18,plane:6,blend:0,source:null,target:null,filters:[]}]});
  shell.handleHostMessage({t:'inspect_reply',id:7,name:'console',vars:[['value','abc']]});
  assert.match(panel.textContent,/console/);
  panel.querySelector('[data-inspector-focus=vars]').click();
  assert.match(panel.textContent,/abc/);
  panel.querySelector('[data-inspector-focus=graph]').click();
  assert.match(panel.textContent,/lighting_plane/);
  f4();
  assert.equal(panel.hidden, true);
});

test('native in-game settings normalize core fields, emit wire AA and restore keyboard focus', t => {
  const {window, document, sent, shell} = createHarness(t);
  const view = document.getElementById('view');
  const key = (code, options = {}) => document.activeElement.dispatchEvent(new window.KeyboardEvent('keydown',
    {key:code,code,bubbles:true,cancelable:true,...options}));
  shell.handleHostMessage({t:'native_mode',mode:'ingame'});
  shell.handleHostMessage({t:'native_settings_state',developerMode:true,render:{
    preset:'balanced', antiAliasing:true, giIntensity:4, scalingMode:'stretch', resolutionScale:1.25,
    radianceCascades:true, vsync:false, maxFps:90,
  }});
  view.focus();
  key('Comma',{ctrlKey:true,isComposing:true});
  assert.equal(shell.settingsOverlay.isOpen,false);
  key('Comma',{ctrlKey:true});
  const get = id => document.getElementById(id);
  assert.equal(document.activeElement.id,'dm-settings-close');
  assert.equal(get('dm-opt-aa').value,'smaa');
  assert.equal(get('dm-opt-map-scaling').value,'stretch');
  assert.equal(get('dm-opt-gi-intensity').max,'1.5');
  assert.equal(get('dm-opt-gi-intensity').value,'1.5');
  document.querySelector('[data-preset-option="high"]').click();
  const settings = sent.filter(m => m.t === 'native_action' && m.action === 'update_settings').at(-1).payload.render;
  assert.equal(settings.antiAliasing,'sharp_bilinear');
  assert.equal(settings.scalingMode,'stretch');
  assert.equal(settings.giIntensity,.7);
  assert.equal(settings.resolutionScale,1.25);
  assert.equal(settings.maxFps,90);
  key('Escape');
  assert.equal(document.activeElement,view);
  key('F4',{shiftKey:true});
  assert.equal(get('inspector').hidden,false);
  key('Escape');
  assert.equal(get('inspector').hidden,true);
});

test('native replay bridge routes the shared HUD to Rust and keeps listing notifications separate', t=>{
  const {shell,document,sent,window}=createHarness(t);
  assert.equal(shell.replayInstalled,true);
  shell.handleHostMessage({t:'locale',locale:'zh-Hans'});
  shell.handleHostMessage({t:'replay_state',player:{tick:2,first:1,last:20,playing:true,speed:1,
    camera:[16,8,2],mobs:[{id:1,name:'Alice'}],follow:null,pov:false}});
  const hud=document.getElementById('replay-hud');
  assert.ok(hud);
  const sendButton=label=>[...hud.querySelectorAll('button')].find(b=>b.textContent===label).click();
  // Explicitly verified in zh-Hans regardless of host runner OS locale.
  assert.ok([...hud.querySelectorAll('button')].some(b=>b.textContent==='暂停'));
  // Hide/show toggle collapses the floating bar cleanly.
  const hideBtn=[...hud.querySelectorAll('button')].find(b=>b.textContent.includes('隐藏'));
  assert.ok(hideBtn);
  hideBtn.click();
  assert.equal(hud.classList.contains('collapsed'),true);
  const showBtn=[...hud.querySelectorAll('button')].find(b=>b.textContent.includes('控制条'));
  assert.ok(showBtn);
  showBtn.click();
  assert.equal(hud.classList.contains('collapsed'),false);
  // Switching locale updates replay HUD live.
  shell.handleHostMessage({t:'locale',locale:'en'});
  sendButton('Pause');
  assert.deepEqual(sent.at(-1),{t:'native_action',action:'replay_control',payload:{action:'pause'}});
  const select=hud.querySelector('[aria-label="Follow mob"]');
  select.value='1';
  select.dispatchEvent(new window.Event('change'));
  assert.deepEqual(sent.at(-1).payload,{action:'follow',id:1});
  shell.handleHostMessage({t:'replay_state',files:['/tmp/test.dmrec'],enabled:true});
  assert.ok(hud.isConnected);
  sendButton('Close ×');
  assert.equal(sent.at(-1).payload.action,'close');
  assert.equal(hud.isConnected,false);
});

test('native replay export drawer routes AV1 video & dmrec clip IPC and tracks progress', async t => {
  const {shell,document,sent,window}=createHarness(t);
  shell.handleHostMessage({t:'locale',locale:'zh-Hans'});
  shell.handleHostMessage({t:'replay_state',player:{
    tick:5,first:1,last:100,playing:false,speed:1,rate:2,round_id:'r-77',
    camera:[16,8,1],mobs:[],follow:null,pov:false,
    export_formats:[
      {id:'av1-mp4',label:'MP4 (AV1)',ext:'mp4'},
      {id:'av1-webm',label:'WebM (AV1)',ext:'webm'},
    ],
  }});
  const hud=document.getElementById('replay-hud');
  assert.ok(hud);
  const expToggle=[...hud.querySelectorAll('button')].find(b=>b.textContent.includes('导出'));
  assert.ok(expToggle);
  expToggle.click();
  const fmtSelect=hud.querySelector('.export-grid select');
  fmtSelect.value='av1-webm';
  fmtSelect.dispatchEvent(new window.Event('change'));
  const videoBtn=hud.querySelector('.export-actions button.primary');
  videoBtn.click();
  const videoMsg=sent.find(m=>m.action==='replay_export_video');
  assert.ok(videoMsg);
  assert.equal(videoMsg.payload.formatId,'av1-webm');
  assert.equal(videoMsg.payload.startTick,1);
  assert.equal(videoMsg.payload.endTick,100);
  shell.handleHostMessage({t:'replay_export',event:'progress',phase:'recording',fraction:0.5,tick:50,startTick:1,endTick:100});
  assert.ok(hud.querySelector('.export-status').textContent.includes('50%'));
  shell.handleHostMessage({t:'replay_export',event:'done',filename:'dmrun-replay-r-77-1-100.webm',size:65536});
  await new Promise(r=>setTimeout(r,10));
  assert.ok(hud.querySelector('.export-status').textContent.includes('dmrun-replay-r-77-1-100.webm'));
});

test('native warm reboot uses packet boot, jitter and admission, legacy waits 3000 ms', async t => {
  const {shell,sent,document}=createHarness(t);
  t.mock.timers.enable({apis:['setTimeout','setInterval','Date']});
  t.mock.method(Math,'random',()=>.5);
  const calls=[];
  const responses=[{boot:7},{boot:8,admission_open:false},{boot:8},{boot:9}];
  t.mock.method(globalThis,'fetch',async()=>{calls.push(Date.now());return Response.json(responses.shift());});
  const tick=async ms=>{t.mock.timers.tick(ms);await new Promise(r=>setImmediate(r));};
  shell.handleHostMessage({t:'reboot',warm:true,previous_boot:7,retry_after_ms:40,jitter_ms:250});
  assert.ok(document.getElementById('round-transition'));
  await tick(164);
  assert.deepEqual(calls,[]);
  await tick(1);
  await tick(100);
  assert.ok(!sent.some(m=>m.action==='reconnect'));
  await tick(100);
  assert.deepEqual(calls,[165,265,365]);
  assert.deepEqual(sent.filter(m=>m.action==='reconnect'),[{t:'native_action',action:'reconnect',payload:{rejoin_from:7}}]);
  shell.handleHostMessage({t:'reboot'});
  await tick(2999);
  assert.equal(calls.length,3);
  await tick(1);
  assert.equal(calls.at(-1),3365);
});

test('native settings route beam toggle and shared acoustic arcs', t=>{
  const {shell,sent,document,window}=createHarness(t);
  shell.handleHostMessage({t:'native_mode',mode:'ingame'});
  shell.handleHostMessage({t:'native_settings_state',render:{preset:'ultra',volumetric_beams:false}});
  shell.settingsOverlay.open();
  const beam=document.getElementById('dm-opt-volumetricBeams');
  assert.equal(beam.checked,false);
  beam.click();
  assert.equal(sent.filter(m=>m.action==='update_settings').at(-1).payload.render.volumetricBeams,true);
  const acoustic=document.getElementById('dm-opt-acoustic-hud');
  acoustic.value='accessibility';
  acoustic.dispatchEvent(new window.Event('change'));
  shell.settingsOverlay.close();
  shell.handleHostMessage({t:'acoustic_pulse',sector:3,diffusion:.9,intensity:.8,category:'alarm',duration_ms:600});
  assert.ok(document.querySelector('#stage svg path[transform="rotate(135)"]'));
});

test('IME teardown blurs prompt/TGUI/cmd inputs before map focus, heals stuck composing, and never preventDefaults Shift/Ctrl (#241)', t => {
  const { shell, sent, document, window, postFromFrame } = createHarness(t);
  shell.handleHostMessage({ t: 'native_mode', mode: 'ingame' });
  const view = document.getElementById('view');
  const cmd = document.getElementById('cmd');

  // 1. Prompt modal closing mid-composition must blur the active input BEFORE setting inert / removing.
  shell.handleHostMessage({ t: 'prompt', id: 91, kind: 'text', title: 'Say', message: 'Text:', default: '' });
  const modal = document.querySelector('.modal');
  const modalInput = modal.querySelector('input');
  assert.ok(modalInput);
  modalInput.focus();
  modalInput.dispatchEvent(new window.Event('compositionstart', { bubbles: true }));
  let blurBeforeInert = false;
  const origBlur = modalInput.blur.bind(modalInput);
  modalInput.blur = () => {
    blurBeforeInert = !modal.inert && modal.isConnected;
    origBlur();
  };
  const okBtn = modal.querySelector('.modal-actions button');
  assert.ok(okBtn);
  okBtn.click();
  assert.equal(blurBeforeInert, true, 'prompt input must blur before modal becomes inert or removed');
  assert.equal(document.activeElement, view);

  // Subsequent map key must forward immediately (composing must NOT remain stuck true).
  sent.length = 0;
  view.dispatchEvent(new window.KeyboardEvent('keydown', { code: 'KeyW', key: 'w', bubbles: true, cancelable: true }));
  view.dispatchEvent(new window.KeyboardEvent('keyup', { code: 'KeyW', key: 'w', bubbles: true, cancelable: true }));
  assert.deepEqual(
    sent.filter(m => m.t === 'map_key').map(m => [m.kind, m.code]),
    [['down', 'KeyW'], ['up', 'KeyW']],
  );

  // 2. Hiding / closing a loaded TGUI window posts { dmrunBlur: true } to its iframe before hiding.
  shell.handleHostMessage({ t: 'browse', options: 'window=tgui_say;size=231x30', html: '<html><body><input id="say"/></body></html>' });
  const tguiSay = shell.windows.get('tgui_say');
  assert.ok(tguiSay);
  postFromFrame(tguiSay.frame, { dmrunDocumentLoaded: 1 });
  const postedToIframe = [];
  Object.defineProperty(tguiSay.frame, 'contentWindow', {
    configurable: true,
    value: { postMessage: (msg) => postedToIframe.push(msg) },
  });
  shell.handleHostMessage({ t: 'winset', control: 'tgui_say', params: 'is-visible=true;focus=true' });
  postedToIframe.length = 0;
  shell.handleHostMessage({ t: 'winset', control: 'tgui_say', params: 'is-visible=false' });
  assert.ok(
    postedToIframe.some(m => m && m.dmrunBlur === true),
    'hiding TGUI window must post dmrunBlur to iframe',
  );

  // 3. focusMap() blurs an active editable input (#cmd) before focusing #view and clears composing.
  cmd.focus();
  cmd.dispatchEvent(new window.Event('compositionstart', { bubbles: true }));
  let cmdBlurred = false;
  const origCmdBlur = cmd.blur.bind(cmd);
  cmd.blur = () => {
    cmdBlurred = true;
    origCmdBlur();
  };
  shell.focusMap();
  assert.equal(cmdBlurred, true, 'focusMap must blur active editable element before focusing #view');
  assert.equal(document.activeElement, view);

  // 4. Bare Shift / Ctrl (including keyCode 229 and Ctrl+Shift) must NEVER call e.preventDefault() on #view.
  sent.length = 0;
  for (const init of [
    { code: 'ShiftLeft', key: 'Shift', shiftKey: true },
    { code: 'ShiftRight', key: 'Process', keyCode: 229, shiftKey: true },
    { code: 'ControlLeft', key: 'Control', ctrlKey: true },
    { code: 'ShiftLeft', key: 'Shift', ctrlKey: true, shiftKey: true },
  ]) {
    const ev = new window.KeyboardEvent('keydown', { ...init, bubbles: true, cancelable: true });
    if (init.keyCode !== undefined) Object.defineProperty(ev, 'keyCode', { value: init.keyCode });
    view.dispatchEvent(ev);
    assert.equal(ev.defaultPrevented, false, `must not preventDefault on ${init.code} (key=${init.key})`);
    view.dispatchEvent(new window.KeyboardEvent('keyup', { code: init.code, key: init.key, bubbles: true }));
  }
  assert.ok(sent.some(m => m.t === 'map_key' && m.kind === 'down' && m.code === 'ShiftLeft'));
  assert.ok(sent.some(m => m.t === 'map_key' && m.kind === 'down' && m.code === 'ControlLeft'));
});

test('native shell sound/file/icon upload prompts and color prompt work end-to-end', async t => {
  const { shell, sent, document, window } = createHarness(t);
  shell.handleHostMessage({ t: 'native_mode', mode: 'ingame' });

  const calls = [];
  let failOnce = true;
  t.mock.method(globalThis, 'fetch', async (url, init) => {
    calls.push({ url, init });
    if (failOnce) {
      failOnce = false;
      return new Response(JSON.stringify({ ok: false, error: 'upload rejected' }), { status: 413 });
    }
    return Response.json({ ok: true, name: 'theme.ogg', size: 12 });
  });

  // 1. Sound prompt uploads via /api/prompt-upload, recovers on error, and sends upload_token.
  sent.length = 0;
  shell.handleHostMessage({
    t: 'prompt',
    id: 301,
    kind: 'sound',
    title: 'Upload Sound',
    message: 'Choose a sound file',
    choices: [],
    cancelable: true,
    default: null,
    upload_token: 'native-tok-301',
    max_bytes: 4096,
  });
  let modal = document.querySelector('.modal');
  let input = modal.querySelector('input[type="file"]');
  assert.ok(input);
  assert.ok(input.getAttribute('accept')?.includes('.ogg'));
  const file = new window.Blob(['OggS-1234567'], { type: 'audio/ogg' });
  Object.defineProperty(file, 'name', { value: 'theme.ogg' });
  Object.defineProperty(input, 'files', { value: [file], configurable: true });

  const [confirmBtn, cancelBtn] = modal.querySelectorAll('.modal-actions button');
  await confirmBtn.onclick();
  assert.equal(calls.length, 1);
  assert.match(calls[0].url, /\/api\/prompt-upload\?id=301&token=native-tok-301&name=theme\.ogg/);
  assert.equal(calls[0].init?.headers?.['X-DMRun-Token'], 'testtok123');
  assert.equal(confirmBtn.disabled, false);
  assert.equal(cancelBtn.disabled, false);
  assert.equal(modal.querySelector('.modal-file-status').dataset.state, 'error');
  assert.equal(sent.filter(m => m.t === 'prompt_reply').length, 0);

  await confirmBtn.onclick();
  assert.equal(calls.length, 2);
  assert.deepEqual(sent.find(m => m.t === 'prompt_reply'), {
    t: 'prompt_reply',
    id: 301,
    value: 'native-tok-301',
  });

  // 2. Color prompt syncs picker & hex text and replies with #rrggbb.
  sent.length = 0;
  shell.handleHostMessage({
    t: 'prompt',
    id: 302,
    kind: 'color',
    title: 'Color',
    message: 'Pick tint',
    choices: [],
    cancelable: true,
    default: '#abcdef',
  });
  modal = document.querySelector('.modal');
  const picker = modal.querySelector('input[type="color"]');
  const hex = modal.querySelector('input.modal-color-hex');
  assert.equal(picker.value, '#abcdef');
  assert.equal(hex.value, '#abcdef');
  picker.value = '#ff8800';
  picker.dispatchEvent(new window.Event('input'));
  assert.equal(hex.value, '#ff8800');
  modal.querySelector('.modal-actions button').click();
  assert.deepEqual(sent.find(m => m.t === 'prompt_reply'), {
    t: 'prompt_reply',
    id: 302,
    value: '#ff8800',
  });

  // 3. Cancel on file prompt emits explicit null.
  sent.length = 0;
  shell.handleHostMessage({
    t: 'prompt',
    id: 303,
    kind: 'file',
    title: 'File',
    message: 'Choose a file',
    choices: [],
    cancelable: true,
    default: null,
    upload_token: 'native-tok-303',
    max_bytes: 4096,
  });
  modal = document.querySelector('.modal');
  assert.equal(modal.querySelector('input[type="file"]').getAttribute('accept'), null);
  modal.querySelectorAll('.modal-actions button')[1].click();
  assert.deepEqual(sent.find(m => m.t === 'prompt_reply'), {
    t: 'prompt_reply',
    id: 303,
    value: null,
  });
});

test('dynamic winset F3 .output macro yields F3 HUD in developer mode and forwards single:true output to tgui_say', (t) => {
  const { window, document, shell, sent, frameMessages, postFromFrame } = createHarness(t);
  shell.handleHostMessage({ t: 'native_mode', mode: 'ingame' });
  shell.handleHostMessage({
    t: 'skin',
    skin: {
      windows: {
        mainwindow: { elems: [{ id: 'mainwindow', type: 'MAIN', macro: 'default' }] },
        tgui_say: { elems: [{ id: 'tgui_say', type: 'MAIN', size: '231x30', titlebar: 'false', 'is-visible': 'false' }] },
      },
      macros: { default: { elems: [] } },
    },
  });
  shell.handleHostMessage({ t: 'native_settings_state', settings: { developerMode: true } });

  // Register TianGuan13-style dynamic F3 Admin Say macro via winset (no ANY macro in skin).
  const payload = '%7b%22type%22%3a%22open%22%2c%22payload%22%3a%7b%22channel%22%3a%22Admin%22%2c%22expr%22%3a%22a+b&c%22%7d%7d';
  shell.handleHostMessage({
    t: 'winset',
    control: 'default-[0x1234]',
    params: `parent=default;name=F3;command=.output tgui_say.browser:update ${payload}`,
  });
  assert.equal(shell.macros.has('F3'), true, 'dynamic winset must register F3 in shell.macros');

  // Pressing F3 in developer mode must NOT open the performance HUD; it must forward map_key to Rust.
  sent.length = 0;
  const view = document.getElementById('view');
  const f3Ev = new window.KeyboardEvent('keydown', { code: 'F3', key: 'F3', bubbles: true, cancelable: true });
  view.dispatchEvent(f3Ev);
  assert.equal(f3Ev.defaultPrevented, true);
  assert.ok(sent.some(m => m.t === 'map_key' && m.kind === 'down' && m.code === 'F3'));
  assert.ok(!sent.some(m => m.t === 'native_action' && m.action === 'toggle_f3'));
  view.dispatchEvent(new window.KeyboardEvent('keyup', { code: 'F3', key: 'F3', bubbles: true, cancelable: true }));

  // Load tgui_say window and verify `{ t: 'output', single: true }` forwards `single: true` to the iframe,
  // while normal server `{ t: 'output' }` without `single` keeps `single` undefined.
  shell.handleHostMessage({ t: 'browse', options: 'window=tgui_say;size=231x30', html: '<html><body><input id="say"/></body></html>' });
  const tguiSay = shell.windows.get('tgui_say');
  assert.ok(tguiSay);
  postFromFrame(tguiSay.frame, { dmrunDocumentLoaded: 1 });
  frameMessages.get(tguiSay.frame).length = 0;

  shell.handleHostMessage({
    t: 'output',
    control: 'tgui_say.browser:update',
    text: payload,
    single: true,
  });
  shell.handleHostMessage({
    t: 'output',
    control: 'tgui_say.browser:update',
    text: 'a=1&b=2',
  });

  const outputs = frameMessages.get(tguiSay.frame)
    .map(m => m?.dmrunOutput)
    .filter(Boolean);
  assert.deepEqual(outputs, [
    { func: 'update', text: payload, single: true },
    { func: 'update', text: 'a=1&b=2' },
  ]);
});

test('stage_focus sends restoreIme:true for #cmd, TGUI/tgui_say iframes, and text prompts, and omits it on blur/non-editable UI (#310)', async (t) => {
  const { window, document, shell, sent, postFromFrame } = createHarness(t);
  shell.handleHostMessage({ t: 'native_mode', mode: 'ingame' });
  let docFocused = true;
  document.hasFocus = () => docFocused;

  const focusMsgs = () => sent.filter(m => m.t === 'stage_focus');

  // 1. Focusing the map stage sends stage_focus(true) and marks IME suppressed.
  sent.length = 0;
  shell.focusMap();
  assert.deepEqual(focusMsgs(), [{ t: 'stage_focus', focused: true }]);

  // 2. Focusing #cmd sends stage_focus(false, restoreIme: true) once.
  sent.length = 0;
  const cmd = document.getElementById('cmd');
  cmd.focus();
  cmd.dispatchEvent(new window.FocusEvent('focusin', { bubbles: true }));
  assert.deepEqual(focusMsgs(), [{ t: 'stage_focus', focused: false, restoreIme: true }]);

  // Re-focusing #cmd without returning to the map does not emit a duplicate restore.
  sent.length = 0;
  cmd.dispatchEvent(new window.FocusEvent('focusin', { bubbles: true }));
  assert.deepEqual(focusMsgs(), []);

  // 3. Return to map, then open a non-editable dialog (stageFocused becomes false WITHOUT restoreIme),
  //    then focus a TGUI / tgui_say iframe -> must STILL send restoreIme: true even though stageFocused was already false!
  sent.length = 0;
  shell.focusMap();
  assert.deepEqual(focusMsgs(), [{ t: 'stage_focus', focused: true }]);

  sent.length = 0;
  shell.toggleSettingsDrawer();
  assert.deepEqual(focusMsgs(), [{ t: 'stage_focus', focused: false }]);
  assert.equal(focusMsgs()[0].restoreIme, undefined, 'opening non-editable settings drawer must not restore IME');
  shell.toggleSettingsDrawer(); // close settings drawer without returning focus to stage

  shell.handleHostMessage({
    t: 'browse',
    options: 'window=tgui_say;size=231x30',
    html: '<html><body><input id="say"/></body></html>',
  });
  const tguiSay = shell.windows.get('tgui_say');
  assert.ok(tguiSay);
  postFromFrame(tguiSay.frame, { dmrunDocumentLoaded: 1 });
  sent.length = 0;
  tguiSay.frame.focus();
  tguiSay.frame.dispatchEvent(new window.FocusEvent('focusin', { bubbles: true }));
  assert.deepEqual(focusMsgs(), [{ t: 'stage_focus', focused: false, restoreIme: true }]);

  // 4. Return to map, then Alt-Tab blur (`doc.hasFocus() === false`) -> must NOT set restoreIme: true.
  sent.length = 0;
  shell.focusMap();
  assert.deepEqual(focusMsgs(), [{ t: 'stage_focus', focused: true }]);

  sent.length = 0;
  docFocused = false;
  window.dispatchEvent(new window.Event('blur'));
  await new Promise(r => setTimeout(r, 15));
  assert.deepEqual(focusMsgs(), [{ t: 'stage_focus', focused: false }]);
  assert.equal(focusMsgs()[0].restoreIme, undefined, 'Alt-Tab window blur must not set restoreIme');
  docFocused = true;

  // 5. Return to map, then switch to launcher mode -> must NOT set restoreIme: true.
  sent.length = 0;
  shell.focusMap();
  assert.deepEqual(focusMsgs(), [{ t: 'stage_focus', focused: true }]);
  sent.length = 0;
  shell.handleHostMessage({ t: 'native_mode', mode: 'launcher' });
  assert.deepEqual(focusMsgs(), [{ t: 'stage_focus', focused: false }]);
  assert.equal(focusMsgs()[0].restoreIme, undefined, 'switching to launcher must not set restoreIme');

  // 6. Back in game: return to map, open a text prompt modal -> mounting modal sends focused:false without restoreIme,
  //    then focusing the modal's <input> sends focused:false with restoreIme:true!
  shell.handleHostMessage({ t: 'native_mode', mode: 'ingame' });
  sent.length = 0;
  shell.focusMap();
  assert.deepEqual(focusMsgs(), [{ t: 'stage_focus', focused: true }]);

  sent.length = 0;
  shell.handleHostMessage({
    t: 'prompt',
    id: 410,
    kind: 'text',
    title: 'Say',
    message: 'Enter text',
    choices: [],
    cancelable: true,
    default: '',
  });
  await new Promise(r => setTimeout(r, 15));
  const modalInput = document.querySelector('.modal input');
  assert.ok(modalInput);
  modalInput.focus();
  modalInput.dispatchEvent(new window.FocusEvent('focusin', { bubbles: true }));
  assert.ok(
    focusMsgs().some(m => m.focused === false && m.restoreIme === true),
    `focusing prompt modal input must emit restoreIme:true, got ${JSON.stringify(focusMsgs())}`,
  );
  // Clean up modal
  document.querySelector('.modal')?.remove();
});

test('fb-332: native frameless titlebar inset prevents tall TGUI windows from hiding under #game-titlebar', (t) => {
  assert.equal(computeTitlebarTopInset(false, true, 30, 900), 30);
  assert.equal(computeTitlebarTopInset(false, true, 0, 900), 30);
  assert.equal(computeTitlebarTopInset(true, true, 30, 900), 0);
  assert.equal(computeTitlebarTopInset(false, false, 30, 900), 0);

  // Stored geometry with y=0 and height=860 on an 840px viewport clamps below the 30px titlebar.
  const sanitized = JSON.parse(
    sanitizeTguiStorageValue('{"pos":[100,0],"size":[650,860]}', 1280, 840, 30),
  );
  assert.deepEqual(sanitized, { pos: [100, 30], size: [650, 810] });

  const { shell, frameMessages } = createHarness(t);
  shell.handleHostMessage({ t: 'native_mode', mode: 'ingame' });
  shell.handleHostMessage({ t: 'window_state', maximized: false, fullscreen: false, frameless: true });
  shell.handleHostMessage({ t: 'skin', skin: NOVA_SKIN });
  shell.handleHostMessage({ t: 'winclone', src: 'tgui_window', id: 'tgui-opfor' });
  shell.handleHostMessage({ t: 'browse', options: 'window=tgui-opfor;file=tgui.html', html: '<html><body>OPFOR</body></html>' });
  shell.handleHostMessage({ t: 'winset', control: 'tgui-opfor', params: 'is-visible=true;pos=100,0;size=650x860' });

  const win = shell.windows.get('tgui-opfor');
  assert.ok(win);
  const bounds = shell.floating.getBounds('tgui-opfor');
  assert.ok(bounds);
  assert.equal(bounds.y, 30, 'tall window must start at y=30 below #game-titlebar in windowed frameless mode');
  assert.equal(bounds.height, 720 - 30, 'tall window height must fit within viewport minus #game-titlebar');

  // Entering fullscreen hides #game-titlebar and reclaims y=0..720.
  shell.handleHostMessage({ t: 'window_state', maximized: false, fullscreen: true, frameless: true });
  const fsBounds = shell.floating.getBounds('tgui-opfor');
  assert.ok(fsBounds);
  assert.equal(fsBounds.y, 0);
  assert.equal(fsBounds.height, 720);
  assert.ok(frameMessages.get(win.frame)?.some((m) => m.dmrunBox && m.dmrunBox.top === 30));
});

test('fb-344/fb-348: secondary map glides track VIS_INHERIT_ID turfs, snap glide<=0, ignore depth-2 vis_contents & animated pixel offsets, and clear on room jump', (t) => {
  const { shell } = createHarness(t);
  shell.handleHostMessage({ t: 'skin', skin: NOVA_SKIN });
  shell.handleHostMessage({ t: 'winclone', src: 'tgui_window', id: 'tgui-ent' });
  shell.handleHostMessage({ t: 'browse', options: 'window=tgui-ent;file=tgui.html', html: '<html><body>Monitor</body></html>' });
  shell.handleHostMessage({ t: 'winset', control: 'tgui-ent', params: 'is-visible=true' });
  shell.handleHostMessage({
    t: 'winset',
    control: 'ent_map',
    params: 'parent=tgui-ent;type=map;pos=8,32;size=224x224;is-visible=true',
  });

  const floorPath = 'icons/turf/fb344_floor.dmi';
  const wallPath = 'icons/obj/fb344_wall.dmi';
  const mobPath = 'icons/mob/fb344_mob.dmi';
  const floorImg = { width: 32, height: 32, naturalWidth: 32, naturalHeight: 32 };
  const wallImg = { width: 32, height: 32, naturalWidth: 32, naturalHeight: 32 };
  const mobImg = { width: 32, height: 32, naturalWidth: 32, naturalHeight: 32 };
  for (const [p, img] of [[floorPath, floorImg], [wallPath, wallImg], [mobPath, mobImg]]) {
    icons.set(p, { img, meta: { w: 32, h: 32, cols: 1, states: { '': { i: 0, d: 1, f: 1, delays: [1] } } } });
  }
  t.after(() => {
    icons.delete(floorPath);
    icons.delete(wallPath);
    icons.delete(mobPath);
  });

  const sub = shell.subMaps.get('ent_map');
  assert.ok(sub);
  const draws = [];
  sub.canvas.getContext = () => ({
    fillStyle: '',
    globalAlpha: 1,
    globalCompositeOperation: 'source-over',
    imageSmoothingEnabled: false,
    clearRect: () => {},
    fillRect: () => {},
    setTransform: () => {},
    save: () => {},
    restore: () => {},
    beginPath: () => {},
    rect: () => {},
    clip: () => {},
    drawImage: (img, _sx, _sy, _sw, _sh, dx, dy) => draws.push({ img, dx, dy }),
  });

  // 1) Web flatten() produces turfId without hitId for VIS_INHERIT_ID turf, and locks glideAnchor
  //    to physical `va` while animated pixel_y/pixel_z still animate visually.
  const prevAnimTime = flattenState.animTime;
  try {
    const camAtom = [500, 0, 0, 3, 'cam', {
      o: [
        { i: floorPath, ti: 1001, x: 32, y: 64 },
        {
          i: mobPath, vi: 2002, gs: 8, x: 36, y: 58, w: 3, z: 4, va: [32, 64],
          an: [{ s: 100, l: -1, st: [{ t: 10, e: 0, v: [['y', 58, 70], ['z', 4, 10]] }] }],
          o: [{ i: wallPath, vi: 3003 }], // depth-2 vis_contents child (no gs, no ti)
        },
      ],
    }];
    flattenState.animTime = 102;
    const opsT1 = [];
    flatten(camAtom, opsT1, { n: 0 }, [0, 0], undefined, true);
    flattenState.animTime = 108;
    const opsT2 = [];
    flatten(camAtom, opsT2, { n: 0 }, [0, 0], undefined, true);

    const turfOp = opsT1.find((op) => op.turfId === 1001);
    assert.ok(turfOp);
    assert.equal(turfOp.hitId, undefined, 'VIS_INHERIT_ID turf must keep hitId undefined');
    assert.deepEqual(turfOp.glideAnchor, [32, 64]);

    const mob1 = opsT1.find((op) => op.hitId === 2002);
    const mob2 = opsT2.find((op) => op.hitId === 2002);
    assert.ok(mob1 && mob2);
    assert.notEqual(mob1.py, mob2.py, 'animated pixel_y/pixel_z must still update visual py');
    assert.deepEqual(mob1.glideAnchor, [32, 64]);
    assert.deepEqual(mob2.glideAnchor, [32, 64]);

    const badge = opsT1.find((op) => op.hitId === 3003);
    assert.ok(badge);
    assert.equal(badge.turfId, undefined);
    assert.equal(badge.glide, undefined);
  } finally {
    flattenState.animTime = prevAnimTime;
  }

  // 2) Camera pan with VIS_INHERIT_ID turfs (hitId=undefined, turfId=1001..1003), a moving
  //    depth-2 vis_contents child (hitId=3003, glide=undefined), a stationary wall (glide=0),
  //    and a walking mob (glide=8):
  const makeBatch = (turfIds, turfShiftX, wallX, mobX, badgeX) => ({
    width: 224,
    height: 224,
    iconSize: 32,
    tickMs: 50,
    ops: [
      { id: 500, icon: floorPath, state: '', dir: 2, plane: 0, layer: 2, sub: 0, seq: 0, tx: 0, ty: 0, px: turfShiftX, py: 0, alpha: 1, colors: [], blend: 0, abs: [0, 0], mo: 1, turfId: turfIds[0], glideAnchor: [turfShiftX, 0], screen: true },
      { id: 500, icon: floorPath, state: '', dir: 2, plane: 0, layer: 2, sub: 0, seq: 1, tx: 0, ty: 0, px: turfShiftX + 32, py: 0, alpha: 1, colors: [], blend: 0, abs: [0, 0], mo: 1, turfId: turfIds[1], glideAnchor: [turfShiftX + 32, 0], screen: true },
      { id: 500, icon: floorPath, state: '', dir: 2, plane: 0, layer: 2, sub: 0, seq: 2, tx: 0, ty: 0, px: turfShiftX + 64, py: 0, alpha: 1, colors: [], blend: 0, abs: [0, 0], mo: 1, turfId: turfIds[2], glideAnchor: [turfShiftX + 64, 0], screen: true },
      { id: 500, icon: wallPath, state: '', dir: 2, plane: 0, layer: 3, sub: 0, seq: 3, tx: 0, ty: 0, px: wallX, py: 32, alpha: 1, colors: [], blend: 0, abs: [0, 0], mo: 1, hitId: 2001, glide: 0, glideAnchor: [wallX, 32], screen: true },
      { id: 500, icon: mobPath, state: '', dir: 2, plane: 0, layer: 4, sub: 0, seq: 4, tx: 0, ty: 0, px: mobX, py: 64, alpha: 1, colors: [], blend: 0, abs: [0, 0], mo: 1, hitId: 2002, glide: 8, glideAnchor: [mobX, 64], screen: true },
      // Depth-2 vis_contents child (has hitId, no glide, no turfId) moving wildly — must NOT pollute camera pan!
      { id: 500, icon: wallPath, state: '', dir: 2, plane: 0, layer: 4, sub: 1, seq: 5, tx: 0, ty: 0, px: badgeX, py: 64, alpha: 1, colors: [], blend: 0, abs: [0, 0], mo: 1, hitId: 3003, glideAnchor: [badgeX, 64], screen: true },
    ],
  });

  // Frame 0: initial room
  shell.handleHostMessage({ t: 'native_submap_ops', maps: { ent_map: makeBatch([1001, 1002, 1003], 32, 64, 64, 64) } });
  shell.drawSubMaps(1000);

  // Frame 1: camera pans east by 1 tile (all turfs & stationary wall shift -32px),
  // while mob steps 1 tile east in world space (stays at x=64 on screen) and depth-2 badge jumps +96px!
  shell.handleHostMessage({ t: 'native_submap_ops', maps: { ent_map: makeBatch([1001, 1002, 1003], 0, 32, 64, 160) } });
  const glidingAfterPan = shell.drawSubMaps(1050);
  assert.equal(glidingAfterPan, true, 'walking mob (glide=8) must smoothly glide after camera pan');
  const glideState = shell.subGlides.get('ent_map');
  assert.equal(glideState.glides.has(2001), false, 'stationary wall (glide=0) must NOT glide on camera pan');
  assert.equal(glideState.glides.has(2002), true, 'walking mob (glide=8) must glide smoothly across the panned turf');

  // Frame 2: even if a stationary wall (glide=0) shifts without camera pan, it must SNAP (never Hermite glide).
  shell.handleHostMessage({ t: 'native_submap_ops', maps: { ent_map: makeBatch([1001, 1002, 1003], 0, 96, 64, 160) } });
  shell.drawSubMaps(1080);
  assert.equal(glideState.glides.has(2001), false, 'cur.glide === 0 movable must snap instead of gliding');

  // Frame 3: camera switches to a completely different room (disjoint turfIds) -> ALL active glides clear!
  shell.handleHostMessage({ t: 'native_submap_ops', maps: { ent_map: makeBatch([9001, 9002, 9003], 32, 64, 96, 96) } });
  const glidingAfterSwitch = shell.drawSubMaps(1100);
  assert.equal(glidingAfterSwitch, false, 'switching camera rooms must clear all active glides immediately');
  assert.equal(glideState.glides.size, 0);
});

test('fb-357: Native Launcher mode applies slider native_settings_state once without re-rendering Launcher DOM', (t) => {
  const { window, document } = createHarness(t);
  document.body.dataset.nativeMode = 'launcher';
  const sent = [];
  const shell = new NativeShell({
    doc: document,
    autoConnect: false,
    send: (m) => sent.push(m),
  });
  t.after(() => shell.dispose());

  const makeSettingsMsg = (overrides = {}) => ({
    t: 'native_settings_state',
    themeMode: 'dark',
    uiScale: 1.0,
    locale: 'zh-Hans',
    playerName: 'Spaceman',
    preferBinaryView: true,
    autoSaveReplayOnExit: false,
    standaloneGameWindows: true,
    developerMode: false,
    render: {
      preset: 'original',
      resolutionScale: 1.0,
      smoothCamera: true,
      dragGhost: true,
      antiAliasing: 'off',
      smoothLighting: false,
      bloom: 'off',
      tonemap: 'off',
      sharpening: 0,
      hidpiMaptext: true,
      atmosphere: false,
      fogOfWar: true,
      radianceCascades: true,
      giIntensity: 0.7,
      volumetricBeams: false,
      dustDensity: 0.35,
      vsync: true,
      maxFps: 0,
      mapScaling: 'fit',
      displayRefreshHz: 144,
      reducePlaneFilters: false,
      gpuPreference: 'auto',
      ...(overrides.render ?? {}),
    },
    audio: {
      muted: false,
      master: 0.85,
      music: 0.7,
      sfx: 0.9,
      ambience: 0.65,
      backgroundAudio: 'duck',
      spatialAcoustics: true,
      occlusionStrength: 1.0,
      reverbAmount: 0.35,
      ...(overrides.audio ?? {}),
    },
    directoryMirrors: [...(overrides.directoryMirrors ?? ['https://dmrun.org/api/v1/servers'])],
    ssoProviders: [...(overrides.ssoProviders ?? [])],
    backends: {
      audio: 'Rodio',
      webview: 'WebView2',
      gpu: 'NVIDIA RTX 4070',
      gpuBackend: 'Dx12',
      gpuDeviceType: 'DiscreteGpu',
    },
    ...(overrides.top ?? {}),
  });

  // Seed initial state in Launcher mode and open SettingsOverlay.
  shell.handleHostMessage(makeSettingsMsg());
  shell.settingsOverlay.open('display');

  const launcherRoot = document.querySelector('#launcher-root .dm-launcher-root');
  const launcherBodyChild = launcherRoot?.querySelector('.dm-lbody')?.firstElementChild;
  const resSlider = document.getElementById('dm-opt-res-scale');
  assert.ok(launcherRoot && launcherBodyChild && resSlider, 'launcher DOM and settings slider must exist');

  // Spy on SettingsOverlay.applySettingsState call count & LauncherApp.render() calls.
  let overlayApplyCount = 0;
  const origOverlayApply = shell.settingsOverlay.applySettingsState.bind(shell.settingsOverlay);
  shell.settingsOverlay.applySettingsState = (msg) => {
    overlayApplyCount++;
    return origOverlayApply(msg);
  };
  let launcherRenderCount = 0;
  const launcher = shell.launcher;
  assert.ok(launcher, 'Native Launcher mode must initialize LauncherApp');
  const origLauncherRender = launcher.render.bind(launcher);
  launcher.render = (...args) => {
    launcherRenderCount++;
    return origLauncherRender(...args);
  };

  // Drag slider and receive Rust's native_settings_state echoes (with fresh cloned arrays/objects).
  resSlider.dispatchEvent(new window.Event('pointerdown', { bubbles: true }));
  resSlider.value = '1.25';
  resSlider.dispatchEvent(new window.Event('input', { bubbles: true }));
  resSlider.value = '1.5';
  resSlider.dispatchEvent(new window.Event('input', { bubbles: true }));

  shell.handleHostMessage(makeSettingsMsg({ render: { preset: 'custom', resolutionScale: 1.25 } }));
  assert.equal(overlayApplyCount, 1, 'native_settings_state must invoke SettingsOverlay.applySettingsState exactly once');
  assert.equal(launcherRenderCount, 0, 'slider native_settings_state must NOT re-render LauncherApp');
  assert.equal(document.querySelector('#launcher-root .dm-launcher-root .dm-lbody')?.firstElementChild, launcherBodyChild, 'Launcher DOM must remain untouched');
  assert.equal(document.getElementById('dm-opt-res-scale'), resSlider, 'slider node must remain identical');
  assert.equal(resSlider.value, '1.5', 'stale echo must not rubber-band slider');

  shell.handleHostMessage(makeSettingsMsg({ render: { preset: 'custom', resolutionScale: 1.5 } }));
  assert.equal(overlayApplyCount, 2, 'second native_settings_state must also invoke applySettingsState exactly once');
  assert.equal(launcherRenderCount, 0, 'second slider echo must still NOT re-render LauncherApp');
  window.dispatchEvent(new window.Event('pointerup', { bubbles: true }));
  assert.equal(document.getElementById('dm-opt-res-scale'), resSlider);
  assert.equal(resSlider.value, '1.5');

  // When a Launcher-owned field (e.g. themeMode or playerName) genuinely changes, LauncherApp DOES re-render.
  shell.handleHostMessage(makeSettingsMsg({ top: { themeMode: 'light' }, render: { preset: 'custom', resolutionScale: 1.5 } }));
  assert.equal(overlayApplyCount, 3);
  assert.equal(launcherRenderCount, 1, 'changing a Launcher-owned field must re-render LauncherApp');
  assert.equal(document.documentElement.dataset.theme, 'light');
});

test('late world_cache_scope re-renders docked browseroutput with scoped base href and preserves queued output', (t) => {
  const { shell } = createHarness(t);

  // Simulate reconnect where `browse(browseroutput)` arrives before `world_cache_scope`.
  shell.handleHostMessage({ t: 'native_session_reset' });
  shell.handleHostMessage({
    t: 'browse',
    options: 'window=outputwindow.browseroutput',
    html: '<!doctype html><html><head><link rel="stylesheet" href="tgui-panel.bundle.css"></head><body>chat</body></html>',
  });
  shell.handleHostMessage({
    t: 'output',
    control: 'browseroutput:update',
    text: '{"type":"chat/message","payload":{"text":"hello"}}',
  });

  const chatWin = shell.windows.get('browseroutput');
  assert.ok(chatWin, 'docked browseroutput window must be mounted');
  assert.equal(chatWin.renderedCacheScope, '', 'initial render happened before cacheScope arrived');
  const firstFrame = chatWin.frame;
  assert.ok(
    firstFrame.getAttribute('srcdoc')?.includes('/cache/'),
    'unscoped srcdoc should initially have unscoped /cache/ base href',
  );

  // Now `world_cache_scope` arrives: docked window must re-render with `/cache/<scope>/`
  // AND preserve the early queued `browseroutput:update` output message.
  const scope = '11111111-2222-3333-4444-555555555555';
  shell.handleHostMessage({ t: 'world_cache_scope', id: scope });

  assert.equal(chatWin.renderedCacheScope, scope, 'docked chat must re-render under the new cacheScope');
  assert.notEqual(chatWin.frame, firstFrame, 'docked chat iframe must be replaced with scoped srcdoc');
  assert.ok(
    chatWin.frame.getAttribute('srcdoc')?.includes(`/cache/${scope}/`),
    `re-rendered docked chat srcdoc must point <base href> to /cache/${scope}/`,
  );
  const queued = shell.frameOutput.get(chatWin.frame)?.queue ?? [];
  assert.equal(queued.length, 1, 'early queued browseroutput:update must be preserved across scope upgrade');
  assert.equal(queued[0].func, 'update');
});

test('feat-379: native cache settings UI renders, emits actions, protects focus, and supports fallback/envOverride/7 locales', (t) => {
  const { window, document, shell, sent } = createHarness(t);
  shell.handleHostMessage({ t: 'native_mode', mode: 'launcher' });

  // 1. Seed native_settings_state with cache metadata and open General settings tab.
  shell.handleHostMessage({
    t: 'native_settings_state',
    themeMode: 'dark',
    locale: 'en',
    cache: {
      configuredDir: '',
      effectiveDir: '/home/user/.cache/dmrun-assets',
      defaultDir: '/home/user/.cache/dmrun-assets',
      isCustom: false,
      envOverride: false,
      diskCacheDisabled: false,
      fallbackActive: false,
      fallbackReason: null,
      sizeBytes: null,
      sizeScanning: true,
    },
  });
  shell.settingsOverlay.open('general');

  const group = document.getElementById('dm-cache-settings-group');
  const input = document.getElementById('dm-cache-dir-input');
  const badge = document.getElementById('dm-cache-size-badge');
  const browseBtn = document.getElementById('dm-cache-browse-btn');
  const applyBtn = document.getElementById('dm-cache-apply-btn');
  const openBtn = document.getElementById('dm-cache-open-btn');
  const resetBtn = document.getElementById('dm-cache-reset-btn');
  const clearBtn = document.getElementById('dm-opt-clear-asset-cache');
  const meta = document.getElementById('dm-cache-status-meta');
  assert.ok(group && input && badge && browseBtn && applyBtn && openBtn && resetBtn && clearBtn && meta);
  assert.equal(badge.textContent, 'Scanning…');
  assert.equal(input.placeholder, '/home/user/.cache/dmrun-assets');
  assert.equal(resetBtn.disabled, true, 'reset button disabled when already on default');

  // 2. Focus input & type unsaved path; async size update AND structural update must not steal focus or wipe text!
  input.focus();
  input.value = 'D:\\Games\\DMRunCache';
  shell.handleHostMessage({
    t: 'native_settings_state',
    locale: 'en',
    cache: {
      configuredDir: '',
      effectiveDir: '/home/user/.cache/dmrun-assets',
      defaultDir: '/home/user/.cache/dmrun-assets',
      isCustom: false,
      envOverride: false,
      diskCacheDisabled: false,
      fallbackActive: false,
      fallbackReason: null,
      sizeBytes: 15 * 1024 * 1024,
      sizeScanning: false,
    },
  });
  assert.equal(document.getElementById('dm-cache-dir-input'), input, 'in-place size update must keep input node');
  assert.equal(document.activeElement, input, 'in-place size update must not steal focus');
  assert.equal(input.value, 'D:\\Games\\DMRunCache', 'unsaved text must not be wiped');
  assert.equal(badge.textContent, '15.0 MB');

  // Even a structural settings change (directoryMirrors) defers while #dm-cache-dir-input is focused (isInlineFormInput).
  shell.handleHostMessage({
    t: 'native_settings_state',
    locale: 'en',
    directoryMirrors: ['https://mirror.example/api/v1/servers'],
  });
  assert.equal(document.getElementById('dm-cache-dir-input'), input, 'isInlineFormInput must defer structural rebuild');
  assert.equal(input.value, 'D:\\Games\\DMRunCache');

  // 3. Emit Apply, Browse, Open Folder, Clear Cache, and Reset actions.
  sent.length = 0;
  input.closest('form').dispatchEvent(new window.Event('submit', { bubbles: true, cancelable: true }));
  browseBtn.click();
  openBtn.click();
  clearBtn.click();
  assert.deepEqual(
    sent.filter((m) => m.t === 'native_action'),
    [
      { t: 'native_action', action: 'set_cache_dir', payload: { path: 'D:\\Games\\DMRunCache' } },
      { t: 'native_action', action: 'pick_cache_dir' },
      { t: 'native_action', action: 'open_cache_dir' },
      { t: 'native_action', action: 'clear_asset_cache' },
    ],
  );

  // Blur input, then receive confirmed custom path from Rust -> updates input & enables Reset.
  input.blur();
  shell.handleHostMessage({
    t: 'native_settings_state',
    locale: 'en',
    cache: {
      configuredDir: '/mnt/ssd/dmrun-cache',
      effectiveDir: '/mnt/ssd/dmrun-cache',
      defaultDir: '/home/user/.cache/dmrun-assets',
      isCustom: true,
      envOverride: false,
      diskCacheDisabled: false,
      fallbackActive: false,
      fallbackReason: null,
      sizeBytes: 0,
      sizeScanning: false,
    },
  });
  const inputAfter = document.getElementById('dm-cache-dir-input');
  const resetAfter = document.getElementById('dm-cache-reset-btn');
  const badgeAfter = document.getElementById('dm-cache-size-badge');
  assert.equal(inputAfter.value, '/mnt/ssd/dmrun-cache');
  assert.equal(resetAfter.disabled, false);
  assert.equal(badgeAfter.textContent, '0 B');

  sent.length = 0;
  resetAfter.click();
  assert.deepEqual(
    sent.filter((m) => m.t === 'native_action'),
    [{ t: 'native_action', action: 'set_cache_dir', payload: { path: '' } }],
  );

  // 4. Fallback warning state & envOverride disabled state & diskCacheDisabled badge.
  shell.handleHostMessage({
    t: 'native_settings_state',
    locale: 'en',
    cache: {
      configuredDir: '/mnt/missing-drive/cache',
      effectiveDir: '/home/user/.cache/dmrun-assets',
      defaultDir: '/home/user/.cache/dmrun-assets',
      isCustom: false,
      envOverride: false,
      diskCacheDisabled: false,
      fallbackActive: true,
      fallbackReason: 'Permission denied',
      sizeBytes: 2048,
      sizeScanning: false,
    },
  });
  const metaFallback = document.getElementById('dm-cache-status-meta');
  assert.ok(metaFallback.classList.contains('warn'), 'fallbackActive must style meta as warning');
  assert.ok(metaFallback.textContent.includes('Permission denied'));
  assert.equal(document.getElementById('dm-cache-size-badge').textContent, '2.0 KB');

  shell.handleHostMessage({
    t: 'native_settings_state',
    locale: 'en',
    cache: {
      configuredDir: '',
      effectiveDir: '/env/override/cache',
      defaultDir: '/home/user/.cache/dmrun-assets',
      isCustom: true,
      envOverride: true,
      diskCacheDisabled: true,
      fallbackActive: false,
      fallbackReason: null,
      sizeBytes: 0,
      sizeScanning: false,
    },
  });
  assert.equal(document.getElementById('dm-cache-dir-input').disabled, true, 'envOverride disables path input');
  assert.equal(document.getElementById('dm-cache-browse-btn').disabled, true, 'envOverride disables browse');
  assert.equal(document.getElementById('dm-cache-apply-btn').disabled, true, 'envOverride disables apply');
  assert.equal(document.getElementById('dm-cache-reset-btn').disabled, true, 'envOverride disables reset');
  assert.ok(document.getElementById('dm-cache-status-meta').classList.contains('accent'));
  assert.ok(document.getElementById('dm-cache-size-badge').textContent.includes('DMRUN_DISK_CACHE'));

  // 5. All 7 locales render non-empty localized cache copy.
  for (const loc of SUPPORTED_LOCALES) {
    shell.handleHostMessage({
      t: 'native_settings_state',
      locale: loc.code,
      cache: {
        configuredDir: '',
        effectiveDir: '/cache/dmrun-assets',
        defaultDir: '/cache/dmrun-assets',
        isCustom: false,
        envOverride: false,
        diskCacheDisabled: false,
        fallbackActive: false,
        fallbackReason: null,
        sizeBytes: 1024,
        sizeScanning: false,
      },
    });
    const lbl = document.querySelector('#dm-cache-settings-group .dm-cache-label')?.textContent?.trim();
    const brw = document.getElementById('dm-cache-browse-btn')?.textContent?.trim();
    const apl = document.getElementById('dm-cache-apply-btn')?.textContent?.trim();
    const opn = document.getElementById('dm-cache-open-btn')?.textContent?.trim();
    const rst = document.getElementById('dm-cache-reset-btn')?.textContent?.trim();
    assert.ok(lbl && brw && apl && opn && rst, `all cache labels must be non-empty for locale ${loc.code}`);
  }

  // 6. Web Launcher mode (no native cache callbacks) MUST hide #dm-cache-settings-group.
  const webMount = document.createElement('div');
  document.body.append(webMount);
  const webOverlay = new SettingsOverlay({
    doc: document,
    mount: webMount,
    isNative: false,
    locale: 'en',
    callbacks: {
      onUpdateSettings: () => {},
      onSetTelemetryStream: () => {},
      onSaveSsoProviders: () => {},
      onSaveDirectoryMirrors: () => {},
    },
  });
  t.after(() => webOverlay.dispose());
  webOverlay.open('general');
  assert.equal(webMount.querySelector('#dm-cache-settings-group'), null, 'Web Launcher must not render native cache controls');
});

test('wildcard winget("*") returns geometry for /tg/station lobby and chat panes', (t) => {
  const { document, shell } = createHarness(t);
  const stage = document.getElementById('stage');
  const chat = document.getElementById('chat-pane') ?? document.getElementById('out');
  stage.getBoundingClientRect = () => ({ left: 0, top: 0, width: 960, height: 720, right: 960, bottom: 720 });
  if (chat) chat.getBoundingClientRect = () => ({ left: 960, top: 200, width: 320, height: 520, right: 1280, bottom: 720 });

  const lobbyInfo = shell.winget('mapwindow.map_lobby_selector', ['*']);
  assert.deepEqual(lobbyInfo.size, { x: 960, y: 720 });
  assert.deepEqual(lobbyInfo.pos, { x: 0, y: 0 });
  assert.equal(lobbyInfo['is-visible'], true);

  const chatInfo = shell.winget('output_browser', ['*']);
  assert.ok(chatInfo.size && typeof chatInfo.size === 'object', 'output_browser wildcard winget must return size');
  assert.equal(typeof chatInfo.size.x, 'number');
  assert.equal(typeof chatInfo.size.y, 'number');
});

test('#view lostpointercapture and window pointerup/pointercancel release active presses without double-emitting (FB-318)', (t) => {
  const { window, document, sent } = createHarness(t);
  const view = document.getElementById('view');
  const side = document.getElementById('side');
  const ptrs = () => sent.filter((m) => m.t === 'map_pointer');
  const mkPtr = (type, init = {}, pointerId = 7) => {
    const ev = new window.MouseEvent(type, { bubbles: true, ...init });
    Object.defineProperty(ev, 'pointerId', { configurable: true, value: pointerId });
    return ev;
  };

  // 1. Normal click on #view (pointerup bubbles to window, then lostpointercapture fires):
  //    must emit exactly ['down', 'up'] with zero duplicate 'up' and zero spurious 'cancel'.
  sent.length = 0;
  view.dispatchEvent(mkPtr('pointerdown', { clientX: 100, clientY: 120, button: 0, buttons: 1 }, 1));
  view.dispatchEvent(mkPtr('pointerup', { clientX: 100, clientY: 120, button: 0, buttons: 0 }, 1));
  view.dispatchEvent(mkPtr('lostpointercapture', { clientX: 100, clientY: 120, button: 0, buttons: 0 }, 1));
  assert.deepEqual(ptrs().map((p) => p.kind), ['down', 'up']);

  // 2. Capture lost mid-press (e.g. TGUI overlay opens under cursor before pointerup):
  //    lostpointercapture emits 'cancel' once; any later window pointerup/pointercancel does NOT double-emit.
  sent.length = 0;
  view.dispatchEvent(mkPtr('pointerdown', { clientX: 140, clientY: 180, button: 0, buttons: 1 }, 2));
  view.dispatchEvent(mkPtr('lostpointercapture', { clientX: 140, clientY: 180, button: 0, buttons: 0 }, 2));
  window.dispatchEvent(mkPtr('pointerup', { clientX: 140, clientY: 180, button: 0, buttons: 0 }, 2));
  window.dispatchEvent(mkPtr('pointercancel', { clientX: 140, clientY: 180, button: 0, buttons: 0 }, 2));
  assert.deepEqual(ptrs().map((p) => p.kind), ['down', 'cancel']);

  // 3. Plain Event('lostpointercapture') (without clientX/Y) falls back to last known stage coords (never NaN).
  sent.length = 0;
  view.dispatchEvent(mkPtr('pointerdown', { clientX: 88, clientY: 99, button: 2, buttons: 2 }, 3));
  view.dispatchEvent(new window.Event('lostpointercapture'));
  assert.deepEqual(ptrs().map((p) => [p.kind, p.x, p.y, p.button]), [['down', 88, 99, 2], ['cancel', 88, 99, 2]]);

  // 4. Press on #view, release outside #view (over #side -> bubbles to window only):
  //    window pointerup fallback emits 'up' once; repeated window pointerup does not double-emit.
  sent.length = 0;
  view.dispatchEvent(mkPtr('pointerdown', { clientX: 50, clientY: 60, button: 0, buttons: 1 }, 4));
  side.dispatchEvent(mkPtr('pointerup', { clientX: 900, clientY: 60, button: 0, buttons: 0 }, 4));
  window.dispatchEvent(mkPtr('pointerup', { clientX: 900, clientY: 60, button: 0, buttons: 0 }, 4));
  assert.deepEqual(ptrs().map((p) => p.kind), ['down', 'up']);

  // 5. Press on #view, pointercancel delivered on window (not #view): emits 'cancel' once.
  sent.length = 0;
  view.dispatchEvent(mkPtr('pointerdown', { clientX: 60, clientY: 70, button: 1, buttons: 4 }, 5));
  window.dispatchEvent(mkPtr('pointercancel', { clientX: 60, clientY: 70, button: 1, buttons: 0 }, 5));
  window.dispatchEvent(mkPtr('pointercancel', { clientX: 60, clientY: 70, button: 1, buttons: 0 }, 5));
  assert.deepEqual(ptrs().map((p) => p.kind), ['down', 'cancel']);

  // 6. Unrelated window pointerup when no #view press is active emits zero map_pointer events.
  sent.length = 0;
  side.dispatchEvent(mkPtr('pointerdown', { clientX: 900, clientY: 60, button: 0, buttons: 1 }, 6));
  side.dispatchEvent(mkPtr('pointerup', { clientX: 900, clientY: 60, button: 0, buttons: 0 }, 6));
  assert.equal(ptrs().length, 0);

  // 7. Window blur mid-press cancels active #view press once so stage_pointer never wedges.
  sent.length = 0;
  view.dispatchEvent(mkPtr('pointerdown', { clientX: 200, clientY: 210, button: 0, buttons: 1 }, 7));
  window.dispatchEvent(new window.Event('blur'));
  window.dispatchEvent(mkPtr('pointerup', { clientX: 200, clientY: 210, button: 0, buttons: 0 }, 7));
  assert.deepEqual(ptrs().map((p) => p.kind), ['down', 'cancel']);
});
