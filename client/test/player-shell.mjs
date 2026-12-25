import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { JSDOM, VirtualConsole } from 'jsdom';
import {
  ckey, clampSidebarWidth, forgetAccount, loadDisplaySettings, mapDisplaySize, mapScale, nameToken, onLocaleChange,
  parseStatus, probeStatus, Recovery, refusalMessage, rememberAccount,
  rememberedAccounts, rendererPreference, saveDisplaySettings, saveNameToken,
  setLocale, store, STRINGS, text,
} from '../dist/shell.js';
import { guardShellInput } from '../dist/dom.js';
import { SettingsOverlay } from '../dist/settings-overlay.js';

function mockGlobal(t, name, value) {
  const original = Object.getOwnPropertyDescriptor(globalThis, name);
  Object.defineProperty(globalThis, name, { configurable: true, writable: true, value });
  t.after(() => {
    if (original) Object.defineProperty(globalThis, name, original);
    else delete globalThis[name];
  });
}

function memoryStorage() {
  const data = new Map();
  return {
    getItem: (key) => data.get(key) ?? null,
    setItem: (key, value) => data.set(key, value),
    removeItem: (key) => data.delete(key),
  };
}

test('ckey follows Rust Unicode alphanumeric, preserves @, and lowercases after filtering', () => {
  assert.equal(ckey('  MiXeD_Name-7 @ 李雷 🛸 '), 'mixedname7@李雷');
  assert.equal(ckey('ΟΣ!'), 'ος');
  assert.equal(ckey('İ'), 'i\u0307');
  assert.equal(ckey('A\u0345Ⅲ²'), 'a\u0345ⅲ²');
  assert.equal(ckey('\u0301!?'), '');
});

test('remembered accounts share canonical tokens and remove only the selected account', (t) => {
  mockGlobal(t, 'localStorage', memoryStorage());
  saveNameToken('李 雷', 'local');
  saveNameToken('李 @ 雷', 'tagged');
  rememberAccount('李 雷');
  rememberAccount('李@雷');
  rememberAccount('李-@-雷');
  assert.deepEqual(rememberedAccounts(), ['李-@-雷', '李 雷']);
  assert.equal(nameToken('李雷'), 'local');
  assert.equal(nameToken('李@雷'), 'tagged');
  forgetAccount('李 @ 雷');
  assert.equal(store.get('name'), null);
  assert.equal(nameToken('李@雷'), '');
  assert.equal(nameToken('李雷'), 'local');
  assert.deepEqual(rememberedAccounts(), ['李 雷']);
});

test('status preserves a real zero, missing bridge counts, and validated boot identifiers', async () => {
  assert.deepEqual(parseStatus({ name: 'Round', players: 0, boot: 17 }), { name: 'Round', players: 0, boot: 17 });
  assert.deepEqual(parseStatus({ name: 'Gateway', boot: 16 }), { name: 'Gateway', players: null, boot: 16 });
  assert.deepEqual(parseStatus({ players: -1, boot: '17', name: ' ' }), { name: null, players: null, boot: null });
  assert.deepEqual(parseStatus({ name: 'Station', players: 5, boot: 9, banner_url: 'https://cdn.example/banner.webp' }),
    { name: 'Station', players: 5, boot: 9, bannerUrl: 'https://cdn.example/banner.webp' });
  assert.deepEqual(parseStatus({ name: 'Station', players: 5, boot: 9, banner_url: 'javascript:alert(1)' }),
    { name: 'Station', players: 5, boot: 9 });
  assert.equal(parseStatus({ admission_open: false }).admissionOpen, false);
  for (const value of [undefined, true, 0, null, 'false', {}]) {
    const status = parseStatus({ admission_open: value, admission_phase: 'booting' });
    assert.equal(status.admissionOpen, undefined);
    assert.equal(status.admissionNotice, undefined);
  }
  for (const phase of [undefined, 'unknown', 'toString', ['verifying'], { phase: 'booting' }]) {
    assert.equal(parseStatus({ admission_open: false, admission_phase: phase }).admissionNotice, 'admissionWait');
  }
  assert.throws(() => parseStatus(null), /Invalid/);
  const status = await probeStatus({
    fetcher: async (url, options) => {
      assert.equal(url, '/status');
      assert.equal(options.cache, 'no-store');
      return Response.json({ name: 'Gateway', boot: 16 });
    },
  });
  assert.equal(status.players, null);
  assert.ok(Number.isInteger(status.httpMs) && status.httpMs >= 0);
});

test('HTTP errors, aborts and response timeouts fail the probe', async () => {
  await assert.rejects(probeStatus({ fetcher: async () => new Response('<html>', { status: 503 }) }), /HTTP 503/);
  const fetcher = async (_url, { signal }) => ({
    ok: true,
    json: () => new Promise((_, reject) => {
      signal.addEventListener('abort', () => reject(signal.reason), { once: true });
    }),
  });
  await assert.rejects(probeStatus({ fetcher, timeoutMs: 10 }), { name: 'TimeoutError' });
  const controller = new AbortController();
  const probe = probeStatus({ fetcher, signal: controller.signal });
  await Promise.resolve();
  controller.abort();
  await assert.rejects(probe, { name: 'AbortError' });
});

const statusWithBoot = (boot) => ({ boot, name: null, players: null });

test('direct reboot waits through offline probes and the previous boot, including manual retry', async () => {
  const snapshots = [];
  const replies = [new Error('offline'), statusWithBoot(7), statusWithBoot(null), statusWithBoot(8)];
  let ready = 0;
  const recovery = new Recovery('rebooting', 7, async () => {
    const response = replies.shift();
    if (response instanceof Error) throw response;
    return response;
  }, (snapshot) => snapshots.push(snapshot), () => ready++);
  try {
    recovery.start();
    assert.ok(snapshots.at(-1).deadline > Date.now());
    await recovery.retryNow();
    assert.equal(ready, 0);
    await recovery.retryNow();
    assert.equal(snapshots.at(-1).waitingForBoot, true);
    assert.equal(ready, 0);
    await recovery.retryNow();
    assert.equal(ready, 0);
    await recovery.retryNow();
    assert.equal(ready, 1);
    await recovery.retryNow();
    assert.equal(ready, 1);
  } finally {
    recovery.cancel();
  }
});

test('unknown reboot ID establishes a baseline and gateway recovery accepts an unchanged boot', async () => {
  let boot = 7;
  let ready = 0;
  const probe = async () => statusWithBoot(boot);
  const direct = new Recovery('rebooting', null, probe, () => {}, () => ready++);
  const gateway = new Recovery('gateway_reboot', 8, probe, () => {}, () => ready++);
  try {
    direct.start();
    await direct.retryNow();
    await direct.retryNow();
    assert.equal(ready, 0);
    boot = 8;
    await direct.retryNow();
    assert.equal(ready, 1);
    gateway.start();
    await gateway.retryNow();
    assert.equal(ready, 2);
  } finally {
    direct.cancel();
    gateway.cancel();
  }
});

test('a new boot ID and the grace period never bypass a closed world', async t => {
  t.mock.timers.enable({ apis: ['Date'] });
  for (const reason of ['rebooting', 'gateway_reboot', 'reconnecting', 'bridge_busy']) {
    for (const previous of [7, null]) {
      let open = false;
      let entered = 0;
      const snapshots = [];
      const recovery = new Recovery(reason, previous,
        async () => parseStatus({ boot: 8, admission_open: open, admission_phase: 'verifying' }),
        s => snapshots.push(s), () => entered++);
      try {
        recovery.start();
        t.mock.timers.tick(16_000);
        await recovery.retryNow();
        assert.equal(entered, 0);
        assert.equal(snapshots.at(-1).waitingForBoot, true);
        assert.equal(snapshots.at(-1).admissionNotice, 'admissionVerifying');
        open = true;
        await recovery.retryNow();
        await recovery.retryNow();
        assert.equal(entered, 1);
      } finally { recovery.cancel(); }
    }
  }
});

