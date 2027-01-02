import assert from 'node:assert/strict';
import vm from 'node:vm';
import { JSDOM, ResourceLoader, VirtualConsole } from 'jsdom';
import {
  BRIDGE,
  createReplacementFrame,
  extractExternalIframe,
  extractExternalRedirect,
  isDockedBrowserReadyMessage,
  isDragZonePayload,
  isIframeDragMovePayload,
  isIframeDragStartPayload,
  isIframeHotkeyPayload,
  normalizeCacheImageUrl,
  prepareDocument,
  rewriteBrowseNavigation,
  startIframeMoveDrag,
  startParentWindowDrag,
  stripLeadingMacroComment,
} from '../dist/browse.js';
import { parseWinsetParams } from '../dist/skin.js';

assert.deepEqual(
  parseWinsetParams('parent=default&name=East%2bUP&command=KeyUp+%22East%22+%5b%5bmap.mouse-pos%5d%5d+%5b%5bmap.size%5d%5d'),
  { parent: 'default', name: 'East+UP', command: 'KeyUp "East" [[map.mouse-pos]] [[map.size]]' },
);
assert.deepEqual(
  parseWinsetParams('parent=default;name=East+UP;command="KeyUp East"'),
  { parent: 'default', name: 'East+UP', command: 'KeyUp East' },
);

const doc = prepareDocument(`
<html><head><title>Lobby</title></head><body>
<script>
  function focusMap() {
    location = 'byond://winset?id=mapwindow.map&focus=true';
    window.location.href = "byond://?src=0x1;action=loaded";
    window.location.assign('byond://winset?command=.send-lobby-text');
    location.replace("byond://winget?id=map&property=size&callback=Byond.__callbacks__[0]");
  }
</script>
<script>var note = "literal location = 'byond://ignored'";</script>
</body></html>`, undefined, 3, 'scope-1');

assert.ok(doc.includes("window.__dmrunLocation.href = 'byond://winset?id=mapwindow.map&focus=true'"));
assert.ok(doc.includes('window.__dmrunLocation.href = "byond://?src=0x1;action=loaded"'));
assert.ok(doc.includes("window.__dmrunLocation.assign('byond://winset?command=.send-lobby-text')"));
assert.ok(doc.includes('window.__dmrunLocation.replace("byond://winget?id=map&property=size&callback=Byond.__callbacks__[0]")'));
assert.ok(doc.includes(`var note = "literal location = 'byond://ignored'"`));

const ready = '?action=ehjax&type=datum&datum=chatOutput&proc=doneLoading';
assert.equal(isDockedBrowserReadyMessage({ dmrunTopic: ready }), true);
assert.equal(isDockedBrowserReadyMessage({ dmrunCall: 'byond://' + ready.replaceAll('&', ';') }), true);
assert.equal(isDockedBrowserReadyMessage({ dmrunCall: 'byond://?tgui=1&type=ready' }), true);
assert.equal(isDockedBrowserReadyMessage({ dmrunTopic: '?tgui=1;type=ready' }), true);
assert.equal(isDockedBrowserReadyMessage({ dmrunTopic: ready.replace('doneLoading', 'ping') }), false);
assert.equal(isDockedBrowserReadyMessage({ dmrunTopic: ready.replace('chatOutput', 'other') }), false);
assert.equal(isDockedBrowserReadyMessage({ dmrunCall: 'byond://winset?tgui=1&type=ready' }), false);

const scripts = prepareDocument(`
<head data-chat>
  <script src="jquery.min.js" data-note="a > b"></script>
  <script src='https://cdn.example/jquery.js'></script>
  <script src="keep.js" crossorigin="use-credentials"></script>
  <script src="errorHandler.js"></script>
  <script src="https://cdn.example/js/browserOutput.1234abcd.js"></script>
  <script type="application/json">{"example":"location = 1"}</script>
  <!-- <script src="not-a-script.js"></script> -->
</head>
`, undefined, 7, 'scope');
assert.ok(scripts.trimStart().startsWith('<head data-chat><base href="http://127.0.0.1/cache/scope/">'));
assert.ok(scripts.includes('<script crossorigin="anonymous" src="jquery.min.js" data-note="a > b">'));
assert.ok(scripts.includes("<script src='https://cdn.example/jquery.js'>"));
assert.ok(scripts.includes('<script src="keep.js" crossorigin="use-credentials">'));
assert.ok(scripts.includes('window.__dmrunLoadScript("http://127.0.0.1/cache/scope/errorHandler.js","")'));
assert.ok(scripts.includes('window.__dmrunLoadScript("https://cdn.example/js/browserOutput.1234abcd.js","")'));
assert.ok(scripts.includes('<script type="application/json">{"example":"location = 1"}</script>'));
assert.ok(scripts.includes('<!-- <script src="not-a-script.js"></script> -->'));

// A deferred dependency must run after ordinary scripts, even if its
// response is cached and it appears first in the document.
{
  const messages = [];
  const html = prepareDocument('<head><script defer src="browserOutput.js"></script>' +
    '<script src="errorHandler.js"></script></head><body><button>ok</button></body>', undefined, 16, 'scope');
  const dom = new JSDOM(html, {
    url: 'http://127.0.0.1/',
    runScripts: 'dangerously',
    beforeParse(w) {
      w.parent = { postMessage: data => messages.push(data) };
      w.fetch = async url => ({ ok: true, text: async () => url.endsWith('/errorHandler.js')
        ? 'window.sequence = (window.sequence || "") + "handler";'
        : 'window.sequence = (window.sequence || "") + document.querySelector("button").textContent;' });
    },
  });
  try {
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(dom.window.sequence, 'handlerok');
    assert.equal(messages.filter(m => m.dmrunDocumentLoaded === 16).length, 1);
  } finally {
    dom.window.close();
  }
}

// A native deferred script must run before a subsequent rewritten deferred
// script, even when the rewritten script resolves immediately.
{
  const messages = [];
  let releaseVendor;
  const vendorReady = new Promise(resolve => { releaseVendor = resolve; });
  class DelayedVendorLoader extends ResourceLoader {
    fetch(url) {
      if (url === 'http://127.0.0.1/cache/scope/vendor.js') {
        return vendorReady.then(() => Buffer.from('window.sequence = (window.sequence || "") + "vendor:";'));
      }
      return null;
    }
  }
  const html = prepareDocument('<head><script defer src="vendor.js"></script>' +
    '<script defer src="browserOutput.js"></script></head><body><button>ok</button></body>', undefined, 160, 'scope');
  assert.ok(!html.includes('<script>window.__dmrunFlushDeferred()</script>'));
  const dom = new JSDOM(html, {
    url: 'http://127.0.0.1/',
    runScripts: 'dangerously',
    resources: new DelayedVendorLoader(),
    beforeParse(w) {
      w.parent = { postMessage: data => messages.push(data) };
      w.fetch = async url => {
        assert.equal(url, 'http://127.0.0.1/cache/scope/browserOutput.js');
        return {
          ok: true,
          text: async () => 'window.sequence = (window.sequence || "") + document.querySelector("button").textContent;',
        };
      };
    },
  });
  try {
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(dom.window.sequence, undefined);
    releaseVendor();
    await new Promise(resolve => setImmediate(resolve));
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(dom.window.sequence, 'vendor:ok');
    assert.equal(messages.filter(m => m.dmrunDocumentLoaded === 160).length, 1);
  } finally {
    dom.window.close();
  }
}

// Hashed title scripts read the DOM and signal readiness via BYOND navigation.
// Keep the document load event blocked to model a slow background movie (which
// delays window.load without blocking DOMContentLoaded).
{
  const title = '<script defer src="asset.1234abcd.js"></script>';
  const messages = [];
  const html = prepareDocument('<html><head>' + title + '</head><body><button disabled>13%</button></body></html>',
    { id: 'mapwindow.title_browser' }, 17, 'scope', {});
  const dom = new JSDOM(html, {
    url: 'http://127.0.0.1/',
    runScripts: 'dangerously',
    beforeParse(w) {
      w.parent = { postMessage: data => messages.push(data) };
      w.addEventListener('load', e => e.stopImmediatePropagation(), { once: true });
      w.fetch = async url => {
        assert.equal(url, 'http://127.0.0.1/cache/scope/asset.1234abcd.js');
        return { ok: true, text: async () => `
          const button = document.querySelector('button');
          function updateLoadedCount(n) { button.textContent = n + '%'; }
          function finishLoading() { button.disabled = false; }
          window.location = 'byond://?src=0x1;titleReady=true';
        ` };
      };
    },
  });
  try {
    const w = dom.window;
    await new Promise(resolve => setImmediate(resolve));
    assert.ok(messages.some(m => m.dmrunCall === 'byond://?src=0x1;titleReady=true'));
    const ready = () => messages.filter(m => m.dmrunDocumentLoaded === 17).length;
    assert.equal(ready(), 1);
    for (const [func, text] of [['updateLoadedCount', '100'], ['finishLoading', '']]) {
      w.dispatchEvent(new w.MessageEvent('message', {
        source: w.parent, data: { dmrunOutput: { func, text }, generation: 17 },
      }));
    }
    assert.equal(w.document.querySelector('button').textContent, '100%');
    assert.equal(w.document.querySelector('button').disabled, false);
    w.dispatchEvent(new w.Event('load'));
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(ready(), 1);
  } finally {
    dom.window.close();
  }
  assert.ok(prepareDocument(title, { id: 'nova_title_browser' }, 17, 'scope', {})
    .includes('window.__dmrunLoadScript("http://127.0.0.1/cache/scope/asset.1234abcd.js","",true)'));
  for (const [id, script] of [
    ['chat', title], ['title_browser', title.replace('defer', 'async defer')],
    ['title_browser', title.replace('defer', 'nomodule defer')],
    ['title_browser', title.replace('defer', 'defer type="module"')],
    ['title_browser', title.replace('defer', 'defer integrity="sha256-abc"')],
    ['title_browser', title.replace('asset.', 'https://cdn.example/asset.')],
  ]) {
    assert.ok(!prepareDocument(script, { id }, 17, 'scope', {}).includes('window.__dmrunLoadScript("'));
  }
}

// Calling titleReady=true from an inline script while deferred scripts are
// still queued (or appended while waiting) must wait for all deferred scripts
// to execute before posting dmrunDocumentLoaded.
{
  const messages = [];
  let releaseFirst, releaseSecond, releaseThird;
  const firstGate = new Promise(resolve => { releaseFirst = resolve; });
  const secondGate = new Promise(resolve => { releaseSecond = resolve; });
  const thirdGate = new Promise(resolve => { releaseThird = resolve; });
  const html = prepareDocument(
    '<html><head>' +
      '<script defer src="asset.1111aaaa.js"></script>' +
      '<script>window.cef_to_byond("byond://?src=0x1;titleReady=true");</script>' +
      '<script defer src="asset.2222bbbb.js"></script>' +
    '</head><body><button>ready</button></body></html>',
    { id: 'mapwindow.title_browser' }, 171, 'scope', {},
  );
  const dom = new JSDOM(html, {
    url: 'http://127.0.0.1/',
    runScripts: 'dangerously',
    beforeParse(w) {
      w.parent = { postMessage: data => messages.push(data) };
      w.order = [];
      w.addEventListener('load', e => e.stopImmediatePropagation(), { once: true });
      w.fetch = async url => {
        if (url.endsWith('/asset.1111aaaa.js')) {
          await firstGate;
          return { ok: true, text: async () => 'window.order.push("first");' };
        }
        if (url.endsWith('/asset.2222bbbb.js')) {
          await secondGate;
          return {
            ok: true,
            text: async () => 'window.order.push("second"); window.__dmrunLoadScript("asset.3333cccc.js", "", true);',
          };
        }
        if (url.endsWith('/asset.3333cccc.js')) {
          await thirdGate;
          return { ok: true, text: async () => 'window.order.push("third:" + document.querySelector("button").textContent);' };
        }
        throw new Error('unexpected fetch: ' + url);
      };
    },
  });
  try {
    const ready = () => messages.filter(m => m.dmrunDocumentLoaded === 171).length;
    await new Promise(resolve => setImmediate(resolve));
    assert.ok(messages.some(m => m.dmrunCall === 'byond://?src=0x1;titleReady=true'));
    assert.deepEqual(dom.window.order, []);
    assert.equal(ready(), 0);
    releaseFirst();
    await new Promise(resolve => setImmediate(resolve));
    assert.deepEqual(dom.window.order, ['first']);
    assert.equal(ready(), 0);
    releaseSecond();
    await new Promise(resolve => setImmediate(resolve));
    assert.deepEqual(dom.window.order, ['first', 'second']);
    assert.equal(ready(), 0);
    releaseThird();
    await new Promise(resolve => setImmediate(resolve));
    assert.deepEqual(dom.window.order, ['first', 'second', 'third:ready']);
    assert.equal(ready(), 1);
  } finally {
    dom.window.close();
  }
}

