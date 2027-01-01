import assert from 'node:assert/strict';
import test from 'node:test';
import vm from 'node:vm';
import { JSDOM } from 'jsdom';
import { BRIDGE, prepareDocument } from '../dist/browse.js';

function createBridgeSandbox(overrides = {}) {
  const match = BRIDGE.match(/<script>([\s\S]*)<\/script>/i);
  assert.ok(match, 'BRIDGE must contain <script>');
  const { document: docOverrides, ...restOverrides } = overrides;
  const posted = [];
  const listeners = { window: {}, document: {} };
  const sandbox = {
    EventTarget: class extends EventTarget {},
    URL,
    URLSearchParams,
    location: { href: 'about:srcdoc', assign() {}, replace() {} },
    document: {
      readyState: 'loading',
      body: null,
      baseURI: 'http://127.0.0.1/cache/scope/',
      createElement() { return { remove() {} }; },
      head: {
        append(script) { new vm.Script(script.text).runInContext(context); },
      },
      addEventListener(type, fn) { (listeners.document[type] ??= []).push(fn); },
      dispatchEvent(event) { (listeners.document[event.type] ?? []).forEach((fn) => fn(event)); },
      ...docOverrides,
    },
    screen: {},
    console: { log() {}, warn() {}, error() {} },
    parent: { postMessage(data) { posted.push(data); } },
    XMLHttpRequest: function () {},
    addEventListener(type, fn) { (listeners.window[type] ??= []).push(fn); },
    removeEventListener() {},
    __dmrunDocument: 9,
    ...restOverrides,
  };
  sandbox.XMLHttpRequest.prototype = {
    open() {},
    send() {},
    get status() { return 200; },
    get statusText() { return 'OK'; },
  };
  sandbox.window = sandbox;
  const context = vm.createContext(sandbox);
  vm.runInContext(match[1], context);
  const emit = (group, type, payload = {}) => {
    for (const fn of [...(listeners[group][type] ?? [])]) fn(payload);
  };
  const deliverOutput = (func, text, generation = sandbox.__dmrunDocument, single) => {
    const dmrunOutput = single ? { func, text, single } : { func, text };
    emit('window', 'message', { source: sandbox.parent, data: { dmrunOutput, generation } });
  };
  return { sandbox, context, posted, listeners, emit, deliverOutput };
}

test('dmrunOutput calls arriving while loading are queued in arrival order and flushed at DOM-ready', () => {
  const { sandbox, emit, deliverOutput } = createBridgeSandbox();
  const seen = [];
  sandbox.panel = {
    init(arg) {
      assert.ok(sandbox.document.body, 'init must run only after body is parsed');
      seen.push(['init', arg]);
    },
    append(a, b) {
      seen.push(['append', a, b]);
    },
  };

  // Arrives before <body> exists and before DOMContentLoaded.
  deliverOutput('panel.init', 'first+call');
  deliverOutput('panel.append', 'one&two');
  // Stale generation and prototype-pollution paths must never be queued.
  deliverOutput('panel.append', 'stale', 8);
  deliverOutput('__proto__.init', 'bad');
  deliverOutput('panel.constructor.init', 'bad');
  assert.deepEqual(seen, [], 'calls must wait while document is still loading');

  // Complete parsing and fire DOMContentLoaded -> exact FIFO flush.
  sandbox.document.body = {};
  sandbox.document.readyState = 'interactive';
  emit('document', 'DOMContentLoaded');
  assert.deepEqual(seen, [
    ['init', 'first call'],
    ['append', 'one', 'two'],
  ]);
});