test('cancel aborts an in-flight probe and prevents duplicate reloads', async () => {
  let reply;
  let signal;
  let ready = 0;
  let probes = 0;
  const recovery = new Recovery('reconnecting', null, (attemptSignal) => {
    probes++;
    signal = attemptSignal;
    return new Promise((resolve) => { reply = resolve; });
  }, () => {}, () => ready++);
  recovery.start();
  const attempt = recovery.retryNow();
  await recovery.retryNow();
  assert.equal(probes, 1);
  recovery.cancel();
  assert.ok(signal.aborted);
  reply(statusWithBoot(null));
  await attempt;
  assert.equal(ready, 0);
});

test('recovery automatically probes when its countdown expires', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout', 'Date'], now: 100 });
  let ready = false;
  let deadline;
  const recovery = new Recovery('reconnecting', null, async () => statusWithBoot(null),
    (snapshot) => { deadline = snapshot.deadline; }, () => { ready = true; });
  recovery.start();
  assert.equal(deadline, 3100);
  t.mock.timers.tick(2999);
  assert.equal(ready, false);
  t.mock.timers.tick(1);
  await Promise.resolve();
  assert.equal(ready, true);
});

test('locale changes persist, translations match, and certificate failures have their own state', async (t) => {
  mockGlobal(t, 'localStorage', memoryStorage());
  assert.deepEqual(Object.keys(STRINGS.en).sort(), Object.keys(STRINGS['zh-Hans']).sort());
  for (const [key, value] of Object.entries(STRINGS.en)) {
    const placeholders = (template) => template.match(/\{\w+\}/g)?.sort() ?? [];
    assert.deepEqual(placeholders(value), placeholders(STRINGS['zh-Hans'][key]), key);
  }
  const html = await readFile(new URL('../index.html', import.meta.url), 'utf8');
  for (const [, key] of html.matchAll(/data-i18n(?:-placeholder|-title|-label)?="(\w+)"/g)) {
    assert.ok(Object.hasOwn(STRINGS.en, key), key);
  }
  for (const panel of ['map', 'chat', 'stat']) {
    assert.match(html, new RegExp(`data-panel="${panel}"[^>]+aria-controls="`));
  }
  assert.deepEqual(refusalMessage('hub_certificate_failed'), { state: 'hub_certificate_failed', key: 'hub_certificate_failed' });
  assert.equal(refusalMessage('hub_certificate_required').state, 'hub_certificate_failed');
  assert.equal(refusalMessage('bridge_busy').state, 'rejected');
  const seen = [];
  const stop = onLocaleChange(() => seen.push(text('hub_certificate_failed')));
  try {
    setLocale('en');
    assert.match(seen.at(-1), /authentication failed/);
    assert.equal(text('retryIn', { seconds: 3 }), 'Retrying in 3s');
    assert.equal(store.get('locale'), 'en');
    setLocale('zh-Hans');
    assert.match(seen.at(-1), /验证失败/);
    assert.equal(text('unknownPlayers'), '在线人数未知');
    assert.equal(store.get('locale'), 'zh-Hans');
  } finally { stop(); }
});

test('display preferences normalize invalid storage and provide predictable scaling', () => {
  const storage = memoryStorage();
  const defaults = {
    uiScale: 100, sightShade: true, preferBinaryView: true,
    pixelMovement: true, cameraSmoothing: true, clickRipples: false, interfaceMotion: true, performanceHud: false, developerMode: false,
  };
  assert.deepEqual(loadDisplaySettings(storage), { ...defaults, renderer: 'auto', scaling: 'fit' });
  storage.setItem('dmrun-settings.display', '{"renderer":"canvas","scaling":"pixel","hoverHints":true}');
  assert.deepEqual(loadDisplaySettings(storage), { ...defaults, renderer: 'canvas', scaling: 'pixel' });
  saveDisplaySettings({ renderer: 'webgpu', scaling: 'integer' }, storage);
  assert.deepEqual(loadDisplaySettings(storage), { ...defaults, renderer: 'webgpu', scaling: 'integer' });
  storage.setItem('dmrun-settings.display', '{"renderer":"unknown","scaling":"smooth"}');
  assert.deepEqual(loadDisplaySettings(storage), { ...defaults, renderer: 'auto', scaling: 'fit' });
  const launcherStorage = memoryStorage();
  launcherStorage.setItem('dmrun-web-launcher:developerMode', 'true');
  assert.equal(loadDisplaySettings(launcherStorage).developerMode, true);
  saveDisplaySettings({ developerMode: false }, launcherStorage);
  assert.equal(launcherStorage.getItem('dmrun-web-launcher:developerMode'), 'false');
  assert.equal(loadDisplaySettings(launcherStorage).developerMode, false);
  assert.equal(rendererPreference(new URLSearchParams('renderer=webgl'), 'canvas'), 'webgl');
  assert.equal(rendererPreference(new URLSearchParams(), 'canvas'), 'canvas');
  assert.equal(mapScale(2.8, 'fit'), 2.8);
  assert.equal(mapScale(2.8, 'integer'), 2);
  assert.equal(mapScale(2.8, 'pixel'), 1);
  assert.equal(mapScale(.45, 'pixel'), 1 / 3);
  assert.deepEqual(mapDisplaySize(200, 100, 350, 190, 'stretch'), { width: 350, height: 190 });
  assert.deepEqual(mapDisplaySize(200, 100, 350, 190, 'fit'), { width: 350, height: 175 });
  for (const scaling of ['pixel', 'stretch', 'fit']) {
    saveDisplaySettings({ renderer: 'canvas', scaling }, storage);
    assert.equal(loadDisplaySettings(storage).scaling, scaling);
  }
  assert.equal(mapScale(.6, 'integer'), .6);
});

test('sidebar bounds preserve map space and keep the separator range coherent', () => {
  assert.equal(clampSidebarWidth(1000, 1920), 1000);
  assert.equal(clampSidebarWidth(1000, 1280), 960);
  assert.equal(clampSidebarWidth(1000, 901), 676);
  assert.equal(clampSidebarWidth(150, 1280), 160);
  assert.equal(clampSidebarWidth(200, 1280), 200);
  assert.equal(clampSidebarWidth(460, 360), 270);
});

test('an unknown reboot ID cannot strand the player on a healthy replacement server', async t => {
  t.mock.timers.enable({ apis: ['setTimeout', 'Date'], now: 100 });
  const snapshots = [];
  let ready = 0;
  let reachable = true;
  const recovery = new Recovery('rebooting', null, async () => {
    if (!reachable) throw new Error('offline');
    return statusWithBoot(42);
  }, value => snapshots.push(value), () => ++ready);
  recovery.start();
  assert.equal(snapshots.at(-1).waitingForBoot, true);
  await recovery.retryNow();
  assert.equal(ready, 0);
  t.mock.timers.tick(12_001);
  await Promise.resolve();
  assert.equal(ready, 1);

  recovery.start();
  reachable = false;
  await recovery.retryNow();
  reachable = true;
  await recovery.retryNow();
  assert.equal(ready, 2);
});

test('shell keys and composing Enter do not reach game handlers, while held map keys can release', (t) => {
  class Element extends EventTarget {
    hasAttribute() { return true; }
  }
  class Key extends Event {
    constructor(type, code, path, init = {}) {
      super(type, { cancelable: true });
      Object.assign(this, { code, key: code, stopped: false, ...init });
      this.path = path;
    }
    composedPath() { return this.path; }
    stopPropagation() { this.stopped = true; }
    stopImmediatePropagation() {
      this.stopped = true;
      super.stopImmediatePropagation();
    }
  }
  mockGlobal(t, 'Element', Element);
  const doc = new EventTarget();
  const cmd = new Element();
  doc.getElementById = () => cmd;
  guardShellInput(doc);
  const control = new Element();
  const press = (type, code, path = []) => {
    const key = new Key(type, code, path);
    doc.dispatchEvent(key);
    return key.stopped;
  };
  assert.ok(press('keydown', 'ArrowLeft', [control]));
  assert.ok(press('keyup', 'ArrowLeft'));
  assert.equal(press('keydown', 'KeyW'), false);
  assert.equal(press('keyup', 'KeyW', [control]), false);
  let entered = false;
  cmd.addEventListener('keydown', () => { entered = true; });
  cmd.dispatchEvent(new Key('keydown', 'Enter', [], { isComposing: true }));
  assert.equal(entered, false);
});