// If the bridge shim executes when document.readyState is already past
// "loading", deferred scripts must still flush without waiting for another
// DOMContentLoaded event.
{
  const bridgeMatch = BRIDGE.match(/<script>([\s\S]*)<\/script>/i);
  assert.ok(bridgeMatch);
  const ran = [];
  const completeSandbox = {
    EventTarget: class extends EventTarget {},
    URL,
    URLSearchParams,
    location: { href: 'about:srcdoc', assign() {}, replace() {} },
    document: {
      readyState: 'complete',
      baseURI: 'http://127.0.0.1/cache/',
      createElement() { return { remove() {} }; },
      head: { append(script) { vm.runInContext(script.text, completeContext); } },
      addEventListener() {},
      dispatchEvent() {},
    },
    screen: {},
    console: { log() {}, warn() {}, error() {} },
    parent: { postMessage() {} },
    XMLHttpRequest: function () {},
    addEventListener() {},
    removeEventListener() {},
    fetch: async url => ({ ok: true, text: async () => `ran.push(${JSON.stringify(url)});` }),
    ran,
  };
  completeSandbox.XMLHttpRequest.prototype = {
    open() {}, send() {}, get status() { return 200; }, get statusText() { return 'OK'; },
  };
  completeSandbox.window = completeSandbox;
  const completeContext = vm.createContext(completeSandbox);
  vm.runInContext(bridgeMatch[1], completeContext);
  completeSandbox.__dmrunLoadScript('first.js', '', true);
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(ran, ['http://127.0.0.1/cache/first.js']);
  completeSandbox.__dmrunLoadScript('second.js', '', true);
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(ran, ['http://127.0.0.1/cache/first.js', 'http://127.0.0.1/cache/second.js']);
}

// Neither a different window nor an unrelated title-screen command should
// bypass the normal load barrier.
for (const [id, command] of [['chat', 'titleReady=true'], ['title_browser', 'titleReady=false']]) {
  const messages = [];
  const html = prepareDocument('<head></head>', { id }, 18, 'scope', {});
  const dom = new JSDOM(html, {
    url: 'http://127.0.0.1/',
    runScripts: 'dangerously',
    beforeParse(w) {
      w.parent = { postMessage: data => messages.push(data) };
      w.addEventListener('load', e => e.stopImmediatePropagation(), { once: true });
    },
  });
  try {
    const ready = () => messages.filter(m => m.dmrunDocumentLoaded === 18).length;
    await new Promise(resolve => setImmediate(resolve));
    dom.window.cef_to_byond('byond://?src=0x1;' + command);
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(ready(), 0);
    dom.window.dispatchEvent(new dom.window.Event('load'));
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(ready(), 1);
  } finally {
    dom.window.close();
  }
}

// Verify BRIDGE runtime hooks in a sandboxed VM context (window.open, navigation, form submit, runByond).
const match = BRIDGE.match(/<script>([\s\S]*)<\/script>/i);
assert.ok(match, 'BRIDGE must contain <script>');
const posted = [];
const listeners = { window: {}, document: {}, navigation: {} };
const windowEvents = new EventTarget();
const timers = [];
const nativeNavigations = [];
const scriptSources = new Map();
const scriptLoads = [];
const sandbox = {
  EventTarget: class extends EventTarget {},
  URL,
  URLSearchParams,
  location: {
    get href() { return 'about:srcdoc'; },
    set href(url) { nativeNavigations.push(['href', url]); },
    assign(url) { nativeNavigations.push(['assign', url]); },
    replace(url) { nativeNavigations.push(['replace', url]); },
  },
  document: {
    baseURI: 'http://127.0.0.1/cache/',
    get cookie() { throw new DOMException('opaque origin', 'SecurityError'); },
    set cookie(_) { throw new DOMException('opaque origin', 'SecurityError'); },
    createElement() { return { remove() {} }; },
    head: {
      append(script) { new vm.Script(script.text).runInContext(context); },
    },
    addEventListener(type, fn) { (listeners.document[type] ??= []).push(fn); },
    dispatchEvent(event) { (listeners.document[event.type] ?? []).forEach(fn => fn(event)); },
  },
  screen: {},
  console: { log() {}, warn() {}, error() {} },
  parent: { postMessage(data) { posted.push(data); } },
  XMLHttpRequest: function () {},
  MouseEvent: class extends Event {
    constructor(type, { bubbles, ...coords }) { super(type, { bubbles }); Object.assign(this, coords); }
  },
  SubmitEvent: class extends Event {
    constructor(type, options) {
      super(type, options);
      this.submitter = options.submitter ?? null;
    }
  },
  HTMLFormElement: class extends EventTarget {
    entries = [['one', 'two']];
    elements = [];
    getAttribute(name) { return name === 'action' ? ready : null; }
    reportValidity() { return true; }
    submit() { throw new Error('Native BYOND form submission'); }
    requestSubmit() { throw new Error('Native BYOND form submission'); }
  },
  async fetch(url, options) {
    assert.equal(options.credentials, 'omit');
    scriptLoads.push(url);
    return { ok: true, text: () => scriptSources.get(url) };
  },
  HTMLImageElement: class {
    constructor(src) {
      Object.assign(this, { src, isConnected: true, naturalWidth: 0, srcset: '' });
    }
  },
  setTimeout(fn) { timers.push(fn); },
  navigation: { addEventListener(type, fn) { (listeners.navigation[type] ??= []).push(fn); } },
  addEventListener(type, fn, options) {
    (listeners.window[type] ??= []).push(fn);
    windowEvents.addEventListener(type, fn, options);
  },
  removeEventListener(type, fn, options) { windowEvents.removeEventListener(type, fn, options); },
  open() { return { orig: true }; },
  FormData: class { constructor(form) { this.entries = form.entries; } forEach(cb) { for (const [k, v] of this.entries) cb(v, k); } },
};
const xhrPrototype = () => ({
  open(method, url) { this.request = {method, url}; },
  send() {},
  get status() { return this.rawStatus ?? 0; },
  get statusText() { return this.rawStatusText ?? ''; },
});
sandbox.XMLHttpRequest.prototype = xhrPrototype();
sandbox.window = sandbox;
sandbox.__dmrunDocument = 7;
sandbox.__dmrunTgui = true;
const context = vm.createContext(sandbox);
vm.runInContext(match[1], context);
const run = (source) => vm.runInContext(rewriteBrowseNavigation(source), context);

// Frame focus identifies its document, and TGUI chrome retains its own mouse stream.
const focusSignals = () => posted.filter(message => message.dmrunFocus);
windowEvents.dispatchEvent(new Event('focus'));
assert.equal(focusSignals().at(-1)?.generation, 7);
const eventFor = (type, fields) => sandbox.document.dispatchEvent({ type, ...fields });
let captured = null, mouseup = null;
const handle = {
  closest: () => true,
  setPointerCapture: id => { captured = id; },
  hasPointerCapture: id => id === captured,
  releasePointerCapture: () => { captured = null; },
};
sandbox.document.addEventListener('mouseup', event => { mouseup = event; });
eventFor('pointerdown', { target: handle, button: 0, pointerType: 'mouse', pointerId: 21, screenX: 10 });
assert.equal(captured, 21);
assert.equal(focusSignals().length, 2);
eventFor('pointermove', { pointerId: 21, screenX: 50 });
eventFor('pointercancel', { pointerId: 3 });
assert.equal(captured, 21);
eventFor('pointercancel', { pointerId: 21 });
assert.equal(captured, null);
assert.equal(mouseup?.screenX, 50);
mouseup = null;
eventFor('pointerdown', { target: handle, button: 0, pointerType: 'mouse', pointerId: 22 });
eventFor('pointerup', { pointerId: 22 });
assert.equal(captured, null);
assert.equal(mouseup, null, 'a physical mouseup should be the only normal drag end');
posted.length = 0;

const unloadEvents = [];
const initialPageHide = [...(listeners.window.pagehide ?? [])];
sandbox.onLegacyUnload = event => unloadEvents.push(event.type);
run("window.addEventListener('unload', onLegacyUnload)");
assert.equal(listeners.window.unload, undefined);
assert.deepEqual(listeners.window.pagehide, [...initialPageHide, sandbox.onLegacyUnload]);
windowEvents.dispatchEvent(new Event('pagehide'));
run("window.removeEventListener('unload', onLegacyUnload)");
windowEvents.dispatchEvent(new Event('pagehide'));
assert.deepEqual(unloadEvents, ['pagehide']);

const target = new sandbox.EventTarget();
target.addEventListener('unload', sandbox.onLegacyUnload, { once: true });
target.dispatchEvent(new Event('unload'));
target.dispatchEvent(new Event('pagehide'));
target.dispatchEvent(new Event('pagehide'));
assert.deepEqual(unloadEvents, ['pagehide', 'pagehide']);

assert.equal(sandbox.document.cookie, '');
sandbox.document.cookie = 'theme=dark; Path=/; Expires=Fri, 31 Dec 2099 23:59:59 GMT';
sandbox.document.cookie = '__proto__=safe=value';
assert.equal(sandbox.document.cookie, 'theme=dark; __proto__=safe=value');
sandbox.document.cookie = 'theme=light; Max-Age=0; Expires=Fri, 31 Dec 2099 23:59:59 GMT';
sandbox.document.cookie = 'old=gone; expires=Sat, 01 Jan 2000 00:00:00 GMT';
assert.equal(sandbox.document.cookie, '__proto__=safe=value');
sandbox.document.cookie = '__proto__=gone; Max-Age=-1';
assert.equal(sandbox.document.cookie, '');
const writeBlocked = {
  ...sandbox,
  EventTarget: class extends EventTarget {},
  addEventListener() {},
  navigation: undefined,
  XMLHttpRequest: function () {},
  HTMLFormElement: undefined,
  console: { ...sandbox.console },
  document: {
    ...sandbox.document,
    addEventListener() {},
    get cookie() { return 'native=value'; },
    set cookie(_) { throw new DOMException('opaque write', 'SecurityError'); },
  },
};
writeBlocked.window = writeBlocked;
writeBlocked.XMLHttpRequest.prototype = xhrPrototype();
vm.runInNewContext(match[1], writeBlocked);
assert.equal(writeBlocked.document.cookie, 'native=value');
writeBlocked.document.cookie = 'session=local';
assert.equal(writeBlocked.document.cookie, 'session=local');
assert.equal(sandbox.document.cookie, '');

const localImage = new sandbox.HTMLImageElement('http://127.0.0.1/cache/card.gif');
const externalImage = new sandbox.HTMLImageElement('https://example.com/cache/card.gif');
const imageError = (target) => listeners.document.error.forEach(fn => fn({ target }));
imageError(externalImage);
assert.equal(timers.length, 0, 'external images must not be retried');
for (let attempt = 1; attempt <= 6; attempt++) {
  imageError(localImage);
  timers.shift()();
  assert.equal(new URL(localImage.src).searchParams.get('__dmrun_retry'), String(attempt));
}
imageError(localImage);
assert.equal(timers.length, 0, 'stop retrying after the limit');
const changedImage = new sandbox.HTMLImageElement('http://127.0.0.1/cache/first.png');
imageError(changedImage);
changedImage.src = 'http://127.0.0.1/cache/second.png';
timers.shift()();
assert.equal(changedImage.src, 'http://127.0.0.1/cache/second.png');

// Mobile TGUI DmIcon retry-storm fix: tgui-core/Image.js appends malformed `?attempt=N` onto
// URLs that already have a query string (`?state=foo&frame=1?attempt=1`). Verify canonical
// normalization strips `attempt` & `__dmrun_retry`, rewrites cleanly, and caps at 6 attempts.
assert.equal(
  normalizeCacheImageUrl('http://127.0.0.1/cache/icon.png?state=foo&frame=1?attempt=2'),
  'http://127.0.0.1/cache/icon.png?state=foo&frame=1',
);
assert.equal(
  normalizeCacheImageUrl('http://127.0.0.1/cache/icon.png?state=foo&frame=1&__dmrun_retry=3?attempt=4'),
  'http://127.0.0.1/cache/icon.png?state=foo&frame=1',
);
assert.equal(
  normalizeCacheImageUrl('http://127.0.0.1/cache/card.gif?attempt=1'),
  'http://127.0.0.1/cache/card.gif',
);
const dmIconImg = new sandbox.HTMLImageElement('http://127.0.0.1/cache/icons/dm.png?state=bar&frame=1');
for (let attempt = 1; attempt <= 6; attempt++) {
  imageError(dmIconImg);
  // Simulate tgui-core/Image.js mutating src in bubble phase before browse.ts's timer fires.
  dmIconImg.src += `?attempt=${attempt}`;
  timers.shift()();
  assert.equal(dmIconImg.src, `http://127.0.0.1/cache/icons/dm.png?state=bar&frame=1&__dmrun_retry=${attempt}`);
}
imageError(dmIconImg);
assert.equal(timers.length, 0, 'Image.js ?attempt=N mutations must never reset browse.ts retry counter');
assert.ok(BRIDGE.includes('.ImageButton__image img{display:block;}'), 'TGUI frames prevent collapsed inline img boxes');

const takePosted = () => JSON.parse(JSON.stringify(posted.pop()));

// WebView2's skin API shares the existing URL bridge. A reply from a
// replaced document must stay separate from this document's pending reads.
sandbox.BYOND.winset('tooltip', { isVisible: false, pos: '101,102' });
assert.deepEqual(takePosted(), { dmrunCall: 'byond://winset?id=tooltip&is-visible=false&pos=101%2C102', generation: 7 });
sandbox.BYOND.command('say hello');
assert.deepEqual(takePosted(), { dmrunCall: 'byond://winset?command=say%20hello', generation: 7 });
const mapSizes = sandbox.BYOND.winget('map', ['size', 'viewSize']);
const winget = new URL(takePosted().dmrunCall);
assert.equal(winget.searchParams.get('property'), 'size,view-size');
const name = winget.searchParams.get('callback');
function replyWinget(generation, value) {
  for (const fn of listeners.window.message) fn({ source: sandbox.parent, data: {
    dmrunCallback: { name, value }, generation,
  } });
}
replyWinget(6, null);
const size = { size: { x: 640, y: 480 }, 'view-size': { x: 512, y: 480 } };
replyWinget(7, size);
assert.deepEqual(await mapSizes, size);