test('dmrunOutput calls targeting late-defined functions preserve arrival order across deferred scripts and load', async () => {
  const seen = [];
  let releaseScript;
  const scriptGate = new Promise((resolve) => { releaseScript = resolve; });
  const { sandbox, emit, deliverOutput } = createBridgeSandbox({
    fetch: async () => {
      await scriptGate;
      return {
        ok: true,
        text: async () => `
          window.lateApi = {
            setup: function (v) { window.seen.push(['setup', v]); },
            push: function (v) { window.seen.push(['push', v]); },
          };
        `,
      };
    },
  });
  sandbox.seen = seen;
  sandbox.earlyFn = (v) => seen.push(['early', v]);

  // Queue a deferred rewritten script and send outputs before it finishes.
  sandbox.__dmrunLoadScript('browserOutput.js', '', true);
  sandbox.document.body = {};
  sandbox.document.readyState = 'interactive';
  emit('document', 'DOMContentLoaded');

  // First call targets not-yet-defined lateApi.setup; second targets already-defined earlyFn.
  // Both must wait for the in-flight deferred script and run in exact arrival order.
  deliverOutput('lateApi.setup', 'alpha');
  deliverOutput('earlyFn', 'beta');
  deliverOutput('lateApi.push', 'gamma');
  assert.deepEqual(seen, []);

  releaseScript();
  await new Promise((resolve) => setImmediate(resolve));
  await new Promise((resolve) => setImmediate(resolve));
  assert.deepEqual(JSON.parse(JSON.stringify(seen)), [
    ['setup', 'alpha'],
    ['early', 'beta'],
    ['push', 'gamma'],
  ]);

  // A call arriving between DOMContentLoaded and window.load for an external
  // module/script handler defined right before load also preserves order.
  seen.length = 0;
  deliverOutput('moduleApi.boot', 'one');
  deliverOutput('earlyFn', 'two');
  assert.deepEqual(seen, [], 'subsequent call must queue behind pending late handler to keep order');

  sandbox.moduleApi = { boot: (v) => seen.push(['boot', v]) };
  sandbox.document.readyState = 'complete';
  emit('window', 'load');
  assert.deepEqual(seen, [
    ['boot', 'one'],
    ['early', 'two'],
  ]);
});

test('dmrunOutput queue enforces bounded cap on stuck loading pages and isolates handler errors', () => {
  const { sandbox, posted, emit, deliverOutput } = createBridgeSandbox();
  const seen = [];
  sandbox.capture = (v) => {
    if (v === '588') throw new Error('boom');
    seen.push(Number(v));
  };

  // Flood 600 calls while page is stuck loading (cap = 512 -> retains newest 512: 88..599).
  for (let i = 0; i < 600; i++) {
    deliverOutput('capture', String(i));
  }
  assert.equal(seen.length, 0);

  // Re-entrant call fired inside flush must run strictly after already-queued items.
  sandbox.capture = (v) => {
    const n = Number(v);
    if (n === 588) throw new Error('handler failure');
    if (n === 88) deliverOutput('capture', '9999');
    seen.push(n);
  };
  sandbox.document.body = {};
  sandbox.document.readyState = 'complete';
  emit('window', 'load');

  assert.equal(seen.length, 512, 'bounded cap 512 minus 1 throwing item plus 1 re-entrant item');
  assert.equal(seen[0], 88);
  assert.equal(seen[seen.length - 2], 599);
  assert.equal(seen[seen.length - 1], 9999);
  assert.ok(
    posted.some((m) => m.dmrunLog?.level === 'error' && m.dmrunLog.text.includes('handler failure')),
    'throwing queued callback must be reported without dropping remaining queued calls',
  );
});