test('the game receives toolbar Escape while shell dialogs and drawers keep their own Escape', t => {
  const { window } = new JSDOM(`<main id="game"><canvas id="view" tabindex="0"></canvas>
    <div data-shell-control><button id="toolbar">Toolbar</button><details id="player-settings"><summary>Settings</summary></details></div>
  </main>`);
  t.after(() => window.close());
  mockGlobal(t, 'Element', window.Element);
  const doc = window.document;
  guardShellInput(doc);
  const received = [];
  window.addEventListener('keydown', e => received.push(e.key));
  const press = (id, init) => doc.getElementById(id).dispatchEvent(new window.KeyboardEvent('keydown', {
    key: 'Escape', code: 'Escape', bubbles: true, cancelable: true, ...init,
  }));
  press('toolbar');
  assert.deepEqual(received, ['Escape']);
  assert.equal(doc.activeElement.id, 'view');
  doc.getElementById('player-settings').open = true;
  press('toolbar');
  doc.getElementById('player-settings').open = false;
  press('toolbar', { isComposing: true });
  assert.deepEqual(received, ['Escape']);
});

function shellPage(t) {
  const make = () => {
    const node = new EventTarget();
    const classes = new Set(), attrs = new Map();
    return Object.assign(node, {
      textContent: '', value: '', dataset: {}, style: {},
      attrs,
      classList: {
        add: name => classes.add(name),
        contains: name => classes.has(name),
        toggle: (name, force) => force ? classes.add(name) : classes.delete(name),
      },
      setAttribute: (name, value) => attrs.set(name, value),
      replaceChildren(...children) { this.children = children; },
      focus() { document.activeElement = this; },
      contains: () => false,
      closest: () => null,
      querySelector: () => null,
      querySelectorAll: () => [],
    });
  };
  const elements = new Map();
  const get = id => {
    if (!elements.has(id)) elements.set(id, make());
    return elements.get(id);
  };
  const locales = ['zh-Hans', 'en'].map(locale => Object.assign(make(), { dataset: { locale } }));
  const document = Object.assign(new EventTarget(), {
    getElementById: get,
    querySelector: () => null,
    querySelectorAll: selector => selector === '#locale-seg button' ? locales : [],
    documentElement: make(),
  });
  const window = new EventTarget();
  document.defaultView = window;
  mockGlobal(t, 'window', window);
  mockGlobal(t, 'document', document);
  mockGlobal(t, 'navigator', { language: 'zh-CN' });
  mockGlobal(t, 'Option', class { constructor(label, value) { Object.assign(this, { label, value }); } });
  const storage = memoryStorage(), session = memoryStorage();
  mockGlobal(t, 'localStorage', storage);
  mockGlobal(t, 'sessionStorage', session);
  mockGlobal(t, 'innerWidth', 1280);
  mockGlobal(t, 'location', new URL('http://localhost/'));
  mockGlobal(t, 'MutationObserver', class { observe() {} });
  const submit = () => get('login-form').onsubmit(new Event('submit', { cancelable: true }));
  get('login-form').requestSubmit = submit;
  return { get, locales, storage, session, submit };
}

test('mounted login shows a Chinese shell and connection state before any module runs', async t => {
  const html = await readFile(new URL('../index.html', import.meta.url), 'utf8');
  const { window } = new JSDOM(html, { url: 'https://example.test/play/' });
  t.after(() => window.close());
  const { document } = window;
  const get = id => document.getElementById(id);
  assert.equal(document.documentElement.lang, 'zh-Hans');
  assert.equal(get('server-name').textContent, 'DM 世界');
  assert.equal(get('auth-progress').textContent, '正在连接服务器…');
  assert.equal(get('auth-progress').hidden, false);
  assert.equal(get('locale-label').textContent, '语言');
  assert.equal(get('locale-seg').querySelector('button').textContent, '简体中文');
  assert.equal(get('connect-label').textContent, '进入游戏');
  assert.ok(get('legacy-login').hidden);
  assert.deepEqual(Array.from(document.querySelectorAll('link[rel=modulepreload]'), link => new URL(link.href).pathname),
    ['/play/dist/entry.js']);
});

test('login localizes live status and validation, remembers choices and waits for IME commit', async t => {
  t.mock.timers.enable({ apis: ['setTimeout', 'setInterval', 'Date'] });
  const { get, locales, storage, submit } = shellPage(t);
  t.mock.method(globalThis, 'fetch', async () => Response.json({ name: 'Hello Station', boot: 8, players: 0 }));
  const shell = await import('../dist/shell.js?login');
  shell.saveNameToken('Crew', 'fixture-token');
  shell.rememberAccount('Crew');
  const joined = [];
  shell.login((...args) => joined.push(args));
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(get('server-name').textContent, 'Hello Station');
  assert.match(get('server-state').textContent, /在线人数 0/);
  assert.equal(get('account-select').value, 'Crew');
  assert.equal(get('key').value, 'Crew');
  locales[1].onclick();
  assert.match(get('server-state').textContent, /Players: 0/);
  assert.equal(get('account-select').children[0].label, 'Choose a name');
  get('account-forget').onclick();
  assert.equal(get('account-picker').hidden, true);
  assert.equal(storage.getItem('dmrun-token.crew'), null);

  const key = get('key');
  const enter = fields => key.dispatchEvent(Object.assign(new Event('keydown', { cancelable: true }), {
    key: 'Enter', ...fields,
  }));
  key.value = '!!!';
  enter();
  assert.equal(get('key-error').textContent, 'The name needs at least one letter or number');
  assert.equal(key.attrs.get('aria-invalid'), 'true');
  locales[0].onclick();
  assert.equal(get('key-error').textContent, '昵称至少要包含一个字母或数字');
  key.value = '李雷';
  key.oninput();
  assert.equal(key.attrs.get('aria-invalid'), 'false');
  key.dispatchEvent(new Event('compositionstart'));
  enter();
  key.dispatchEvent(new Event('compositionend'));
  submit();
  assert.deepEqual(joined, []);
  t.mock.timers.tick(1);
  enter({ keyCode: 229 });
  submit();
  assert.deepEqual(joined, []);
  t.mock.timers.tick(1);
  enter();
  submit();
  assert.deepEqual(joined, [['李雷', 'zh-Hans']]);
  assert.equal(get('connect').disabled, true);
  assert.equal(get('login').inert, true);
  assert.equal(get('login-form').attrs.get('aria-busy'), 'true');
});

test('held login keeps typed names, ignores Enter and enables it on the next open status', async t => {
  t.mock.timers.enable({ apis: ['setTimeout', 'setInterval', 'Date'] });
  const { get, submit } = shellPage(t);
  let response = { boot: 13, admission_open: false };
  t.mock.method(globalThis, 'fetch', async () => response ? Response.json(response) : Promise.reject(new Error('offline')));
  const shell = await import('../dist/shell.js?held-entry');
  const joined = [];
  shell.login(key => joined.push(key));
  get('key').value = '迟到的站员';
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(get('connect').disabled, true);
  assert.equal(get('server-dot').className, 'dot waiting');
  assert.match(get('server-state').textContent, /暂未开放/);
  submit();
  for (const [phase, message] of [['shutting_down', /本轮正在结束/], ['booting', /准备世界和地图/], ['verifying', /正在校验/]]) {
    response = { boot: 14, admission_open: false, admission_phase: phase };
    t.mock.timers.tick(5000);
    await new Promise(resolve => setImmediate(resolve));
    assert.match(get('server-state').textContent, message);
    assert.equal(get('connect').disabled, true);
    submit();
  }
  response = null;
  t.mock.timers.tick(5000);
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(get('connect').disabled, true);
  assert.equal(get('server-state').textContent, shell.text('admissionWait'));
  submit();
  assert.deepEqual(joined, []);
  response = { boot: 13 };
  t.mock.timers.tick(5000);
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(get('connect').disabled, false);
  assert.equal(get('connect-label').textContent, shell.text('enter'));
  submit();
  assert.deepEqual(joined, ['迟到的站员']);
});