assert.equal(sandbox.open('byond://winset?command=.reconnect'), null);
assert.deepEqual(takePosted(), { dmrunCall: 'byond://winset?command=.reconnect', generation: 7 });

let navPrevented = false;
for (const fn of listeners.navigation.navigate ?? []) {
  fn({ cancelable: true, destination: { url: 'byond://?src=0x2;ping=1' }, preventDefault() { navPrevented = true; } });
}
assert.equal(navPrevented, true);
assert.deepEqual(takePosted(), { dmrunCall: 'byond://?src=0x2;ping=1', generation: 7 });

let formPrevented = false;
for (const fn of listeners.window.submit ?? []) {
  fn({
    target: {
      getAttribute(name) { return name === 'action' ? 'byond://?src=0x3' : null; },
      entries: [['msg', 'hi there']],
    },
    preventDefault() { formPrevented = true; },
  });
}
assert.equal(formPrevented, true);
assert.deepEqual(takePosted(), { dmrunCall: 'byond://?src=0x3&msg=hi+there', generation: 7 });

// SS13 GET forms like Ban Panel put ?src=[ref] in action AND include hidden src / admin_token inputs.
// Strip colliding action query keys so src/admin_token are sent once (not duplicated into a DM list),
// while preserving non-overlapping action params and repeated checkbox fields inside FormData.
for (const [action, entries, expected] of [
  [
    '?src=[0x00017a62]',
    [['admin_token', 'tok123'], ['src', '[0x00017a62]'], ['ban_submit', '1']],
    { dmrunTopic: '?admin_token=tok123&src=%5B0x00017a62%5D&ban_submit=1', generation: 7 },
  ],
  [
    'byond://?src=[0x00017a62];mode=edit&admin_token=old',
    [['admin_token', 'new'], ['src', '[0x00017a62]'], ['role', 'sec'], ['role', 'med']],
    { dmrunCall: 'byond://?mode=edit&admin_token=new&src=%5B0x00017a62%5D&role=sec&role=med', generation: 7 },
  ],
  [
    '?src=[0x00017a62]',
    [],
    { dmrunTopic: '?src=[0x00017a62]', generation: 7 },
  ],
]) {
  let dedupPrevented = false;
  for (const fn of listeners.window.submit ?? []) {
    fn({
      target: {
        getAttribute(name) { return name === 'action' ? action : (name === 'method' ? 'get' : null); },
        entries,
      },
      preventDefault() { dedupPrevented = true; },
    });
  }
  assert.equal(dedupPrevented, true);
  assert.deepEqual(takePosted(), expected);
}

let origRunByondCalled = 0;
sandbox.runByond = () => { origRunByondCalled++; };
for (const fn of listeners.document.DOMContentLoaded ?? []) fn();
sandbox.runByond('byond://winset?mainwindow.input.focus=true');
assert.equal(origRunByondCalled, 0);
assert.deepEqual(takePosted(), { dmrunCall: 'byond://winset?mainwindow.input.focus=true', generation: 7 });
sandbox.runByond('http://example.com');
assert.equal(origRunByondCalled, 1);

const preload = new sandbox.XMLHttpRequest();
preload.open('GET', '?asset_cache_preload_data=%7B%7D', true);
preload.send(null);
assert.deepEqual(takePosted(), { dmrunTopic: '?asset_cache_preload_data=%7B%7D', generation: 7 });

// Early optional cache reads must still look missing to game code. Once the
// file is published the same URL returns the real contents and status.
sandbox.document.baseURI = 'http://127.0.0.1/cache/session/';
const manifest = new sandbox.XMLHttpRequest();
manifest.open('GET', 'manifest.json?version=current%20build', true);
assert.equal(manifest.request.url, sandbox.document.baseURI + 'manifest.json?version=current%20build&__dmrun_cache_xhr=1');
Object.assign(manifest, {rawStatus: 204, rawStatusText: 'No Content'});
assert.equal(manifest.status, 404);
assert.equal(manifest.statusText, 'Not Found');
Object.assign(manifest, {rawStatus: 200, rawStatusText: 'OK'});
assert.equal(manifest.status, 200);
assert.equal(manifest.statusText, 'OK');
for (const url of ['https://example.com/cache/session/manifest.json', '../peer/manifest.json', '/status']) {
  manifest.open('GET', url, true);
  Object.assign(manifest, {rawStatus: 204, rawStatusText: 'No Content'});
  assert.equal(manifest.request.url, url);
  assert.equal(manifest.status, 204);
}
sandbox.document.baseURI = 'http://127.0.0.1/cache/';

sandbox.readyUrl = ready;
assert.equal(run('var assignmentResult = (window.location = readyUrl); assignmentResult'), ready);
assert.deepEqual(takePosted(), { dmrunTopic: ready, generation: 7 });
run('if (true) window.location.href = readyUrl + "&window=browseroutput";');
assert.deepEqual(takePosted(), { dmrunTopic: ready + '&window=browseroutput', generation: 7 });
run("location.assign(`byond://?${'action=test'}`);");
assert.deepEqual(takePosted(), { dmrunCall: 'byond://?action=test', generation: 7 });
run("window.location.replace('BYOND://?src=0x8');");
assert.deepEqual(takePosted(), { dmrunCall: 'byond://?src=0x8', generation: 7 });
run("if (location.href === 'about:srcdoc') location = '/native'; location.assign('/other'); location.replace('/last');");
assert.deepEqual(nativeNavigations, [['href', '/native'], ['assign', '/other'], ['replace', '/last']]);
assert.equal(rewriteBrowseNavigation('let location = 1; obj.location = 2; location === 1;'), 'let location = 1; obj.location = 2; location === 1;');
const literals = 'var regex = /window.location = foo/; // location = ignored';
assert.equal(rewriteBrowseNavigation(literals), literals);

const emit = (group, event, payload) => listeners[group][event].forEach(fn => fn(payload));
let clickPrevented = false;
emit('document', 'click', {
  target: { closest: () => ({ getAttribute: () => ready }) },
  preventDefault() { clickPrevented = true; },
});
assert.equal(clickPrevented, true);
assert.deepEqual(takePosted(), { dmrunTopic: ready, generation: 7 });
new sandbox.HTMLFormElement().submit();
assert.deepEqual(takePosted(), { dmrunTopic: ready + '&one=two', generation: 7 });
const form = new sandbox.HTMLFormElement();
const submitter = {
  form, type: 'submit', matches: () => false,
  getAttribute: name => name === 'formaction' ? 'byond://?src=0x2' : null,
};
let cancelled = false;
emit('window', 'click', {
  target: { closest: () => submitter },
  preventDefault() { cancelled = true; },
});
assert.equal(cancelled, true);
assert.deepEqual(takePosted(), { dmrunCall: 'byond://?src=0x2&one=two', generation: 7 });
form.addEventListener('submit', event => event.preventDefault(), { once: true });
form.requestSubmit(submitter);
assert.deepEqual(posted, []);
form.requestSubmit(submitter);
assert.deepEqual(takePosted(), { dmrunCall: 'byond://?src=0x2&one=two', generation: 7 });
const field = { tagName: 'INPUT', type: 'text', form };
form.elements.push(field);
cancelled = false;
emit('window', 'keydown', { key: 'Enter', target: field, preventDefault() { cancelled = true; } });
assert.equal(cancelled, true);
assert.deepEqual(takePosted(), { dmrunTopic: ready + '&one=two', generation: 7 });
emit('document', 'pointerdown', {});
assert.deepEqual(takePosted(), { dmrunFocus: true, generation: 7 });

navPrevented = false;
emit('navigation', 'navigate', {
  cancelable: true, destination: { url: 'http://127.0.0.1/cache/' + ready },
  preventDefault() { navPrevented = true; },
});
assert.equal(navPrevented, true);
assert.deepEqual(takePosted(), { dmrunTopic: ready, generation: 7 });

const deliver = (func, text, generation = 7, source = sandbox.parent) => {
  emit('window', 'message', { source, data: { dmrunOutput: { func, text }, generation } });
};
const outputs = [];
sandbox.outputs = outputs;
run(`
  class Tooltip {
    init(...args) { this.history = [args]; }
    update(...args) { this.history.push(args); }
    hide() { this.history.push(['hidden']); }
  }
  window.tooltip = new Tooltip();
  window.outputBatch = function (json) { outputs.push(JSON.parse(json)); };
`);
for (const callback of ['__proto__.init', 'constructor.init', 'tooltip.__proto__.init',
  'tooltip.constructor.prototype.init', 'tooltip.prototype.init', 'tooltip..init', 'missing.init']) {
  deliver(callback, 'blocked');
}
deliver('tooltip.init', 'wrong-document', 6);
deliver('tooltip.init', 'wrong-source', 7, {});
assert.equal(sandbox.tooltip.history, undefined);
deliver('tooltip.init', 'hello+world&%E4%B8%AD%E6%96%87');
deliver('tooltip.update', 'x%26y&bad%');
deliver('tooltip.hide', '');
assert.deepEqual(JSON.parse(JSON.stringify(sandbox.tooltip.history)), [['hello world', '中文'], ['x&y', 'bad%'], ['hidden']]);
deliver('outputBatch', encodeURIComponent(JSON.stringify([{ message: 'a & b', group: 'say' }])));
assert.deepEqual(JSON.parse(JSON.stringify(outputs)), [[{ message: 'a & b', group: 'say' }]]);

const paneMessages = [];
sandbox.update = message => paneMessages.push(message);
const chat = payload => JSON.stringify({ type: 'chat/message', payload });
const firstChat = '{"sequence":,"content":{"html":"hello & goodbye"}}';
const nextChat = chat('{"sequence":1,"content":{"html":"next"}}');
const unrelated = JSON.stringify({ type: 'other', payload: firstChat });
for (const packet of [chat(firstChat), nextChat, unrelated]) {
  deliver('update', encodeURIComponent(packet));
}
assert.deepEqual(paneMessages, [chat(firstChat.replace(':,', ':0,')), nextChat, unrelated]);
assert.deepEqual(takePosted(), { dmrunLog: { text: 'update other', level: 'log' } });

const errorScript = 'http://127.0.0.1/cache/errorHandler.js';
const chatScript = 'http://127.0.0.1/cache/browserOutput.js';
scriptSources.set(errorScript, `
  window.onerror = function (message) {
    window.location = '?action=debugFileOutput&message=' + encodeURIComponent(message);
  };
`);
scriptSources.set(chatScript, `
  function runByond(uri) { window.location = uri; }
  if (!window.onerror) throw new Error('errorHandler must load first');
  runByond(readyUrl);
`);
sandbox.__dmrunLoadScript('errorHandler.js');
sandbox.__dmrunLoadScript('browserOutput.js');
emit('window', 'load', {});
assert.deepEqual(posted, []);
await new Promise(resolve => setImmediate(resolve));
assert.deepEqual(scriptLoads, [errorScript, chatScript]);
assert.deepEqual(takePosted(), { dmrunDocumentLoaded: 7 });
assert.deepEqual(takePosted(), { dmrunTopic: ready, generation: 7 });
sandbox.onerror('bad value');
assert.deepEqual(takePosted(), { dmrunTopic: '?action=debugFileOutput&message=bad%20value', generation: 7 });

const stack = 'TypeError: bad value\n    at fn (' + chatScript + ':12:4)';
emit('window', 'error', {
  message: 'bad value', filename: chatScript, lineno: 12, colno: 4, error: { stack },
});
assert.deepEqual(takePosted(), {
  dmrunLog: {
    level: 'error', text: 'bad value @' + chatScript + ':12:4\n' + stack, message: 'bad value',
    filename: chatScript, lineno: 12, colno: 4, stack, scriptUrl: chatScript,
  },
  generation: 7,
});
emit('window', 'error', { target: { tagName: 'SCRIPT', src: chatScript } });
assert.equal(takePosted().dmrunLog.scriptUrl, chatScript);
emit('window', 'unhandledrejection', { reason: { message: 'bad value', stack, sourceURL: chatScript } });
assert.equal(takePosted().dmrunLog.message, 'unhandled rejection: bad value');