test('BYOND.winset, BYOND.winget, and BYOND.command preserve Promise and wire ordering', async () => {
  const order = [];
  const wireCalls = [];
  const { sandbox, emit } = createBridgeSandbox({
    document: { readyState: 'complete', body: {} },
  });
  // Intercept postMessage so we can inspect wire ordering and test synchronous & out-of-order replies.
  sandbox.parent = {
    postMessage(msg) {
      if (typeof msg?.dmrunCall === 'string') {
        wireCalls.push(msg.dmrunCall);
      }
    },
  };

  const pWinset = sandbox.BYOND.winset('win', { isVisible: true, pos: '10,20' })
    .then(() => order.push('winset'));
  const pWinget1 = sandbox.BYOND.winget('win', 'pos')
    .then((val) => { order.push(['winget1', val]); return val; });
  const pCommand = sandbox.BYOND.command('say hi')
    .then(() => order.push('command'));
  const pWinget2 = sandbox.BYOND.winget('win', ['size', 'viewSize'])
    .then((val) => { order.push(['winget2', val]); return val; });

  assert.equal(wireCalls.length, 4);
  assert.equal(wireCalls[0], 'byond://winset?id=win&is-visible=true&pos=10%2C20');
  assert.ok(wireCalls[1].startsWith('byond://winget?id=win&property=pos&callback='));
  assert.equal(wireCalls[2], 'byond://winset?command=say%20hi');
  assert.ok(wireCalls[3].startsWith('byond://winget?id=win&property=size%2Cview-size&callback='));

  const cb1 = new URL(wireCalls[1]).searchParams.get('callback');
  const cb2 = new URL(wireCalls[3]).searchParams.get('callback');

  // Stale generation reply must be ignored; out-of-order replies still resolve their own Promise.
  emit('window', 'message', {
    source: sandbox.parent,
    data: { dmrunCallback: { name: cb1, value: 'stale' }, generation: 8 },
  });
  emit('window', 'message', {
    source: sandbox.parent,
    data: { dmrunCallback: { name: cb2, value: { size: '300x200' } }, generation: 9 },
  });
  emit('window', 'message', {
    source: sandbox.parent,
    data: { dmrunCallback: { name: cb1, value: { pos: '10,20' } }, generation: 9 },
  });

  const [, v1, , v2] = await Promise.all([pWinset, pWinget1, pCommand, pWinget2]);
  assert.deepEqual(v1, { pos: '10,20' });
  assert.deepEqual(v2, { size: '300x200' });
  // winset and command resolve strictly ahead of winget replies.
  assert.equal(order[0], 'winset');
  assert.equal(order[1], 'command');
});

test('session-scoped domainStorage fallback supports get/set/remove/clear without breaking hubStorage or localStorage', async () => {
  const html = prepareDocument('<html><head></head><body></body></html>', { id: 'chat' }, 55, 'scope-a', {});
  const hubCalls = [];
  const dom = new JSDOM(html, {
    url: 'http://127.0.0.1/',
    runScripts: 'dangerously',
    beforeParse(w) {
      w.parent = {
        postMessage(msg) {
          if (msg?.dmrunStorage) {
            hubCalls.push(msg.dmrunStorage);
            w.dispatchEvent(new w.MessageEvent('message', {
              source: w.parent,
              data: { dmrunStorageReply: { id: msg.dmrunStorage.id, value: 'from-hub' }, generation: 55 },
            }));
          }
        },
      };
    },
  });
  try {
    const w = dom.window;
    assert.ok(w.domainStorage, 'domainStorage fallback must be installed when missing');
    assert.equal(w.domainStorage.length, 0);
    assert.equal(await w.domainStorage.getItem('missing'), null);

    await w.domainStorage.setItem('theme', 'midnight');
    await w.domainStorage.setItem('count', 42);
    assert.equal(w.domainStorage.length, 2);
    assert.equal(await w.domainStorage.getItem('theme'), 'midnight');
    assert.equal(await w.domainStorage.getItem('count'), '42');
    assert.equal(await w.domainStorage.key(0), 'theme');
    assert.equal(await w.domainStorage.key(1), 'count');
    assert.equal(await w.domainStorage.key(2), null);

    await w.domainStorage.removeItem('theme');
    assert.equal(w.domainStorage.length, 1);
    assert.equal(await w.domainStorage.getItem('theme'), null);

    await w.domainStorage.clear();
    assert.equal(w.domainStorage.length, 0);
    assert.equal(await w.domainStorage.getItem('count'), null);

    // domainStorage must be completely isolated from hubStorage and localStorage.
    assert.equal(hubCalls.length, 0, 'domainStorage must not emit dmrunStorage messages');
    assert.equal(await w.hubStorage.getItem('k'), 'from-hub');
    assert.equal(hubCalls.length, 1);
    w.localStorage.setItem('native-key', 'native-val');
    assert.equal(w.localStorage.getItem('native-key'), 'native-val');
    assert.equal(await w.domainStorage.getItem('native-key'), null);
  } finally {
    dom.window.close();
  }

  // If the host already provides window.domainStorage, BRIDGE must not overwrite it.
  const customDomainStorage = {
    marker: 'host-provided',
    getItem: async () => 'custom',
    setItem: async () => {},
    removeItem: async () => {},
    clear: async () => {},
  };
  const { sandbox } = createBridgeSandbox({ domainStorage: customDomainStorage });
  assert.equal(sandbox.domainStorage, customDomainStorage);
  assert.equal(await sandbox.domainStorage.getItem('any'), 'custom');
});