test('automatic entry shares the in-flight status request and runs only once after release', async t => {
  t.mock.timers.enable({ apis: ['setTimeout', 'setInterval', 'Date'] });
  shellPage(t);
  let checks = 0, joined = 0;
  t.mock.method(globalThis, 'fetch', async () => Response.json({ admission_open: ++checks >= 3, admission_phase: 'booting' }));
  const shell = await import('../dist/shell.js?auto-held-entry');
  shell.initLoginBackdrop();
  shell.whenWorldOpens(() => joined++);
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual([checks, joined], [1, 0]);
  for (const count of [0, 1, 1]) {
    t.mock.timers.tick(5000);
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(joined, count);
  }
  assert.equal(checks, 4);
});

test('cancel stops pending checks, keeps the last frame and allows a single manual attempt', async t => {
  t.mock.timers.enable({ apis: ['setTimeout', 'setInterval', 'Date'] });
  const { get } = shellPage(t);
  let release, rebooted = false, open = false, reloads = 0, probes = 0;
  location.reload = () => reloads++;
  t.mock.method(globalThis, 'fetch', async url => {
    if (!String(url).endsWith('/status')) return Response.json({});
    if (!rebooted) return Response.json({ boot: 7 });
    if (++probes === 1) return new Promise(resolve => { release = () => resolve(Response.json({ boot: 8 })); });
    return Response.json({ boot: 8, admission_open: open, admission_phase: 'verifying' });
  });
  const shell = await import('../dist/shell.js?cancel-reboot');
  const settle = () => new Promise(resolve => setImmediate(resolve));
  shell.setLocale('zh-Hans');
  shell.enterGame();
  shell.connection('Crew', 'connected');
  await settle();
  rebooted = true;
  shell.serverRebooting();
  get('toast-action').onclick();
  get('toast-cancel').onclick();
  release();
  await settle();
  assert.equal(get('toast-countdown').textContent, '');
  assert.equal(get('toast-cancel').hidden, true);
  assert.equal(document.activeElement, get('toast-action'));
  assert.ok(document.documentElement.classList.contains('dm-last-frame'));
  assert.equal(get('conn-text').textContent, '已断开');
  assert.match(get('toast-text').textContent, /自动重试已取消/);
  assert.deepEqual([probes, reloads], [1, 0]);
  get('toast-action').onclick();
  await settle();
  assert.match(get('toast-text').textContent, /自动重试已取消.*正在校验/);
  open = true;
  t.mock.timers.tick(30000);
  await settle();
  assert.deepEqual([probes, reloads], [2, 0]);
  get('toast-action').onclick();
  await settle();
  assert.deepEqual([probes, reloads], [3, 1]);
  assert.ok(!document.documentElement.classList.contains('dm-last-frame'));
});

test('cancel before world entry does not claim a last frame or override later refusals', async t => {
  t.mock.timers.enable({ apis: ['setTimeout', 'setInterval', 'Date'] });
  const { get } = shellPage(t);
  const shell = await import('../dist/shell.js?cancel-first');
  shell.enterGame();
  shell.connection('Crew', 'disconnected');
  get('toast-cancel').onclick();
  for (const locale of Object.keys(STRINGS)) {
    shell.setLocale(locale);
    assert.equal(get('toast-text').textContent, STRINGS[locale].notJoined + ' · ' + STRINGS[locale].retryPaused);
  }
  assert.ok(!document.documentElement.classList.contains('dm-last-frame'));
  shell.nameRefused('Crew', 'world_ban', 'No access');
  assert.equal(get('toast-text').textContent, 'No access');
  assert.equal(get('toast-cancel').hidden, true);
});

test('reboot banner stays live across close and locale changes, then clears before the next entry', async t => {
  t.mock.timers.enable({ apis: ['setTimeout', 'setInterval', 'Date'], now: 10 });
  const { get, session } = shellPage(t);
  let boot = 7, reloads = 0, phase;
  location.reload = () => reloads++;
  const fetches = t.mock.method(globalThis, 'fetch', async () => Response.json({
    boot, ...(phase ? { admission_open: false, admission_phase: phase } : {}),
  }));
  const shell = await import('../dist/shell.js?reboot-banner');
  shell.setLocale('en');
  shell.enterGame();
  shell.connection('Crew', 'connected');
  await new Promise(resolve => setImmediate(resolve));
  const lastFrame = () => document.documentElement.classList.contains('dm-last-frame');
  assert.equal(lastFrame(), false);
  shell.serverRebooting();
  assert.equal(lastFrame(), true);
  assert.equal(get('toast-action').textContent, 'Reconnect now');
  assert.match(get('toast-countdown').textContent, /Retrying in 3s/);
  assert.ok(get('toast').classList.contains('on'));
  t.mock.timers.tick(1000);
  shell.connection('Crew', 'disconnected');
  assert.match(get('toast-countdown').textContent, /Retrying in 2s/);
  const beforeRetry = fetches.mock.callCount();
  get('toast-action').onclick();
  get('toast-action').onclick();
  assert.equal(fetches.mock.callCount(), beforeRetry + 1);
  assert.equal(get('toast-action').attrs.get('aria-disabled'), 'true');
  shell.setLocale('zh-Hans');
  assert.equal(get('toast-countdown').textContent, '正在检查服务器…');
  assert.equal(get('toast-action').textContent, '立即重连');
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(reloads, 0);
  assert.match(get('toast-countdown').textContent, /等待新一局/);
  boot = 8;
  phase = 'verifying';
  get('toast-action').onclick();
  await new Promise(resolve => setImmediate(resolve));
  assert.match(get('toast-text').textContent, /正在校验/);
  assert.equal(lastFrame(), true);
  assert.doesNotMatch(get('toast-countdown').textContent, /等待新一局/);
  shell.setLocale('en');
  assert.match(get('toast-text').textContent, /Running checks/);
  shell.setLocale('zh-Hans');
  assert.equal(reloads, 0);
  phase = undefined;
  get('toast-action').onclick();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(reloads, 1);
  assert.equal(lastFrame(), false);
  assert.equal(get('toast-countdown').textContent, '');
  assert.equal(get('toast-action').onclick, null);
  assert.equal(get('toast-action').hidden, true);
  assert.deepEqual(JSON.parse(session.getItem('dmrun-rejoin')), { name: 'Crew', locale: 'zh-Hans' });

  const ready = await import('../dist/shell.js?next-boot');
  assert.deepEqual(ready.pendingRejoin(), { name: 'Crew', locale: 'zh-Hans' });
  assert.equal(ready.pendingRejoin(), null);
  const accept = ready.trackWorldEntry('Crew');
  accept('token');
  accept('world_cache_scope');
  accept('clock');
  assert.notEqual(get('conn').className, 'dot ok');
  accept('view');
  assert.equal(get('conn').className, 'dot ok');
  assert.equal(get('toast').classList.contains('on'), false);
  assert.equal(get('toast-text').textContent, '');
  assert.equal(session.getItem('dmrun-recoveryAttempt'), null);
});