// Verify synthetic MouseEvent.screenX/Y + in-flight move gating eliminate
// Wayland/Brave screen coordinate farbling and layout-lag drag oscillation.
{
  const tguiListeners = { window: {}, document: {} };
  const tguiPosted = [];
  class ProtoMouseEvent extends Event {
    constructor(type, { bubbles = true, clientX = 0, clientY = 0, buttons = 1, isTrusted = true } = {}) {
      super(type, { bubbles });
      this.clientX = clientX;
      this.clientY = clientY;
      this.buttons = buttons;
      this.__dmrunUseCommittedScreen = true;
      if (isTrusted) Object.defineProperty(this, 'isTrusted', { value: true });
    }
    get screenX() { return 9999; }
    get screenY() { return -9999; }
  }
  const tguiDoc = {
    baseURI: 'http://127.0.0.1/cache/',
    hidden: false,
    head: { append() {} },
    createElement() { return { remove() {} }; },
    addEventListener(type, fn) { (tguiListeners.document[type] ??= []).push(fn); },
    dispatchEvent(event) {
      let stopped = false;
      event.stopImmediatePropagation = () => { stopped = true; };
      for (const fn of tguiListeners.document[event.type] ?? []) {
        if (stopped) break;
        fn(event);
      }
    },
  };
  const winTarget = new EventTarget();
  const tguiSandbox = {
    EventTarget: class extends EventTarget {},
    URL,
    URLSearchParams,
    location: { href: 'about:srcdoc', assign() {}, replace() {} },
    document: tguiDoc,
    screen: {},
    console: { log() {}, warn() {}, error() {} },
    parent: { postMessage(data) { tguiPosted.push(data); } },
    XMLHttpRequest: function () {},
    MouseEvent: ProtoMouseEvent,
    SubmitEvent: class extends Event {},
    HTMLFormElement: undefined,
    setTimeout,
    clearTimeout,
    navigation: undefined,
    addEventListener(type, fn, opts) { winTarget.addEventListener(type, fn, opts); },
    removeEventListener(type, fn, opts) { winTarget.removeEventListener(type, fn, opts); },
    dispatchWindowMessage(data) {
      const ev = new Event('message');
      ev.source = tguiSandbox.parent;
      ev.data = data;
      winTarget.dispatchEvent(ev);
    },
    __dmrunDocument: 9,
    __dmrunTgui: true,
    __dmrunBrowserIds: ['tgui-window-1'],
    __dmrunBox: { x: 100, y: 80, width: 400, height: 300, vw: 1280, vh: 720, top: 0 },
  };
  tguiSandbox.XMLHttpRequest.prototype = xhrPrototype();
  tguiSandbox.window = tguiSandbox;
  const tguiCtx = vm.createContext(tguiSandbox);
  vm.runInContext(match[1], tguiCtx);

  let moveEventsSeenByTgui = 0;
  tguiDoc.addEventListener('mousemove', () => { moveEventsSeenByTgui++; });

  const probeEv = new ProtoMouseEvent('mousemove', { clientX: 25, clientY: 14 });
  assert.equal(probeEv.screenX, 125);
  assert.equal(probeEv.screenY, 94);

  const titlebarHandle = {
    closest: (sel) => sel.includes('TitleBar__dragZone'),
    setPointerCapture() {},
    hasPointerCapture() { return false; },
    releasePointerCapture() {},
  };
  tguiDoc.dispatchEvent({ type: 'pointerdown', isTrusted: true, target: titlebarHandle, button: 0, pointerType: 'mouse', pointerId: 1, buttons: 1, clientX: 20, clientY: 10 });
  tguiSandbox.cef_to_byond('byond://winset?id=tgui-window-1;pos=140,110');
  // Uncommitted mousemove must be suppressed during in-flight move so stale clientX cannot bounce.
  tguiDoc.dispatchEvent(new ProtoMouseEvent('mousemove', { clientX: 60, clientY: 40, buttons: 1 }));
  assert.equal(moveEventsSeenByTgui, 0);

  const callMsg = tguiPosted.find(m => typeof m.geometrySequence === 'number');
  tguiSandbox.dispatchWindowMessage({
    dmrunBoxCommitted: { x: 140, y: 110, width: 400, height: 300, vw: 1280, vh: 720, top: 0 },
    generation: 9,
    geometrySequence: callMsg.geometrySequence,
    geometryRevision: 1,
  });
  const afterCommit = new ProtoMouseEvent('mousemove', { clientX: 20, clientY: 10, buttons: 1 });
  assert.equal(afterCommit.screenX, 160);
  assert.equal(afterCommit.screenY, 120);
  tguiDoc.dispatchEvent(afterCommit);
  assert.equal(moveEventsSeenByTgui, 1);

  tguiDoc.dispatchEvent({ type: 'pointerup', pointerId: 1 });
  await new Promise(r => setTimeout(r, 10));
}

{
  const attrs = new Map([
    ['allow', 'focus-without-user-activation *'],
    ['aria-label', 'statbrowser'],
    ['title', 'Status'],
    ['sandbox', 'allow-scripts allow-modals'],
  ]);
  const oldFrame = {
    className: 'custom-frame',
    style: { width: '320px', height: '240px' },
    tabIndex: 0,
    getAttribute(name) { return attrs.has(name) ? attrs.get(name) : null; },
  };
  let focusBound = 0;
  const createdAttrs = new Map();
  const fakeDoc = {
    createElement(tag) {
      assert.equal(tag, 'iframe');
      return {
        className: '',
        style: { width: '', height: '' },
        tabIndex: -1,
        setAttribute(k, v) { createdAttrs.set(k, v); },
        addEventListener(type, fn) { if (type === 'focus' && typeof fn === 'function') focusBound++; },
      };
    },
  };
  const next = createReplacementFrame(fakeDoc, oldFrame, () => {});
  assert.equal(createdAttrs.get('allow'), 'focus-without-user-activation *');
  assert.equal(createdAttrs.get('aria-label'), 'statbrowser');
  assert.equal(createdAttrs.get('title'), 'Status');
  assert.equal(createdAttrs.has('sandbox'), false);
  assert.equal(next.className, 'custom-frame');
  assert.equal(next.style.width, '320px');
  assert.equal(next.style.height, '240px');
  assert.equal(next.tabIndex, 0);
  assert.equal(focusBound, 1);
}

// Wiki manual iframe extraction (with leading DM macro comment + nested <style> inside <head>)
// and top-level redirect shim detection (`parent.location='...'` / `<meta http-equiv="refresh">`).
{
  const wikiManualHtml = ` // ZH EDIT CHANGE - I18N - ORIGINAL: #define WIKI_PAGE_IFRAME(title, wikiurl, link_identifier) {"
<html>
  <head>
    <meta http-equiv='Content-Type' content='text/html; charset=UTF-8'>
    <title>Chemistry Textbook</title>
    <style>body{margin:0}iframe{display:none}</style>
  </head>
  <body>
    <p>You start skimming through the manual...</p>
    <iframe src="https://wiki.example.org/index.php?title=Guide_to_chemistry&amp;useskin=vector" onload="document.body.classList.add('loaded')"></iframe>
  </body>
</html>`;
  assert.deepEqual(extractExternalIframe(wikiManualHtml, true), {
    url: 'https://wiki.example.org/index.php?title=Guide_to_chemistry&useskin=vector',
    title: 'Chemistry Textbook',
  });
  assert.equal(stripLeadingMacroComment(wikiManualHtml).startsWith('<html>'), true);
  assert.equal(prepareDocument(wikiManualHtml).includes('ZH EDIT CHANGE'), false);

  const spaceLawHtml = `<html><head><style>iframe{display:none}</style></head><body><script>function p(){}</script><p>You start skimming...</p><iframe src="http://wiki.splurt.space/?title=Space_Law&remove_links=1"></iframe></body></html>`;
  assert.deepEqual(extractExternalIframe(spaceLawHtml, true), {
    url: 'https://wiki.splurt.space/?title=Space_Law&remove_links=1',
  });

  const guideShim = `<html><head><meta charset='utf-8'></head><body onLoad="parent.location='https://wiki.example.org/wiki/%E5%A4%AA%E7%A9%BA%E6%B3%95'"></body></html>`;
  assert.deepEqual(extractExternalRedirect(guideShim), {
    url: 'https://wiki.example.org/wiki/%E5%A4%AA%E7%A9%BA%E6%B3%95',
  });

  const metaRefresh = `<html><head><title>Wiki</title><meta http-equiv="refresh" content="0;url=https://wiki.example.org/index.php?title=Surgery"></head><body></body></html>`;
  assert.deepEqual(extractExternalRedirect(metaRefresh), {
    url: 'https://wiki.example.org/index.php?title=Surgery',
    title: 'Wiki',
  });

  // Interactive pages with forms or rich content must NOT be misclassified as redirects.
  const formPage = `<html><body><form><input name="q"><script>window.location='https://example.com'</script></form></body></html>`;
  assert.equal(extractExternalRedirect(formPage), null);
}