test('HiDPI Fit fills the available space and integer modes opt into integer scaling', async () => {
  const { backingSize } = await import('../dist/graphics-quality.js');
  for (const dpr of [1, 1.25, 1.5, 1.75, 2]) {
    const css = mapDisplaySize(480, 320, 791, 542, 'fit', dpr);
    assert.deepEqual(backingSize(css.width, css.height, dpr),
      { width: Math.round(791 * dpr), height: Math.round(791 * 2 / 3 * dpr) });
    for (const mode of ['integer', 'pixel']) {
      const size = mapDisplaySize(480, 320, 791, 542, mode, dpr);
      assert.equal(Math.round(size.width * dpr) % 480, 0);
    }
  }
  assert.deepEqual(backingSize(7680, 4320, 2), { width: 3840, height: 2160 });
  assert.deepEqual(backingSize(0, 0, 1.25), { width: 1, height: 1 });
});

test('clean profile, legacy URLs and invalid storage', async () => {
  const { loadQuality, qualityPreset, namedPreset, worldEffects, protectPresentation } = await import('../dist/graphics-quality.js');
  const storage = memoryStorage();
  const original = qualityPreset('original');
  assert.equal(original.antiAliasing, 'off');
  assert.equal(original.resolutionScale, 'auto-integer');
  assert.deepEqual(mapDisplaySize(480, 480, 1020, 900, original.scalingMode, 1),
    { width: 900, height: 900 });
  assert.equal(original.hidpiMaptext, true);
  assert.equal(worldEffects(original) || protectPresentation(original) || original.smoothLighting, false);
  assert.deepEqual(loadQuality(storage), original);
  storage.setItem('dmrun-settings.quality', JSON.stringify({ ...original, resolutionScale: '100%' }));
  assert.deepEqual(loadQuality(storage), original);
  storage.setItem('dmrun-settings.quality', JSON.stringify({ ...original, preset: 'custom', resolutionScale: '100%' }));
  assert.equal(loadQuality(storage).resolutionScale, '100%');
  for (const [alias, name] of [['classic','original'], ['modern','high'], ['ultra','ultra']]) {
    assert.equal(namedPreset(alias), name);
    assert.deepEqual(qualityPreset(alias), qualityPreset(name));
  }
  storage.setItem('dmrun-settings.quality', '{');
  assert.deepEqual(loadQuality(storage), original);
});

test('sharp presentation gives each source edge exactly one output pixel of transition', async () => {
  const { sharpScale } = await import('../dist/graphics-quality.js');
  // A black/white step at source coordinate 1. Compare the texture sample
  // weight with the exact area of white covered by each output pixel.
  for (const width of [2, 3, 4, 5, 7, 9, 36]) {
    const scale = sharpScale(2, width);
    for (let x = 0; x < width; x++) {
      const p = (x + 0.5) * 2 / width;
      const edge = Math.floor(p + 0.5);
      const uv = edge + Math.max(-0.5, Math.min(0.5, (p - edge) * scale));
      const weight = Math.max(0, Math.min(1, uv - 0.5));
      assert.ok(Math.abs(weight - Math.max(0, Math.min(1, x + 1 - width / 2))) < 1e-10);
    }
  }
  assert.equal(sharpScale(480, 320), 1);
});

test('each quality override changes only that option and persists as Custom', async () => {
  const { choices, toggles, loadQuality, saveQuality, qualityPreset, overrideQuality } = await import('../dist/graphics-quality.js');
  const storage = memoryStorage();
  for (const name of ['original', 'high', 'ultra']) {
    const preset = qualityPreset(name);
    saveQuality(preset, storage);
    assert.deepEqual(loadQuality(storage), preset);
    for (const [key, values] of [...Object.entries(choices), ...toggles.map(key => [key, [false, true]])]) {
      for (const value of values) {
        const expected = { ...preset, [key]: value, preset: preset[key] === value ? name : 'custom' };
        const updated = overrideQuality(preset, key, value);
        assert.deepEqual(updated, expected);
        saveQuality(updated, storage);
        assert.deepEqual(loadQuality(storage), expected);
      }
    }
  }
});

test('legacy toggles migrate with explicit upscaler taking precedence', async () => {
  const {loadQuality} = await import('../dist/graphics-quality.js');
  const load = settings => loadQuality({getItem: () => JSON.stringify({preset: 'modern', ...settings})});
  assert.equal(load({sharp: false}).antiAliasing, 'off');
  assert.equal(load({sharp: true}).antiAliasing, 'sharp-bilinear');
  assert.equal(load({sharp: false, upscaler: 'xbr-lite'}).antiAliasing, 'xbr-lite');
  assert.equal(load({upscaler: 'unknown'}).antiAliasing, 'sharp-bilinear');
  assert.equal(load({lighting: false}).smoothLighting, false);
  assert.equal(load({filmic: false}).tonemap, 'off');
});

test('graphics URL aliases apply on entry and yield to a live custom choice', async t => {
  const {window, shell, get} = await gameShellPage(t, 'graphics-url');
  for (const [alias,preset] of [['classic','original'],['modern','high'],['ultra','ultra']]) {
    window.history.replaceState(null,'','/?renderer=webgl&graphics='+alias);
    assert.equal(shell.playerSettings().quality.preset,preset);
  }
  const cap = get('quality-fpsLimit');
  cap.value = '60';
  cap.dispatchEvent(new window.Event('change'));
  assert.equal(window.location.search,'?renderer=webgl');
  assert.equal(shell.playerSettings().quality.preset,'custom');
  assert.equal(shell.playerSettings().quality.fpsLimit,'60');
});

test('controls help does not hijack F1 in-game, opens from the toolbar or off-game F1, localizes live, and isolates dismissal from game input', async t => {
  const { window, shell, get } = await gameShellPage(t, 'controls');
  const dialog = get('controls-help'), help = get('help-toggle'), canvas = get('view'), game = get('game');
  const seen = [];
  window.addEventListener('keydown', event => seen.push(event.key));
  const key = (target, name, extra) => target.dispatchEvent(new window.KeyboardEvent('keydown', {
    key: name, code: name, bubbles: true, cancelable: true, ...extra,
  }));

  assert.equal(get('controls-title').textContent, '操作速查');
  assert.equal(help.getAttribute('aria-label'), '操作速查');
  // In-game (#game.on): F1 must pass through to the game (e.g. SS13 Adminhelp) instead of opening controls help.
  assert.equal(game.classList.contains('on'), true);
  assert.equal(key(canvas, 'F1'), true);
  assert.equal(dialog.open, false);
  assert.deepEqual(seen, ['F1']);
  seen.length = 0;

  // Outside active game (#game without .on): F1 opens controls help.
  game.classList.remove('on');
  assert.equal(key(canvas, 'F1'), false);
  assert.ok(dialog.open);
  assert.equal(window.document.activeElement.id, 'help-close');
  assert.equal(help.getAttribute('aria-expanded'), 'true');
  assert.match(dialog.textContent, /对象菜单/);
  assert.match(dialog.textContent, /WASD/);
  game.classList.add('on');

  shell.setLocale('en');
  assert.equal(get('controls-title').textContent, 'Controls quick reference');
  assert.match(dialog.textContent, /Object menu/);
  assert.equal(key(get('help-close'), 'Escape'), false);
  assert.deepEqual(seen, []);
  assert.equal(dialog.open, false);
  assert.equal(window.document.activeElement, canvas);
  assert.equal(help.getAttribute('aria-expanded'), 'false');
  key(canvas, 'Escape');
  assert.deepEqual(seen, ['Escape']);

  help.click();
  assert.ok(dialog.open);
  dialog.querySelector('.controls-card').click();
  assert.ok(dialog.open);
  dialog.click();
  assert.equal(dialog.open, false);
  key(canvas, 'F1', { isComposing: true });
  assert.equal(dialog.open, false);
  key(canvas, 'F1', { ctrlKey: true });
  assert.equal(dialog.open, false);
  help.click();
  get('help-close').click();
  assert.equal(dialog.open, false);
});

test('display settings persist the HUD and effects, with live localized performance readings', async t => {
  const { window, shell, get } = await gameShellPage(t, 'performance');
  const hud = get('performance-hud');
  const toggle = (id, checked) => {
    const input = get(id);
    input.checked = checked;
    input.dispatchEvent(new window.Event('change', { bubbles: true }));
  };
  assert.ok(hud.hidden);
  assert.ok(get('pixel-movement').checked && get('camera-smoothing').checked && !get('click-ripples').checked);
  const preset = get('quality-preset'), upscaler = get('quality-antiAliasing');
  preset.value = 'ultra';
  preset.dispatchEvent(new window.Event('change', { bubbles: true }));
  assert.equal(preset.selectedOptions[0].textContent, '超级');
  assert.equal(upscaler.value, 'smaa');
  const gi = get('quality-gi2d'), giQuality = get('quality-giQuality');
  assert.ok(gi.checked);
  assert.equal(gi.parentElement.textContent.trim(), '2D 全局光照');
  assert.ok(gi.parentElement.title.length > 0, 'GI label has localized hover tooltip');
  assert.equal(gi.parentElement.nextElementSibling, giQuality.parentElement);
  assert.equal(giQuality.value, 'fast');
  assert.deepEqual([...giQuality.options].map(o => o.textContent), ['高效', '精细']);
  toggle('performance-hud-pref', true);
  assert.equal(hud.hidden, false);
  assert.equal(shell.loadDisplaySettings().performanceHud, true);

  shell.connection('Crew', 'connected');
  shell.setPlayerMetrics({ backend: 'webgpu', fps: 165, drawnFps: 3, rttMs: 37 });
  assert.equal(get('player-metrics').textContent, 'WebGPU · 165 FPS');
  assert.match(get('player-metrics').title, /165 FPS · 重绘 3\/s/);
  shell.setPerformanceSample({ fps: 59.9, drawnFps: 3, frameMs: 16.7, drawMs: 1.2, downlinkKB: 12.34 });
  assert.equal(hud.textContent, 'WebGPU · 60 FPS · 帧间隔 16.7 ms · 绘制 1.2 ms · 延迟 37 ms · ↓ 12.3 KB/s');
  shell.setLocale('en');
  assert.equal(gi.parentElement.textContent.trim(), '2D Global Illumination');
  assert.match(gi.parentElement.title, /raytraced global illumination/i);
  assert.deepEqual([...giQuality.options].map(o => o.textContent), ['Fast', 'High']);
  assert.equal(hud.textContent, 'WebGPU · 60 FPS · Frame 16.7 ms · Draw 1.2 ms · RTT 37 ms · ↓ 12.3 KB/s');
  assert.equal(preset.selectedOptions[0].textContent, 'Ultra');
  assert.equal(upscaler.selectedOptions[0].textContent, 'SMAA 1×');
  assert.match(upscaler.parentElement.title, /SMAA|xBR-Lite/);
  assert.match(get('quality-sharpening').parentElement.title, /CAS/);
  assert.match(get('quality-tonemap').parentElement.title, /ACES/);
  assert.equal(get('player-metrics').textContent, 'WebGPU · 165 FPS');
  assert.match(get('player-metrics').title, /165 FPS · 3 draws\/s/);
  shell.setPlayerMetrics({ backend: 'canvas', fps: 60, drawnFps: 0, rttMs: null });
  assert.equal(get('player-metrics').textContent, 'Canvas · 60 FPS');
  assert.match(get('player-metrics').title, /unchanged map can show zero/);
  assert.match(hud.textContent, /^Canvas .* RTT — ms/);

  toggle('pixel-movement', false);
  toggle('camera-smoothing', false);
  toggle('click-ripples', false);
  toggle('interface-motion', false);
  assert.equal(window.document.documentElement.classList.contains('no-interface-motion'), true);
  assert.deepEqual(shell.loadDisplaySettings(), {
    renderer: 'auto', scaling: 'fit', uiScale: 100, sightShade: true, preferBinaryView: true,
    pixelMovement: false, cameraSmoothing: false, clickRipples: false,
    interfaceMotion: false, performanceHud: true, developerMode: false,
  });
  toggle('performance-hud-pref', false);
  assert.ok(hud.hidden);
  assert.equal(shell.loadDisplaySettings().performanceHud, false);

  const background = get('background-audio');
  assert.equal(background.value, 'duck');
  background.value = 'mute';
  background.dispatchEvent(new window.Event('change', { bubbles: true }));
  toggle('air-absorption', false);
  toggle('smooth-gain', false);
  assert.equal(shell.playerSettings().audio.background, 'mute');
  assert.equal(shell.playerSettings().audio.airAbsorption, false);
  assert.equal(shell.playerSettings().audio.smoothGain, false);
  assert.equal(shell.playerSettings().quality.preset, 'ultra');
  const { choices, toggles } = await import('../dist/graphics-quality.js');
  preset.value = 'original';
  preset.dispatchEvent(new window.Event('change'));
  for (const [key, options] of Object.entries(choices)) {
    const input = get(key === 'scalingMode' ? 'map-scaling' : 'quality-' + key);
    assert.equal(input.disabled, false);
    input.value = options.find(v => v !== input.value);
    input.dispatchEvent(new window.Event('change'));
    assert.equal(shell.playerSettings().quality[key], input.value);
    assert.equal(preset.value, 'custom');
  }
  for (const key of toggles) {
    const id = 'quality-' + key;
    assert.equal(get(id).disabled, false);
    toggle(id, !get(id).checked);
    assert.equal(shell.playerSettings().quality[key], get(id).checked);
  }
});

test('Feedback #195: hides sidebar logout and frameless strip, integrates center-windows button, and gates debug tools behind Developer Mode', async t => {
  const { window, shell, get } = await gameShellPage(t, 'feedback-195');
  const toggle = (id, checked) => {
    const input = get(id);
    input.checked = checked;
    input.dispatchEvent(new window.Event('change', { bubbles: true }));
  };

  // 1) No exposed quick logout button in the in-game sidebar; legacy sign-out lives inside Settings.
  assert.equal(get('shell-logout'), null);
  assert.equal(get('auth-logout'), null);
  assert.equal(get('settings-session').hidden, false);
  assert.equal(get('settings-signout').textContent, '退出登录');

  // 2) Contextual #frameless-actions starts hidden until a frameless window is active,
  // and compact center-windows button lives in #side-primary across all 7 locales.
  const framelessBar = get('frameless-actions');
  assert.ok(framelessBar);
  assert.equal(framelessBar.hidden, true);
  const centerBtn = get('btn-center-windows');
  assert.ok(centerBtn);
  assert.equal(centerBtn.parentElement.id, 'side-primary');
  assert.equal(centerBtn.disabled, true);
  const expectedCenterLabels = {
    'zh-Hans': '窗口居中',
    en: 'Center windows',
    'zh-Hant': '視窗置中',
    ja: 'ウィンドウを中央に配置',
    ko: '창 가운데 정렬',
    ru: 'Центрировать окна',
    es: 'Centrar ventanas',
  };
  for (const [loc, expected] of Object.entries(expectedCenterLabels)) {
    shell.setLocale(loc);
    assert.equal(centerBtn.title, expected);
    assert.equal(centerBtn.getAttribute('aria-label'), expected);
  }
  shell.setLocale('zh-Hans');

  // 3) Debug buttons and technical renderer readout are hidden by default; ping badge stays visible.
  assert.equal(get('developer-mode').checked, false);
  assert.equal(get('btn-telemetry').hidden, true);
  assert.equal(get('btn-inspector').hidden, true);
  assert.equal(get('player-metrics').hidden, true);
  assert.equal(get('player-rtt').hidden, false);

  // Enabling Developer Mode immediately reveals debug buttons and renderer readout without reload.
  toggle('developer-mode', true);
  assert.equal(shell.loadDisplaySettings().developerMode, true);
  assert.equal(get('btn-telemetry').hidden, false);
  assert.equal(get('btn-inspector').hidden, false);
  assert.equal(get('player-metrics').hidden, false);
  assert.equal(get('player-rtt').hidden, false);

  // Disabling Developer Mode immediately hides them again while keeping ping badge visible.
  toggle('developer-mode', false);
  assert.equal(shell.loadDisplaySettings().developerMode, false);
  assert.equal(get('btn-telemetry').hidden, true);
  assert.equal(get('btn-inspector').hidden, true);
  assert.equal(get('player-metrics').hidden, true);
  assert.equal(get('player-rtt').hidden, false);
});