// Verify TGUI KeyComboModal focus restoration, 0x0 focus-sink click protection,
// bubble-phase browser shortcut shield, and dmrunHotkey forwarding in real JSDOM.
{
  const makeFrame = (selfManaged, html, gen = 11) => {
    const postedMsgs = [];
    const vc = new VirtualConsole();
    const errs = [];
    vc.on('jsdomError', err => errs.push(err));
    const prepared = prepareDocument(html, { selfManaged, box: { getBoundingClientRect: () => ({ left: 0, top: 0, width: 320, height: 240 }) }, frame: { getBoundingClientRect: () => ({ width: 320, height: 240 }) } }, gen, 'scope-1', { x: 0, y: 0, width: 320, height: 240, vw: 1280, vh: 720, top: 0, requestedWidth: 320, requestedHeight: 240 }, ['tgui-window-1']);
    const dom = new JSDOM(prepared, {
      runScripts: 'dangerously',
      pretendToBeVisual: true,
      virtualConsole: vc,
      beforeParse(w) {
        w.postMessage = (data) => postedMsgs.push(data);
      },
    });
    return {
      dom,
      w: dom.window,
      doc: dom.window.document,
      postedMsgs,
      errs,
      deliver(data) {
        dom.window.dispatchEvent(new dom.window.MessageEvent('message', { data, source: dom.window }));
      },
    };
  };

  // 1) TGUI KeyComboModal focus capture, dmrunRestoreFocus, and 0x0 focus-sink click protection.
  const tguiFrame = makeFrame(true, `
    <html><body>
      <div id="modal">
        <div id="sink" tabindex="-1"></div>
        <div id="backdrop">Press a key...</div>
        <button id="disabled-btn" disabled>Awaiting input...</button>
        <button id="confirm-btn">Confirm</button>
        <input id="text-in" type="text" />
      </div>
    </body></html>
  `, 11);
  try {
    const { w, doc, postedMsgs, errs, deliver } = tguiFrame;
    const sink = doc.getElementById('sink');
    const backdrop = doc.getElementById('backdrop');
    const disabledBtn = doc.getElementById('disabled-btn');
    const confirmBtn = doc.getElementById('confirm-btn');
    const textIn = doc.getElementById('text-in');
    sink.getBoundingClientRect = () => ({ left: 0, top: 0, right: 0, bottom: 0, width: 0, height: 0 });

    // KeyComboModal useEffect calls focusRef.current.focus() while window was hidden.
    sink.focus();
    sink.blur();
    assert.equal(doc.activeElement, doc.body);

    // Parent reveals window and sends dmrunRestoreFocus -> refocuses sink.
    deliver({ dmrunRestoreFocus: true, generation: 11 });
    assert.equal(doc.activeElement, sink);

    // Clicking non-focusable modal background restores focus back to the 0x0 sink.
    sink.blur();
    assert.equal(doc.activeElement, doc.body);
    backdrop.dispatchEvent(new w.MouseEvent('click', { bubbles: true, cancelable: true }));
    assert.equal(doc.activeElement, sink);

    // Clicking disabled button restores focus back to the 0x0 sink.
    sink.blur();
    assert.equal(doc.activeElement, doc.body);
    disabledBtn.dispatchEvent(new w.MouseEvent('click', { bubbles: true, cancelable: true }));
    assert.equal(doc.activeElement, sink);

    // Clicking an enabled focusable button does NOT steal focus back to sink.
    confirmBtn.focus();
    confirmBtn.dispatchEvent(new w.MouseEvent('click', { bubbles: true, cancelable: true }));
    assert.equal(doc.activeElement, confirmBtn);

    // Bubble-phase shortcut shield: document-level TGUI hotkeys.js runs BEFORE window sees F3!
    let docSawPrevented = null;
    doc.addEventListener('keydown', (e) => {
      if (e.code === 'F3') docSawPrevented = e.defaultPrevented;
    });
    const fireKey = (target, type, init) => {
      const ev = new w.KeyboardEvent(type, { bubbles: true, cancelable: true, ...init });
      target.dispatchEvent(ev);
      return ev;
    };

    postedMsgs.length = 0;
    const f3Ev = fireKey(doc.body, 'keydown', { code: 'F3', key: 'F3' });
    assert.equal(docSawPrevented, false, 'document-level hotkeys.js must see defaultPrevented === false');
    assert.equal(f3Ev.defaultPrevented, true, 'window bubble shield must prevent F3 browser find');
    assert.equal(postedMsgs.some(m => m.dmrunHotkey), false, 'normal TGUI F3 should not double-post dmrunHotkey');

    // Ctrl+S, Ctrl+F, Ctrl+D, Ctrl+A (on body), Alt+ArrowLeft, BrowserBack prevented; Ctrl+C/V/X/A/Z/Y preserved in text inputs.
    assert.equal(fireKey(doc.body, 'keydown', { code: 'KeyS', key: 's', ctrlKey: true }).defaultPrevented, true);
    assert.equal(fireKey(doc.body, 'keydown', { code: 'KeyF', key: 'f', ctrlKey: true }).defaultPrevented, true);
    assert.equal(fireKey(doc.body, 'keydown', { code: 'KeyD', key: 'd', ctrlKey: true }).defaultPrevented, true);
    assert.equal(fireKey(doc.body, 'keydown', { code: 'KeyA', key: 'a', ctrlKey: true }).defaultPrevented, true, 'Ctrl+A must not select all outside text inputs');
    assert.equal(fireKey(doc.body, 'keydown', { code: 'KeyC', key: 'c', ctrlKey: true }).defaultPrevented, false, 'Ctrl+C preserved for copying text');
    assert.equal(fireKey(doc.body, 'keydown', { code: 'ArrowLeft', key: 'ArrowLeft', altKey: true }).defaultPrevented, true);
    assert.equal(fireKey(doc.body, 'keydown', { code: 'BrowserBack', key: 'BrowserBack' }).defaultPrevented, true);
    for (const [code, key] of [['KeyC', 'c'], ['KeyV', 'v'], ['KeyX', 'x'], ['KeyA', 'a'], ['KeyZ', 'z'], ['KeyY', 'y']]) {
      assert.equal(fireKey(textIn, 'keydown', { code, key, ctrlKey: true }).defaultPrevented, false, `Ctrl+${key} must not be blocked`);
    }

    // F5 in TGUI IS forwarded via dmrunHotkey (hotkeys.js ignores F5).
    postedMsgs.length = 0;
    const f5Down = fireKey(doc.body, 'keydown', { code: 'F5', key: 'F5' });
    const f5Up = fireKey(doc.body, 'keyup', { code: 'F5', key: 'F5' });
    assert.equal(f5Down.defaultPrevented, true);
    assert.equal(f5Up.type, 'keyup');
    const f5Hotkeys = postedMsgs.filter(m => isIframeHotkeyPayload(m.dmrunHotkey)).map(m => [m.dmrunHotkey.kind, m.dmrunHotkey.code]);
    assert.deepEqual(f5Hotkeys, [['down', 'F5'], ['up', 'F5']]);

    // Inside a TGUI <input>, F3 IS forwarded via dmrunHotkey (hotkeys.js pauses on inputs).
    textIn.focus();
    postedMsgs.length = 0;
    const inputF3 = fireKey(textIn, 'keydown', { code: 'F3', key: 'F3' });
    fireKey(textIn, 'keyup', { code: 'F3', key: 'F3' });
    assert.equal(inputF3.defaultPrevented, true);
    assert.deepEqual(
      postedMsgs.filter(m => isIframeHotkeyPayload(m.dmrunHotkey)).map(m => [m.dmrunHotkey.kind, m.dmrunHotkey.code]),
      [['down', 'F3'], ['up', 'F3']],
    );

    // If KeyComboModal prevents F5 on document, dmrunHotkey must NOT be forwarded!
    const modalPrevent = (e) => { if (e.code === 'F5') e.preventDefault(); };
    doc.addEventListener('keydown', modalPrevent);
    postedMsgs.length = 0;
    fireKey(sink, 'keydown', { code: 'F5', key: 'F5' });
    fireKey(sink, 'keyup', { code: 'F5', key: 'F5' });
    doc.removeEventListener('keydown', modalPrevent);
    assert.equal(postedMsgs.some(m => m.dmrunHotkey), false);

    // Contextmenu blocked on non-editable without selection, allowed on <input>.
    const ctxBackdrop = new w.MouseEvent('contextmenu', { bubbles: true, cancelable: true });
    backdrop.dispatchEvent(ctxBackdrop);
    assert.equal(ctxBackdrop.defaultPrevented, true);
    const ctxInput = new w.MouseEvent('contextmenu', { bubbles: true, cancelable: true });
    textIn.dispatchEvent(ctxInput);
    assert.equal(ctxInput.defaultPrevented, false);

    // dragover / drop / auxclick(3, 4) prevented.
    const dragEv = new w.Event('dragover', { bubbles: true, cancelable: true });
    doc.body.dispatchEvent(dragEv);
    assert.equal(dragEv.defaultPrevented, true);
    const dropEv = new w.Event('drop', { bubbles: true, cancelable: true });
    doc.body.dispatchEvent(dropEv);
    assert.equal(dropEv.defaultPrevented, true);
    const backBtnEv = new w.MouseEvent('auxclick', { bubbles: true, cancelable: true, button: 3 });
    doc.body.dispatchEvent(backBtnEv);
    assert.equal(backBtnEv.defaultPrevented, true);

    // Detached sink no longer steals clicks.
    sink.remove();
    textIn.blur();
    backdrop.dispatchEvent(new w.MouseEvent('click', { bubbles: true, cancelable: true }));
    assert.equal(doc.activeElement, doc.body);
    assert.deepEqual(errs, []);
  } finally {
    tguiFrame.dom.window.close();
  }

  // TGUI sends WASD itself. Only the omitted modifier should cross the bridge.
  for (const managed of [false, true]) {
    const { w, doc, postedMsgs, dom, errs } = makeFrame(managed,
      '<html><body><input><select></select><div contenteditable></div><div tabindex="-1"></div></body></html>', 37);
    try {
      const walk = () => postedMsgs.filter(m => 'dmrunWalk' in m).map(m => [m.dmrunWalk, m.generation]);
      const key = (type, init = {}) => doc.activeElement.dispatchEvent(new w.KeyboardEvent(type, {
        bubbles: true, cancelable: true, altKey: type === 'keydown', code: 'AltLeft', key: 'Alt', ...init,
      }));
      for (const opts of [{ ctrlKey: true }, { metaKey: true }, { isComposing: true }, { key: 'AltGraph' }]) {
        key('keydown', opts);
        key('keyup');
      }
      doc.addEventListener('keydown', e => e.preventDefault(), { once: true });
      key('keydown');
      key('keyup');
      const imeDirection = { code: 'KeyA', key: 'Process', keyCode: 229 };
      for (const overrides of [{ isComposing: true }, { ctrlKey: true }, { metaKey: true },
        { modifierAltGraph: true }, { key: 'AltGraph' }, { key: 'a' }, { code: 'KeyX' }, { altKey: false }]) {
        key('keydown', { ...imeDirection, ...overrides });
        key('keyup');
      }
      doc.dispatchEvent(new w.Event('compositionstart'));
      key('keydown', imeDirection);
      doc.dispatchEvent(new w.Event('compositionend'));
      key('keyup');
      for (const control of doc.querySelectorAll('input,select,div')) {
        control.focus();
        assert.equal(doc.activeElement, control);
        key('keydown');
        key('keydown', { code: 'KeyA', key: 'a' });
        key('keydown', imeDirection);
        key('keyup');
        control.blur();
      }
      assert.deepEqual(walk(), []);
      key('keydown');
      key('keydown', { repeat: true });
      key('keydown', { code: 'AltRight' });
      key('keyup');
      assert.deepEqual(walk(), managed ? [[true,37]] : []);
      key('keyup', { code: 'AltRight' });
      for (const stop of [
        () => doc.querySelector('input').focus(),
        () => w.dispatchEvent(new w.Event('blur')),
        () => doc.dispatchEvent(new w.Event('compositionstart')),
        () => w.dispatchEvent(new w.Event('pagehide')),
      ]) {
        key('keydown', { code: 'KeyS', key: 's' });
        stop();
        key('keyup');
        doc.activeElement.blur();
        doc.dispatchEvent(new w.Event('compositionend'));
      }
      assert.deepEqual(walk(), managed ? Array.from({ length: 5 }, () => [[true,37], [false,37]]).flat() : []);
      // A new document (or a refocused panel) can receive auto-repeat
      // without its own keydown. TGUI's per-document held map is then empty.
      for (const altKey of [true, false]) {
        const press = { code: 'KeyW', key: 'w', altKey };
        const repeat = { ...press, repeat: true };
        const start = walk().length;
        assert.equal(key('keydown', repeat), !managed);
        assert.equal(walk().length, start);
        assert.equal(key('keydown', press), true);
        assert.equal(key('keydown', repeat), true);
        // Repeats for another direction remain stale.
        assert.equal(key('keydown', { ...repeat, code: 'KeyS', key: 's' }), !managed);
        w.dispatchEvent(new w.Event('blur'));
        assert.equal(key('keydown', repeat), !managed);
        assert.deepEqual(walk().slice(start), managed && altKey ? [[true,37], [false,37]] : []);
        key('keydown', press);
        key('keyup', press);
        assert.equal(key('keydown', repeat), !managed);
        key('keyup');
        for (const target of doc.querySelectorAll('input,select,div')) {
          target.focus();
          assert.equal(key('keydown', repeat), true);
          target.blur();
        }
      }
      // The panel gained focus while Alt was already down. Some IMEs label
      // these physical keys as Process without an active composition.
      for (const code of ['KeyW', 'KeyA', 'KeyS', 'KeyD']) {
        const start = walk().length;
        assert.equal(key('keydown', { ...imeDirection, code }), true);
        key('keydown', { ...imeDirection, code, repeat: true });
        w.dispatchEvent(new w.Event('blur'));
        assert.deepEqual(walk().slice(start), managed ? [[true,37], [false,37]] : []);
        key('keyup');
        assert.equal(walk().length, start + (managed ? 2 : 0));
      }
      assert.deepEqual(errs, []);
    } finally {
      dom.window.close();
    }
  }

  // 2) Non-TGUI iframe (e.g. browseroutput chat / statbrowser) forwards F1-F12 via dmrunHotkey.
  const chatFrame = makeFrame(false, '<html><body><div id="chat">Hello</div></body></html>', 12);
  try {
    const { w, doc, postedMsgs, errs } = chatFrame;
    const chat = doc.getElementById('chat');
    postedMsgs.length = 0;
    const evDown = new w.KeyboardEvent('keydown', { code: 'F3', key: 'F3', bubbles: true, cancelable: true });
    chat.dispatchEvent(evDown);
    const evUp = new w.KeyboardEvent('keyup', { code: 'F3', key: 'F3', bubbles: true, cancelable: true });
    chat.dispatchEvent(evUp);
    assert.equal(evDown.defaultPrevented, true);
    assert.deepEqual(
      postedMsgs.filter(m => isIframeHotkeyPayload(m.dmrunHotkey)).map(m => [m.dmrunHotkey.kind, m.dmrunHotkey.code, m.generation]),
      [['down', 'F3', 12], ['up', 'F3', 12]],
    );
    assert.deepEqual(errs, []);
  } finally {
    chatFrame.dom.window.close();
  }
}