test('Web parity settings: UI scale, Fog of War, binary view, performance preset, login banner_url, and cross-tab storage sync', async t => {
  const { window, shell, get } = await gameShellPage(t, 'web-parity');
  const toggle = (id, checked) => {
    const input = get(id);
    input.checked = checked;
    input.dispatchEvent(new window.Event('change', { bubbles: true }));
  };

  // UI Scale 90%-140% updates CSS custom property and persists.
  const scaleSel = get('ui-scale');
  scaleSel.value = '125';
  scaleSel.dispatchEvent(new window.Event('change', { bubbles: true }));
  assert.equal(shell.loadDisplaySettings().uiScale, 125);
  assert.equal(window.document.documentElement.style.getPropertyValue('--ui-scale'), '1.25');

  // Fog of War and Binary View toggles persist cleanly.
  assert.equal(get('sight-shade').checked, true);
  assert.equal(get('prefer-binary-view').checked, true);
  toggle('sight-shade', false);
  toggle('prefer-binary-view', false);
  assert.equal(shell.loadDisplaySettings().sightShade, false);
  assert.equal(shell.loadDisplaySettings().preferBinaryView, false);

  // Performance preset enables reducePlaneFilters and disables bloom/GI.
  const preset = get('quality-preset');
  preset.value = 'performance';
  preset.dispatchEvent(new window.Event('change', { bubbles: true }));
  assert.equal(shell.playerSettings().quality.preset, 'performance');
  assert.equal(shell.playerSettings().quality.reducePlaneFilters, true);
  assert.equal(get('quality-reducePlaneFilters').checked, true);

  // Cross-tab storage sync updates theme, locale, audio, quality, and display across tabs & Web Launcher.
  const notifications = [];
  const unsub = shell.onPlayerSettingsChange(s => notifications.push(s));
  t.after(unsub);
  window.localStorage.setItem('dmrun-theme', 'light');
  window.dispatchEvent(new window.StorageEvent('storage', { key: 'dmrun-theme', newValue: 'light' }));
  assert.equal(window.document.documentElement.dataset.theme, 'light');

  window.localStorage.setItem('dmrun-web-launcher:themeMode', '"dark"');
  window.dispatchEvent(new window.StorageEvent('storage', { key: 'dmrun-web-launcher:themeMode', newValue: '"dark"' }));
  assert.equal(window.document.documentElement.dataset.theme, 'dark');

  const root = window.document.documentElement;
  window.localStorage.setItem('dmrun-web-launcher:themeStyle', '"default"');
  assert.equal(shell.setShellStyle('flat'), 'flat');
  assert.equal(root.dataset.style, 'flat');
  assert.equal(window.localStorage.getItem('dmrun-themeStyle'), 'flat');
  assert.equal(window.localStorage.getItem('dmrun-web-launcher:themeStyle'), '"flat"');
  for (const [key, value, style] of [['dmrun-themeStyle', 'neon', undefined], ['dmrun-web-launcher:themeStyle', '"flat"', 'flat'], ['dmrun-themeStyle', null, undefined]]) {
    if (value === null) window.localStorage.removeItem(key);
    else window.localStorage.setItem(key, value);
    window.dispatchEvent(new window.StorageEvent('storage', { key, newValue: value }));
    assert.equal(root.dataset.style, style, `${key} ${value}`);
  }

  window.localStorage.setItem('dmrun-web-launcher:locale', '"en"');
  window.dispatchEvent(new window.StorageEvent('storage', { key: 'dmrun-web-launcher:locale', newValue: '"en"' }));
  assert.equal(window.document.documentElement.lang, 'en');

  window.localStorage.setItem('dmrun-settings.audio', JSON.stringify({ master: 0.4, muted: true }));
  window.dispatchEvent(new window.StorageEvent('storage', { key: 'dmrun-settings.audio', newValue: '{"master":0.4,"muted":true}' }));
  assert.equal(shell.playerSettings().audio.muted, true);
  assert.equal(shell.playerSettings().audio.master, 0.4);
  assert.ok(notifications.length >= 1);

  // Login banner_url renders on the login card and hides cleanly on load error.
  const html = await readFile(new URL('../index.html', import.meta.url), 'utf8');
  const { window: loginWin } = new JSDOM(html, { url: 'http://localhost/', virtualConsole: new VirtualConsole() });
  t.after(() => loginWin.close());
  for (const name of ['document', 'Element', 'CustomEvent', 'MutationObserver', 'localStorage', 'location', 'innerWidth']) {
    mockGlobal(t, name, loginWin[name]);
  }
  mockGlobal(t, 'window', loginWin);
  mockGlobal(t, 'fetch', async () => Response.json({ name: 'Banner Station', players: 3, boot: 2, banner_url: 'https://cdn.example/station.webp' }));
  const loginShell = await import(`../dist/shell.js?fixture=banner-${Date.now()}`);
  loginShell.initLoginBackdrop();
  for (let i = 0; i < 6; i++) await Promise.resolve();
  const wrap = loginWin.document.getElementById('server-banner-wrap');
  const img = loginWin.document.getElementById('server-banner');
  assert.equal(wrap.hidden, false);
  assert.equal(img.src, 'https://cdn.example/station.webp');
  img.onerror(new loginWin.Event('error'));
  assert.equal(wrap.hidden, true);
});

async function gameShellPage(t, fixture) {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const html = await readFile(new URL('../index.html', import.meta.url), 'utf8');
  const { window } = new JSDOM(html, { url: 'http://localhost/', virtualConsole: new VirtualConsole() });
  t.after(() => window.close());
  for (const name of ['document', 'Element', 'CustomEvent', 'MutationObserver', 'localStorage', 'location', 'history', 'innerWidth']) {
    mockGlobal(t, name, window[name]);
  }
  mockGlobal(t, 'window', window);
  mockGlobal(t, 'fetch', async () => Response.json({ name: 'World', players: 0, boot: 1 }));
  const dialog = window.document.getElementById('controls-help');
  // JSDOM parses dialogs but does not implement the native top layer and focus restoration.
  let previous;
  dialog.showModal = () => {
    previous = window.document.activeElement;
    dialog.open = true;
    dialog.querySelector('[autofocus]').focus();
  };
  dialog.close = () => {
    dialog.open = false;
    previous?.focus();
  };
  const shell = await import(`../dist/shell.js?${fixture}`);
  shell.autologin('zh-Hans');
  return { window, shell, get: id => window.document.getElementById(id) };
}