// Parent-driven zero-jitter TGUI drag handoff, < 3px click preservation,
// pointerleave fast-flick handoff, resize isolation, and startIframeMoveDrag shield.
{
  const tguiListeners = { window: {}, document: {} };
  const tguiPosted = [];
  class ProtoMouseEvent extends Event {
    constructor(type, { bubbles = true, clientX = 0, clientY = 0, screenX = 0, screenY = 0, buttons = 1, isTrusted = false } = {}) {
      super(type, { bubbles });
      this.clientX = clientX;
      this.clientY = clientY;
      this._screenX = screenX;
      this._screenY = screenY;
      this.buttons = buttons;
      if (isTrusted) Object.defineProperty(this, 'isTrusted', { value: true });
    }
    get screenX() { return this._screenX; }
    get screenY() { return this._screenY; }
  }
  const tguiDoc = {
    baseURI: 'http://127.0.0.1/cache/',
    hidden: false,
    head: { append() {} },
    createElement() { return { remove() {} }; },
    addEventListener(type, fn) { (tguiListeners.document[type] ??= []).push(fn); },
    removeEventListener(type, fn) {
      const list = tguiListeners.document[type];
      if (!list) return;
      const idx = list.indexOf(fn);
      if (idx >= 0) list.splice(idx, 1);
    },
    dispatchEvent(event) {
      let stopped = false;
      event.stopImmediatePropagation = () => { stopped = true; };
      for (const fn of [...(tguiListeners.document[event.type] ?? [])]) {
        if (stopped) break;
        fn(event);
      }
    },
  };
  const winTarget = new EventTarget();
  const tguiSandbox = {
    EventTarget: class extends EventTarget {},
    URL,
    URLSearchParams,
    location: { href: 'about:srcdoc', assign() {}, replace() {} },
    document: tguiDoc,
    screen: {},
    console: { log() {}, warn() {}, error() {} },
    parent: { postMessage(data) { tguiPosted.push(data); } },
    XMLHttpRequest: function () {},
    MouseEvent: ProtoMouseEvent,
    SubmitEvent: class extends Event {},
    HTMLFormElement: undefined,
    setTimeout,
    clearTimeout,
    navigation: undefined,
    addEventListener(type, fn, opts) { winTarget.addEventListener(type, fn, opts); },
    removeEventListener(type, fn, opts) { winTarget.removeEventListener(type, fn, opts); },
    dispatchWindowEvent(event) { winTarget.dispatchEvent(event); },
    dispatchWindowMessage(data) {
      const ev = new Event('message');
      ev.source = tguiSandbox.parent;
      ev.data = data;
      winTarget.dispatchEvent(ev);
    },
    __dmrunDocument: 15,
    __dmrunTgui: true,
    __dmrunBrowserIds: ['tgui-window-drag'],
    __dmrunBox: { x: 100, y: 80, width: 400, height: 300, vw: 1280, vh: 720, top: 0 },
  };
  tguiSandbox.XMLHttpRequest.prototype = xhrPrototype();
  tguiSandbox.window = tguiSandbox;
  vm.runInContext(match[1], vm.createContext(tguiSandbox));

  let moveSeen = 0;
  let lastMouseUp = null;
  tguiDoc.addEventListener('mousemove', () => { moveSeen++; });
  tguiDoc.addEventListener('mouseup', (e) => {
    lastMouseUp = { clientX: e.clientX, clientY: e.clientY, screenX: e.screenX, screenY: e.screenY, useCommitted: !!e.__dmrunUseCommittedScreen };
  });

  const makeHandle = (matchSel) => {
    let cap = null;
    return {
      get captured() { return cap; },
      closest: (sel) => sel.includes(matchSel),
      setPointerCapture(id) { cap = id; },
      hasPointerCapture(id) { return cap === id; },
      releasePointerCapture(id) { if (cap === id) cap = null; },
    };
  };

  // 1) Clicking (< 3px movement) on .TitleBar__dragZone must NOT trigger dmrunDragStart.
  const titleHandle = makeHandle('TitleBar__dragZone');
  tguiPosted.length = 0;
  tguiDoc.dispatchEvent({ type: 'pointerdown', target: titleHandle, button: 0, pointerType: 'mouse', pointerId: 1, buttons: 1, clientX: 20, clientY: 10 });
  assert.equal(titleHandle.captured, 1);
  tguiDoc.dispatchEvent({ type: 'pointermove', pointerId: 1, buttons: 1, clientX: 21, clientY: 11 });
  assert.equal(tguiPosted.some(m => m.dmrunDragStart), false, '< 3px move must not request parent drag');
  assert.equal(titleHandle.captured, 1);
  tguiDoc.dispatchEvent({ type: 'pointerup', pointerId: 1, buttons: 0, clientX: 21, clientY: 11 });
  assert.equal(titleHandle.captured, null);
  assert.equal(tguiPosted.some(m => m.dmrunDragStart || m.dmrunDragCancel), false);
  assert.equal(lastMouseUp, null, 'normal click release must not synthesize mouseup');

  // 2) Moving >= 3px on .TitleBar__dragZone hands off to parent drag, retains iframe
  //    pointer capture, forwards immutable native screenX/Y deltas via dmrunDragMove,
  //    suppresses iframe mousemove / stale pos-only winset / pre-end compatibility mouseup,
  //    ignores iframe blur/pointercancel, and dispatches synthetic mouseup at final coordinates.
  tguiPosted.length = 0;
  moveSeen = 0;
  lastMouseUp = null;
  const makePointerEv = (type, init) => {
    const { target, screenX, screenY, isTrusted, ...rest } = init;
    const ev = new ProtoMouseEvent(type, init);
    Object.assign(ev, rest);
    if (target !== undefined) Object.defineProperty(ev, 'target', { value: target, configurable: true });
    return ev;
  };
  tguiDoc.dispatchEvent(makePointerEv('pointerdown', { target: titleHandle, button: 0, pointerType: 'mouse', pointerId: 2, buttons: 1, clientX: 20, clientY: 10, screenX: 520, screenY: 390, isTrusted: true }));
  assert.equal(titleHandle.captured, 2);
  tguiDoc.dispatchEvent(makePointerEv('pointermove', { pointerId: 2, buttons: 1, clientX: 24, clientY: 11, screenX: 524, screenY: 391, isTrusted: true }));
  assert.equal(titleHandle.captured, 2, 'iframe must retain pointer capture so browser keeps delivering drag pointermove');
  const startMsg = tguiPosted.find(m => m.dmrunDragStart);
  assert.deepEqual(JSON.parse(JSON.stringify(startMsg)), {
    dmrunDragStart: { offsetX: 20, offsetY: 10, clientX: 24, clientY: 11 },
    generation: 15,
  });

  tguiSandbox.dispatchWindowMessage({ dmrunDragActive: true, generation: 15 });
  // Subsequent pointermove inside stationary iframe forwards exact client deltas
  // relative to dragStartClientX/Y regardless of hostile/broken screenX/Y.
  tguiPosted.length = 0;
  tguiDoc.dispatchEvent(makePointerEv('pointermove', { pointerId: 2, buttons: 1, clientX: 240, clientY: 140, screenX: 18, screenY: 12, isTrusted: true }));
  assert.deepEqual(JSON.parse(JSON.stringify(tguiPosted.find(m => m.dmrunDragMove))), {
    dmrunDragMove: { dx: 220, dy: 130 },
    generation: 15,
  });

  tguiDoc.dispatchEvent(new ProtoMouseEvent('mousemove', { clientX: 35, clientY: 20, buttons: 1, isTrusted: true }));
  tguiDoc.dispatchEvent(new ProtoMouseEvent('mousemove', { clientX: 50, clientY: 25, buttons: 1, isTrusted: false }));
  assert.equal(moveSeen, 0, 'all iframe mousemove events must be suppressed while parent drag is active');

  // Stale TGUI rAF pos-only winset must be suppressed during active parent drag; size winset passes through.
  tguiPosted.length = 0;
  tguiSandbox.cef_to_byond('byond://winset?id=tgui-window-drag&pos=100%2C80');
  assert.equal(tguiPosted.some(m => m.dmrunCall), false, 'stale pos-only winset must be suppressed during parent drag');
  tguiSandbox.cef_to_byond('byond://winset?id=tgui-window-drag&size=420x310');
  assert.equal(tguiPosted.some(m => m.dmrunCall?.includes('size=420x310')), true);

  // Iframe blur / pointercancel must NOT prematurely terminate a parent-owned drag.
  tguiDoc.dispatchEvent({ type: 'pointercancel', pointerId: 2 });
  tguiSandbox.dispatchWindowEvent(new Event('blur'));
  assert.equal(lastMouseUp, null, 'iframe blur/pointercancel must not end parent drag prematurely');

  // pointerup requests parent drag end with final stationary client delta; the browser's immediate pre-end mouseup is suppressed until dmrunDragEnd.
  tguiPosted.length = 0;
  tguiDoc.dispatchEvent(makePointerEv('pointerup', { pointerId: 2, buttons: 0, clientX: 240, clientY: 140, screenX: 18, screenY: 12, isTrusted: true }));
  assert.deepEqual(JSON.parse(JSON.stringify(tguiPosted.find(m => m.dmrunDragCancel))), {
    dmrunDragCancel: { notify: true, dx: 220, dy: 130 },
    generation: 15,
  });
  tguiDoc.dispatchEvent(new ProtoMouseEvent('mouseup', { clientX: 18, clientY: 12, buttons: 0, isTrusted: true }));
  assert.equal(lastMouseUp, null, 'stale compatibility mouseup before dmrunDragEnd must be suppressed');

  // Parent finishes drag at (320, 210): iframe releases capture, updates screenLeft/Top and fires synthetic mouseup.
  tguiSandbox.dispatchWindowMessage({
    dmrunBox: { x: 320, y: 210, width: 400, height: 300, vw: 1280, vh: 720, top: 0 },
    dmrunBoxCommitted: { x: 320, y: 210, width: 400, height: 300, vw: 1280, vh: 720, top: 0 },
    dmrunDragEnd: { x: 320, y: 210, offsetX: 20, offsetY: 10 },
    generation: 15,
    geometrySequence: 2,
    geometryRevision: 5,
  });
  assert.equal(titleHandle.captured, null, 'iframe must release pointer capture when dmrunDragEnd arrives');
  assert.equal(tguiSandbox.screenLeft, 320);
  assert.equal(tguiSandbox.screenTop, 210);
  assert.deepEqual(lastMouseUp, {
    clientX: 20,
    clientY: 10,
    screenX: 340,
    screenY: 220,
    useCommitted: true,
  });
  // Subsequent mousemove after drag end flows normally again.
  tguiDoc.dispatchEvent(new ProtoMouseEvent('mousemove', { clientX: 22, clientY: 12, buttons: 0, isTrusted: true }));
  assert.equal(moveSeen, 1);
  await new Promise(r => setTimeout(r, 10));

  // 3) Fast flick pointerleave on document with buttons&1 immediately hands off to parent.
  tguiPosted.length = 0;
  tguiDoc.dispatchEvent({ type: 'pointerdown', target: titleHandle, button: 0, pointerType: 'mouse', pointerId: 3, buttons: 1, clientX: 15, clientY: 4 });
  tguiDoc.dispatchEvent({ type: 'pointerleave', pointerId: 3, buttons: 0, clientX: 15, clientY: -2 });
  assert.equal(tguiPosted.some(m => m.dmrunDragStart), false, 'pointerleave without LMB held must not start drag');
  tguiDoc.dispatchEvent({ type: 'pointerleave', pointerId: 3, buttons: 1, clientX: 16, clientY: -6 });
  assert.deepEqual(JSON.parse(JSON.stringify(tguiPosted.find(m => m.dmrunDragStart))), {
    dmrunDragStart: { offsetX: 15, offsetY: 4, clientX: 16, clientY: -6 },
    generation: 15,
  });
  tguiSandbox.dispatchWindowMessage({ dmrunDragActive: true, generation: 15 });
  tguiSandbox.dispatchWindowMessage({
    dmrunBox: { x: 110, y: 70, width: 400, height: 300, vw: 1280, vh: 720, top: 0 },
    dmrunBoxCommitted: { x: 110, y: 70, width: 400, height: 300, vw: 1280, vh: 720, top: 0 },
    dmrunDragEnd: { x: 110, y: 70, offsetX: 15, offsetY: 4 },
    generation: 15,
    geometrySequence: 3,
    geometryRevision: 6,
  });
  await new Promise(r => setTimeout(r, 10));

  // 4) .TguiSay__drag and Alt+.Window__content hand off to parent; resize handles do NOT.
  const sayHandle = makeHandle('TguiSay__drag');
  tguiPosted.length = 0;
  tguiDoc.dispatchEvent({ type: 'pointerdown', target: sayHandle, button: 0, pointerType: 'mouse', pointerId: 4, buttons: 1, clientX: 10, clientY: 8 });
  tguiDoc.dispatchEvent({ type: 'pointermove', pointerId: 4, buttons: 1, clientX: 15, clientY: 8 });
  assert.equal(!!tguiPosted.find(m => m.dmrunDragStart), true, '.TguiSay__drag must hand off to parent');
  tguiDoc.dispatchEvent({ type: 'pointerup', pointerId: 4, buttons: 0 });
  await new Promise(r => setTimeout(r, 10));

  const contentHandle = makeHandle('Window__content');
  tguiPosted.length = 0;
  tguiDoc.dispatchEvent({ type: 'pointerdown', target: contentHandle, button: 0, pointerType: 'mouse', pointerId: 5, buttons: 1, altKey: true, clientX: 40, clientY: 30 });
  tguiDoc.dispatchEvent({ type: 'pointermove', pointerId: 5, buttons: 1, clientX: 45, clientY: 30 });
  assert.equal(!!tguiPosted.find(m => m.dmrunDragStart), true, 'Alt+.Window__content must hand off to parent');
  tguiDoc.dispatchEvent({ type: 'pointerup', pointerId: 5, buttons: 0 });
  await new Promise(r => setTimeout(r, 10));

  const resizeHandle = makeHandle('Window__resizeHandle__');
  tguiPosted.length = 0;
  tguiDoc.dispatchEvent({ type: 'pointerdown', target: resizeHandle, button: 0, pointerType: 'mouse', pointerId: 6, buttons: 1, clientX: 398, clientY: 298 });
  tguiDoc.dispatchEvent({ type: 'pointermove', pointerId: 6, buttons: 1, clientX: 430, clientY: 330 });
  assert.equal(tguiPosted.some(m => m.dmrunDragStart), false, 'resize handles must stay on iframe resize path');
  assert.equal(resizeHandle.captured, 6);
  tguiDoc.dispatchEvent({ type: 'pointerup', pointerId: 6, buttons: 0 });
  await new Promise(r => setTimeout(r, 10));

  // 5) Direct unit verification of isDragZonePayload, isIframeDragStartPayload,
  //    isIframeDragMovePayload, and startIframeMoveDrag stationary-iframe ghost lifecycle.
  assert.equal(isDragZonePayload(null), true);
  assert.equal(isDragZonePayload({ x: 45, y: 0, width: 260, height: 32 }), true);
  assert.equal(isDragZonePayload({ x: 45, y: 0, width: 10, height: 32 }), false);
  assert.equal(isDragZonePayload({ x: NaN, y: 0, width: 260, height: 32 }), false);
  assert.equal(isIframeDragStartPayload({ offsetX: 10, offsetY: 5, clientX: 14, clientY: 5 }), true);
  assert.equal(isIframeDragStartPayload({ offsetX: NaN, offsetY: 5, clientX: 14, clientY: 5 }), false);
  assert.equal(isIframeDragStartPayload(null), false);
  assert.equal(isIframeDragMovePayload({ dx: 220, dy: -45 }), true);
  assert.equal(isIframeDragMovePayload({ dx: Infinity, dy: 0 }), false);
  assert.equal(isIframeDragMovePayload({ clientX: 42, clientY: 14, seq: 0 }), true);
  assert.equal(isIframeDragMovePayload({ clientX: 42, clientY: 14, seq: NaN }), false);
  assert.equal(isIframeDragMovePayload(null), false);

  const shieldDom = new JSDOM('<!doctype html><html><body><div id="win"></div></body></html>');
  try {
    const sDoc = shieldDom.window.document;
    const sWin = shieldDom.window;
    const winBox = sDoc.getElementById('win');
    const moved = [];
    const ended = [];
    let shieldCap = null;
    const drag = startIframeMoveDrag({
      doc: sDoc,
      win: sWin,
      windowId: 'tgui-window-1',
      box: winBox,
      chromeHeight: 0,
      startX: 100,
      startY: 80,
      width: 400,
      height: 300,
      payload: { offsetX: 20, offsetY: 10, clientX: 24, clientY: 10 },
      onMove: (x, y) => moved.push([x, y]),
      onEnd: (notify, ox, oy) => ended.push({ notify, ox, oy }),
    });
    const shield = sDoc.querySelector('.dmrun-drag-shield');
    const ghost = sDoc.querySelector('.dmrun-drag-ghost');
    assert.ok(shield, 'drag shield must be mounted');
    assert.ok(ghost, 'translucent drag ghost must be mounted');
    assert.equal(winBox.classList.contains('dmrun-drag-source'), true, 'source window must be dimmed during ghost drag');
    assert.equal(shield.style.position, 'fixed');
    assert.equal(shield.style.zIndex, '2147483647');
    assert.equal(ghost.style.transform, 'translate3d(104px, 80px, 0)');
    assert.deepEqual(moved, [], 'source window must remain stationary while ghost previews movement');
    shield.setPointerCapture = (id) => { shieldCap = id; };
    shield.hasPointerCapture = (id) => shieldCap === id;
    shield.releasePointerCapture = (id) => { if (shieldCap === id) shieldCap = null; };

    // Iframe-forwarded delta updates ONLY the ghost transform without moving the source window.
    drag.moveByDelta(220, 130);
    assert.equal(ghost.style.transform, 'translate3d(320px, 210px, 0)');
    assert.deepEqual(moved, [], 'moveByDelta must not relocate the iframe mid-drag');

    const move1 = new sWin.Event('pointermove', { bubbles: true, cancelable: true });
    Object.assign(move1, { pointerId: 7, buttons: 1, clientX: 220, clientY: 150 });
    shield.dispatchEvent(move1);
    assert.equal(shieldCap, 7);
    assert.equal(ghost.style.transform, 'translate3d(200px, 140px, 0)');
    assert.deepEqual(moved, [], 'shield pointermove must preview via ghost without moving iframe mid-drag');

    // Released outside viewport -> buttons & 1 === 0 commits final position ONCE and cleans up.
    const moveReleased = new sWin.Event('pointermove', { bubbles: true, cancelable: true });
    Object.assign(moveReleased, { pointerId: 7, buttons: 0, clientX: 250, clientY: 160 });
    shield.dispatchEvent(moveReleased);
    assert.equal(shieldCap, null);
    assert.equal(sDoc.querySelector('.dmrun-drag-shield'), null);
    assert.equal(sDoc.querySelector('.dmrun-drag-ghost'), null);
    assert.equal(winBox.classList.contains('dmrun-drag-source'), false);
    assert.deepEqual(moved, [[200, 140]], 'final window position must commit exactly once on release');
    assert.deepEqual(ended, [{ notify: true, ox: 20, oy: 10 }]);
    assert.equal(drag.windowId, 'tgui-window-1');
  } finally {
    shieldDom.window.close();
  }
}

// Linux Wayland / opaque-origin iframe drag regression test:
// Simulate hostile Wayland MouseEvent.screenX === clientX, broken movementX,
// high-frequency mouse polling, and verify that because the iframe stays
// stationary until pointerup (ghost preview only), there is ZERO feedback loop,
// ZERO oscillation, and exact final commit on pointerup.
{
  const parentDom = new JSDOM('<!doctype html><html><body><div id="win"></div></body></html>');
  try {
    const pDoc = parentDom.window.document;
    const pWin = parentDom.window;
    const winBox = pDoc.getElementById('win');
    let nextRafId = 1;
    const rafQueue = new Map();
    pWin.requestAnimationFrame = (cb) => {
      const id = nextRafId++;
      rafQueue.set(id, cb);
      return id;
    };
    pWin.cancelAnimationFrame = (id) => {
      rafQueue.delete(id);
    };
    const flushRaf = () => {
      const entries = [...rafQueue.entries()];
      rafQueue.clear();
      for (const [, cb] of entries) cb(0);
    };

    const startX = 100, startY = 80;
    let boxX = startX, boxY = startY;
    const moveHistory = [];
    const toIframe = [];
    const fakeFrame = {
      getBoundingClientRect: () => ({ left: boxX, top: boxY, width: 400, height: 300, right: boxX + 400, bottom: boxY + 300 }),
      contentWindow: { postMessage(data) { toIframe.push(data); } },
    };

    const iframeListeners = { document: {} };
    const toParent = [];
    class WaylandMouseEvent extends Event {
      constructor(type, { bubbles = true, clientX = 0, clientY = 0, movementX = 0, movementY = 0, buttons = 1, isTrusted = true } = {}) {
        super(type, { bubbles });
        this.clientX = clientX;
        this.clientY = clientY;
        this.movementX = movementX;
        this.movementY = movementY;
        this.buttons = buttons;
        if (isTrusted) Object.defineProperty(this, 'isTrusted', { value: true });
      }
      // Linux Wayland bug: native screenX/Y equals iframe-local clientX/Y!
      get screenX() { return this.clientX; }
      get screenY() { return this.clientY; }
    }
    const iframeDoc = {
      baseURI: 'http://127.0.0.1/cache/',
      hidden: false,
      head: { append() {} },
      createElement() { return { remove() {} }; },
      addEventListener(type, fn) { (iframeListeners.document[type] ??= []).push(fn); },
      removeEventListener(type, fn) {
        const list = iframeListeners.document[type];
        if (!list) return;
        const idx = list.indexOf(fn);
        if (idx >= 0) list.splice(idx, 1);
      },
      dispatchEvent(event) {
        let stopped = false;
        event.stopImmediatePropagation = () => { stopped = true; };
        for (const fn of [...(iframeListeners.document[event.type] ?? [])]) {
          if (stopped) break;
          fn(event);
        }
      },
    };
    const iframeWinTarget = new EventTarget();
    const parentBridge = {
      postMessage(data) { toParent.push(data); },
    };
    const gen = 18;
    const iframeSandbox = {
      EventTarget: class extends EventTarget {},
      URL,
      URLSearchParams,
      location: { href: 'about:srcdoc', assign() {}, replace() {} },
      document: iframeDoc,
      screen: {},
      console: { log() {}, warn() {}, error() {} },
      parent: parentBridge,
      frameElement: null,
      XMLHttpRequest: function () {},
      MouseEvent: WaylandMouseEvent,
      SubmitEvent: class extends Event {},
      HTMLFormElement: undefined,
      setTimeout,
      clearTimeout,
      navigation: undefined,
      addEventListener(type, fn, opts) { iframeWinTarget.addEventListener(type, fn, opts); },
      removeEventListener(type, fn, opts) { iframeWinTarget.removeEventListener(type, fn, opts); },
      dispatchWindowMessage(data) {
        const ev = new Event('message');
        ev.source = parentBridge;
        ev.data = data;
        iframeWinTarget.dispatchEvent(ev);
      },
      __dmrunDocument: gen,
      __dmrunTgui: true,
      __dmrunBrowserIds: ['tgui-window-wayland'],
      __dmrunBox: { x: startX, y: startY, width: 400, height: 300, vw: 1280, vh: 720, top: 0 },
    };
    iframeSandbox.XMLHttpRequest.prototype = xhrPrototype();
    iframeSandbox.window = iframeSandbox;
    vm.runInContext(match[1], vm.createContext(iframeSandbox));

    let captured = null;
    const handle = {
      closest: (sel) => sel.includes('Window__content'),
      setPointerCapture(id) { captured = id; },
      hasPointerCapture(id) { return captured === id; },
      releasePointerCapture(id) { if (captured === id) captured = null; },
    };
    const fireWaylandPointer = (type, ptrX, ptrY, extra = {}) => {
      const { target, ...rest } = extra;
      // Iframe stays at (boxX, boxY) = (startX, startY) throughout drag!
      const cx = ptrX - boxX;
      const cy = ptrY - boxY;
      const ev = new WaylandMouseEvent(type, {
        clientX: cx,
        clientY: cy,
        movementX: -999,
        movementY: 999,
        buttons: type === 'pointerup' ? 0 : 1,
        isTrusted: true,
      });
      Object.assign(ev, { pointerId: 9, pointerType: 'mouse', button: 0, altKey: true, ...rest });
      if (target !== undefined) Object.defineProperty(ev, 'target', { value: target, configurable: true });
      iframeDoc.dispatchEvent(ev);
    };

    let activeDrag = null;
    const pumpParentMessages = () => {
      for (const msg of toParent.splice(0)) {
        if (msg.generation !== gen) continue;
        if (msg.dmrunDragStart) {
          activeDrag = startIframeMoveDrag({
            doc: pDoc,
            win: pWin,
            windowId: 'tgui-window-wayland',
            box: winBox,
            frame: fakeFrame,
            generation: gen,
            chromeHeight: 0,
            startX: boxX,
            startY: boxY,
            width: 400,
            height: 300,
            payload: msg.dmrunDragStart,
            onMove: (x, y) => {
              boxX = x;
              boxY = y;
              moveHistory.push([x, y]);
            },
            onEnd: (notify, ox, oy) => {
              activeDrag = null;
              if (notify) {
                toIframe.push({
                  dmrunBox: { x: boxX, y: boxY, width: 400, height: 300, vw: 1280, vh: 720, top: 0 },
                  dmrunBoxCommitted: { x: boxX, y: boxY, width: 400, height: 300, vw: 1280, vh: 720, top: 0 },
                  dmrunDragEnd: { x: boxX, y: boxY, offsetX: ox, offsetY: oy },
                  generation: gen,
                  geometrySequence: 1,
                  geometryRevision: 1,
                });
              }
            },
          });
          toIframe.push({ dmrunDragActive: true, generation: gen });
        } else if (msg.dmrunDragMove && activeDrag) {
          const m = msg.dmrunDragMove;
          if (typeof m.dx === 'number' && typeof m.dy === 'number') {
            activeDrag.moveByDelta(m.dx, m.dy);
          }
        } else if (msg.dmrunDragCancel && activeDrag) {
          const cancel = typeof msg.dmrunDragCancel === 'object' ? msg.dmrunDragCancel : null;
          if (cancel?.notify && typeof cancel.dx === 'number' && typeof cancel.dy === 'number') {
            activeDrag.moveByDelta(cancel.dx, cancel.dy);
          }
          activeDrag.stop(!!cancel?.notify);
        }
      }
    };
    const pumpIframeMessages = () => {
      for (const msg of toIframe.splice(0)) iframeSandbox.dispatchWindowMessage(msg);
    };

    const offsetX = 20, offsetY = 10;
    const startPtrX = startX + offsetX, startPtrY = startY + offsetY;
    fireWaylandPointer('pointerdown', startPtrX, startPtrY, { target: handle });
    assert.equal(captured, 9);
    fireWaylandPointer('pointermove', startPtrX + 4, startPtrY + 1);
    pumpParentMessages();
    pumpIframeMessages();
    assert.ok(activeDrag !== null, 'parent drag must start');
    assert.deepEqual([boxX, boxY], [startX, startY], 'iframe must NOT move on dmrunDragStart');
    const ghost = pDoc.querySelector('.dmrun-drag-ghost');
    assert.ok(ghost, 'ghost preview must be visible');
    assert.equal(ghost.style.transform, `translate3d(${startX + 4}px, ${startY + 1}px, 0)`);

    // Drag 250px right and 150px down across 10 animation frames with 3 pointermoves per frame.
    for (let frameIdx = 1; frameIdx <= 10; frameIdx++) {
      const stepEndX = startPtrX + frameIdx * 25;
      const stepEndY = startPtrY + frameIdx * 15;
      for (let sub = 1; sub <= 3; sub++) {
        const subX = startPtrX + (frameIdx - 1) * 25 + Math.round((25 * sub) / 3);
        const subY = startPtrY + (frameIdx - 1) * 15 + Math.round((15 * sub) / 3);
        fireWaylandPointer('pointermove', subX, subY);
      }
      pumpParentMessages();
      assert.equal(rafQueue.size, 1, 'multiple pointermoves in one frame must coalesce into one rAF');
      flushRaf();
      assert.equal(boxX, startX, 'source iframe X must remain stationary during drag');
      assert.equal(boxY, startY, 'source iframe Y must remain stationary during drag');
      assert.equal(moveHistory.length, 0, 'onMove must not be called mid-drag');
      assert.equal(
        ghost.style.transform,
        `translate3d(${stepEndX - offsetX}px, ${stepEndY - offsetY}px, 0)`,
        `frame ${frameIdx} ghost must track cursor exactly without oscillation`,
      );
    }

    // Release at exact final position: commits ONCE to (startX + 250, startY + 150).
    fireWaylandPointer('pointerup', startPtrX + 250, startPtrY + 150);
    pumpParentMessages();
    assert.equal(rafQueue.size, 0, 'stop() must cancel pending rAF');
    assert.equal(pDoc.querySelector('.dmrun-drag-shield'), null);
    assert.equal(pDoc.querySelector('.dmrun-drag-ghost'), null);
    assert.equal(winBox.classList.contains('dmrun-drag-source'), false);
    assert.deepEqual(moveHistory, [[startX + 250, startY + 150]], 'window must commit exactly once on pointerup');
    pumpIframeMessages();
    assert.equal(captured, null, 'dmrunDragEnd must release iframe pointer capture');
  } finally {
    parentDom.window.close();
  }
}