test('controls help lists what the running game binds', async t => {
  const { shell, get } = await gameShellPage(t, 'controls-game');
  const { activeSkinMacros, loadSkinMacros } = await import('../dist/skin.js');
  const controls = { macros: new Map(), popup: 'click' };
  shell.setControlsReader(() => controls);
  shell.setLocale('en');
  const bind = names => {
    const elems = Object.entries(names).map(([name, command]) => ({ name, command }));
    controls.macros = activeSkinMacros(loadSkinMacros({ macros: { default: { elems } } }));
    shell.renderControls();
  };
  const rows = selector => [...get('controls-help').querySelectorAll(selector + ' .controls-row')]
    .filter(row => !row.closest('[hidden]'))
    .map(row => [...row.children].map(cell => [...cell.childNodes]
      .filter(node => !node.hidden).map(node => node.textContent).join('').trim()));
  const moving = () => rows('dl:first-child');

  get('help-toggle').click();
  assert.deepEqual(moving().map(row => row[1]).filter(value => value.length < 30),
    ['WASD \u2191 \u2190 \u2193 \u2192', 'Right click', 'Hold left button and drag']);
  assert.ok(!get('controls-walk').hidden);
  assert.ok(get('controls-game').hidden);
  const own = () => rows('h3 + dl').map(row => row[1]);
  assert.deepEqual(own(), ['Ctrl+,', 'F3', 'F4']);

  controls.popup = 'shift';
  bind({
    W: 'say', 'NORTH+REP': '.north', SOUTH: 'crouch', T: '"say \\"hi\\""', 'CTRL+SHIFT+F2': 'photo', ALT: 'walk-start', 'ALT+UP': 'walk-stop',
    'G+UP': 'let-go', NUMPAD5: 'press [[*]]', NORTHEAST: '.northeast', X: '', F3: 'who',
  });
  assert.deepEqual(moving()[0], ['Move', 'ASD \u2191 \u2190 \u2192']);
  assert.ok(get('controls-walk').hidden);
  assert.deepEqual(moving()[1], ['Object menu', 'Shift + Right click']);
  assert.deepEqual(own(), ['Ctrl+,', 'Alt+F3', 'F4']);
  assert.deepEqual(rows('#controls-macros'), [
    ['say', 'W'], ['crouch', '\u2193'], ['say "hi"', 'T'], ['photo', 'Ctrl+Shift+F2'], ['walk-start', 'Alt'],
    ['let-go', 'G on release'], ['press NUMPAD5', 'Numpad 5'], ['.northeast', 'Page Up'], ['who', 'F3'],
  ]);
  shell.setLocale('ru');
  assert.match(get('controls-macros').textContent, /G при отпускании/);

  // Partial WASD walk keys sync the second <kbd> inside #controls-walk.
  shell.setLocale('en');
  bind({ W: 'say' });
  assert.equal(get('controls-walk').hidden, false);
  assert.equal(get('controls-walk').querySelectorAll('kbd')[1].textContent, 'ASD');

  // Malformed +UP macros never throw, quoted-empty commands don't suppress X+UP, and F3+ALT+F3 hides the shortcut.
  bind({ '+UP': 'boom', '+UP+REP': 'boom2', X: '""', 'X+UP': 'release-x', F3: 'who', 'ALT+F3': 'hud' });
  assert.deepEqual(rows('#controls-macros'), [
    ['release-x', 'X on release'], ['who', 'F3'], ['hud', 'Alt+F3'],
  ]);
  assert.deepEqual(own(), ['Ctrl+,', 'F4']);

  // ANY+UP alone does not trigger ANY mode (aligning with runtime handlers).
  bind({ 'ANY+UP': 'key-up [[*]]' });
  assert.equal(get('controls-note').hidden, true);
  assert.deepEqual(own(), ['Ctrl+,', 'F3', 'F4']);

  controls.popup = 'off';
  bind({ ANY: 'key-down [[*]]', 'ANY+UP': 'key-up [[*]]', ESCAPE: 'menu' });
  assert.ok(get('controls-move').hidden && get('controls-popup').hidden && get('controls-walk').hidden);
  assert.equal(get('controls-note').hidden, false);
  assert.deepEqual(rows('#controls-macros'), []);
});

test('Web in-game settings open the shared drawer and persist gameplay and graphics changes', async t => {
  const {window, shell, get} = await gameShellPage(t,'shared-game-drawer');
  get('player-settings').querySelector('summary').click();
  const overlay = get('dm-settings-overlay');
  assert.ok(overlay?.classList.contains('open'));
  assert.ok(overlay.contains(get('renderer-pref')));
  assert.equal(get('dm-opt-gpu-pref'), null);
  assert.equal(get('dm-opt-reverb'), null);
  assert.equal(get('dm-opt-prediction'), null);
  assert.ok(overlay.contains(get('game-diagnostics')));
  overlay.querySelector('[data-settings-tab="gameplay"]').click();
  const binary = get('dm-opt-binary-view');
  assert.equal(binary.closest('section').hidden, false);
  binary.click();
  assert.equal(shell.playerSettings().display.preferBinaryView, false);
  overlay.querySelector('[data-settings-tab="display"]').click();
  overlay.querySelector('[data-preset-option="ultra"]').click();
  assert.equal(shell.playerSettings().quality.preset, 'ultra');
  const beams = get('dm-opt-volumetricBeams');
  assert.equal(beams.checked,true);
  beams.click();
  assert.equal(shell.playerSettings().quality.volumetric,false);
  assert.equal(shell.playerSettings().quality.gi2d,true);
  const aa = get('dm-opt-aa');
  aa.value = 'xbr-lite';
  aa.dispatchEvent(new window.Event('change'));
  assert.equal(shell.playerSettings().quality.antiAliasing, 'xbr-lite');
  assert.ok(overlay.contains(get('renderer-pref')));

  // Rows of the page are moved into the drawer, not rebuilt with it.
  const search = get('dm-settings-search');
  const type = value => {
    search.value = value;
    search.dispatchEvent(new window.Event('input'));
  };
  const listed = id => !get(id).closest('.dm-settings-miss, [hidden]');
  type('webgpu');
  assert.ok(listed('renderer-pref'));
  assert.equal(listed('dm-opt-aa'), false);
  assert.equal(listed('quality-giQuality'), false);
  assert.equal(get('apply-renderer').classList.contains('dm-settings-miss'), false);
  assert.equal(get('renderer-note').classList.contains('dm-settings-miss'), false);
  // When a URL renderer override makes #renderer-note/#apply-renderer visible mid-search, they stay listed.
  window.history.replaceState(null, '', '/?renderer=canvas');
  get('pixel-movement').click();
  assert.equal(get('apply-renderer').hidden, false);
  assert.equal(get('apply-renderer').classList.contains('dm-settings-miss'), false);
  assert.ok(listed('apply-renderer'));
  assert.ok(listed('renderer-note'));
  // Changing #renderer-pref mid-search keeps companion controls free of .dm-settings-miss.
  const renderer = get('renderer-pref');
  renderer.value = 'webgl';
  renderer.dispatchEvent(new window.Event('change'));
  assert.equal(shell.playerSettings().display.renderer, 'webgl');
  assert.equal(get('apply-renderer').classList.contains('dm-settings-miss'), false);
  assert.equal(get('renderer-note').classList.contains('dm-settings-miss'), false);
  type('');
  assert.ok(listed('quality-giQuality'));
  assert.ok(listed('dm-opt-aa'));
  get('dm-settings-close').click();
  assert.equal(overlay.classList.contains('open'), false);

  // Native SettingsOverlay telemetry card syncs aria-hidden when revealed/hidden by search under developerMode.
  const nativeMount = window.document.createElement('div');
  window.document.body.append(nativeMount);
  const nativeOverlay = new SettingsOverlay({
    doc: window.document,
    mount: nativeMount,
    isNative: true,
    locale: 'en',
    callbacks: { onUpdateSettings: () => {}, onSetTelemetryStream: () => {} },
  });
  t.after(() => { nativeOverlay.dispose(); nativeMount.remove(); });
  nativeOverlay.applySettingsState({ developerMode: true });
  nativeOverlay.open('general');
  const nativeSearch = nativeMount.querySelector('#dm-settings-search');
  nativeSearch.value = 'evictions';
  nativeSearch.dispatchEvent(new window.Event('input'));
  const telemetryCard = nativeMount.querySelector('[data-section="telemetry"]');
  assert.equal(telemetryCard.hidden, false);
  assert.equal(telemetryCard.getAttribute('aria-hidden'), 'false');
  nativeSearch.value = 'vsync';
  nativeSearch.dispatchEvent(new window.Event('input'));
  assert.equal(telemetryCard.hidden, true);
  assert.equal(telemetryCard.getAttribute('aria-hidden'), 'true');
});