// Parent-owned titlebar drag strip:
// 1) Bridge reports unobstructed .TitleBar__title rect via dmrunDragZone and reports
//    null whenever a modal/button obscures any sample point.
// 2) startParentWindowDrag drags live in parent viewport CSS pixels with >= 2px
//    click threshold and zero iframe feedback loop.
// 3) dmrunDragEnd with fromParentStrip synthesizes zero-delta mousedown+mouseup
//    on .TitleBar__dragZone so TGUI persists the new window geometry.
{
  const dom = new JSDOM(`<!doctype html><html><body>
    <div class="TitleBar">
      <div class="TitleBar__dragZone"></div>
      <div class="TitleBar__statusIcon"></div>
      <div class="TitleBar__title">PDA</div>
      <div class="TitleBar__buttons"><button id="btn">?</button></div>
      <div class="TitleBar__close">x</div>
    </div>
    <div id="modal-cover" class="Modal" style="display:none"></div>
  </body></html>`);
  try {
    const w = dom.window;
    const d = w.document;
    const dragZone = d.querySelector('.TitleBar__dragZone');
    const titleEl = d.querySelector('.TitleBar__title');
    const modalEl = d.getElementById('modal-cover');
    dragZone.getBoundingClientRect = () => ({ left: 0, top: 0, right: 400, bottom: 32, width: 400, height: 32 });
    titleEl.getBoundingClientRect = () => ({ left: 45, top: 6, right: 310, bottom: 26, width: 265, height: 20 });
    let modalOpen = false;
    d.elementFromPoint = () => (modalOpen ? modalEl : dragZone);

    const posted = [];
    const parentBridge = { postMessage(data) { posted.push(data); } };
    const winTarget = new EventTarget();
    let downSeen = null;
    let upSeen = null;
    dragZone.addEventListener('mousedown', (e) => {
      downSeen = { screenX: e.screenX, screenY: e.screenY, clientX: e.clientX, clientY: e.clientY };
    });
    d.addEventListener('mouseup', (e) => {
      upSeen = { screenX: e.screenX, screenY: e.screenY, clientX: e.clientX, clientY: e.clientY };
    });

    const sb = {
      EventTarget: class extends EventTarget {},
      URL,
      URLSearchParams,
      location: { href: 'about:srcdoc', assign() {}, replace() {} },
      document: d,
      Element: w.Element,
      screen: {},
      console: { log() {}, warn() {}, error() {} },
      parent: parentBridge,
      frameElement: null,
      XMLHttpRequest: function () {},
      MouseEvent: w.MouseEvent,
      SubmitEvent: class extends Event {},
      HTMLFormElement: undefined,
      MutationObserver: undefined,
      setTimeout: (fn) => { fn(); return 1; },
      clearTimeout() {},
      requestAnimationFrame: (fn) => { fn(0); return 1; },
      navigation: undefined,
      addEventListener(type, fn, opts) { winTarget.addEventListener(type, fn, opts); },
      removeEventListener(type, fn, opts) { winTarget.removeEventListener(type, fn, opts); },
      dispatchWindowMessage(data) {
        const ev = new Event('message');
        ev.source = parentBridge;
        ev.data = data;
        winTarget.dispatchEvent(ev);
      },
      __dmrunDocument: 21,
      __dmrunTgui: true,
      __dmrunBrowserIds: ['tgui-window-strip'],
      __dmrunBox: { x: 100, y: 80, width: 400, height: 300, vw: 1280, vh: 720, top: 0 },
    };
    sb.XMLHttpRequest.prototype = xhrPrototype();
    sb.window = sb;
    vm.runInContext(match[1], vm.createContext(sb));

    const firstZone = posted.find(m => 'dmrunDragZone' in m);
    assert.deepEqual(JSON.parse(JSON.stringify(firstZone)), {
      dmrunDragZone: { x: 45, y: 0, width: 265, height: 32 },
      generation: 21,
    });

    // When a Modal obscures the titlebar, dmrunDragZone immediately drops to null.
    posted.length = 0;
    modalOpen = true;
    sb.dispatchWindowMessage({ dmrunSyncSubmaps: true, generation: 21 });
    assert.deepEqual(JSON.parse(JSON.stringify(posted.find(m => 'dmrunDragZone' in m))), {
      dmrunDragZone: null,
      generation: 21,
    });

    // startParentWindowDrag live parent-viewport drag test.
    const strip = d.createElement('div');
    d.body.append(strip);
    let stripCap = null;
    strip.setPointerCapture = (id) => { stripCap = id; };
    strip.hasPointerCapture = (id) => stripCap === id;
    strip.releasePointerCapture = (id) => { if (stripCap === id) stripCap = null; };
    const stripMoves = [];
    const stripEnds = [];
    const down = new w.Event('pointerdown', { bubbles: true, cancelable: true });
    Object.assign(down, { pointerId: 33, button: 0, pointerType: 'mouse', buttons: 1, clientX: 180, clientY: 96 });
    const pDrag = startParentWindowDrag({
      doc: d,
      win: w,
      windowId: 'tgui-window-strip',
      strip,
      pointerEvent: down,
      startX: 100,
      startY: 80,
      onMove: (x, y) => stripMoves.push([x, y]),
      onEnd: (moved, ox, oy) => stripEnds.push({ moved, ox, oy }),
    });
    assert.equal(stripCap, 33);
    assert.equal(d.body.classList.contains('floating-drag'), true);
    // < 2px jitter does not move window or mount shield yet.
    const smallMove = new w.Event('pointermove', { bubbles: true, cancelable: true });
    Object.assign(smallMove, { pointerId: 33, buttons: 1, clientX: 181, clientY: 96 });
    strip.dispatchEvent(smallMove);
    assert.deepEqual(stripMoves, []);
    // Live move updates immediately in parent viewport CSS pixels.
    const liveMove = new w.Event('pointermove', { bubbles: true, cancelable: true });
    Object.assign(liveMove, { pointerId: 33, buttons: 1, clientX: 330, clientY: 206 });
    strip.dispatchEvent(liveMove);
    assert.deepEqual(stripMoves, [[250, 190]]);
    assert.ok(d.querySelector('.dmrun-drag-shield'));
    const up = new w.Event('pointerup', { bubbles: true, cancelable: true });
    Object.assign(up, { pointerId: 33, buttons: 0, clientX: 350, clientY: 226 });
    strip.dispatchEvent(up);
    assert.equal(stripCap, null);
    assert.equal(d.body.classList.contains('floating-drag'), false);
    assert.equal(d.querySelector('.dmrun-drag-shield'), null);
    assert.deepEqual(stripMoves, [[250, 190], [270, 210]]);
    assert.deepEqual(stripEnds, [{ moved: true, ox: 80, oy: 16 }]);
    assert.equal(pDrag.windowId, 'tgui-window-strip');

    // dmrunDragEnd with fromParentStrip synthesizes zero-delta mousedown + mouseup on .TitleBar__dragZone.
    sb.dispatchWindowMessage({
      dmrunBox: { x: 270, y: 210, width: 400, height: 300, vw: 1280, vh: 720, top: 0 },
      dmrunBoxCommitted: { x: 270, y: 210, width: 400, height: 300, vw: 1280, vh: 720, top: 0 },
      dmrunDragEnd: { x: 270, y: 210, offsetX: 80, offsetY: 16, fromParentStrip: true },
      generation: 21,
      geometrySequence: 1,
      geometryRevision: 2,
    });
    assert.deepEqual(downSeen, { screenX: 350, screenY: 226, clientX: 80, clientY: 16 });
    assert.deepEqual(upSeen, { screenX: 350, screenY: 226, clientX: 80, clientY: 16 });
  } finally {
    dom.window.close();
  }
}

// Parent { dmrunBlur: true } message blurs active iframe inputs and clears composing/walk state (#241).
{
  const dom = new JSDOM('<!doctype html><html><body><input id="say" type="text"></body></html>', {
    url: 'http://127.0.0.1:8390/browse',
  });
  try {
    const w = dom.window;
    const d = w.document;
    const posted = [];
    const parentStub = { postMessage: msg => posted.push(msg) };
    const winListeners = new Map();
    const sb = {
      EventTarget: class extends EventTarget {},
      URL,
      URLSearchParams,
      location: { href: 'about:srcdoc', assign() {}, replace() {} },
      document: d,
      Element: w.Element,
      screen: {},
      console: { log() {}, warn() {}, error() {} },
      parent: parentStub,
      frameElement: null,
      XMLHttpRequest: function () {},
      MouseEvent: w.MouseEvent,
      SubmitEvent: class extends Event {},
      HTMLFormElement: undefined,
      MutationObserver: undefined,
      setTimeout: (fn) => { fn(); return 1; },
      clearTimeout() {},
      requestAnimationFrame: (fn) => { fn(0); return 1; },
      navigation: undefined,
      addEventListener: (type, fn) => {
        if (!winListeners.has(type)) winListeners.set(type, []);
        winListeners.get(type).push(fn);
      },
      removeEventListener: () => {},
      dispatchEvent: () => true,
      __dmrunDocument: 22,
      __dmrunTgui: true,
      __dmrunBrowserIds: ['tgui_say'],
    };
    sb.XMLHttpRequest.prototype = xhrPrototype();
    sb.window = sb;
    vm.runInContext(match[1], vm.createContext(sb));

    const input = d.getElementById('say');
    input.focus();
    assert.equal(d.activeElement, input);
    d.dispatchEvent(new w.Event('compositionstart', { bubbles: true }));

    // Stale generation dmrunBlur must be ignored.
    for (const fn of winListeners.get('message') || []) {
      fn({ source: parentStub, data: { dmrunBlur: true, generation: 999 } });
    }
    assert.equal(d.activeElement, input);

    // Matching generation dmrunBlur blurs active input and clears composing so Alt walk works again.
    let blurCount = 0;
    const origBlur = input.blur.bind(input);
    input.blur = () => { blurCount++; origBlur(); };
    for (const fn of winListeners.get('message') || []) {
      fn({ source: parentStub, data: { dmrunBlur: true, generation: 22 } });
    }
    assert.equal(blurCount, 1);
    assert.notEqual(d.activeElement, input);

    // Verify composing was cleared by triggering Alt walk on body.
    posted.length = 0;
    const altEv = { key: 'Alt', code: 'AltLeft', repeat: false, defaultPrevented: false, isComposing: false, keyCode: 18, ctrlKey: false, metaKey: false, target: d.body, preventDefault() {} };
    for (const fn of winListeners.get('keydown') || []) fn(altEv);
    assert.ok(posted.some(m => m && m.dmrunWalk === true), 'dmrunBlur must clear composing so TGUI Alt walk works');
  } finally {
    dom.window.close();
  }
}

// Local /dmrun-storage-iframe rewrite & __dmrunStorageReq bridge must route
// TGUI iframe storage straight through window.hubStorage without colliding with
// TGUI's IFrameIndexedDbBackend.get(key) listener (`message.data.key === key`).
{
  const raw = '<!doctype html><html><head><meta id="tgui:storagecdn" content="https://cdn.example/iframe.html" /></head><body></body></html>';
  const prepared = prepareDocument(raw, { id: 'browseroutput', selfManaged: true, docked: 'chat' }, 41, 'scope-1', {});
  assert.ok(
    prepared.includes('<meta id="tgui:storagecdn" content="http://127.0.0.1/dmrun-storage-iframe?v=2" />'),
    `expected local storage iframe URL, got: ${prepared.slice(0, 400)}`,
  );
  const store = new Map([
    ['panel-settings', JSON.stringify({ theme: 'dark' })],
    ['chat-state', JSON.stringify({ version: 5, currentPageId: 'main' })],
  ]);
  const dom = new JSDOM(prepared, {
    url: 'http://127.0.0.1/',
    runScripts: 'dangerously',
    beforeParse(w) {
      w.parent = {
        postMessage(msg) {
          if (msg && msg.dmrunStorage) {
            const { id, op, key, value } = msg.dmrunStorage;
            let replyVal = null;
            if (op === 'get') replyVal = store.has(key) ? store.get(key) : null;
            else if (op === 'set') store.set(key, value);
            else if (op === 'remove') store.delete(key);
            else if (op === 'clear') store.clear();
            w.dispatchEvent(new w.MessageEvent('message', {
              source: w.parent,
              data: { dmrunStorageReply: { id, value: replyVal }, generation: 41 },
            }));
          }
        },
      };
    },
  });
  try {
    const replies = [];
    const tguiSaw = [];
    const childSource = { postMessage(msg) { replies.push(msg); } };
    // Simulate TGUI's IFrameIndexedDbBackend.get(key) listener registered after BRIDGE.
    dom.window.addEventListener('message', (ev) => {
      if (ev.source === childSource && ev.data && ev.data.key) {
        tguiSaw.push({ key: ev.data.key, value: ev.data.value });
      }
    });
    // New protocol (op/storageKey/storageValue — no `key` property).
    dom.window.dispatchEvent(new dom.window.MessageEvent('message', {
      source: childSource,
      data: { __dmrunStorageReq: true, id: 7, op: 'get', storageKey: 'panel-settings' },
    }));
    await new Promise(resolve => setImmediate(resolve));
    assert.deepEqual(JSON.parse(JSON.stringify(replies)), [{ __dmrunStorageReply: true, id: 7, value: { theme: 'dark' } }]);
    assert.deepEqual(tguiSaw, [], 'TGUI listener must never see __dmrunStorageReq messages');
    // Legacy cached iframe payload (`type`/`key`) must also be consumed via stopImmediatePropagation().
    dom.window.dispatchEvent(new dom.window.MessageEvent('message', {
      source: childSource,
      data: { __dmrunStorageReq: true, id: 8, type: 'get', key: 'chat-state' },
    }));
    await new Promise(resolve => setImmediate(resolve));
    assert.deepEqual(JSON.parse(JSON.stringify(replies[1])), { __dmrunStorageReply: true, id: 8, value: { version: 5, currentPageId: 'main' } });
    assert.deepEqual(tguiSaw, [], 'legacy __dmrunStorageReq with `key` must be stopped before TGUI sees it');
    dom.window.dispatchEvent(new dom.window.MessageEvent('message', {
      source: childSource,
      data: { __dmrunStorageReq: true, op: 'set', storageKey: 'telemetry', storageValue: { connections: [1] } },
    }));
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(store.get('telemetry'), '{"connections":[1]}');
    // Setting undefined removes the key instead of storing literal "undefined".
    dom.window.dispatchEvent(new dom.window.MessageEvent('message', {
      source: childSource,
      data: { __dmrunStorageReq: true, op: 'set', storageKey: 'telemetry', storageValue: undefined },
    }));
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(store.has('telemetry'), false);
    // byondstorage-migrated must not clutter hubStorage.
    dom.window.dispatchEvent(new dom.window.MessageEvent('message', {
      source: childSource,
      data: { __dmrunStorageReq: true, op: 'set', storageKey: 'byondstorage-migrated', storageValue: true },
    }));
    assert.equal(store.has('byondstorage-migrated'), false);
  } finally {
    dom.window.close();
  }
}

console.log('PASS browse bridge routing, callbacks, cookies, scripts, and error reporting');
