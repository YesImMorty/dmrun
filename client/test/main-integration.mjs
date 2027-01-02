// Drive the compiled entry point through socket messages and shell controls.
// The DOM records layout and iframe messages without creating a graphics context.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { runInNewContext } from 'node:vm';
import { JSDOM, VirtualConsole } from 'jsdom';
import { bindAnimation } from '../dist/scene-animation.js';
import { CameraFollow } from '../dist/game-feel.js';
import { GLCompositor } from '../dist/gl-compositor.js';
import { WebGPUCompositor } from '../dist/wgpu-compositor.js';
import { flatten, flattenState, icons, invalidateSpriteFrame, opFrameIndex, rawPixels, requestRawPixels } from '../dist/sprites.js';
import { computePlaneHitModes } from '../dist/view.js';
import { setLocale, text } from '../dist/shell.js';

class Element extends EventTarget {
  constructor(doc, tag) {
    super();
    this.ownerDocument = doc;
    doc.nodes?.push(this);
    this.tagName = tag.toUpperCase();
    this.style = { display: '', visibility: '' };
    this.dataset = {};
    this.children = [];
    this.attributes = new Map();
    const classes = new Set();
    this.classList = {
      add: name => classes.add(name),
      remove: name => { classes.delete(name); this.className = this.className?.split(' ').filter(c => c !== name).join(' '); },
      contains: name => classes.has(name) || !!this.className?.split(' ').includes(name),
      toggle: (name, force) => force ? classes.add(name) : classes.delete(name),
    };
    if (tag === 'iframe') {
      this.messages = [];
      this.contentWindow = { postMessage: data => this.messages.push(data) };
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
  get textContent() {
    if (this._text !== undefined) return this._text;
    if (this.children.length) return this.children.map(c => c.textContent ?? '').join('');
    return undefined;
  }
  set textContent(v) { this._text = v; }
  replaceWith(...nodes) {
    const parent = this.parentElement;
    if (!parent) return;
    const idx = parent.children.indexOf(this);
    if (idx < 0) return;
    this.parentElement = null;
    for (const node of nodes) {
      node.remove();
      node.parentElement = parent;
    }
    parent.children.splice(idx, 1, ...nodes);
  }
  contains(node) { return node === this || this.children.some(child => child.contains(node)); }
  get childElementCount() { return this.children.length; }
  get isConnected() { return this.ownerDocument.body.contains(this); }
  matches(selector) { return selector.startsWith('.') && this.classList.contains(selector.slice(1)); }
  replaceChildren(...nodes) { this.children = []; this.append(...nodes); }
  setAttribute(name, value) { this.attributes.set(name, value); }
  getAttribute(name) { return this.attributes.has(name) ? this.attributes.get(name) : null; }
  hasAttribute(name) { return this.attributes.has(name); }
  removeAttribute(name) { this.attributes.delete(name); }
  closest(selector) {
    if (selector === '#game') return this.id === 'game' ? this : this.parentElement?.closest(selector);
    if (this.id === 'cmd' && selector.includes('#cmd')) return this;
    if (this.tagName === 'IFRAME' && selector.includes('iframe')) return this;
    if (this.tagName === 'INPUT' && selector.includes('input')) return this;
    return null;
  }
  querySelector(selector) {
    const tag = selector.toUpperCase();
    for (const node of this.children) {
      if (node.tagName === tag || '.' + node.className === selector) return node;
      const child = node.querySelector(selector);
      if (child) return child;
    }
    return null;
  }
  querySelectorAll(selector) {
    const tags = selector.toUpperCase().split(', ');
    return this.children.flatMap(node => (tags.includes(node.tagName) || node.classList.contains(selector.slice(1)) && selector.startsWith('.') ? [node] : []).concat(node.querySelectorAll(selector)));
  }
  focus() { this.ownerDocument.activeElement = this; }
  getContext(kind) {
    assert.equal(kind, '2d');
    return { canvas: this, drawImage: (...args) => { this.imageDraw = args; } };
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

function page(t, skin) {
  const win = new EventTarget();
  const doc = new EventTarget();
  doc.nodes = [];
  const elements = new Map();
  class Input extends Element {}
  class Button extends Element {}
  const get = id => {
    if (!elements.has(id)) {
      const e = new Element(doc, id === 'view' ? 'canvas' : 'div');
      e.id = id;
      elements.set(id, e);
    }
    return elements.get(id);
  };
  Object.assign(doc, {
    defaultView: win, body: get('body'), head: get('head'), documentElement: get('html'),
    getElementById: get, hasFocus: () => true, createElement: tag => tag === 'input' ? new Input(doc, tag) :
      tag === 'button' ? new Button(doc, tag) : new Element(doc, tag),
    querySelector: selector => selector.includes('.modal') ? doc.body.querySelector('.modal') ??
      (selector.includes('#player-settings[open]') && get('player-settings').open ? get('player-settings') : null) : null,
    querySelectorAll: selector => {
      if (selector === '#side-tabs button') return get('side-tabs').children;
      if (selector === '[data-i18n]') return doc.nodes.filter(node => node.dataset.i18n);
      if (selector === '[data-localized-label]') return doc.nodes.filter(node => node.hasAttribute('data-localized-label'));
      return [];
    },
  });
  const data = new Map([['dmrun-settings.display', '{"renderer":"canvas","scaling":"fit"}']]);
  const storage = { getItem: k => data.get(k) ?? null, setItem: (k, v) => data.set(k, v), removeItem: k => data.delete(k) };
  class Socket {
    static OPEN = 1;
    readyState = 1;
    sent = [];
    closed = [];
    constructor(url) { this.url = url; }
    send(text) { this.sent.push(JSON.parse(text)); }
    receive(m) { this.onmessage({ data: JSON.stringify(m) }); }
    close(code, reason) { this.closed.push({ code, reason }); this.readyState = 3; }
  }
  class Observer { observe() {} }
  const intervals = new Map();
  const interval = (fn, ms) => { const id = intervals.size + 1; intervals.set(id, { fn, ms }); return id; };
  win.setInterval = interval;
  const globals = {
    window: win, document: doc, Element, HTMLElement: Element, HTMLInputElement: Input, HTMLButtonElement: Button, WebSocket: Socket,
    localStorage: storage, sessionStorage: storage, innerWidth: 800, innerHeight: 600,
    location: new URL('http://localhost/?autologin=Test'), ResizeObserver: Observer, MutationObserver: Observer,
    requestAnimationFrame: () => 1, setInterval: interval, clearInterval: id => intervals.delete(id),
    fetch: async url => {
      if (url === '/auth/config') return Response.json({ mode: 'legacy' });
      if (url === '/skin') return Response.json(await skin);
      return Response.json({ boot: 1 });
    },
  };
  for (const [key, value] of Object.entries(globals)) {
    const original = Object.getOwnPropertyDescriptor(globalThis, key);
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value });
    t.after(() => original ? Object.defineProperty(globalThis, key, original) : delete globalThis[key]);
  }
  for (const panel of ['map', 'chat', 'stat', 'verbs']) {
    const tab = new Element(doc, 'button');
    tab.dataset.panel = panel;
    get('side-tabs').append(tab);
  }
  get('stage').append(get('view-wrap'));
  get('game').append(get('stage'), get('side'));
  get('side').append(get('side-head'), get('side-tabs'), get('side-panes'));
  get('side-head').append(get('side-toggle'));
  get('side-panes').append(get('stat-pane'), get('chat-pane'));
  get('stat-pane').append(get('verbs'));
  get('chat-pane').append(get('out'));
  get('view-wrap').append(get('view'), get('maptext'));
  Object.assign(get('stage'), { clientWidth: 253, clientHeight: 290 });
  Object.assign(get('view'), { width: 100, height: 100 });
  const event = (target, type, fields = {}) => target.dispatchEvent(Object.assign(new Event(type, { cancelable: true }), fields));
  const frameMessage = (w, fields, generation = 1) =>
    event(win, 'message', { source: w.frame.contentWindow, data: { generation, ...fields } });
  return { win, get, storage, intervals, event, frameMessage };
}

function loadBrowseFrame(t, frame) {
  const sent = [];
  const virtualConsole = new VirtualConsole();
  const errors = [];
  virtualConsole.on('jsdomError', error => errors.push(error));
  const { window } = new JSDOM(frame.srcdoc, { runScripts: 'dangerously', virtualConsole,
    beforeParse: w => { w.postMessage = data => sent.push(data); } });
  t.after(() => window.close());
  return {
    window, sent, errors,
    deliver: (data, source = window) => window.dispatchEvent(new window.MessageEvent('message', { data, source })),
  };
}

test('game entry integrates the shell, iframe bridge and wire protocol', async t => {
  const skin = {
    windows: {
      mainwindow: { elems: [{ id: 'mainwindow', type: 'MAIN', macro: 'base_macro' }] },
      statwindow: { elems: [{ id: 'statbrowser', type: 'BROWSER', 'is-visible': 'false' }] },
      infowindow: { elems: [{ id: 'info', type: 'BROWSER', 'is-visible': 'true' }] },
      mapwindow: { elems: [{ id: 'map', type: 'MAP', 'font-family': 'Fusion Pixel 12px Mono zh_hans', 'font-size': '9',
        style: '.spess { font-family: Spess Font; -dm-text-outline: 1px #123; }' }] },
    },
    macros: {
      base_macro: { elems: [
        { id: 'asaymacro', name: 'CTRL+T', command: 'asay' },
        { name: 'Any', command: '.keydown [[*]]' },
        { name: 'Any+UP', command: '.keyup [[*]]' },
        { id: 'paused', name: 'P', command: 'pause', 'is-disabled': 'true' },
      ] },
      input_box_macro: { elems: [] },
    },
    menus: {},
  };
  const skinResponse = Promise.withResolvers();
  const { win, get, storage, intervals, event, frameMessage } = page(t, skinResponse.promise);
  await import('../dist/main.js');
  const game = win.dmrun;
  let ws = game.ws;
  ws.onopen();
  const key = (action, key, code, mods = {}) => event(win, 'key' + action, { key, code, ...mods });
  const press = (name, code, mods) => {
    const before = ws.sent.length;
    key('down', name, code, mods);
    key('up', name, code, mods);
    return ws.sent.slice(before);
  };
  const winset = (control, params) => ws.receive({ t: 'winset', control, params });
  const commands = (...lines) => lines.map(text => ({ t: 'command', text }));

  await t.test('cold-login status windows mount regardless of skin and browse arrival order', async () => {
    const browse = (id, html) => ws.receive({ t: 'browse', options: `window=${id};file=panel.html;titlebar=0`, html });
    ws.receive({ t: 'verbs', list: ['Look', 'Say'] });
    browse('statwindow.statbrowser', '<div class="stat-container">Status</div>');
    assert.equal(game.windows.size, 0);
    skinResponse.resolve(skin);
    await new Promise(resolve => setImmediate(resolve));

    const stat = game.windows.get('statbrowser');
    assert.equal(stat.box.parentElement, get('stat-pane'));
    assert.equal(stat.box.style.display, 'none');
    assert.equal(get('verbs').childElementCount, 2);
    assert.match(stat.frame.srcdoc, /class="stat-container"/);
    frameMessage(stat, { dmrunDocumentLoaded: 1 });
    assert.equal(get('game').dataset.panel, 'stat');
    assert.equal(stat.box.style.display, '');
    assert.equal(get('verbs').style.display, 'none');
    assert.ok(!ws.sent.some(packet => packet.href?.includes('reload_statbrowser')));
    browse('statbrowser', '');
    assert.equal(get('verbs').style.display, '');

    get('side-tabs').children.find(tab => tab.dataset.panel === 'map').onclick();
    winset('infowindow.info', 'is-visible=false');
    browse('info', '<p>Custom status</p>');
    const info = game.windows.get('info');
    assert.equal(info.box.parentElement, get('stat-pane'));
    frameMessage(info, { dmrunDocumentLoaded: 1 });
    assert.equal(info.box.style.display, 'none');
    winset('infowindow.info', 'is-visible=true');
    assert.equal(info.box.style.display, '');
    assert.equal(get('game').dataset.panel, 'map');
    assert.equal(get('verbs').style.display, 'none');
    browse('info', '');
  });

  await t.test('the active MAP control supplies font defaults and authored outline CSS', () => {
    const css = get('head').querySelector('style').textContent;
    assert.match(css, /#maptext\{font-family: "Fusion Pixel 12px Mono zh_hans"; font-size: 9pt\}/);
    assert.match(css, /#maptext \.spess.*-webkit-text-stroke: 1px #123; paint-order: stroke fill/);
    assert.match(css, /#out \.spess/);
  });

  await t.test('Goon macros start on /skin load and follow edits and main-window switching', () => {
    get('view').focus();
    assert.equal(game.input.gameMode, 'macros');
    assert.equal(get('input-mode').textContent, 'Game macros');
    assert.deepEqual(press('w', 'KeyW'), commands('.keydown W', '.keyup W'));
    assert.deepEqual(press('t', 'KeyT', { ctrlKey: true }), commands('asay', '.keyup T'));
    assert.deepEqual(press('p', 'KeyP'), commands('.keydown P', '.keyup P'));
    winset('base_macro.paused', 'is-disabled=false;command=unpause');
    assert.deepEqual(press('p', 'KeyP'), commands('unpause', '.keyup P'));
    winset('base_macro.paused', 'is-disabled=true');
    assert.equal(game.winget('base_macro.paused', ['is-disabled'])['is-disabled'], true);
    winset('mainwindow', 'macro="input_box_macro"');
    assert.equal(game.input.gameMode, 'map');
    assert.equal(get('input-mode').textContent, 'Map');
    assert.deepEqual(press('p', 'KeyP'), []);

    winset('base_macro.asaymacro', 'command=staff-chat');
    assert.deepEqual(press('t', 'KeyT', { ctrlKey: true }), []);
    winset('mainwindow', 'macro=base_macro');
    assert.equal(game.input.gameMode, 'macros');
    assert.equal(get('input-mode').textContent, 'Game macros');
    assert.deepEqual(press('t', 'KeyT', { ctrlKey: true }), commands('staff-chat', '.keyup T'));
  });

  await t.test('SPLURT-zh erases runtime macros through the wire and runs the preserved Shift commands', () => {
    ws.receive({ t: 'skin', skin: {
      windows: { mainwindow: { elems: [{ id: 'mainwindow', type: 'MAIN', macro: 'default' }] } },
      macros: { default: { elems: [
        { id: 'Shift', name: 'SHIFT', command: '.winset :map.right-click=false\nKeyDown Shift [[map.mouse-pos]] [[map.size]]' },
        { id: 'ShiftUp', name: 'SHIFT+UP', command: '.winset "default.Shift.is-disabled=false ? map.right-click=true"\nKeyUp Shift [[map.mouse-pos]] [[map.size]]' },
      ] } },
    } });
    assert.equal(game.input.gameMode, 'map');
    winset('default-[0x1]', 'parent=default;name=Any;command="KeyDown [[*]]\r\n \r\nsecond-line"');
    winset('default-[0x2]', 'parent=default;name=Any+UP;command=KeyUp [[*]]');
    assert.equal(game.input.gameMode, 'macros');
    assert.deepEqual(press('w', 'KeyW'), commands('KeyDown W', 'second-line', 'KeyUp W'));
    for (const [name, alt] of [['a','AltLeft'], ['s','AltRight'], ['w','AltLeft'], ['d','AltRight']]) {
      const beforeWalk = ws.sent.length;
      key('down', 'Alt', alt, { altKey: true });
      const letter = name.toUpperCase();
      key('down', name === 'a' ? 'Dead' : name, 'Key'+letter, { altKey: true });
      key('down', name, 'Key'+letter, { altKey: true, repeat: true });
      key('up', name, 'Key'+letter, { altKey: true });
      key('up', 'Alt', alt);
      assert.deepEqual(ws.sent.slice(beforeWalk), commands('KeyDown Alt', 'second-line', 'KeyDown '+letter, 'second-line', 'KeyUp '+letter, 'KeyUp Alt'));
    }
    ws.receive({ t: 'winget', id: 50, controls: ['default'], props: ['children'] });
    assert.deepEqual(ws.sent.at(-1), {
      t: 'winget_reply', id: 50, values: { 'default.children': 'Shift;ShiftUp;default-[0x1];default-[0x2]' },
    });
    ws.receive({ t: 'winget', id: 51, controls: ['default.*'], props: ['command'] });
    const wildcard = new URLSearchParams(ws.sent.at(-1).values['default.*.command']);
    const ids = [...wildcard.keys()].map(key => key.split('.').slice(0, 2).join('.'));
    assert.deepEqual(ids, ['default.Shift', 'default.ShiftUp', 'default.default-[0x1]', 'default.default-[0x2]']);
    const erase = ids.filter(id => !['default.Shift', 'default.ShiftUp'].includes(id));
    winset('', erase.map((id, i) => `${id}.parent=${i === 0 ? 'null' : 'none'}`).join(';'));
    assert.equal(game.skinWinget('default', 'children'), 'Shift;ShiftUp');
    assert.equal(game.input.gameMode, 'map');

    const before = ws.sent.length;
    key('down', 'Shift', 'ShiftLeft', { shiftKey: true });
    assert.equal(game.skinWinget('map', 'right-click'), 'false');
    key('up', 'Shift', 'ShiftLeft');
    assert.equal(game.skinWinget('map', 'right-click'), 'true');
    assert.deepEqual(ws.sent.slice(before), commands('KeyDown Shift 0 0 100 100', 'KeyUp Shift 0 0 100 100'));

    winset('default-[0x1]', 'parent=default;name=Any;command=.keydown [[*]]');
    assert.equal(game.input.gameMode, 'macros');
    assert.deepEqual(press('w', 'KeyW'), commands('.keydown W'));
    winset('default.default-[0x1]', 'parent=""');
    assert.equal(game.input.gameMode, 'map');
    ws.receive({ t: 'skin', skin: { windows: {} } });
  });

  await t.test('Escape runs the SPLURT-zh menu command and calls update in the browser document', st => {
    // The Menu button command from SPLURT-zh/interface/skin.dmf, also used by SSinput for Escape.
    const menu = String.raw`".winset \"mapwindow.escape_menu.is-visible=true?mapwindow.escape_menu.is-visible=false:mapwindow.escape_menu.is-visible=true\"\n.output mapwindow.escape_menu:update %7B%22type%22%3A%22toggle%22%2C%22payload%22%3Anull%7D"`;
    ws.receive({ t: 'skin', skin: {
      windows: { mapwindow: { elems: [
        { id: 'mapwindow', type: 'MAIN', size: '640x480', macro: 'default' }, { id: 'map', type: 'MAP' },
        { id: 'escape_menu', type: 'BROWSER', pos: '0,0', size: '640x480', anchor1: '0,0', anchor2: '100,100', 'is-visible': 'false' },
      ] } },
      macros: { default: { elems: [{ id: 'menu', name: 'eScApE', command: menu }] } },
    } });
    const control = 'MapWindow.Escape_Menu';
    assert.equal(game.skinWinget(control, 'is-visible'), 'false');
    ws.receive({ t: 'browse', options: 'window=mapwindow.escape_menu;file=escape_menu.html;titlebar=0',
      html: '<script>window.received = []; function update(value) { window.received.push(value); }</script>' });
    const menuWindow = game.windows.get('escape_menu');
    const errors = [];
    const console = new VirtualConsole();
    console.on('jsdomError', error => errors.push(error));
    const frame = new JSDOM(menuWindow.frame.srcdoc, { runScripts: 'dangerously', virtualConsole: console });
    st.after(() => frame.window.close());
    const deliver = () => {
      const data = menuWindow.frame.messages.at(-1);
      frame.window.dispatchEvent(new frame.window.MessageEvent('message', { data, source: frame.window }));
    };
    get('view').focus();
    assert.deepEqual(press('Escape', 'Escape'), []);
    assert.equal(game.skinWinget(control, 'is-visible'), 'true');
    assert.equal(menuWindow.box.classList.contains('overlay-blur'), true);
    assert.ok(!menuWindow.frame.messages.some(message => message.dmrunOutput));
    frameMessage(menuWindow, { dmrunDocumentLoaded: 1 });
    deliver();
    assert.deepEqual(Array.from(frame.window.received), ['{"type":"toggle","payload":null}']);
    assert.deepEqual(errors, []);

    winset('default.menu', 'parent=null');
    winset('runtime-escape', `parent=default;name=EscAPE;command=${menu.slice(0, -1)}\\nReset-Held-Keys"`);
    get('player-settings').open = true;
    assert.deepEqual(press('Escape', 'Escape'), []);
    assert.equal(game.skinWinget(control, 'is-visible'), 'true');
    get('player-settings').open = false;
    assert.deepEqual(press('Escape', 'Escape'), commands('Reset-Held-Keys'));
    deliver();
    assert.equal(game.skinWinget(control, 'is-visible'), 'false');
    assert.equal(menuWindow.box.classList.contains('overlay-blur'), false);
    assert.equal(frame.window.received.length, 2);

    press('Escape', 'Escape');
    frameMessage(menuWindow, { dmrunEscape: true }, 2);
    assert.equal(game.skinWinget(control, 'is-visible'), 'true');
    frameMessage(menuWindow, { dmrunEscape: true });
    deliver();
    assert.equal(game.skinWinget(control, 'is-visible'), 'false');
    assert.equal(frame.window.received.length, 3);
    game.runCommand('.output mapwindow.escape_menu:update a & b+c');
    deliver();
    assert.equal(frame.window.received.at(-1), 'a & b+c');
    game.closeWindow('escape_menu');
    assert.equal(menuWindow.box.isConnected, false);
    ws.receive({ t: 'skin', skin: { windows: {} } });
  });

  await t.test('a winset-created lobby browser fills the map area while its CHILD shows the lobby pane', () => {
    ws.receive({ t: 'skin', skin: { windows: {
      mainwindow: { elems: [{ id: 'mainwindow', type: 'MAIN', 'is-default': 'true' }, { id: 'split', type: 'CHILD', left: 'mapwindow', right: 'info' }] },
      mapwindow: { elems: [
        { id: 'mapwindow', type: 'MAIN', size: '640x480', 'is-pane': 'true' },
        { id: 'map_lobby_selector', type: 'CHILD', anchor1: '0,0', anchor2: '100,100', left: 'lobby_screen' },
      ] },
      map_screen: { elems: [{ id: 'map_screen', type: 'MAIN', size: '640x480', 'is-pane': 'true' }, { id: 'map', type: 'MAP' }] },
      lobby_screen: { elems: [{ id: 'lobby_screen', type: 'MAIN', size: '640x480', 'is-pane': 'true' }] },
    } } });
    winset('lobby_menu', 'parent=');
    winset('lobby_menu', 'parent=lobby_screen&type=BROWSER&pos=0%2C0&size=640x480&anchor1=0%2C0&anchor2=100%2C100');
    const lobby = game.windows.get('lobby_menu');
    assert.equal(lobby.box.parentElement, get('overlays'));
    assert.equal(game.shown(lobby), false);
    ws.receive({ t: 'browse', options: 'window=lobby_menu', html: '<div>LOBBY</div>' });
    assert.equal(game.shown(lobby), true);
    winset('mapwindow.map_lobby_selector', 'left=map_screen');
    assert.equal(game.shown(lobby), false);
    winset('mapwindow.map_lobby_selector', 'left=lobby_screen');
    assert.equal(game.shown(lobby), true);
    winset('lobby_menu', 'parent=');
    assert.equal(game.windows.has('lobby_menu'), false);
    assert.equal(lobby.box.isConnected, false);
    ws.receive({ t: 'skin', skin: { windows: {} } });
  });

  await t.test('T opens and focuses the preloaded TGUI Say browser through either skin name', async st => {
    const open = encodeURIComponent(JSON.stringify({ type: 'open', payload: { channel: 'Say' } }));
    ws.receive({ t: 'skin', skin: {
      windows: {
        mainwindow: { elems: [{ id: 'mainwindow', type: 'MAIN', macro: 'speech' }] },
        tgui_say: { elems: [
          { id: 'tgui_say', type: 'MAIN', 'is-visible': 'false', size: '231x30' },
          { id: 'browser', type: 'BROWSER', size: '231x30' },
        ] },
        preview: { elems: [{ id: 'preview', type: 'MAIN' }, { id: 'browser', type: 'BROWSER' }] },
      },
      macros: { speech: { elems: [{ name: 'T', command: `.output tgui_say.browser:update ${open}` }] } },
    } });
    ws.receive({ t: 'browse', options: 'window=tgui_say;file=tgui_say.html;titlebar=0', html: `
      <script>
        function update(payload) {
          window.speech = JSON.parse(payload);
          BYOND.winset('tgui_say.browser', { pos: '170,230', size: '231x42', isVisible: true, focus: true });
        }
      </script>` });
    const say = game.findWindow('tgui_say');
    assert.ok(say);
    assert.equal(game.findWindow('TGUI_SAY.Browser'), say);
    assert.equal(game.findWindow('preview.browser'), undefined);
    assert.equal(game.shown(say), false);
    const frame = loadBrowseFrame(st, say.frame);
    get('view').focus();
    press('t', 'KeyT');
    assert.ok(!say.frame.messages.some(m => m.dmrunOutput));
    frameMessage(say, { dmrunDocumentLoaded: 1 });
    frame.deliver(say.frame.messages.find(m => m.dmrunOutput));
    assert.deepEqual(JSON.parse(JSON.stringify(frame.window.speech)), { type: 'open', payload: { channel: 'Say' } });
    frameMessage(say, frame.sent.find(m => m.dmrunCall?.startsWith('byond://winset')));
    await new Promise(resolve => setTimeout(resolve, 0));
    assert.equal(document.activeElement, say.frame);
    const geometry = { pos: { x: 170, y: 230 }, size: { x: 231, y: 42 }, 'is-visible': true, focus: true };
    for (const control of ['tgui_say', 'tgui_say.browser']) {
      assert.deepEqual(game.winget(control, Object.keys(geometry)), geometry);
      assert.equal(game.skinWinget(control, 'pos'), '170,230');
    }
    assert.deepEqual(frame.errors, []);
    ws.receive({ t: 'browse', options: 'window=tgui_say.browser', html: '' });
    assert.equal(game.findWindow('tgui_say'), undefined);
  });

  await t.test('Goon and tgui ready Topics reveal only the current docked document', () => {
    const ready = '?action=ehjax&type=datum&datum=chatOutput&proc=doneLoading';
    for (const [id, field, href] of [
      ['browseroutput', 'dmrunTopic', ready], ['statbrowser', 'dmrunCall', 'byond://?tgui=1&type=ready'],
    ]) {
      const browse = html => ws.receive({ t: 'browse', options: 'window=' + id, html });
      const fallback = get(id === 'statbrowser' ? 'verbs' : 'out');
      browse('<html>first</html>');
      const firstFrame = game.windows.get(id).frame;
      browse('<html>second</html>');
      const w = game.windows.get(id);
      assert.notEqual(w.frame, firstFrame);
      assert.equal(firstFrame.parentElement, null);
      assert.equal(w.frame.parentElement, w.box);
      frameMessage(w, { [field]: href }, 1);
      frameMessage({ frame: { contentWindow: {} } }, { [field]: href }, 2);
      assert.equal(w.box.style.display, 'none');
      const before = ws.sent.length;
      frameMessage(w, { [field]: href }, 2);
      assert.deepEqual(ws.sent.slice(before), [{ t: 'topic', href: href.replace('byond://', '') }]);
      assert.equal(w.box.style.display, '');
      assert.equal(fallback.style.display, 'none');
      browse('');
      assert.equal(fallback.style.display, '');
    }
  });

  await t.test('TGUI CommandBar replaces the fallback and legacy input uses one set of aliases', async st => {
    ws.receive({ t: 'skin', skin: { windows: {
      output_browser: { elems: [{ id: 'output_browser', type: 'MAIN' }, { id: 'browseroutput', type: 'BROWSER' }] },
      inputwindow: { elems: [{ id: 'inputwindow', type: 'MAIN', 'is-pane': 'true' }, { id: 'input', type: 'INPUT' }] },
      entry: { elems: [{ id: 'entry', type: 'MAIN' }, { id: 'field', type: 'INPUT' }] },
    } } });
    const input = get('cmd'), bar = get('cmdbar');
    assert.equal(bar.hidden, false);
    winset('inputwindow.input', 'command=say');
    winset('input', 'text=Power restored;focus=true');
    assert.equal(document.activeElement, input);
    assert.equal(game.skinWinget('input', 'command'), 'say');
    assert.deepEqual(game.winget('inputwindow.input', ['text', 'focus']), { text: 'Power restored', focus: true });
    const before = ws.sent.length;
    event(input, 'keydown', { key: 'Enter' });
    assert.deepEqual(ws.sent.slice(before), commands('say Power restored'));
    assert.equal(game.skinWinget('inputwindow.input', 'text'), '');
    winset('entry', 'is-visible=true');
    assert.equal(bar.hidden, true);
    winset('entry.field', 'is-visible=false');
    assert.equal(bar.hidden, false);

    ws.receive({ t: 'browse', options: 'window=output_browser', html: '<main>Chat <input class="CommandBar__input"></main>' });
    const chat = game.findWindow('output_browser.browseroutput');
    const frame = loadBrowseFrame(st, chat.frame);
    assert.equal(chat.docked, 'chat');
    assert.equal(bar.hidden, false);
    frameMessage(chat, { dmrunCall: 'byond://?tgui=1&type=ready' }, 2);
    assert.equal(bar.hidden, false);
    await Promise.resolve();
    frameMessage(chat, frame.sent.findLast(m => m.dmrunCommandInput));
    assert.equal(bar.hidden, false, 'The panel remains hidden until it is ready');
    frameMessage(chat, { dmrunCall: 'byond://?tgui=1&type=ready' });
    assert.equal(bar.hidden, true);
    const command = frame.window.document.querySelector('input');
    command.remove();
    await Promise.resolve();
    frameMessage(chat, frame.sent.findLast(m => m.dmrunCommandInput === false));
    assert.equal(bar.hidden, false);
    frame.window.document.querySelector('main').append(command);
    await Promise.resolve();
    frameMessage(chat, frame.sent.findLast(m => m.dmrunCommandInput));
    assert.equal(bar.hidden, true);
    winset('output_browser.browseroutput', 'is-visible=false');
    assert.equal(bar.hidden, false);
    assert.deepEqual(frame.errors, []);
    winset('browseroutput', 'is-visible=true');
    assert.equal(bar.hidden, true);
    ws.receive({ t: 'browse', options: 'window=output_browser', html: '' });
    assert.equal(bar.hidden, false);
    winset('input', 'command=!Look');
    assert.equal(game.skinWinget('inputwindow.input', 'command'), '');
    assert.equal(game.skinWinget('inputwindow.input', 'text'), 'Look');
  });

  await t.test('Paradise output_browser.chat_panel docks into #chat-pane, hides fallback #out, and toggles via legacy_output_selector', () => {
    ws.receive({ t: 'skin', skin: { windows: {
      outputwindow: { elems: [{ id: 'outputwindow', type: 'MAIN', 'is-pane': 'true' }, { id: 'legacy_output_selector', type: 'CHILD', left: 'output_legacy' }] },
      output_legacy: { elems: [{ id: 'output_legacy', type: 'MAIN', 'is-pane': 'true' }, { id: 'output', type: 'OUTPUT', 'is-default': 'true' }] },
      output_browser: { elems: [{ id: 'output_browser', type: 'MAIN', pos: '0,0', size: '640x456', 'is-pane': 'true' }, { id: 'chat_panel', type: 'BROWSER', pos: '0,0', size: '640x456' }] },
    } } });
    const out = get('out');
    const framelessBar = get('frameless-actions');
    ws.receive({ t: 'browse', options: 'window=chat_panel;file=tgui-panel.html;size=640x456', html: '<main>Paradise Chat</main>' });
    const chat = game.findWindow('output_browser.chat_panel');
    assert.ok(chat);
    assert.equal(chat.docked, 'chat');
    assert.equal(chat.box.parentElement, get('chat-pane'));
    assert.equal(framelessBar.hidden, true);
    assert.equal(out.style.display, '');
    frameMessage(chat, { dmrunCall: 'byond://?tgui=1&window_id=chat_panel&type=ready' });
    assert.equal(chat.box.style.display, '');
    assert.equal(out.style.display, 'none');
    assert.equal(framelessBar.hidden, true);
    // Switching Paradise's CHILD selector back to output_legacy restores #out and back to output_browser re-docks fancy chat.
    winset('outputwindow.legacy_output_selector', 'left=output_legacy');
    assert.equal(out.style.display, '');
    winset('outputwindow.legacy_output_selector', 'left=output_browser');
    assert.equal(out.style.display, 'none');
    ws.receive({ t: 'browse', options: 'window=chat_panel', html: '' });
    assert.equal(out.style.display, '');
  });

  await t.test('floating windows share focus, retain minimized documents and detach submaps', () => {
    game.browse('window=a;size=250x120', 'a');
    game.browse('window=b;size=230x110', 'b');
    const a = game.windows.get('a'), b = game.windows.get('b');
    assert.ok(+a.box.style.zIndex < +b.box.style.zIndex);
    frameMessage(a, { dmrunFocus: true });
    assert.ok(+a.box.style.zIndex > +b.box.style.zIndex);
    const frame = a.frame;
    game.winset('a', { 'is-minimized': 'true', 'can-resize': 'false' });
    assert.equal(game.winget('a', ['is-minimized'])['is-minimized'], true);
    assert.equal(a.box.style.visibility, 'hidden');
    assert.equal(a.frame.parentElement, a.box);
    a.restoreButton.onclick();
    assert.equal(a.box.style.visibility, '');
    assert.equal(a.frame, frame);
    for (const parent of ['none', 'null', '']) {
      game.winset('map-child', { parent: 'a', type: 'map', size: '32x32' });
      const sub = game.subMaps.get('map-child');
      game.winset('map-child', { parent });
      assert.equal(sub.canvas.parentElement, null);
      assert.ok(!game.subMaps.has('map-child'));
      game.winset('browser-child', { parent: 'mapwindow', type: 'browser' });
      game.winset('browser-child', { parent });
      assert.ok(!game.windows.has('browser-child'));
    }
    game.browse('window=tgui-window-1;file=tgui;size=250x100', 'content');
    const tg = game.windows.get('tgui-window-1');
    game.winset(tg.id, { 'is-visible': 'true', 'is-minimized': 'true', pos: '900,400', size: '210x109' });
    assert.equal(tg.box.style.left, '590px');
    assert.equal(tg.frame.style.width, '210px');
    assert.equal(game.floating.isMinimized(tg.id), false);

    game.browse('window=geometry;size=230x180', 'fixture');
    game.floating.move('geometry', 40, 60);
    game.floating.resize('geometry', 'se', 35, 15);
    const moved = game.floating.getBounds('geometry');
    game.browse('window=geometry;size=230x180', 'repeat fixture');
    assert.deepEqual(game.floating.getBounds('geometry'), moved);
    game.closeWindow('geometry');
    game.browse('window=geometry;size=230x180', 'reopened fixture');
    assert.notDeepEqual(game.floating.getBounds('geometry'), moved);
    game.closeWindow('geometry');
  });

  await t.test('top toolbar center-windows button and contextual frameless-actions bar manage open floating windows', () => {
    const html = readFileSync(new URL('../index.html', import.meta.url), 'utf8');
    assert.match(html, /id="frameless-actions"/);
    assert.match(html, /id="btn-center-windows"/);
    const w = game.windows.get('tgui-window-1');
    const centerBtn = get('btn-center-windows');
    const bar = get('frameless-actions');
    const fTitle = get('frameless-title');
    const fCenter = get('frameless-center');
    const fMin = get('frameless-minimize');
    const fClose = get('frameless-close');
    game.floating.focus(w.id);
    assert.equal(centerBtn.disabled, false);
    assert.equal(bar.hidden, false);
    assert.equal(fTitle.textContent, w.title || w.id);
    assert.equal(fClose.hidden, true, 'selfManaged TGUI windows hide direct close in frameless bar');

    // Open a second floating popup (tgui_say), drag both away from center, then center all with one click.
    const say = game.createWindow('tgui_say', 'tgui_say', false, { size: '240x80', titlebar: 'false' }, true, true);
    game.floating.setBounds(w.id, { x: 420, y: 310, width: 300, height: 200 });
    game.floating.setBounds(say.id, { x: 460, y: 360, width: 240, height: 80 });
    const beforeTgui = game.floating.getBounds(w.id);
    const beforeSay = game.floating.getBounds(say.id);
    centerBtn.onclick();
    assert.notDeepEqual(game.floating.getBounds(w.id), beforeTgui);
    assert.notDeepEqual(game.floating.getBounds(say.id), beforeSay);
    game.closeWindow(say.id);

    // Minimizing and restoring a TGUI window via #frameless-actions still preserves its iframe and focus handling.
    game.floating.focus(w.id);
    fMin.onclick();
    assert.equal(w.box.style.visibility, 'hidden');
    assert.equal(w.frame.parentElement, w.box);
    w.restoreButton.onclick();
    assert.equal(game.floating.activeId, w.id);
    assert.equal(document.activeElement, w.frame);
    game.floating.setBounds(w.id, { x: 420, y: 310, width: 300, height: 200 });
    const movedAgain = game.floating.getBounds(w.id);
    fCenter.onclick();
    assert.notDeepEqual(game.floating.getBounds(w.id), movedAgain);
    game.winset(w.id, { 'can-minimize': 'false' });
    assert.equal(fMin.hidden, true);
    assert.equal(game.floating.minimize(w.id, true), false);
    assert.equal(game.floating.isMinimized(w.id), false);
    game.winset(w.id, { 'can-minimize': 'true' });

    const custom = game.createWindow('frameless-fixture', 'Fixture', false);
    game.winset(custom.id, { 'on-close': '.closed', 'can-close': 'false' });
    assert.equal(custom.canClose, false);
    assert.equal(fClose.hidden, true);
    game.winset(custom.id, { 'can-close': 'true' });
    assert.equal(custom.canClose, true);
    assert.equal(fClose.hidden, false);
    fClose.onclick();
    assert.deepEqual(ws.sent.at(-1), { t: 'command', text: '.closed' });
    assert.ok(!game.windows.has(custom.id));
  });

  await t.test('empty-iframe map-only submap popups never steal focus and clip overhanging sprites on opaque background (#198-1, #198-6)', async st => {
    const view = get('view');
    view.focus();
    // Register popupwindow in skin (even with can-resize=false as in TG/SPLURT skin.dmf),
    // winclone it for an AI 1984 camera popup (no browse HTML), and verify free resizing scales the submap canvas.
    game.skin = {
      windows: {
        popupwindow: {
          elems: [{ id: 'popupwindow', type: 'MAIN', title: '1984 Camera', size: '224x224', titlebar: 'true', 'can-resize': 'false' }],
        },
      },
    };
    game.winclone('popupwindow', 'camera_1984');
    const popup = game.windows.get('camera_1984');
    assert.ok(popup);
    game.winset('camera_1984.map', { parent: 'camera_1984', type: 'map', size: '224x224', 'background-color': '#101418' });
    game.winset('camera_1984', { 'is-visible': 'true', focus: 'true' });
    await new Promise(resolve => setTimeout(resolve, 0));
    // Must NEVER auto-focus the empty about:blank iframe; focus remains on map view.
    assert.equal(document.activeElement, view);
    assert.equal(popup.box.dataset.mapOnly, '1');
    assert.equal(popup.frame.tabIndex, -1);
    assert.equal(popup.frame.style.pointerEvents, 'none');
    assert.ok(popup.box.children.some(c => c.dataset?.resizeEdge === 'se'), 'map-only popup must enable resize handles even when popupwindow skin has can-resize=false');

    // Verify drawSubMaps paints opaque background, ignores firealarm px=+26 overhang for bounds, and clips viewport.
    const floorPath = 'submap-floor-198.dmi';
    const alarmPath = 'submap-alarm-198.dmi';
    icons.set(floorPath, { img: { width: 32, height: 32 }, meta: { w: 32, h: 32, cols: 1, states: { '': { o: 0, f: 1, d: 1 } } } });
    icons.set(alarmPath, { img: { width: 32, height: 32 }, meta: { w: 32, h: 32, cols: 1, states: { '': { o: 0, f: 1, d: 1 } } } });
    st.after(() => { icons.delete(floorPath); icons.delete(alarmPath); });
    const sub = game.subMaps.get('camera_1984.map');
    assert.ok(sub);
    assert.equal(sub.background, '#101418');
    const opsLog = [];
    const mockCtx = {
      fillStyle: '',
      globalAlpha: 1,
      globalCompositeOperation: 'source-over',
      imageSmoothingEnabled: false,
      clearRect: (...a) => opsLog.push(['clearRect', ...a]),
      fillRect(...a) { opsLog.push(['fillRect', this.fillStyle, ...a]); },
      setTransform: (...a) => opsLog.push(['setTransform', ...a]),
      save: () => opsLog.push(['save']),
      restore: () => opsLog.push(['restore']),
      beginPath: () => opsLog.push(['beginPath']),
      rect: (...a) => opsLog.push(['rect', ...a]),
      clip: () => opsLog.push(['clip']),
      drawImage: () => opsLog.push(['drawImage']),
    };
    sub.canvas.width = 224;
    sub.canvas.height = 224;
    sub.canvas.getContext = () => mockCtx;
    game.subOps = new Map([[
      'camera_1984.map',
      [
        { id: 1, icon: floorPath, state: '', dir: 2, plane: 0, layer: 2, sub: 0, seq: 0, tx: 0, ty: 0, px: 0, py: 0, alpha: 1, colors: [], blend: 0, abs: [0, 0], mo: 1, screen: true },
        { id: 2, icon: floorPath, state: '', dir: 2, plane: 0, layer: 2, sub: 0, seq: 1, tx: 0, ty: 0, px: 0, py: 0, alpha: 1, colors: [], blend: 0, abs: [192, 192], mo: 1, screen: true },
        { id: 3, icon: alarmPath, state: '', dir: 2, plane: 0, layer: 4, sub: 0, seq: 2, tx: 0, ty: 0, px: 26, py: 0, alpha: 1, colors: [], blend: 0, abs: [192, 96], mo: 1, screen: true },
      ],
    ]]);
    game.drawSubMaps(0);
    assert.ok(opsLog.some(e => e[0] === 'fillRect' && e[1] === '#101418' && e[4] === 224 && e[5] === 224), 'fills opaque background');
    // Scale must be 1.0 (224 / 224), NOT shrunk to 224 / 256 due to firealarm px=+26!
    assert.ok(opsLog.some(e => e[0] === 'setTransform' && e[1] === 1 && e[4] === 1 && e[5] === 0 && e[6] === 0), 'tight 7x7 scale=1 transform');
    assert.ok(opsLog.some(e => e[0] === 'rect' && e[1] === 0 && e[2] === 0 && e[3] === 224 && e[4] === 224), 'clips to camera viewport');
    assert.ok(opsLog.some(e => e[0] === 'clip'), 'applies viewport clip');
    assert.equal(opsLog.filter(e => e[0] === 'save').length, opsLog.filter(e => e[0] === 'restore').length, 'balanced save/restore');
    // Dragging the SE resize handle must scale the submap canvas dynamically (both growing and shrinking).
    game.floating.resize('camera_1984', 'se', 112, 112);
    assert.equal(sub.canvas.width, 336);
    assert.equal(sub.canvas.height, 336);
    assert.equal(sub.canvas.style.width, '336px');
    assert.equal(sub.canvas.style.height, '336px');
    opsLog.length = 0;
    game.drawSubMaps(0);
    assert.ok(opsLog.some(e => e[0] === 'setTransform' && Math.abs(e[1] - 1.5) < 1e-6 && Math.abs(e[4] - 1.5) < 1e-6), 'submap scales smoothly to 1.5x when enlarged');
    game.floating.resize('camera_1984', 'se', -168, -168);
    assert.equal(sub.canvas.width, 168);
    assert.equal(sub.canvas.height, 168);
    game.closeWindow('camera_1984');
  });

  await t.test('AI multicam popups cap initial size to <=50% main map, allow compact resize, click-through with control, smooth mob glide, and snap remote AI eye jumps (#264, #238)', async st => {
    const view = get('view');
    const prevViewRect = view.getBoundingClientRect;
    view.getBoundingClientRect = () => ({ left: 0, top: 0, width: 720, height: 720, right: 720, bottom: 720 });
    const floorPath = 'submap-floor-264.dmi';
    const mobPath = 'submap-mob-264.dmi';
    const floorImg = { width: 32, height: 32, naturalWidth: 32, naturalHeight: 32 };
    const mobImg = { width: 32, height: 32, naturalWidth: 32, naturalHeight: 32 };
    rawPixels.set(floorImg, { data: new Uint8Array(32 * 32 * 4).fill(255), width: 32, height: 32 });
    rawPixels.set(mobImg, { data: new Uint8Array(32 * 32 * 4).fill(255), width: 32, height: 32 });
    icons.set(floorPath, { img: floorImg, meta: { w: 32, h: 32, cols: 1, states: { '': { o: 0, f: 1, d: 1 } } } });
    icons.set(mobPath, { img: mobImg, meta: { w: 32, h: 32, cols: 1, states: { '': { o: 0, f: 1, d: 1 } } } });
    st.after(() => {
      view.getBoundingClientRect = prevViewRect;
      icons.delete(floorPath);
      icons.delete(mobPath);
      rawPixels.delete(floorImg);
      rawPixels.delete(mobImg);
    });

    game.skin = {
      windows: {
        popupwindow: {
          elems: [{ id: 'popupwindow', type: 'MAIN', title: '1984', size: '120x120', titlebar: 'true', 'can-resize': 'false' }],
        },
      },
    };
    const popId = 'camera-[0x2001]';
    const mapId = 'camera-[0x2001]_map';
    game.winclone('popupwindow', popId);
    game.winset(popId, { title: '1984', size: '640x640', 'is-visible': 'true' });
    game.winset(mapId, { parent: popId, type: 'map', size: '640x640', anchor1: '0,0', anchor2: '640,640' });
    const sub = game.subMaps.get(mapId);
    assert.ok(sub);
    // 1. Oversized 640x640 popup must compactly default to <= 50% of 720x720 main map (360x360).
    assert.equal(sub.canvas.width, 360);
    assert.equal(sub.canvas.height, 360);
    // Must allow free shrinking down to 124x124.
    game.floating.resize(popId, 'se', -236, -236);
    assert.equal(sub.canvas.width, 124);
    assert.equal(sub.canvas.height, 124);
    game.floating.resize(popId, 'se', 100, 100); // back to 224x224 (scale = 1.0 for 7x7)
    assert.equal(sub.canvas.width, 224);
    assert.equal(sub.canvas.height, 224);

    // 2. Smooth mob glide interpolation inside secondary map (#264-4).
    const draws = [];
    const mockCtx = {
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
    };
    sub.canvas.getContext = () => mockCtx;
    sub.canvas.getBoundingClientRect = () => ({ left: 100, top: 100, width: 224, height: 224, right: 324, bottom: 324 });
    const makeFrame = (mobPx) => [
      { id: 90, icon: floorPath, state: '', dir: 2, plane: 0, layer: 2, sub: 0, seq: 0, tx: 0, ty: 0, px: 0, py: 0, alpha: 1, colors: [], blend: 0, abs: [0, 0], mo: 1, hitId: 1001, glideAnchor: [0, 0], screen: true },
      { id: 90, icon: floorPath, state: '', dir: 2, plane: 0, layer: 2, sub: 0, seq: 1, tx: 0, ty: 0, px: 192, py: 192, alpha: 1, colors: [], blend: 0, abs: [192, 192], mo: 1, hitId: 1002, glideAnchor: [192, 192], screen: true },
      { id: 90, icon: mobPath, state: '', dir: 2, plane: 0, layer: 4, sub: 0, seq: 2, tx: 0, ty: 0, px: mobPx, py: 96, alpha: 1, colors: [], blend: 0, abs: [0, 0], mo: 1, hitId: 2002, glide: 8, glideAnchor: [mobPx, 96], screen: true },
    ];
    game.subOps = new Map([[mapId, makeFrame(64)]]);
    game.drawSubMaps(1000);
    // Move mob 1 tile east (64 -> 96) at t = 1050ms; mid-glide at t = 1100ms must draw between 64 and 96!
    draws.length = 0;
    game.subOps = new Map([[mapId, makeFrame(96)]]);
    const stillGliding = game.drawSubMaps(1050);
    assert.equal(stillGliding, true, 'active mob glide inside AI multicam must request animation frames');
    const midDraws = [];
    draws.length = 0;
    game.drawSubMaps(1120);
    for (const d of draws) if (d.img === mobImg) midDraws.push(d.dx);
    assert.ok(midDraws.length === 1 && midDraws[0] > 64 && midDraws[0] < 96, `mob inside multicam must glide smoothly between 64 and 96, got ${midDraws}`);
    // Settle completely at t = 2000ms.
    game.drawSubMaps(2000);

    // 3. Click and double-click inside multicam .submap canvas hits mob (2002) and turf (1001) with exact control (#264-3).
    ws.sent.length = 0;
    // Mob sits at world x=[96..128], y=[96..128] inside 224x224 => canvas x=112, canvas y=224-112=112 => client=(212, 212).
    const firePointer = (type, clientX, clientY, button = 0) => {
      const ev = Object.assign(new Event(type), { clientX, clientY, button, pointerId: 7, shiftKey: false, ctrlKey: false, altKey: false });
      (type === 'pointerdown' ? sub.canvas : window).dispatchEvent(ev);
    };
    firePointer('pointerdown', 212, 212, 0);
    firePointer('pointerup', 212, 212, 0);
    const firstClick = ws.sent.find(m => m.t === 'click' && !m.double);
    assert.ok(firstClick, 'clicking inside multicam popup must send click packet');
    assert.equal(firstClick.id, 2002);
    assert.equal(firstClick.control, mapId);
    assert.ok(firstClick.sl.startsWith(`${mapId}:`));
    // Second click within 500ms fires paired DblClick with control=mapId.
    ws.sent.length = 0;
    firePointer('pointerdown', 212, 212, 0);
    firePointer('pointerup', 212, 212, 0);
    const dblClick = ws.sent.find(m => m.t === 'click' && m.double === true);
    assert.ok(dblClick, 'double-clicking inside multicam popup must send DblClick packet');
    assert.equal(dblClick.id, 2002);
    assert.equal(dblClick.control, mapId);
    game.closeWindow(popId);

    // 4. Remote AI camera eye snaps 2-tile jumps immediately and clamps slow stride on 1-tile steps (#264 comments).
    const aiView = (cx, cy, wt, eyeGlide) => ({
      t: 'view', mobId: 100, eyeId: 200, eyeGlide, cx, cy, rx: 7, ry: 7, cz: 1, tl: 0.5, wt,
      atoms: [[1, cx, cy, 0, 'floor', { i: floorPath }]], screen: [],
    });
    const v0 = aiView(50, 50, 10, 4);
    const vJump = aiView(52, 50, 10.5, 4);
    game.startGlides(v0, vJump, 500);
    assert.equal(game.glides.has(200), false, '2-tile remote AI eye jump must snap immediately');
    const vStep = aiView(53, 50, 11, 4);
    game.startGlides(vJump, vStep, 550);
    const eyeGlide = game.glides.get(200);
    assert.ok(eyeGlide && eyeGlide.ms <= 160, `remote AI eye 1-tile follow must clamp slow stride >= 16px/tick (got ${eyeGlide?.ms}ms)`);
  });

  await t.test('tiny, hidden and off-screen utility browsers do not interrupt map input', async () => {
    const view = get('view');
    view.focus();
    const active = game.floating.activeId;
    const fixture = '<input autofocus><script>window.loaded = true;</script>';
    winset('ime_capture', 'parent=mapwindow;type=browser;pos=0,0;size=1x1;anchor1=0,0;is-visible=true');
    ws.receive({ t: 'browse', options: 'window=mapwindow.ime_capture', html: fixture });
    winset('mapwindow.ime_capture', 'focus=true');
    const ime = game.windows.get('ime_capture');
    assert.equal(ime.box.classList.contains('win-utility'), true);
    assert.equal(ime.box.querySelector('.win-bar'), null);
    assert.equal(ime.box.inert, true);
    assert.equal(ime.frame.tabIndex, -1);
    assert.match(ime.frame.srcdoc, /window.loaded = true/);
    assert.match(ime.frame.srcdoc, /window\.__dmrunUtility=true/);
    assert.equal(game.shown(ime), false);

    game.browse('window=tiny;size=1x1', fixture);
    const tiny = game.windows.get('tiny');
    assert.equal(tiny.box.querySelector('.win-bar'), null);
    assert.equal(game.shown(tiny), false);
    game.browse('window=offscreen;size=120x80;pos=-150,-100;titlebar=false', fixture);
    assert.equal(game.shown(game.windows.get('offscreen')), false);

    winset('hidden', 'parent=mapwindow;type=browser;size=300x240;titlebar=1;is-visible=false;focus=true');
    game.browse('window=hidden', fixture);
    const hidden = game.windows.get('hidden');
    assert.equal(game.shown(hidden), false);
    assert.equal(hidden.box.inert, true);
    frameMessage(ime, { dmrunFocus: true });
    frameMessage(hidden, { dmrunFocus: true });
    await new Promise(resolve => setTimeout(resolve, 5));
    assert.equal(document.activeElement, view);
    assert.equal(game.floating.activeId, active);

    winset('hidden', 'focus=false;is-visible=true');
    assert.equal(game.shown(hidden), true);
    assert.equal(hidden.box.inert, false);
    winset('mapwindow.ime_capture', 'size=150x80;focus=false');
    assert.ok(ime.frame.messages.some(message => message.dmrunUtility === false));
    for (const id of ['ime_capture', 'tiny', 'offscreen', 'hidden']) game.closeWindow(id);
  });

  await t.test('20 rapid TGUI drag moves clamp monotonically with no remount or visibility changes', async st => {
    const id = 'tgui-window-drag';
    winset(id, 'pos=100,90;size=220x110;is-visible=true');
    game.browse(`window=${id};file=drag.html;titlebar=0`, `
      <div class="TitleBar__dragZone">Drag</div>
      <script>
        const id = '${id}';
        let offset;
        window.reads = [];
        window.positions = [];
        window.saved = null;
        window.recall = hubStorage.getItem('drag-geometry').then(value => { window.restored = value; });
        document.querySelector('.TitleBar__dragZone').onmousedown = event => {
          offset = [event.screenX - screenLeft, event.screenY - screenTop];
        };
        document.onmousemove = event => {
          cef_to_byond('byond://winset?id=' + id + '&pos=' + (event.screenX - offset[0]) + ',' + (event.screenY - offset[1]));
          positions.push([screenLeft, screenTop]);
          reads.push(BYOND.winget(id, ['pos', 'size']));
        };
        document.onmouseup = () => {
          window.saved = { pos: [screenLeft, screenTop], size: [innerWidth, innerHeight] };
          hubStorage.setItem('drag-geometry', JSON.stringify(saved));
        };
      </script>`);
    const w = game.findWindow(id);
    const frame = loadBrowseFrame(st, w.frame);
    const f = frame.window;
    const handle = f.document.querySelector('.TitleBar__dragZone');
    let captured;
    handle.setPointerCapture = id => { captured = id; };
    handle.hasPointerCapture = id => captured === id;
    handle.releasePointerCapture = () => { captured = undefined; };
    const send = message => frameMessage(w, message);
    const pointer = (type, target) => target.dispatchEvent(Object.assign(new f.Event(type, { bubbles: true }),
      { pointerId: 1, pointerType: 'mouse', button: 0 }));
    const mouse = (type, screenX, screenY, target) =>
      target.dispatchEvent(new f.MouseEvent(type, { bubbles: true, screenX, screenY }));
    const drain = () => frame.sent.splice(0).forEach(send);
    frameMessage(w, { dmrunDocumentLoaded: 1 });
    drain(); // The geometry recall was already in flight when the drag started.
    const initial = w.frame.messages.find(message => message.dmrunBox);
    frame.deliver(initial);
    assert.deepEqual([f.screenLeft, f.screenTop, f.innerWidth, f.innerHeight], [100, 90, 220, 110]);
    const savedReply = w.frame.messages.find(message => message.dmrunStorageReply);
    const sample = { x: f.screenLeft, y: f.screenTop };
    const offsetRead = f.BYOND.winget(id, 'pos');
    w.frame.messages.length = 0;
    winset(id, 'pos=130,115');
    drain();
    w.frame.messages.forEach(message => frame.deliver(message));
    assert.deepEqual(w.frame.messages.at(-1).dmrunCallback.value, { pos: { x: 130, y: 115 } });
    const read = (await offsetRead).pos;
    assert.deepEqual({ x: read.x, y: read.y }, sample);
    winset(id, 'pos=100,90');
    frame.deliver(w.frame.messages.at(-1));
    pointer('pointerdown', handle);
    assert.equal(captured, 1);
    mouse('mousedown', 112, 103, handle);
    frame.deliver(savedReply);
    await Promise.resolve();
    assert.equal(f.restored, undefined);

    let mounts = 0;
    Object.defineProperty(w.frame, 'srcdoc', { get: () => 'original document', set: () => { mounts++; } });
    const visibility = st.mock.method(w.box.classList, 'toggle');
    const expected = [];
    const replies = [];
    let previousX = 100;
    for (let i = 1; i <= 20; i++) {
      mouse('mousemove', 112 + i * 25, 103 + i * 4, f.document);
      const x = Math.min(100 + i * 25, 580), y = 90 + i * 4;
      expected.push([x, y]);
      assert.ok(x > previousX);
      previousX = x;
      assert.deepEqual([f.screenLeft, f.screenTop], [x, y]);
      // Hold all host acknowledgements until after the frame has predicted
      // the clamped position. Each host query still reads its own applied box.
      w.frame.messages.length = 0;
      drain();
      const [box, reply] = w.frame.messages;
      assert.equal(w.frame.messages.length, 2);
      assert.deepEqual([box.dmrunBox.x, box.dmrunBox.y], [x, y]);
      assert.deepEqual(reply.dmrunCallback.value, { pos: { x, y }, size: { x: 220, y: 110 } });
      replies.push(box, reply);
    }
    assert.deepEqual(JSON.parse(JSON.stringify(f.positions)), expected);
    for (const message of replies.toReversed()) {
      frame.deliver(message);
      assert.deepEqual([f.screenLeft, f.screenTop], expected.at(-1));
    }
    await Promise.all(f.reads);

    w.frame.messages.length = 0;
    f.BYOND.winset(id, { size: '200x110' });
    drain();
    frame.deliver(w.frame.messages[0]);
    assert.equal(f.screenLeft, 580, 'A size-only winset keeps the clamped position');

    w.frame.messages.length = 0;
    f.BYOND.winset(id, { size: '240x120', pos: '620,172', focus: true });
    assert.deepEqual([f.screenLeft, f.screenTop, f.innerWidth, f.innerHeight], [560, 172, 240, 120]);
    drain();
    assert.equal(w.frame.messages.filter(m => m.dmrunBox).length, 1);
    frame.deliver(w.frame.messages[0]);
    pointer('pointerup', handle);
    mouse('mouseup', 612, 183, f.document);
    assert.equal(captured, undefined);
    assert.deepEqual(JSON.parse(JSON.stringify(f.saved)), { pos: [560, 172], size: [240, 120] });
    await new Promise(resolve => f.setTimeout(resolve, 0));
    drain();
    frame.deliver(w.frame.messages.find(m => m.dmrunStorageReply?.id === savedReply.dmrunStorageReply.id));
    await f.recall;
    assert.deepEqual(JSON.parse(f.restored), JSON.parse(JSON.stringify(f.saved)));
    assert.equal(mounts, 0);
    assert.ok(!visibility.mock.calls.some(call => call.arguments[0] === 'win-hidden'));
    assert.equal(game.shown(w), true);
    assert.equal(game.findWindow(id).frame, w.frame);
    assert.deepEqual(frame.errors, []);
    game.closeWindow(id);
  });

  await t.test('parent drag shield moves TGUI windows with zero feedback jump, ignores < 3px clicks, and persists final geometry', async st => {
    const id = 'tgui-window-shield';
    const topId = 'tgui-window-top';
    winset(id, 'pos=100,90;size=220x110;is-visible=true');
    game.browse(`window=${id};file=shield.html;titlebar=0`, `
      <div class="TitleBar__dragZone">Drag</div>
      <script>
        const id = '${id}';
        let offset = null;
        let dragging = false;
        window.tguiMoves = 0;
        window.tguiWinsets = [];
        window.saved = null;
        const dragMoveHandler = event => {
          if (!dragging) return;
          window.tguiMoves++;
          const pos = (event.screenX - offset[0]) + ',' + (event.screenY - offset[1]);
          window.tguiWinsets.push(pos);
          BYOND.winset(id, { pos });
        };
        const dragEndHandler = event => {
          dragMoveHandler(event);
          document.removeEventListener('mousemove', dragMoveHandler);
          document.removeEventListener('mouseup', dragEndHandler);
          dragging = false;
          window.saved = { pos: [screenLeft, screenTop], size: [innerWidth, innerHeight] };
          hubStorage.setItem('shield-geometry', JSON.stringify(window.saved));
        };
        document.querySelector('.TitleBar__dragZone').onmousedown = event => {
          dragging = true;
          offset = [event.screenX - screenLeft, event.screenY - screenTop];
          document.addEventListener('mousemove', dragMoveHandler);
          document.addEventListener('mouseup', dragEndHandler);
        };
      </script>`);
    winset(topId, 'pos=140,120;size=200x100;is-visible=true');
    game.browse(`window=${topId};file=top.html;titlebar=0`, '<div>Top</div>');
    const w = game.findWindow(id);
    const frame = loadBrowseFrame(st, w.frame);
    const f = frame.window;
    const handle = f.document.querySelector('.TitleBar__dragZone');
    let captured;
    handle.setPointerCapture = pid => { captured = pid; };
    handle.hasPointerCapture = pid => captured === pid;
    handle.releasePointerCapture = pid => { if (captured === pid) captured = undefined; };
    const send = message => frameMessage(w, message);
    const drain = () => frame.sent.splice(0).forEach(send);
    const firePointer = (type, target, fields = {}) =>
      target.dispatchEvent(Object.assign(new f.Event(type, { bubbles: true, cancelable: true }),
        { pointerId: 1, pointerType: 'mouse', button: 0, buttons: 1, ...fields }));

    frameMessage(w, { dmrunDocumentLoaded: 1 });
    const initial = w.frame.messages.find(m => m.dmrunBox);
    frame.deliver(initial);
    assert.deepEqual([f.screenLeft, f.screenTop, f.innerWidth, f.innerHeight], [100, 90, 220, 110]);
    assert.equal(game.floating.activeId, topId, 'second window starts in front');

    // 1) Clicking (< 3px movement) on .TitleBar__dragZone must NOT post dmrunDragStart or mount shield.
    frame.sent.length = 0;
    w.frame.messages.length = 0;
    firePointer('pointerdown', handle, { clientX: 20, clientY: 10 });
    assert.equal(captured, 1);
    firePointer('pointermove', handle, { clientX: 21, clientY: 11 });
    assert.equal(frame.sent.some(m => m.dmrunDragStart), false, '< 3px move must not request parent drag');
    firePointer('pointerup', handle, { clientX: 21, clientY: 11, buttons: 0 });
    drain();
    assert.equal(captured, undefined);
    assert.equal(document.body.querySelector('.dmrun-drag-shield'), null);
    assert.equal(w.box.style.left, '100px');
    assert.equal(w.box.style.top, '90px');

    // 2) Dragging >= 3px inside the iframe hands off to stationary-iframe ghost drag:
    //    brings window to front, keeps w.box stationary so iframe clientX/Y has zero
    //    feedback loop on Wayland/X11/WebKitGTK, translates .dmrun-drag-ghost monotonically
    //    via both iframe client deltas and parent shield pointermove, commits w.box ONCE
    //    on pointerup, and dispatches synthetic mouseup so TGUI persists exact final geometry.
    frame.sent.length = 0;
    w.frame.messages.length = 0;
    firePointer('pointerdown', handle, { pointerId: 2, clientX: 20, clientY: 10, screenX: 20, screenY: 10 });
    handle.dispatchEvent(Object.assign(new f.MouseEvent('mousedown', { bubbles: true, clientX: 20, clientY: 10 }),
      { __dmrunUseCommittedScreen: true }));
    firePointer('pointermove', handle, { pointerId: 2, clientX: 24, clientY: 11, screenX: 24, screenY: 11 });
    assert.equal(captured, 2, 'iframe must retain pointer capture so browser keeps delivering drag pointermove');
    assert.equal(frame.sent.some(m => m.dmrunDragStart), true);

    drain();
    assert.equal(game.floating.activeId, id, 'parent drag must bring dragged TGUI window to front');
    const shield = document.body.querySelector('.dmrun-drag-shield');
    const ghost = document.body.querySelector('.dmrun-drag-ghost');
    assert.ok(shield !== null, 'parent drag shield must be mounted');
    assert.ok(ghost !== null, 'translucent drag ghost must be mounted');
    assert.equal(w.box.classList.contains('dmrun-drag-source'), true);
    assert.equal(shield.style.position, 'fixed');
    assert.equal(shield.style.zIndex, '2147483647');
    assert.equal(w.box.style.left, '100px', 'source window stays stationary during ghost drag');
    assert.equal(w.box.style.top, '90px');
    assert.equal(ghost.style.transform, 'translate3d(104px, 91px, 0)');

    const activeMsg = w.frame.messages.find(m => m.dmrunDragActive === true);
    assert.ok(activeMsg !== undefined, 'parent must post dmrunDragActive back to iframe');
    assert.equal(w.frame.messages.some(m => m.dmrunBox || m.dmrunBoxCommitted), false, 'no redundant dmrunBox during active drag');
    frame.deliver(activeMsg);

    // Iframe mousemove during parent drag is suppressed; stale TGUI pos winset is dropped on both sides.
    f.tguiMoves = 0;
    f.tguiWinsets.length = 0;
    frame.sent.length = 0;
    f.document.dispatchEvent(new f.MouseEvent('mousemove', { bubbles: true, clientX: 80, clientY: 60 }));
    assert.equal(f.tguiMoves, 0, 'iframe mousemove must stay silent during parent drag');
    frameMessage(w, { dmrunCall: `byond://winset?id=${id}&pos=100,90`, geometrySequence: 99 });
    assert.equal(w.box.style.left, '100px', 'stale iframe pos winset must be ignored while parent drag is active');
    assert.equal(w.box.style.top, '90px');

    const parseGhost = () => {
      const m = /translate3d\((-?\d+)px,\s*(-?\d+)px,\s*0(?:px)?\)/.exec(ghost.style.transform);
      assert.ok(m, `unexpected ghost transform: ${ghost.style.transform}`);
      return [Number(m[1]), Number(m[2])];
    };

    // First 10 monotonic frames arrive on the stationary iframe (with hostile Wayland screenX === clientX).
    w.frame.messages.length = 0;
    let prevLeft = 104, prevTop = 91;
    for (let i = 1; i <= 10; i++) {
      const dx = i * 30;
      const dy = i * 24;
      firePointer('pointermove', handle, {
        pointerId: 2, buttons: 1,
        clientX: 20 + dx,
        clientY: 10 + dy,
        screenX: 20 + dx,
        screenY: 10 + dy,
      });
      drain();
      const expectedX = Math.min(580, Math.max(0, 100 + dx));
      const expectedY = Math.min(490, Math.max(0, 90 + dy));
      const [actualLeft, actualTop] = parseGhost();
      assert.equal(actualLeft, expectedX);
      assert.equal(actualTop, expectedY);
      assert.equal(w.box.style.left, '100px', 'source window stays stationary mid-drag');
      assert.ok(actualLeft >= prevLeft && actualTop >= prevTop, 'iframe-forwarded drag must never jump backward');
      prevLeft = actualLeft;
      prevTop = actualTop;
    }

    // Remaining 10 monotonic frames also work if delivered directly to the parent shield.
    for (let i = 11; i <= 20; i++) {
      const clientX = 124 + i * 30;
      const clientY = 101 + i * 24;
      event(shield, 'pointermove', { pointerId: 2, buttons: 1, clientX, clientY });
      const expectedX = Math.min(580, Math.max(0, clientX - 20));
      const expectedY = Math.min(490, Math.max(0, clientY - 10));
      const [actualLeft, actualTop] = parseGhost();
      assert.equal(actualLeft, expectedX);
      assert.equal(actualTop, expectedY);
      assert.ok(actualLeft >= prevLeft && actualTop >= prevTop, 'ghost coordinates must never jump backward');
      prevLeft = actualLeft;
      prevTop = actualTop;
    }
    assert.equal(w.frame.messages.length, 0, 'parent must not flood iframe with dmrunBox during active drag');

    // Releasing pointer inside stationary iframe commits w.box ONCE to (580, 490) and sends dmrunDragEnd.
    firePointer('pointerup', handle, { pointerId: 2, buttons: 0, clientX: 624, clientY: 491, screenX: 624, screenY: 491 });
    f.document.dispatchEvent(new f.MouseEvent('mouseup', { bubbles: true, clientX: 624, clientY: 491 }));
    assert.equal(f.saved, null, 'pre-end compatibility mouseup must not save stale geometry');
    drain();
    assert.equal(document.body.querySelector('.dmrun-drag-shield'), null, 'drag shield must be removed on pointerup');
    assert.equal(document.body.querySelector('.dmrun-drag-ghost'), null, 'drag ghost must be removed on pointerup');
    assert.equal(w.box.classList.contains('dmrun-drag-source'), false);
    assert.equal(w.box.style.left, '580px');
    assert.equal(w.box.style.top, '490px');
    const endMsg = w.frame.messages.find(m => m.dmrunDragEnd);
    assert.ok(endMsg !== undefined, 'parent must send dmrunDragEnd on release');
    assert.deepEqual(endMsg.dmrunDragEnd, { x: 580, y: 490, offsetX: 20, offsetY: 10 });
    assert.equal(endMsg.dmrunBox.x, 580);
    assert.equal(endMsg.dmrunBox.y, 490);
    assert.equal(endMsg.dmrunBoxCommitted.x, 580);
    assert.equal(endMsg.dmrunBoxCommitted.y, 490);

    frame.sent.length = 0;
    frame.deliver(endMsg);
    assert.equal(captured, undefined, 'iframe must release pointer capture when dmrunDragEnd arrives');
    assert.equal(f.screenLeft, 580);
    assert.equal(f.screenTop, 490);
    assert.deepEqual(JSON.parse(JSON.stringify(f.saved)), { pos: [580, 490], size: [220, 110] });
    assert.deepEqual(JSON.parse(JSON.stringify(f.tguiWinsets)), ['580,490']);
    drain();
    await new Promise(resolve => f.setTimeout(resolve, 0));

    // 2b) Parent-owned titlebar drag strip: dmrunDragZone mounts .tgui-drag-strip on w.box,
    //     dragging it moves w.box live in parent viewport CSS pixels, and releasing posts
    //     dmrunDragEnd with fromParentStrip: true.
    w.frame.messages.length = 0;
    frameMessage(w, { dmrunDragZone: { x: 45, y: 0, width: 130, height: 32 } });
    const strip = w.box.querySelector('.tgui-drag-strip');
    assert.ok(strip !== null, 'dmrunDragZone must mount parent titlebar drag strip');
    assert.equal(strip.style.width, '130px');
    assert.equal(strip.style.height, '32px');
    event(strip, 'pointerdown', { pointerId: 41, button: 0, pointerType: 'mouse', buttons: 1, clientX: 640, clientY: 506 });
    event(strip, 'pointermove', { pointerId: 41, buttons: 1, clientX: 440, clientY: 306 });
    assert.equal(w.box.style.left, '380px', 'parent drag strip must move window live');
    assert.equal(w.box.style.top, '290px');
    event(strip, 'pointerup', { pointerId: 41, buttons: 0, clientX: 440, clientY: 306 });
    const stripEnd = w.frame.messages.find(m => m.dmrunDragEnd?.fromParentStrip === true);
    assert.ok(stripEnd !== undefined, 'parent strip release must notify iframe with fromParentStrip');
    assert.equal(stripEnd.dmrunDragEnd.x, 380);
    assert.equal(stripEnd.dmrunDragEnd.y, 290);
    frameMessage(w, { dmrunDragZone: null });
    assert.equal(strip.style.display, 'none', 'dmrunDragZone: null must hide parent drag strip');

    // 3) Hiding or closing a window mid-drag removes the drag shield & ghost cleanly.
    w.frame.messages.length = 0;
    frameMessage(w, { dmrunDragStart: { offsetX: 15, offsetY: 8, clientX: 20, clientY: 8 } });
    assert.ok(document.body.querySelector('.dmrun-drag-shield') !== null);
    assert.ok(document.body.querySelector('.dmrun-drag-ghost') !== null);
    game.show(w, false);
    assert.equal(document.body.querySelector('.dmrun-drag-shield'), null, 'hiding window mid-drag must remove shield');
    assert.equal(document.body.querySelector('.dmrun-drag-ghost'), null, 'hiding window mid-drag must remove ghost');
    assert.equal(w.frame.messages.some(m => m.dmrunDragEnd), true, 'hiding pooled TGUI window mid-drag notifies frame');

    game.show(w, true);
    frameMessage(w, { dmrunDragStart: { offsetX: 15, offsetY: 8, clientX: 20, clientY: 8 } });
    assert.ok(document.body.querySelector('.dmrun-drag-shield') !== null);
    game.closeWindow(id);
    assert.equal(document.body.querySelector('.dmrun-drag-shield'), null, 'closing window mid-drag must remove shield');
    assert.equal(document.body.querySelector('.dmrun-drag-ghost'), null, 'closing window mid-drag must remove ghost');

    assert.deepEqual(frame.errors, []);
    game.closeWindow(topId);
  });

  await t.test('framed browse windows (VV and Player Panel) remove win-hidden when shown', () => {
    game.browse('window=variables[999];size=600x400', '<p>Variables</p>');
    const vv = game.windows.get('variables[999]');
    assert.ok(vv, 'expected framed browse window');
    assert.equal(vv.box.classList.contains('win-hidden'), false);
    assert.equal(game.shown(vv), true);
    game.closeWindow('variables[999]');
  });

  await t.test('TGUI, overlay, and docked iframe hosts never trap parent selection overlays on double-click', () => {
    for (const rel of ['../index.html', '../src/native-shell.css']) {
      const css = readFileSync(new URL(rel, import.meta.url), 'utf8');
      for (const selector of ['\\.win\\s*\\{', '\\.win iframe\\s*\\{', '\\.overlay\\s*\\{', '\\.overlay iframe\\s*\\{', '\\.docked\\s*\\{', '\\.docked iframe\\s*\\{', '#view\\s*\\{']) {
        assert.match(css, new RegExp(selector + '[^}]*user-select:\\s*none'), `${rel} must disable parent selection on ${selector}`);
      }
      assert.match(css, /\.win :is\(input, textarea, \[contenteditable\]\)\s*\{[^}]*user-select:\s*text/, `${rel} must keep skin inputs selectable`);
    }

    game.browse('window=tgui-window-sel;file=tgui-window-sel.html;titlebar=0;size=320x240', '<main>TGUI</main>');
    const w = game.windows.get('tgui-window-sel');
    assert.ok(w, 'expected TGUI window');
    game.show(w, true);

    const dispatch = (target, type, fields = {}) => {
      const ev = Object.assign(new Event(type, { cancelable: true }), fields);
      target.dispatchEvent(ev);
      return ev;
    };
    assert.equal(dispatch(w.frame, 'selectstart').defaultPrevented, true, 'iframe host must cancel selectstart');
    assert.equal(dispatch(w.box, 'selectstart').defaultPrevented, true, 'window box must cancel selectstart');
    assert.equal(dispatch(w.frame, 'mousedown', { detail: 2 }).defaultPrevented, true, 'iframe host must cancel multi-click mousedown selection');

    // Programmatic/accidental parent selection covering the iframe clears on dmrunFocus / show,
    // even when Selection.containsNode returns false (as Chromium does on unselectable iframes).
    let cleared = 0;
    let intersectedNode = w.frame;
    const prevGetSelection = win.getSelection;
    win.getSelection = () => ({
      isCollapsed: false,
      rangeCount: 1,
      containsNode: () => false,
      getRangeAt: () => ({ intersectsNode: (node) => node === intersectedNode }),
      removeAllRanges: () => { cleared++; },
    });
    try {
      frameMessage(w, { dmrunFocus: true });
      assert.equal(cleared, 1, 'dmrunFocus must clear parent selection intersecting the iframe');

      // Unrelated parent text selection (e.g. chat log in #out) must stay untouched.
      intersectedNode = get('out');
      frameMessage(w, { dmrunFocus: true });
      assert.equal(cleared, 1, 'unrelated parent selection must not be cleared');

      // Reloading a TGUI window replaces the <iframe>; replacement frame must keep selection guards.
      game.browse('window=tgui-window-sel;file=tgui-window-sel.html;titlebar=0;size=320x240', '<main>TGUI v2</main>');
      assert.equal(dispatch(w.frame, 'selectstart').defaultPrevented, true, 'replacement iframe must cancel selectstart');
      intersectedNode = w.frame;
      game.show(w, true);
      assert.equal(cleared, 2, 'showing a pooled TGUI window must clear any stale parent selection on its iframe');
    } finally {
      win.getSelection = prevGetSelection;
      game.closeWindow('tgui-window-sel');
    }
  });

  await t.test('live locale updates toolbar controls, iframe titles, titlebars and minimized windows', () => {
    const { box, frame, closeButton, minimizeButton } = game.windows.get('a');
    const recenter = box.querySelector('.win-bar').children[1];
    setLocale('en');
    assert.equal(closeButton.title, 'Close window');
    assert.equal(recenter.attributes.get('aria-label'), 'Center window');
    game.winset('a', { title: 'Station camera' });
    assert.equal(frame.title, 'Game window: Station camera');
    minimizeButton.onclick();
    const { restoreButton } = game.windows.get('a');
    assert.equal(restoreButton.title, 'Restore window: Station camera');
    setLocale('zh-Hans');
    assert.equal(closeButton.title, '关闭窗口');
    assert.equal(recenter.attributes.get('aria-label'), '将窗口移至中央');
    assert.equal(restoreButton.title, '还原窗口：Station camera');
    assert.equal(frame.title, '游戏窗口：Station camera');
    assert.equal(get('quick-mute').title, '静音');
    assert.equal(get('fullscreen').title, '全屏');
    restoreButton.onclick();
    assert.equal(document.activeElement, frame);
    setLocale('en');
  });

  await t.test('frame focus follows the current document and the browser focus fallback', async () => {
    const a = game.windows.get('a'), b = game.windows.get('b');
    game.browse('window=a;size=250x120', 'new a document');
    frameMessage(b, { dmrunFocus: true });
    frameMessage(a, { dmrunFocus: true }, 1);
    assert.equal(game.floating.activeId, 'b');
    frameMessage(a, { dmrunFocus: true }, 2);
    assert.equal(game.floating.activeId, 'a');
    b.frame.focus();
    event(win, 'blur');
    await new Promise(resolve => setTimeout(resolve, 5));
    assert.equal(game.floating.activeId, 'b');
  });

  await t.test('sidebar width survives desktop and narrow resizes and panel tabs return focus to the map', () => {
    const resize = (width, height) => {
      Object.assign(globalThis, { innerWidth: width, innerHeight: height });
      event(win, 'resize');
    };
    resize(1920, 1080);
    get('vsplit').onkeydown({ key: 'ArrowLeft', preventDefault() {} });
    assert.equal(get('side').style.width, '476px');
    resize(1280, 720);
    assert.equal(get('side').style.width, '476px');
    const split = get('hsplit');
    for (let step = 0; step < 20; step++) split.onkeydown({ key: 'ArrowDown', preventDefault() {} });
    assert.equal(split.attributes.get('aria-valuenow'), '80');
    assert.equal(storage.getItem('dmrun-statSplit'), '80');
    resize(390, 844);
    assert.equal(get('side').style.width, '293px');
    assert.equal(get('vsplit').attributes.get('aria-valuemin'), '160');
    assert.equal(get('vsplit').attributes.get('aria-valuemax'), '293');
    assert.equal(storage.getItem('dmrun-sideWidth'), '476');
    const tabs = get('side-tabs').children;
    tabs.find(tab => tab.dataset.panel === 'chat').onclick();
    assert.equal(get('game').dataset.panel, 'chat');
    game.winset('mapwindow.map', { focus: 'true' });
    assert.equal(get('game').dataset.panel, 'map');
    tabs.find(tab => tab.dataset.panel === 'stat').onclick();
    assert.equal(get('game').dataset.panel, 'stat');
    tabs.find(tab => tab.dataset.panel === 'map').onclick();
    assert.equal(get('game').dataset.panel, 'map');
    assert.equal(document.activeElement, get('view'));
    resize(800, 600);
    assert.equal(get('side').style.width, '476px');
  });

  await t.test('skin splitter width survives browser reflow without replacing the saved user width', st => {
    const resize = (width, height) => {
      Object.assign(globalThis, { innerWidth: width, innerHeight: height });
      event(win, 'resize');
    };
    const sidebar = get('side'), divider = get('vsplit');
    const savedWidth = storage.getItem('dmrun-sideWidth');
    st.mock.method(get('game'), 'getBoundingClientRect', () => ({ width: innerWidth, height: innerHeight }));
    resize(1920, 1080);
    game.winset('mainwindow.split', { splitter: '80' });
    assert.equal(sidebar.style.width, '378px');
    assert.equal(divider.attributes.get('aria-valuenow'), '378');
    resize(1920, 1080);
    resize(1921, 1080);
    assert.equal(sidebar.style.width, '378px');
    resize(390, 844);
    assert.equal(sidebar.style.width, '293px');
    resize(1920, 1080);
    assert.equal(sidebar.style.width, '378px');
    assert.equal(storage.getItem('dmrun-sideWidth'), savedWidth);
    divider.onkeydown({ key: 'ArrowLeft', preventDefault() {} });
    resize(1920, 1080);
    assert.equal(sidebar.style.width, '394px');
    assert.equal(storage.getItem('dmrun-sideWidth'), '394');
  });

  await t.test('the collapsed sidebar leaves one centered toggle at desktop and mobile widths', st => {
    const dom = new JSDOM(readFileSync(new URL('../index.html', import.meta.url), 'utf8'));
    st.after(() => dom.window.close());
    const doc = dom.window.document;
    const side = doc.getElementById('side');
    const toggle = doc.getElementById('side-toggle');
    const rules = [...doc.styleSheets[0].cssRules];
    const desktop = rules.find(rule => rule.selectorText === '#side.collapsed');
    assert.equal(desktop.style.width, '50px');
    assert.equal(desktop.style.getPropertyPriority('width'), 'important');
    assert.equal(desktop.style.getPropertyValue('min-width'), '0');
    const mobile = [...rules.find(rule => rule.conditionText === '(max-width: 900px)').cssRules];
    assert.equal(mobile.find(rule => rule.selectorText === '#side.collapsed').style.width, 'auto');

    side.classList.add('collapsed');
    doc.getElementById('game').classList.add('side-collapsed');
    const visible = node => node === side || dom.window.getComputedStyle(node).display !== 'none' && visible(node.parentElement);
    const buttons = [...side.querySelectorAll('button')];
    assert.deepEqual(buttons.filter(visible), [toggle]);
    assert.equal(dom.window.getComputedStyle(toggle.parentElement).justifyContent, 'center');
    assert.ok(parseFloat(dom.window.getComputedStyle(toggle).width) < parseFloat(desktop.style.width));
    assert.equal(dom.window.getComputedStyle(doc.getElementById('vsplit')).display, 'none');

    innerWidth = 1280;
    event(win, 'resize');
    const split = get('vsplit');
    split.setPointerCapture = () => {};
    split.onpointerdown({ button: 0, pointerId: 5, preventDefault() {} });
    split.onpointermove({ pointerId: 5, clientX: 677 });
    split.onlostpointercapture();
    assert.equal(get('side').style.width, '600px');
    const button = get('side-toggle');
    for (const width of [1280, 390]) {
      innerWidth = width;
      event(win, 'resize');
      const expandedWidth = get('side').style.width;
      button.onclick();
      assert.equal(button.attributes.get('aria-expanded'), 'false');
      assert.equal(get('side').style.width, expandedWidth);
      assert.equal(document.activeElement, button);
      button.onclick();
      assert.equal(button.attributes.get('aria-expanded'), 'true');
      assert.equal(document.activeElement, button);
      assert.equal(get('side').style.width, expandedWidth);
    }
    assert.equal(storage.getItem('dmrun-sideWidth'), '600');
    innerWidth = 800;
    event(win, 'resize');
  });

  await t.test('scaled 21x15 map picks the owning atom pixel and sends exact aim parameters', st => {
    const canvas = get('view');
    st.mock.property(canvas, 'width', 672);
    st.mock.property(canvas, 'height', 480);
    st.mock.method(canvas, 'getBoundingClientRect', () => ({ left: 17, top: 43, width: 1094, height: 781, bottom: 824, right: 1111 }));
    st.mock.property(game, 'view', { cx: 11, cy: 8, rx: 10, ry: 7, atoms: [], screen: [] });
    st.mock.property(game, 'priorPick', undefined);
    st.mock.property(game, 'cameraOffset', [0, 0]);
    st.mock.property(game.settings.display, 'clickRipples', false);
    const ops = [];
    st.mock.property(game, 'mouseOps', ops);
    icons.set('plate.dmi', { meta: { w:32, h:32 } });
    st.after(() => icons.delete('plate.dmi'));
    const click = (x, y) => ({ clientX: 17 + (x + .5) * 1094 / 672, clientY: 824 - (y + .5) * 781 / 480 });
    for (const [dx, dy, angle] of [[1, 0, 90], [0, 1, 0], [0, -1, 180], [-1, 0, 270], [1, 1, 45]]) {
      const tx = 11 + dx, ty = 8 + dy;
      ops.length = 0;
      // The offset overlay covers the point and belongs to the target.
      flatten([82, tx, ty, 1, 'Target', { m: 2, o: [{ i: 'plate.dmi', x: 9, y: -7 }] }], ops, { n: 0 });
      const e = click((tx - 1) * 32 + 15, (ty - 1) * 32 + 15);
      game.sendClick(e, 'left');
      const { t, id, ix, iy, sl } = ws.sent.at(-1);
      assert.deepEqual([t, id, ix, iy, sl], ['click', 82, 16, 16, `${tx}:16,${ty}:16`]);
      const [x, y] = sl.split(',').map(v => { const [tile, pixel] = v.split(':').map(Number); return (tile - 1) * 32 + pixel; });
      assert.equal((Math.atan2(x - 336, y - 240) * 180 / Math.PI + 360) % 360, angle);
    }
    game.cameraOffset = [5, -3];
    game.sendClick(click(11 * 32 + 15 + 5, 8 * 32 + 15 - 3), 'left');
    assert.equal(ws.sent.at(-1).sl, '12:21,9:13');
    assert.deepEqual([ws.sent.at(-1).ix, ws.sent.at(-1).iy], [16,16]);
    // The Hyeseong selector lives on a private image anchored to the shooter.
    // Its clickable slice owns the click even on an offset icon overlay.
    ops.length = 0;
    game.cameraOffset = [0, 0];
    flatten([90, 11, 8, 2, 'selector', { o: [{ vi: 91, m: 2, x: 32,
      o: [{ i: 'plate.dmi', x: 4 }] }] }, 0, 82], ops, { n: 0 });
    game.sendClick(click(11 * 32 + 15, 7 * 32 + 15), 'left');
    assert.deepEqual([ws.sent.at(-1).id, ws.sent.at(-1).ix, ws.sent.at(-1).iy], [91, 16, 16]);
    // Top-left CSS boundary is the top canvas pixel.
    assert.equal(Math.floor(game.canvasPoint({ clientX: 17, clientY: 43 })[1]), 479);
  });

  await t.test('NO_STEPS projectile keeps its authored pixel timeline across tile changes', st => {
    st.mock.property(game, 'camera', new CameraFollow());
    st.mock.property(game, 'cameraOffset', [0,0]);
    st.mock.property(game, 'departingAtoms', []);
    st.mock.property(game, 'glides', new Map());
    st.mock.property(game, 'view', null);
    st.mock.property(flattenState, 'animTime', null);
    const tr = [0,1,0,-1,0,0];
    const view = row => ({ cx: 3, cy: 3, rx: 2, ry: 2, tl: .5, atoms: [row], screen: [] });
    let previous = null, lastPosition = null;
    let oldX = 2, oldY = 2, oldOffsetX = 14, oldOffsetY = 12;
    for (const [tileX, tileY, offsetX, offsetY] of [[2,2,14,12], [3,3,-10,-13], [6,4,-6,-7], [6,4,9,5]]) {
      const fromX = (oldX - tileX) * 32 + oldOffsetX;
      const fromY = (oldY - tileY) * 32 + oldOffsetY;
      const step = { t: 1, e: 0, v: [['x', fromX, offsetX], ['y', fromY, offsetY]] };
      const app = { i: 'projectile.dmi', x: offsetX, y: offsetY, tr, an: [{ s: 0, l: 1, st: [step] }] };
      const row = [72, tileX, tileY, 1, 'bolt', app, -1];
      game.view = view(row);
      game.startGlides(previous, game.view);
      assert.equal(game.glides.has(72), false);
      const ops = [];
      flattenState.animTime = 0;
      flatten(row, ops, { n: 0 });
      const binding = bindAnimation(row, 1, 0, 0, undefined, ops, [], []);
      for (const fraction of [0, .25, .5, .75, 1]) {
        binding.update(fraction, new Set());
        assert.equal(ops.length, 1);
        assert.deepEqual(ops[0].transform, tr);
        assert.equal(ops[0].alpha, 1);
        const position = game.spriteBox(ops[0]);
        assert.deepEqual(position, [
          (tileX - 1) * 32 + fromX + fraction * (offsetX - fromX),
          (tileY - 1) * 32 + fromY + fraction * (offsetY - fromY),
        ]);
        if (fraction === 0 && lastPosition) assert.deepEqual(position, lastPosition);
        lastPosition = position;
      }
      previous = game.view;
      [oldX, oldY, oldOffsetX, oldOffsetY] = [tileX, tileY, offsetX, offsetY];
    }
  });

  await t.test('map winset routes right clicks to secondary actions or a dismissible verb menu', st => {
    const canvas = get('view');
    st.mock.property(game,'view',{ cx:2, cy:2, rx:1, ry:1, screen:[], atoms:[] });
    st.mock.property(game.settings.display,'clickRipples',false);
    st.mock.method(game,'hit',()=>({id:7, ix:15, iy:15, op:{screen:true}}));
    const mouse = (type, shiftKey) => event(canvas,type,{button:2,clientX:20,clientY:20,shiftKey});
    const right = (shift, menu) => {
      const before=ws.sent.length;
      mouse('pointerdown',shift);
      mouse('contextmenu',shift);
      event(win,'pointerup',{button:2,clientX:20,clientY:20,shiftKey:shift});
      const events=ws.sent.slice(before);
      if (menu) {
        assert.deepEqual(events.map(m=>m.t),['context_menu']);
        return events[0];
      }
      assert.deepEqual(events.map(m=>m.t),['mouse_down','click','mouse_up']);
      assert.equal(events[1].button,'right');
    };
    winset('mapwindow.map','right-click=true');
    right(false,false);
    const req=right(true,true);
    const items=[{id:7,name:'Tester',verbs:[{name:'Examine',proc:'examine',cat:'IC',holder:7}]}];
    ws.receive({...req,items});
    const menu=document.body.querySelector('.map-context');
    assert.ok(menu);
    menu.querySelector('button').dispatchEvent(new Event('click'));
    assert.deepEqual(ws.sent.at(-1),{t:'invoke_obj_verb',id:7,proc:'examine',holder:7});
    winset('map','right-click=false');
    const stale=right(false,true);
    event(win,'keydown',{key:'Escape',code:'Escape'});
    ws.receive({...stale,items});
    assert.equal(document.body.querySelector('.map-context'),null);
    ws.receive({t:'popup_mode',enabled:false});
    right(false,false);
    ws.receive({t:'popup_mode',enabled:true});
  });

  await t.test('162.5 ms eye glides stay centered across 200/150/150/150 ms arrivals', st => {
    let time = 0;
    st.mock.method(performance, 'now', () => time);
    st.mock.property(game, 'view', null);
    st.mock.property(game, 'departingAtoms', []);
    st.mock.property(game, 'frameNow', 0);
    st.mock.property(game.settings.display, 'cameraSmoothing', false);
    st.mock.property(game, 'camera', new CameraFollow());
    st.mock.property(game, 'glides', new Map());
    st.mock.property(game, 'cameraOffset', [0, 0]);
    for (const smooth of [false, true]) {
      game.settings.display.cameraSmoothing = smooth;
      game.camera = new CameraFollow();
      let old = null;
      time = 0;
      const step = x => {
        const cx = x + 10, cy = 7;
        // A decoy with a different glide_size moves between the same centers.
        const atoms = [[1, 10, cy, 0], [2, cx, cy, 2, '', {}, 32 / 3.25],
          [3, cx, cy, 2, 'Other mob', {}, 32]];
        const next = { cx, cy, rx: 7, ry: 7, tl: .5, eyeId: 2, atoms };
        game.startGlides(old, next);
        old = game.view = next;
      };
      step(0);
      game.sampleCamera(time);
      let worldX = -Infinity;
      for (let i = 0; i < 16; i++) {
        step(i + 1);
        const arrival = time + [200, 150, 150, 150][i % 4];
        assert.ok(game.glides.get(2).ms <= 212.5);
        for (; time < arrival; time += 5) {
          game.frameNow = time;
          game.sampleCamera(time);
          const sprite = { id: 2, tx: old.cx, ty: old.cy, px: 0, py: 0 };
          assert.deepEqual(game.spriteBox(sprite), [224, 224]);
          assert.deepEqual(game.spriteBox({ ...sprite, px: -6, py: 4 }), [218, 228]);
          const x = old.cx * 32 - game.cameraOffset[0];
          assert.ok(x > worldX, `camera stopped at ${time} ms`);
          worldX = x;
        }
      }
    }
  });

  await t.test('authored pixel steps stay centered across turf boundaries and floor changes', st => {
    let time = 0;
    st.mock.method(performance, 'now', () => time);
    st.mock.property(game.settings.display, 'cameraSmoothing', false);
    st.mock.property(game.settings.display, 'pixelMovement', true);
    st.mock.property(game, 'view', null);
    st.mock.property(game, 'frameNow', 0);
    st.mock.property(game, 'departingAtoms', []);
    st.mock.property(game, 'camera', new CameraFollow());
    st.mock.property(game, 'glides', new Map());
    st.mock.property(game, 'cameraOffset', [0, 0]);

    const update = (cx, sx, cz = 1, drawEye = true) => {
      const next = { cx, cy: 7, cz, rx: 2, ry: 2, tl: .5, eyeId: 2, eyeStep: [sx, 0],
        atoms: drawEye ? [[1, 10, 7, 0], [2, cx, 7, 2, '', { x: sx, step: [sx, 0] }, 8]] : [[1, 10, 7, 0]] };
      game.startGlides(game.view, next);
      game.view = next;
    };
    const cameraX = now => {
      game.frameNow = time = now;
      game.sampleCamera(now);
      const { cx, cy, eyeStep: [sx] } = game.view;
      assert.deepEqual(game.spriteBox({id: 2, tx: cx, ty: cy, px: sx, py: 0}), [64, 64]);
      return cx * 32 - game.cameraOffset[0];
    };

    update(10, 24);
    assert.equal(cameraX(0), 344);
    update(11, 0);
    assert.equal(cameraX(0), 344);
    assert.equal(cameraX(25), 346.5); // 8px over 50ms + 30ms sub-tile reserve
    update(11, 4);
    assert.equal(cameraX(25), 346.5); // 8px over 50ms + 30ms sub-tile reserve
    assert.equal(cameraX(125), 356);
    assert.equal(game.gliding(125), false);
    update(11, 12, 2);
    assert.equal(cameraX(125), 364);
    assert.equal(game.glides.size, 0);

    update(10, 12, 3, false);
    assert.equal(cameraX(125), 332);
    update(11, -8, 3, false);
    assert.equal(cameraX(125), 332);
    assert.equal(cameraX(325), 344);
  });

  await t.test('64px override image holds its parent screen rectangle throughout the alpha animation', st => {
    const tree = { i: 'tree64.dmi', x: -16, y: -8 };
    const fade = { i: tree.i, a: 128, an: [{ s: 0, l: 1, st: [{ t: 10, e: 0, v: [['a', 255, 128]] }] }] };
    st.mock.property(game, 'view', { cx: 10, cy: 10, rx: 2, ry: 2 });
    st.mock.property(game, 'cameraOffset', [0, 0]);
    st.mock.property(game, 'glides', new Map());
    st.mock.property(flattenState, 'animTime', null);
    icons.set(tree.i, { meta: { w: 64, h: 64 } });
    st.after(() => icons.delete(tree.i));
    const rect = row => {
      const ops = [];
      flatten(row, ops, { n: 0 });
      const [op] = ops;
      const { w, h } = icons.get(op.icon).meta;
      return [...game.spriteBox(op), w, h, op.alpha];
    };
    const parent = [17, 10, 10, 1, 'Tree', tree];
    const image = [21, 10, 10, 1, '', fade, 0, 17, -16, -8, 1];
    const expected = rect(parent).slice(0, 4);
    assert.deepEqual(expected, [48, 56, 64, 64]);
    for (const time of [0, 2.5, 5, 10]) {
      flattenState.animTime = time;
      const sampled = rect(image);
      assert.deepEqual(sampled.slice(0, 4), expected);
      if (time === 5) assert.ok(sampled[4] > 128 / 255 && sampled[4] < 1);
    }
    image[5] = { ...fade, x: 7 };
    assert.deepEqual(rect(image).slice(0, 4), [55, 56, 64, 64]);
    image[5].an = [{ s: 0, l: 1, st: [{ t: 10, e: 0, v: [['x', 0, 8]] }] }];
    flattenState.animTime = 5;
    assert.deepEqual(rect(image).slice(0, 4), [52, 56, 64, 64]);
  });

  await t.test('only the controlled mob has a composed drag preview, including when the eye follows another mob', st => {
    const view = get('view');
    const oldView = game.view;
    const oldOps = game.mouseOps;
    const { width, height } = view;
    const rect = { left: 10, top: 20, right: 202, bottom: 84, width: 192, height: 64 };
    st.mock.method(view, 'getBoundingClientRect', () => rect);
    Object.assign(view, { width: 96, height: 32 });
    const sprite = 'drag-fixture.dmi';
    const img = { naturalWidth: 64, naturalHeight: 32 };
    st.after(() => {
      game.cancelMousePress();
      icons.delete(sprite);
      rawPixels.delete(img);
      game.view = oldView;
      game.mouseOps = oldOps;
      Object.assign(view, { width, height });
    });
    const style = new JSDOM(readFileSync(new URL('../index.html', import.meta.url), 'utf8'));
    st.after(() => style.window.close());
    const css = [...style.window.document.styleSheets[0].cssRules].find(rule => rule.selectorText === '.drag-ghost').style;
    assert.equal(Number(css.opacity), .48);
    assert.equal(css.getPropertyValue('pointer-events'), 'none');
    const pixels = new Uint8Array(64 * 32 * 4);
    // Both atlas frames are clear except the clothing pixel at the press.
    pixels[(14 * 64 + 32 + 10) * 4 + 3] = 255;
    rawPixels.set(img, { data: pixels, width: 64, height: 32 });
    icons.set(sprite, { img, meta: { w: 32, h: 32, cols: 2, states: {
      base: { o: 0, d: 1, f: 1 }, coat: { o: 1, d: 1, f: 1 } } } });
    const app = { i: sprite, s: 'base', o: [{ i: sprite, s: 'coat' }] };
    const mob = [11, 4, 10, 2, 'Crewmember', app];
    game.view = { t: 'view', mobId: 11, eyeId: 12, cx: 5, cy: 10, rx: 1, ry: 0, atoms: [mob], screen: [] };
    const ops = [], seq = { n: 0 };
    flatten([10, 4, 10, 1, 'Floor item', { i: sprite, s: 'base', m: 2 }], ops, seq);
    flatten(mob, ops, seq);
    const op = ops[1];
    ops.push({ ...op, id: 17, mo: 0 }, { ...op, id: 12, mo: 2, tx: 5 }, { ...op, id: 13, mo: 2, screen: true, abs: [64, 0] });
    game.mouseOps = game.orderOps(ops);
    assert.equal(game.hit({ clientX: 29, clientY: 48 }).id, 10);
    // Translate the coat alone; its opaque pixel remains the mob's hit surface.
    const coat = ops.find(op => op.state === 'coat');
    coat.transform = [1, 0, 4, 0, 1, 0];
    assert.equal(game.hit({ clientX: 30, clientY: 48 }).id, 10);
    assert.equal(game.hit({ clientX: 38, clientY: 48 }).id, 11);
    delete coat.transform;
    const mouse = (target, type, x, y = 48) => event(target, type, { clientX: x, clientY: y, button: 0 });
    const ghost = () => document.body.querySelector('.drag-ghost');
    const outline = () => document.body.querySelector('.drag-target');
    // A whole number, adding 80 to a fraction can come out just under 80 ms later
    let now = Math.ceil(performance.now()) + 1000;
    st.mock.method(performance, 'now', () => now);

    for (const [x, id, expectGhost] of [[29, 10, false], [90, 12, false], [155, 13, true]]) {
      mouse(view, 'pointerdown', x);
      assert.deepEqual([ws.sent.at(-1).t, ws.sent.at(-1).id], ['mouse_down', id]);
      mouse(win, 'pointermove', 40);
      if (expectGhost) assert.equal(ghost()?.tagName, 'CANVAS');
      else assert.equal(ghost(), null);
      assert.equal(document.body.classList.contains('map-dragging'), true);
      mouse(win, 'pointerup', 40);
      assert.deepEqual(ws.sent.slice(-3).map(p => [p.t, p.id]),
        [['mouse_drag', 10], ['mouse_drop', 10], ['mouse_up', 10]]);
      assert.equal(ghost(), null);
      assert.equal(document.body.classList.contains('map-dragging'), false);
    }

    mouse(view, 'pointerdown', 30);
    assert.equal(ws.sent.at(-1).id, 11);
    mouse(win, 'pointermove', 35);
    assert.equal(ghost(), null);
    mouse(win, 'pointerup', 35);
    assert.equal(ws.sent.at(-1).t, 'mouse_up');
    assert.notEqual(ws.sent.at(-2).t, 'mouse_drop');
    mouse(view, 'pointerdown', 30);
    // At 2x zoom, 6 CSS px (3 logical px <= 5) stays below the dual drag threshold;
    // 11 CSS px (5.5 logical px > 5) starts mouse_drag immediately WITHOUT flashing a world ghost yet.
    mouse(win, 'pointermove', 36);
    assert.equal(ws.sent.at(-1).t, 'mouse_down');
    mouse(win, 'pointermove', 41);
    assert.equal(ws.sent.at(-1).t, 'mouse_drag');
    assert.equal(ghost(), null);
    // 12px before 80ms still keeps world ghost hidden.
    mouse(win, 'pointermove', 42);
    assert.equal(ghost(), null);
    // Once >= 12px AND >= 80ms elapse, the world ghost reveals at the exact grab offset.
    now += 80;
    mouse(win, 'pointermove', 42);
    assert.equal(ghost().tagName, 'CANVAS');
    assert.equal(ghost().childElementCount, 0);
    assert.equal(ghost().style.left, '22px');
    assert.equal(ghost().style.top, '20px');
    assert.equal(ghost().style.width, '64px');
    const content = ghost().imageDraw[0];
    assert.deepEqual(content.imageDraw[0].imageDraw, [img, 32, 0, 32, 32, 0, 0, 32, 32]);
    mouse(win, 'pointermove', 90);
    mouse(win, 'pointermove', 155);
    assert.equal(ghost().style.left, '135px');
    assert.equal(game.mousePress.source.id, 11);
    assert.equal(outline(), null);
    mouse(win, 'pointerup', 155);
    assert.deepEqual(ws.sent.slice(-2).map(p => [p.t, p.id]), [['mouse_drop', 13], ['mouse_up', 13]]);
    const afterDragCount = ws.sent.length;
    mouse(view, 'click', 155);
    mouse(view, 'dblclick', 155);
    assert.equal(ws.sent.length, afterDragCount, 'drag release suppresses both trailing click and dblclick');
    assert.equal(ghost(), null);
    assert.equal(outline(), null);

    for (const cancel of [() => event(win, 'blur'), () => press('Escape', 'Escape'), () => mouse(win, 'contextmenu', 90)]) {
      mouse(view, 'pointerdown', 30);
      now += 80;
      mouse(win, 'pointermove', 90);
      assert.ok(ghost());
      cancel();
      assert.deepEqual(ws.sent.slice(-2), [
        { t: 'mouse_drop', id: 0, button: 'left' },
        { t: 'mouse_up', id: 0, button: 'left' },
      ]);
      assert.equal(ghost(), null);
      assert.equal(outline(), null);
      assert.equal(document.body.classList.contains('map-dragging'), false);
      const sent = ws.sent.length;
      mouse(win, 'pointerup', 90);
      assert.equal(ws.sent.length, sent);
    }
  });

  await t.test('drag ghost respects dp metadata, custom map_cursor suppression, world reveal delay, and dragGhost toggle', (st) => {
    const view = get('view');
    const { width, height } = view;
    const oldView = game.view;
    const oldOps = game.mouseOps;
    const rect = { left: 0, top: 0, right: 256, bottom: 64, width: 256, height: 64 };
    st.mock.method(view, 'getBoundingClientRect', () => rect);
    Object.assign(view, { width: 128, height: 32 });
    game.canvasRect = null;
    const sprite = 'drag-dp.dmi';
    const img = { naturalWidth: 32, naturalHeight: 32 };
    st.after(() => {
      game.cancelMousePress();
      icons.delete(sprite);
      rawPixels.delete(img);
      game.view = oldView;
      game.mouseOps = oldOps;
      game.canvasRect = null;
      game.setDragGhostEnabled(true);
      ws.receive({ t: 'map_cursor', cursor: null });
      Object.assign(view, { width, height });
    });
    const pixels = new Uint8Array(32 * 32 * 4);
    for (let i = 0; i < 32 * 32; i++) pixels[i * 4 + 3] = 255;
    rawPixels.set(img, { data: pixels, width: 32, height: 32 });
    icons.set(sprite, { img, meta: { w: 32, h: 32, cols: 1, states: { '': { o: 0, d: 1, f: 1 } } } });
    const wall = [201, 4, 10, 1, 'Wall', { i: sprite, m: 2 }];
    const item = [202, 5, 10, 1, 'Toolbox', { i: sprite, m: 2, dp: 1 }];
    const staticHud = [203, '3,1', 'Static HUD', { i: sprite, m: 2 }];
    const dragHud = [204, '4,1', 'Inventory Slot', { i: sprite, m: 2, dp: 1 }];
    game.view = {
      t: 'view', mobId: 202, eyeId: 202, cx: 5, cy: 10, rx: 1, ry: 0,
      atoms: [wall, item], screen: [staticHud, dragHud],
    };
    const ops = [], seq = { n: 0 };
    flatten(wall, ops, seq);
    flatten(item, ops, seq);
    const hudBase = ops[0];
    ops.push(
      { ...hudBase, id: 203, mo: 2, screen: true, abs: [64, 0] },
      { ...hudBase, id: 204, mo: 2, screen: true, abs: [96, 0] },
    );
    game.mouseOps = game.orderOps(ops);
    let now = Math.ceil(performance.now()) + 2000;
    st.mock.method(performance, 'now', () => now);
    const mouse = (target, type, x, y = 32) => event(target, type, { clientX: x, clientY: y, button: 0 });
    const ghost = () => document.body.querySelector('.drag-ghost');

    // 1. On a dp-reporting view, wall (no dp) and static HUD button (no dp) produce NO ghost,
    //    while item (dp: 1) and inventory slot HUD (dp: 1) DO produce a ghost.
    mouse(view, 'pointerdown', 20); // hits wall (201)
    assert.equal(ws.sent.at(-1).id, 201);
    now += 100;
    mouse(win, 'pointermove', 40);
    assert.equal(ws.sent.at(-1).t, 'mouse_drag');
    assert.equal(ghost(), null, 'movable without dp must not show drag ghost on dp-reporting view');
    mouse(win, 'pointerup', 40);

    mouse(view, 'pointerdown', 140); // hits static HUD (203)
    assert.equal(ws.sent.at(-1).id, 203);
    now += 100;
    mouse(win, 'pointermove', 160);
    assert.equal(ghost(), null, 'static HUD without dp must not show drag ghost on dp-reporting view');
    mouse(win, 'pointerup', 160);

    // Draggable HUD (204, dp: 1) stays click at 6 CSS px (3 logical px at 2x) and reveals ghost IMMEDIATELY once dual threshold is crossed (>5 logical px).
    mouse(view, 'pointerdown', 200);
    assert.equal(ws.sent.at(-1).id, 204);
    mouse(win, 'pointermove', 206);
    assert.equal(ws.sent.at(-1).t, 'mouse_down');
    mouse(win, 'pointermove', 211);
    assert.equal(ws.sent.at(-1).t, 'mouse_drag');
    assert.equal(ghost()?.tagName, 'CANVAS', 'HUD with dp:1 reveals ghost immediately on drag start');
    mouse(win, 'pointerup', 211);
    assert.equal(ghost(), null);

    // 2. World item (202, dp: 1): mouse_drag fires once dual threshold (>5 logical px) is crossed without ghost; ghost reveals at >=12px & >=80ms.
    mouse(view, 'pointerdown', 80);
    assert.equal(ws.sent.at(-1).id, 202);
    mouse(win, 'pointermove', 91);
    assert.equal(ws.sent.at(-1).t, 'mouse_drag');
    assert.equal(ghost(), null, 'world item must not flash ghost before 12px / 80ms');
    now += 80;
    mouse(win, 'pointermove', 92);
    assert.equal(ghost()?.tagName, 'CANVAS', 'world item with dp:1 reveals ghost at >=12px and >=80ms');

    // 3. Custom map_cursor mid-drag immediately kills active ghost AND suppresses new ghosts until reset to null.
    ws.receive({ t: 'map_cursor', cursor: { icon: 'weapon_pointer.dmi', state: 'all' } });
    assert.equal(ghost(), null, 'non-null map_cursor must clear active drag ghost immediately');
    mouse(win, 'pointermove', 110);
    assert.equal(ghost(), null, 'ghost must stay suppressed while custom map_cursor is active');
    mouse(win, 'pointerup', 110);

    mouse(view, 'pointerdown', 200);
    mouse(win, 'pointermove', 220);
    assert.equal(ghost(), null, 'custom map_cursor suppresses even HUD drag ghost on start');
    mouse(win, 'pointerup', 220);

    ws.receive({ t: 'map_cursor', cursor: null });
    mouse(view, 'pointerdown', 200);
    mouse(win, 'pointermove', 211);
    assert.equal(ghost()?.tagName, 'CANVAS', 'clearing map_cursor restores drag ghost eligibility');

    // 4. Toggling dragGhostEnabled=false clears active ghost and suppresses future ghosts.
    game.setDragGhostEnabled(false);
    assert.equal(ghost(), null);
    mouse(win, 'pointerup', 211);
    mouse(view, 'pointerdown', 200);
    mouse(win, 'pointermove', 220);
    assert.equal(ghost(), null, 'dragGhostEnabled=false suppresses drag ghost');
    mouse(win, 'pointerup', 220);
    game.setDragGhostEnabled(true);
  });

  await t.test('ambience and quick mute share the mixer setting and retain other bus levels', () => {
    const input = get('volume-ambience');
    input.valueAsNumber = 35;
    input.oninput();
    assert.equal(game.sounds.getMixer().ambience, .35);
    const mute = get('quick-mute');
    mute.onclick();
    assert.equal(mute.attributes.get('aria-pressed'), 'true');
    assert.equal(get('mute-all').checked, true);
    assert.equal(JSON.parse(storage.getItem('dmrun-settings.audio')).ambience, .35);
    get('mute-all').checked = false;
    get('mute-all').onchange();
    assert.equal(mute.attributes.get('aria-pressed'), 'false');
    assert.deepEqual(game.sounds.getMixer(), {
      master: 1, music: 1, sfx: 1, ambience: .35, muted: false,
      background: 'duck', airAbsorption: true, smoothGain: true,
    });
  });

  await t.test('focusing a docked iframe opens its narrow-screen panel once the document is ready', async () => {
    game.browse('window=browseroutput', '<html>chat</html>');
    const chat = game.windows.get('browseroutput');
    get('side-tabs').children.find(tab => tab.dataset.panel === 'map').onclick();
    game.winset('browseroutput', { focus: 'true' });
    assert.equal(get('game').dataset.panel, 'map');
    frameMessage(chat, { dmrunTopic: '?action=ehjax&type=datum&datum=chatOutput&proc=doneLoading' });
    await new Promise(resolve => setTimeout(resolve, 5));
    assert.equal(document.activeElement, chat.frame);
    assert.equal(get('game').dataset.panel, 'chat');
    get('side-tabs').children.find(tab => tab.dataset.panel === 'map').onclick();
  });

  await t.test('closed telemetry retains only recent network traffic throughout a long session', st => {
    let now = performance.now() + 3000;
    st.mock.method(performance, 'now', () => now);
    const dev = game.devtools;
    for (let i = 0; i < 72_000; i++) {
      now += 50;
      dev.recordPacket(100, { t: 'clock', wt: i });
    }
    assert.ok(dev.packetSamples.length < 150, 'history stayed bounded before the first HUD read');
    assert.equal(dev.telemetryState().kbps, 16.4);
    now += 2001;
    assert.equal(dev.telemetryState().kbps, 0);
  });

  await t.test('open telemetry and inspector reflect live locale changes', () => {
    get('view').focus();
    const sparseUpdate = { t: 'view_delta', atom_order: Array(10_000), screen_order: [], atoms: [[1]], screen: [] };
    for (let i = 0; i < 64; i++) game.devtools.recordPacket(100, sparseUpdate);
    game.devtools.toggleTelemetry(true);
    game.devtools.toggleInspector(true);
    const find = (root, selector) => get(root).querySelector(selector);
    assert.equal(find('inspector', '.insp-title').textContent, 'Live inspector');
    assert.equal(find('telemetry', '.tel-head').children[0].textContent, 'DMRun telemetry');
    assert.ok(find('telemetry', '.tel-grid').children.some(c => c.textContent?.endsWith('99.9% of view rows omitted')));
    setLocale('zh-Hans');
    assert.equal(find('inspector', '.insp-title').textContent, '实时检视器');
    assert.equal(find('telemetry', '.tel-head').children[0].textContent, 'DMRun 性能监视器');
    assert.ok(find('telemetry', '.tel-grid').children.some(c => c.textContent?.endsWith('省略 99.9% 的视图行')));
    // The server echoes the same locale after a settings change.
    const drawerHeader = find('inspector', '.insp-head');
    setLocale('zh-Hans');
    assert.equal(find('inspector', '.insp-head'), drawerHeader);
    game.devtools.toggleTelemetry(false);
    game.devtools.toggleInspector(false);
    setLocale('en');
  });

  await t.test('F3 downloads a local trace and discards it when closed', async st => {
    const dev = game.devtools;
    assert.equal(dev.movement, undefined);
    let download;
    st.mock.method(URL, 'createObjectURL', blob => {
      download = blob;
      return 'blob:movement-trace-test';
    });
    st.mock.method(URL, 'revokeObjectURL', () => {});
    const createElement = document.createElement.bind(document);
    st.mock.method(document, 'createElement', tag => {
      const node = createElement(tag);
      if (tag === 'a') node.click = () => assert.equal(node.download, 'dmrun-movement-trace.json');
      return node;
    });
    dev.toggleTelemetry(true);
    const zone = { t: 'view', cx: 5, cy: 6, rx: 1, ry: 1, atoms: [], screen: [] };
    st.mock.property(game, 'view', zone);
    game.ws.receive(zone);
    const button = get('telemetry').querySelector('.tel-download');
    dev.toggleTelemetry(true);
    assert.equal(button, get('telemetry').querySelector('.tel-download'));
    button.dispatchEvent(new Event('click'));
    await new Promise(resolve => setTimeout(resolve, 0));
    const parsed = JSON.parse(await download.text());
    assert.deepEqual(parsed.events.map(event => event.type), ['ws-callback', 'view-applied']);
    assert.ok(parsed.events[0].msFromStart <= parsed.events[1].msFromStart);
    dev.toggleTelemetry(false);
    assert.equal(dev.movement, undefined);
    download = undefined;
    button.dispatchEvent(new Event('click'));
    assert.equal(download, undefined);
    dev.toggleTelemetry(true);
    assert.equal(JSON.parse(await (await dev.movement.exportTrace(performance.now())).text()).events.length, 0);
    dev.toggleTelemetry(false);
  });

  await t.test('F3 reports the drawn adapter and active backing pixels including anonymous WebGL and Canvas fallback', st => {
    const map = game.canvas, gpu = document.createElement('canvas');
    Object.assign(gpu, { width: 1920, height: 1080 });
    st.mock.property(map, 'width', 1344);
    st.mock.property(map, 'height', 864);
    st.mock.property(game, 'gpu', { canvas: gpu });
    const values = () => get('telemetry').querySelector('.tel-grid').children.map(node => node.textContent);
    const draw = (backend, renderer) => {
      map.dataset.renderer = backend;
      game.gpu.gpuInfo = { backend, renderer, tier: 'unknown' };
      game.recordFrame(performance.now(), backend, 3);
      game.devtools.toggleTelemetry(true);
      return values();
    };
    const previousBackend = map.dataset.renderer;
    try {
      assert.ok(draw('webgl', 'NVIDIA GeForce RTX 4070').includes('NVIDIA GeForce RTX 4070'));
      assert.ok(values().includes('1344×864 → 1920×1080'));
      st.mock.property(game, 'webgpuStatus', { state: 'noAdapter' });
      game.gpu.lastGpuMs = 42.5;
      game.devtools.toggleTelemetry(true);
      assert.ok(values().includes('Browser returned no adapter'));
      assert.ok(values().includes('42.50 ms'));
      assert.ok(draw('webgl', 'Brave').includes('Brave (model unavailable)'));
      assert.ok(draw('webgl', 'WebKit WebGL').includes('WebKit WebGL (model unavailable)'));
      setLocale('zh-Hans');
      assert.ok(values().includes('WebKit WebGL（未提供型号）'));
      assert.ok(draw('canvas', '').includes('未提供型号'));
      assert.ok(values().includes('1344×864 → 1344×864'));
    } finally {
      if (previousBackend) map.dataset.renderer = previousBackend;
      else delete map.dataset.renderer;
      game.reportGpuInfo();
      game.devtools.toggleTelemetry(false);
      setLocale('en');
    }
  });

  await t.test('browser winget returns the map pane and rendered view sizes', st => {
    game.browse('window=map-inspector', 'inspection');
    const w = game.windows.get('map-inspector');
    st.mock.method(get('stage'), 'getBoundingClientRect', () => ({ width: 250, height: 180 }));
    st.mock.method(get('view'), 'getBoundingClientRect', () => ({ width: 210, height: 150 }));
    frameMessage(w, { dmrunCall: 'byond://winget?id=mapwindow.map&property=size,view-size&callback=BYOND.winget:1' });
    assert.deepEqual(w.frame.messages.at(-1), {
      dmrunCallback: {
        name: 'BYOND.winget:1',
        value: { size: { x: 250, y: 180 }, 'view-size': { x: 210, y: 150 } },
      },
      generation: 1,
    });
    game.browse('window=map-inspector', '');
  });

  await t.test('first-visit chat storage matches the SPLURT v5 main page', st => {
    const request = { op: 'get', key: 'tg-chat-state' };
    const state = JSON.parse(game.storage(request));
    const { createdAt, ...page } = state.pageById.main;
    assert.ok(Number.isFinite(createdAt));
    assert.deepEqual(state, {
      version: 5,
      currentPageId: 'main',
      scrollTracking: true,
      pages: ['main'],
      pageById: {
        main: {
          id: 'main', isMain: true, name: 'Main', createdAt,
          unreadCount: 0, hideUnreadCount: false,
          acceptedTypes: Object.fromEntries([
            'adminchat', 'adminlog', 'adminpm', 'attacklog', 'combat', 'deadchat',
            'debug', 'entertainment', 'info', 'localchat', 'looc', 'mentor',
            'modchat', 'ooc', 'prayer', 'radio', 'rlooc', 'subtle', 'system',
            'unknown', 'warning',
          ].map(type => [type, true])),
        },
      },
    });
    for (const corrupt of ['null', 'undefined', '', '{}', '{bad-json']) {
      storage.setItem('dmrun-hub:tg-chat-state', corrupt);
      const { createdAt: corruptCreatedAt, ...corruptPage } = JSON.parse(game.storage(request)).pageById.main;
      assert.ok(Number.isFinite(corruptCreatedAt));
      assert.deepEqual(corruptPage, page);
    }
    storage.removeItem('dmrun-hub:tg-chat-state');
    st.mock.method(storage, 'getItem', () => { throw new Error('storage denied'); });
    const { createdAt: blockedCreatedAt, ...blockedPage } = JSON.parse(game.storage(request)).pageById.main;
    assert.ok(Number.isFinite(blockedCreatedAt));
    assert.deepEqual(blockedPage, page);
    assert.equal(game.storage({ op: 'get', key: 'other' }), null);
  });

  await t.test('live scaling preserves view, overlay and hit coordinates', () => {
    const view = get('view'), scale = get('map-scaling');
    const overlay = game.createOverlay('anchor', { pos: [10.4, 5.6], size: [33, 11], design: [253, 290], anchor1: null, anchor2: null });
    game.gpu = { canvas: new Element(document, 'canvas'), dispose() {} };
    for (const [mode, width, height] of [
      ['integer', 200, 200], ['fit', 253, 253], ['pixel', 100, 100], ['stretch', 253, 290],
    ]) {
      scale.value = mode;
      scale.onchange();
      assert.ok(Math.abs(parseFloat(view.style.width) - width) < 1e-9);
      assert.equal(game.gpu.canvas.style.width, view.style.width);
      const [x, y] = [width / 100, height / 100], zoom = Math.max(x, y);
      assert.equal(get('maptext').style.zoom, String(zoom));
      assert.equal(get('maptext').style.transform, height === width ? '' : `scale(${x / zoom}, ${y / zoom})`);
      assert.ok(Math.abs(parseFloat(view.style.height) - height) < 1e-9);
      assert.equal(game.gpu.canvas.style.height, view.style.height);
      const [mx, my] = game.canvasPoint({ clientX: width / 4, clientY: height / 2 });
      assert.ok(Math.abs(mx - 25) < 1e-9 && Math.abs(my - 50) < 1e-9);
      assert.equal(overlay.box.style.left, '10px');
      assert.equal(overlay.box.style.top, '6px');
    }
    const resolution = get('quality-resolutionScale');
    scale.value = 'fit';
    scale.onchange();
    resolution.value = 'auto-integer';
    resolution.onchange();
    assert.equal(view.style.width, '253px');
    resolution.value = '100%';
    resolution.onchange();
    game.gpu = null;
  });

  await t.test('Canvas pans a cached world batch including entering edge tiles', st => {
    const path = 'pan-fixture.dmi';
    icons.set(path, { img: {}, meta: { w: 32, h: 32, cols: 1, states: { '': { o: 0, d: 1, f: 1 } } } });
    st.after(() => icons.delete(path));
    const draws = [];
    st.mock.method(Element.prototype, 'getContext', function () {
      return { canvas: this, scale() {}, resetTransform() {}, clearRect() {},
        drawImage: (...args) => draws.push([this, ...args]) };
    });
    st.mock.property(game, 'masters', new Map());
    st.mock.property(game, 'maptexts', []);
    st.mock.property(game, 'glides', new Map());
    st.mock.property(game, 'pipelineCanvases', new Map());
    st.mock.property(game, 'pipelineRendered', new Map());
    st.mock.property(game, 'view', { cx: 5, cy: 5, rx: 1, ry: 1, atoms: [] });
    st.mock.property(game, 'cameraOffset', [0, 0]);
    st.mock.property(game, 'ops', [3, 4, 5].map((tx, seq) => ({
      id: tx, tx, ty: 5, px: 0, py: 0, plane: 1, layer: 1, sub: 0,
      icon: path, state: '', dir: 2, alpha: 1, blend: 0, colors: [], seq,
    })));
    const insert = st.mock.method(game.pipelineSprites, 'set');
    game.drawPipeline(0);
    const plane = game.pipelineCanvases.get(1);
    const first = draws.find(([target]) => target === plane);
    assert.equal(first[2], -32);
    assert.equal(first[1].width, 96);
    game.cameraOffset = [12.3, -7.1];
    game.drawPipeline(16);
    const second = draws.filter(([target]) => target === plane).at(-1);
    assert.equal(insert.mock.callCount(), 1);
    assert.equal(second[1], first[1]);
    assert.deepEqual(second.slice(2), [first[2] + 12, first[3] + 7]);
    game.cameraOffset = [100, 0];
    game.drawPipeline(32);
    assert.equal(insert.mock.callCount(), 2, 'a pan outside the cached bounds must reclip');
  });

  await t.test('Canvas keeps relayed HiDPI maptext aligned with clicks during camera tracking and zoom', st => {
    const canvases = new Map(), raster = { canvas: { width: 44, height: 24 }, x: -1, y: -1, width: 22, height: 12 };
    st.mock.method(Element.prototype, 'getContext', function (kind) {
      assert.equal(kind, '2d');
      const context = canvases.get(this) ?? {
        canvas: this, scale: st.mock.fn(), resetTransform() {}, clearRect() {}, save() {}, restore() {}, drawImage: st.mock.fn(),
      };
      canvases.set(this, context);
      return context;
    });
    st.mock.method(game.maptextLayer, 'raster', () => raster);
    st.mock.property(game, 'presentationSize', { width: 200, height: 200 });
    st.mock.property(game, 'pipelineCanvases', new Map());
    st.mock.property(game, 'masters', new Map([[1, { rt: '*text' }], [2, {}]]));
    st.mock.property(game, 'maptexts', [{ id: 1, abs: [0, 0], px: 0, py: 0, plane: 1, screen: true,
      layer: 0, sub: 0, alpha: 1, html: '你好 Hello', w: 20, h: 10, mx: 0, my: 0 }]);
    st.mock.property(game, 'ops', [{ id: 2, abs: [0, 0], px: 0, py: 0, plane: 2, screen: true,
      layer: 0, sub: 0, alpha: 1, source: '*text', icon: '', blend: 0, colors: [], seq: 1 }]);
    st.after(() => { game.canvasPresentation?.remove(); game.canvasPresentation = undefined; });
    game.drawPipeline(0);
    const source = game.pipelineCanvases.get(1), relay = game.pipelineCanvases.get(2), display = game.canvasPresentation;
    for (const canvas of [source, relay, display]) assert.deepEqual([canvas.width, canvas.height], [200, 200]);
    assert.deepEqual(canvases.get(source).scale.mock.calls[0].arguments, [2, 2]);
    assert.deepEqual(canvases.get(source).drawImage.mock.calls[0].arguments, [raster.canvas, -1, 89, 22, 12]);
    assert.deepEqual(canvases.get(relay).drawImage.mock.calls[0].arguments, [source, 0, 0, 100, 100]);
    assert.deepEqual(canvases.get(display).drawImage.mock.calls.at(-1).arguments, [relay, 0, 0, 200, 200]);

    let now = 1000;
    st.mock.method(performance, 'now', () => now);
    const old = { cx: 5, cy: 5, rx: 1, ry: 1, eyeId: 100, atoms: [[99, 5, 5, 0], [100, 5, 5, 2, '', {}, 16]], screen: [] };
    const next = { ...old, cx: 6, atoms: [old.atoms[0], [100, 6, 5, 2, '', {}, 16]] };
    st.mock.property(game, 'view', next);
    st.mock.property(game, 'camera', new CameraFollow());
    st.mock.property(game, 'cameraOffset', [0, 0]);
    st.mock.property(game, 'glides', new Map());
    st.mock.property(game, 'departingAtoms', []);
    st.mock.property(game, 'frameNow', now);
    game.startGlides(null, old);
    game.startGlides(old, next);
    const text = { ...game.maptexts[0], abs: undefined, screen: false, tx: 6, ty: 5 };
    game.maptexts = [text];
    st.mock.property(game, 'mouseOps', [{ ...text, mo: 2 }]);

    const drawAt = time => {
      game.frameNow = now = time;
      game.sampleCamera(now);
      game.drawPipeline(now);
      const [left, bottom] = game.spriteBox(text);
      assert.deepEqual(canvases.get(source).drawImage.mock.calls.at(-1).arguments,
        [raster.canvas, left - 1, 89 - bottom, 22, 12]);
      return left;
    };
    const left = drawAt(1032);
    assert.ok(Number.isInteger(left) && left > 32 && left < 64);

    win.devicePixelRatio = 1.25;
    st.mock.property(game, 'presentationDpr', 1);
    st.after(() => { delete win.devicePixelRatio; });
    const rasterScale = st.mock.method(game.maptextLayer, 'setDisplayScale');
    const scale = get('map-scaling');
    scale.value = 'integer';
    scale.onchange();
    const zoomedLeft = drawAt(1032);
    assert.equal(zoomedLeft, left);
    for (const canvas of [source, relay, display]) assert.deepEqual([canvas.width, canvas.height], [300, 300]);
    assert.deepEqual(canvases.get(source).scale.mock.calls.at(-1).arguments, [3, 3]);
    assert.deepEqual(rasterScale.mock.calls.at(-1).arguments, [3]);

    const view = get('view'), rect = view.getBoundingClientRect();
    const point = { clientX: rect.left + rect.width * (left + 4.5) / 100,
      clientY: rect.bottom - rect.height * 39.5 / 100 };
    st.mock.property(game.settings.display, 'clickRipples', true);
    game.sendClick(point, 'left');
    const { t: type, id, ix, iy } = ws.sent.at(-1);
    assert.deepEqual({ type, id, ix, iy }, { type: 'click', id: 1, ix: 5, iy: 8 });
    const pulse = get('view-feedback').querySelector('.click-pulse');
    assert.ok(pulse);
    st.after(() => game.feedback.clearPulses());
    scale.value = 'stretch';
    scale.onchange();
    const movedLeft = drawAt(1060);
    assert.ok(movedLeft < left);
    for (const canvas of [source, relay, display]) assert.deepEqual([canvas.width, canvas.height], [316, 363]);
    assert.deepEqual(canvases.get(source).scale.mock.calls.at(-1).arguments, [3.16, 3.63]);
    assert.deepEqual(rasterScale.mock.calls.at(-1).arguments, [3.63]);
    game.feedback.update(now);
    const pulseLeft = parseFloat(/translate3d\(([-0-9.]+)cqw/.exec(pulse.style.transform)?.[1] ?? 'NaN');
    assert.ok(Math.abs(pulseLeft - (movedLeft + 4.5)) < 1e-9);
  });

  await t.test('selecting a renderer replaces the URL override and reports refused software adapters', async st => {
    const select = get('renderer-pref');
    select.value = 'webgl';
    select.onchange();
    assert.equal(game.gpuMode, 'webgl');
    const oldHistory = globalThis.history;
    location.searchParams.set('renderer', 'webgl');
    globalThis.history = { state: {}, replaceState(_, __, url) { location.href = url.href; } };
    try {
      select.value = 'canvas';
      select.onchange();
      assert.equal(location.searchParams.has('renderer'), false);
      assert.equal(game.gpuMode, 'canvas');
    } finally { globalThis.history = oldHistory; }
    const adapter = { hardware: false, gpuInfo: { tier: 'software' }, dispose: st.mock.fn() };
    st.mock.method(WebGPUCompositor, 'create', async () => adapter);
    st.mock.getter(globalThis, 'navigator', () => ({ gpu: {} }));
    select.value = 'webgpu';
    select.onchange();
    const view = game.view;
    game.view = { pipeline: true };
    const render = st.mock.method(game, 'drawGPUPipeline');
    game.draw(0);
    assert.equal(render.mock.callCount(), 0);
    game.view = view;
    await game.webgpuStartup;
    assert.equal(WebGPUCompositor.create.mock.calls[0].arguments[0], false);
    assert.equal(adapter.dispose.mock.callCount(), 1);
    assert.equal(game.webgpuStatus?.state, 'software');
    assert.equal(game.gpu, null);
    assert.equal(get('webgpu-status').textContent, 'WebGPU · Browser offered only a software adapter');
    assert.equal(get('retry-webgpu').hidden, false);
    get('retry-webgpu').dispatchEvent(new Event('click'));
    await game.webgpuStartup;
    assert.equal(WebGPUCompositor.create.mock.callCount(), 2);
    select.value = 'canvas';
    select.onchange();
  });

  await t.test('WebGL requests high performance and preserves its buffer only when opted in', st => {
    const gl = new Proxy({
      getExtension: name => name === 'WEBGL_debug_renderer_info' ? { UNMASKED_RENDERER_WEBGL: 1 } : null,
      getParameter: name => name === 1 ? 'ANGLE (Intel UHD Graphics 770)' : 'WebKit WebGL',
      isContextLost: () => false,
      RENDERER: 2,
    }, { get: (target, key) => target[key] ?? (() => ({})) });
    const getContext = st.mock.fn(() => gl);
    const canvas = { getContext };
    st.mock.method(document, 'createElement', () => canvas);
    const attributes = {
      alpha: false, antialias: false, depth: false, stencil: false,
      premultipliedAlpha: true, preserveDrawingBuffer: false,
      powerPreference: 'high-performance', desynchronized: false,
    };
    assert.deepEqual(new GLCompositor().gpuInfo, {
      backend: 'webgl', renderer: 'ANGLE (Intel UHD Graphics 770)', tier: 'integrated',
    });
    assert.deepEqual(getContext.mock.calls.map(call => call.arguments), [['webgl2', attributes]]);

    getContext.mock.resetCalls();
    getContext.mock.mockImplementationOnce(() => null);
    gl.getExtension = () => null;
    game.gpuMode = 'webgl';
    game.search.set('preserveBuffer', '1');
    const attach = st.mock.method(game, 'attachGpu', () => {});
    try {
      game.ensureGpu();
      assert.deepEqual(getContext.mock.calls.map(call => call.arguments), [
        ['webgl2', { ...attributes, preserveDrawingBuffer: true }],
        ['webgl2', {
          alpha: false, antialias: false, depth: false, stencil: false,
          premultipliedAlpha: true, preserveDrawingBuffer: true,
        }],
      ]);
      assert.deepEqual(attach.mock.calls[0].arguments[0].gpuInfo, {
        backend: 'webgl', renderer: 'WebKit WebGL', tier: 'unknown',
      });
      assert.equal(attach.mock.calls[0].arguments[0].hardware, true);
    } finally {
      game.search.delete('preserveBuffer');
      game.gpuMode = 'canvas';
    }
  });

  await t.test('Auto avoids a known software WebGL driver, but permits explicit WebGL and redacted adapters', st => {
    const released = st.mock.fn();
    const shader = st.mock.fn(() => ({}));
    let name = 'ANGLE (Google, Vulkan SwiftShader Device)';
    const gl = new Proxy({
      getExtension: ext => ext === 'WEBGL_debug_renderer_info' ? { UNMASKED_RENDERER_WEBGL: 1 }
        : ext === 'WEBGL_lose_context' ? { loseContext: released } : null,
      getParameter: key => key === 1 ? name : key === 2 ? 'WebKit WebGL' : 8,
      createShader: shader, RENDERER: 2,
    }, { get: (target, key) => target[key] ?? (() => ({})) });
    const canvas = new Element(document, 'canvas');
    canvas.getContext = st.mock.fn(() => gl);
    const create = document.createElement.bind(document);
    st.mock.method(document, 'createElement', tag => tag === 'canvas' ? canvas : create(tag));
    st.mock.method(game, 'startWebGPU', () => {});
    st.mock.method(game, 'attachGpu', backend => { game.gpu = backend; });
    const select = get('renderer-pref');
    const choose = value => { select.value = value; select.onchange(); };
    try {
      choose('auto');
      assert.equal(game.ensureGpu(), null);
      assert.equal(game.gpuDisabled, 'software_webgl');
      assert.equal(game.ensureGpu(), null);
      assert.equal(game.drawGPUPipeline(0), false);
      assert.equal(game.canvasFallback, 'software_webgl');
      game.recordFrame(0, 'canvas', 2);
      const tip = get('gpu-guidance'), badge = get('player-metrics');
      for (const locale of ['en', 'zh-Hans', 'zh-Hant', 'ja', 'ko', 'ru', 'es']) {
        setLocale(locale);
        assert.equal(tip.hidden, false);
        assert.equal(tip.textContent, text('canvasSoftwareWebGL'));
        assert.match(tip.textContent, /Canvas/);
        assert.match(text('tipRenderer'), /Canvas/);
        assert.equal(badge.title.split(tip.textContent).length, 2, locale + ': one reason in the badge');
      }
      setLocale('en');
      assert.equal(released.mock.callCount(), 1, 'one context released, no frame-by-frame retries');
      assert.equal(canvas.getContext.mock.callCount(), 1);
      assert.equal(shader.mock.callCount(), 0, 'no shader compilation on CPU');
      choose('webgl');
      assert.equal(game.ensureGpu().gpuInfo.tier, 'software');
      assert.ok(shader.mock.callCount() > 0);
      choose('auto');
      assert.equal(game.gpu, null, 'explicit software backend detached when Auto resumes');
      assert.equal(game.ensureGpu(), null);
      assert.equal(game.gpuDisabled, 'software_webgl');
      choose('canvas');
      game.recordFrame(1, 'canvas', 2);
      assert.equal(tip.hidden, true, 'no warnings when Canvas was selected deliberately');
      for (const [renderer, tier] of [['WebKit WebGL', 'unknown'], ['Intel UHD Graphics 770', 'integrated'], ['RTX 4070', 'discrete']]) {
        name = renderer;
        choose('auto');
        assert.equal(game.ensureGpu().gpuInfo.tier, tier);
        choose('canvas');
      }
    } finally {
      setLocale('en');
      choose('canvas');
      game.setFallback();
    }
  });

  await t.test('a late hardware WebGPU device can recover after software WebGL was skipped', async st => {
    st.mock.getter(globalThis, 'navigator', () => ({ gpu: {} }));
    const pending = Promise.withResolvers();
    st.mock.method(WebGPUCompositor, 'create', () => pending.promise);
    const select = get('renderer-pref');
    const backend = { kind: 'webgpu', gpuInfo: { backend: 'webgpu', renderer: 'GPU', tier: 'integrated' },
      canvas: new Element(document, 'canvas'), hardware: true, dispose: st.mock.fn() };
    try {
      select.value = 'auto';
      select.onchange();
      const loading = game.webgpuStartup;
      game.gpuDisabled = 'software_webgl';
      pending.resolve(backend);
      await loading;
      assert.equal(game.ensureGpu(), backend);
      assert.equal(game.gpuDisabled, false);
    } finally {
      select.value = 'canvas';
      select.onchange();
    }
  });

  await t.test('WebGPU requests high performance first on Windows Chromium and retries adapter failures', async st => {
    const deviceCancellation = new Error('End test before initializing a device');
    const requestDevice = st.mock.fn(async () => { throw deviceCancellation; });
    const hardware = { features: new Set(), info: { vendor: 'nvidia', isFallbackAdapter: false }, requestDevice };
    const fallback = { features: new Set(), isFallbackAdapter: true, requestDevice: () => assert.fail('Software device selected') };
    const preference = [{ powerPreference: 'high-performance' }];
    const requestAdapter = st.mock.fn(async () => hardware);
    st.mock.getter(globalThis, 'navigator', () => ({
      gpu: { requestAdapter }, platform: 'Win32', userAgent: 'Chrome/158.0 Edg/158.0',
    }));

    for (const [first, expected] of [
      [async () => hardware, [preference]],
      [async () => null, [preference, []]],
      [async () => { throw new Error('Adapter request rejected'); }, [preference, []]],
      [async () => fallback, [preference, []]],
      [async () => ({ ...fallback, isFallbackAdapter: undefined, info: { isFallbackAdapter: true } }), [preference, []]],
    ]) {
      requestAdapter.mock.resetCalls();
      requestDevice.mock.resetCalls();
      requestAdapter.mock.mockImplementationOnce(first);
      await assert.rejects(WebGPUCompositor.create(false), deviceCancellation);
      assert.deepEqual(requestAdapter.mock.calls.map(call => call.arguments), expected);
      assert.equal(requestDevice.mock.callCount(), 1);
    }

    requestAdapter.mock.resetCalls();
    requestAdapter.mock.mockImplementation(async () => null);
    requestAdapter.mock.mockImplementationOnce(async () => fallback);
    await assert.rejects(WebGPUCompositor.create(false), /Only software WebGPU adapter available/);
    assert.deepEqual(requestAdapter.mock.calls.map(call => call.arguments), [preference, []]);
  });

  await t.test('automatic rendering prefers WebGPU across platforms and preserves a live fallback until presentation', async st => {
    const make = (kind, tier) => ({
      kind, hardware: tier !== 'unknown', gpuInfo: { backend: kind, renderer: '', tier },
      canvas: new Element(document, 'canvas'), dispose: st.mock.fn(),
    });
    st.mock.getter(globalThis, 'navigator', () => ({ gpu: {}, platform: 'Linux', userAgent: 'Brave' }));
    const create = st.mock.method(WebGPUCompositor, 'create');
    const pending = () => {
      const deferred = Promise.withResolvers();
      create.mock.mockImplementationOnce(() => deferred.promise);
      game.startWebGPU();
      return deferred;
    };
    st.after(() => { game.disposeGpu(); game.gpuMode = 'canvas'; });
    for (const mode of ['canvas', 'webgl']) {
      game.gpuMode = mode;
      game.startWebGPU();
      assert.equal(create.mock.callCount(), 0);
    }
    game.gpuMode = 'auto';
    for (const tier of ['integrated', 'unknown', 'discrete']) {
      const deferred = pending(), device = make('webgpu', tier);
      assert.equal(game.ensureGpu(), null);
      const ready = game.webgpuStartup;
      deferred.resolve(device);
      await ready;
      assert.equal(game.ensureGpu(), device);
      game.disposeGpu();
    }
    for (const success of [true, false]) {
      const fallback = make('webgl', 'integrated'), device = make('webgpu', 'unknown');
      const deferred = pending(), ready = game.webgpuStartup;
      // The adapter arrived after WebGL's first frame.
      game.attachGpu(fallback);
      deferred.resolve(device);
      await ready;
      assert.equal(game.ensureGpu(), fallback);
      assert.equal(game.promoteWebGPU(() => success), success);
      assert.equal(game.ensureGpu(), success ? device : fallback);
      assert.equal(fallback.dispose.mock.callCount(), Number(success));
      assert.equal(device.dispose.mock.callCount(), Number(!success));
      game.disposeGpu();
    }
    const deferred = pending(), ready = game.webgpuStartup;
    game.disposeGpu();
    game.gpuMode = 'webgl';
    const stale = make('webgpu', 'discrete');
    deferred.resolve(stale);
    await ready;
    assert.equal(stale.dispose.mock.callCount(), 1);
    assert.equal(game.gpu, null);
    game.gpuMode = 'auto';
    const lost = make('webgpu', 'integrated');
    game.attachGpu(lost);
    game.failedGPUFrame({ code: 'device_lost' });
    const count = create.mock.callCount();
    game.startWebGPU();
    assert.equal(create.mock.callCount(), count, 'lost WebGPU is not retried before the WebGL fallback');
    assert.equal(lost.dispose.mock.callCount(), 1);
  });

  await t.test('automatic WebGPU waits only through its startup grace period and ignores insecure origins', async st => {
    const old = Object.getOwnPropertyDescriptor(globalThis, 'isSecureContext');
    st.after(() => {
      if (old) Object.defineProperty(globalThis, 'isSecureContext', old);
      else delete globalThis.isSecureContext;
      game.disposeGpu();
      game.gpuMode = 'canvas';
    });
    const deferred = Promise.withResolvers();
    const create = st.mock.method(WebGPUCompositor, 'create', () => deferred.promise);
    st.mock.getter(globalThis, 'navigator', () => ({ gpu: {} }));
    const timer = st.mock.method(globalThis, 'setTimeout', () => 123);
    game.gpuMode = 'auto';
    Object.defineProperty(globalThis, 'isSecureContext', { configurable: true, value: false });
    game.startWebGPU();
    assert.equal(create.mock.callCount(), 0);
    assert.equal(game.webgpuStatus.state, 'insecure');
    game.disposeGpu();
    Object.defineProperty(globalThis, 'isSecureContext', { configurable: true, value: true });
    game.startWebGPU();
    const ready = game.webgpuStartup;
    assert.equal(game.ensureGpu(), null);
    const [expire] = timer.mock.calls.at(-1).arguments;
    expire();
    assert.equal(game.webgpuGrace, undefined);
    deferred.reject(new Error('adapter unavailable'));
    await ready;
    assert.equal(game.webgpuStartup, undefined);
    game.startWebGPU();
    assert.equal(create.mock.callCount(), 1);
  });

  await t.test('WebGPU selection cancels stale requests before and after device creation', async st => {
    const device = Promise.withResolvers(), result = { destroy: st.mock.fn() };
    const requestDevice = st.mock.fn(() => device.promise);
    const adapter = { features: new Set(), requestDevice, info: { isFallbackAdapter: false } };
    const requestAdapter = st.mock.fn(async () => adapter);
    st.mock.getter(globalThis, 'navigator', () => ({ gpu: { requestAdapter } }));
    await assert.rejects(WebGPUCompositor.create(false, () => false), /cancelled/);
    assert.equal(requestDevice.mock.callCount(), 0);
    let current = true;
    const pending = WebGPUCompositor.create(false, () => current);
    await Promise.resolve();
    assert.equal(requestDevice.mock.callCount(), 1);
    current = false;
    device.resolve(result);
    await assert.rejects(pending, /cancelled/);
    assert.equal(result.destroy.mock.callCount(), 1);
  });

  await t.test('colored atlases exceeding 64 MiB stay resident across draws', async st => {
    const width = 2048, height = 1024;
    const buffer = new ArrayBuffer(8 + width * height * 4);
    const header = new DataView(buffer);
    header.setUint32(0, width, true);
    header.setUint32(4, height, true);
    const fetch = st.mock.method(globalThis, 'fetch', async () => ({
      ok: true,
      arrayBuffer: async () => buffer,
    }));
    const images = Array.from({ length: 9 }, (_, i) => ({
      src: `http://localhost/rsc/atlas-${i}.dmi`,
      naturalWidth: width,
      naturalHeight: height,
    }));
    for (const image of images) requestRawPixels(image);
    await new Promise(resolve => setImmediate(resolve));
    for (const image of images) {
      assert.equal(rawPixels.get(image)?.data.buffer, buffer);
      requestRawPixels(image);
    }
    assert.equal(fetch.mock.callCount(), images.length);
  });

  await t.test('frame muting preserves game-muted media and applies to newly playing media', () => {
    const a = game.windows.get('a');
    const toggle = get('mute-all');
    toggle.checked = true;
    toggle.onchange();
    assert.equal(game.sounds.getMixer().muted, true);
    assert.deepEqual(a.frame.messages.at(-1), { dmrunMuted: true });
    game.browse('window=a', 'replacement');
    const script = [...a.frame.srcdoc.matchAll(/<script>([^]*?)<\/script>/g)].at(-1)[1];
    const childWindow = new EventTarget(), childDoc = new EventTarget(), parent = {};
    class Media { constructor(muted) { this.muted = muted; } }
    const media = new Media(false), silent = new Media(true), later = new Media(false);
    childDoc.querySelectorAll = () => [media, silent];
    runInNewContext(script, { window: childWindow, document: childDoc, parent, HTMLMediaElement: Media });
    assert.ok(media.muted && silent.muted);
    const play = new Event('play');
    Object.defineProperty(play, 'target', { value: later });
    childDoc.dispatchEvent(play);
    assert.ok(later.muted);
    event(childWindow, 'message', { source: {}, data: { dmrunMuted: false } });
    assert.ok(media.muted);
    toggle.checked = false;
    toggle.onchange();
    event(childWindow, 'message', { source: parent, data: a.frame.messages.at(-1) });
    assert.ok(!media.muted && !later.muted && silent.muted);
    frameMessage(a, { dmrunDocumentLoaded: 2 }, 2);
    assert.deepEqual(a.frame.messages.at(-1), { dmrunMuted: false });
  });

  await t.test('locale packets, IME guards, macros and map cursor reach their owners', st => {
    ws.receive({ t: 'locale', locale: 'zh-Hans' });
    assert.equal(get('live-locale').value, 'zh-Hans');
    assert.equal(storage.getItem('dmrun-locale'), 'zh-Hans');
    get('live-locale').value = 'en';
    event(get('live-locale'), 'change');
    assert.deepEqual(ws.sent.at(-1), { t: 'locale', locale: 'en' });
    assert.equal(document.documentElement.lang, 'en');
    game.winset('all-keys', { parent: 'default', name: 'Any', command: 'keydown [[*]]' });
    assert.equal(game.input.gameMode, 'macros');
    game.winset('all-keys', { parent: 'null' });
    assert.equal(game.input.gameMode, 'map');
    const cmd = get('cmd');
    cmd.value = 'draft';
    cmd.focus();
    const before = ws.sent.length;
    event(cmd, 'keydown', { key: 'Enter', isComposing: true });
    assert.equal(ws.sent.length, before);
    assert.equal(cmd.value, 'draft');
    event(cmd, 'keydown', { key: 'Escape' });
    assert.equal(document.activeElement, game.canvas);
    const set = st.mock.method(game.mapCursor, 'set', async () => {});
    ws.receive({ t: 'map_cursor', cursor: { icon: 'pointer.dmi', state: 'cross' } });
    assert.deepEqual(set.mock.calls[0].arguments, [{ icon: 'pointer.dmi', state: 'cross' }]);
    ws.receive({ t: 'map_cursor', cursor: null });
    assert.deepEqual(set.mock.calls[1].arguments, [null]);
  });

  await t.test('unflagged IME commit, settings focus and iframe focus are isolated from map keys', () => {
    const btn = get('player-settings'), cmd = get('cmd');
    const count = () => ws.sent.filter(packet => packet.t === 'command' || packet.t === 'cmd').length;
    const start = count();
    cmd.focus();
    cmd.value = '中文';
    event(cmd, 'compositionstart');
    event(cmd, 'keydown', { key: 'Enter' });
    assert.equal(cmd.value, '中文');
    assert.equal(count(), start);
    event(cmd, 'compositionend');
    event(cmd, 'keydown', { key: 'Enter', repeat: true });
    assert.equal(count(), start);
    event(cmd, 'keydown', { key: 'Enter' });
    assert.equal(count(), start + 1);
    assert.equal(cmd.value, '');
    btn.open = true;
    const view = get('view');
    view.focus();
    const key = () => {
      const e = new Event('keydown', { cancelable: true });
      Object.assign(e, { code: 'KeyW', key: 'w' });
      e.composedPath = () => [view];
      win.dispatchEvent(e);
    };
    key();
    assert.equal(count(), start + 1);
    const outside = new Event('pointerdown');
    outside.composedPath = () => [view];
    document.dispatchEvent(outside);
    assert.equal(btn.open, false);
    game.windows.get('a').frame.focus();
    key();
    assert.equal(count(), start + 1);
    const moves = ws.sent.filter(packet => packet.t === 'move').length;
    view.focus();
    key();
    event(win, 'keyup', { key: 'w', code: 'KeyW' });
    assert.equal(ws.sent.filter(packet => packet.t === 'move').length, moves + 1);
  });

  await t.test('a prompt blocks map shortcuts and composing Enter leaves its reply pending', st => {
    st.mock.timers.enable({ apis: ['setTimeout'] });
    ws.receive({ t: 'prompt', id: 71, kind: 'text', message: 'Name', title: '', default: '李', choices: [] });
    const modal = document.querySelector('.modal');
    const input = modal.querySelector('input');
    assert.equal(game.input.refresh(), 'window');
    const before = ws.sent.length;
    event(input, 'keydown', { key: 'Enter', keyCode: 229 });
    assert.equal(ws.sent.length, before);
    assert.equal(modal.parentElement, document.body);
    event(input, 'keydown', { key: 'Enter' });
    assert.deepEqual(ws.sent.at(-1), { t: 'prompt_reply', id: 71, value: '李' });
    assert.ok(modal.isConnected && modal.inert);
    assert.equal(document.querySelector('.modal'), null);
    assert.equal(game.input.refresh(), 'map');
    event(input, 'keydown', { key: 'Enter' });
    assert.equal(ws.sent.length, before + 1);
    st.mock.timers.tick(119);
    assert.ok(modal.isConnected);
    assert.equal(document.activeElement?.id, 'view');
    st.mock.timers.tick(1);
    assert.equal(modal.isConnected, false);
  });

  await t.test('Tab and Shift+Tab wrap within a game prompt', () => {
    game.prompt({ t: 'prompt', kind: 'alert', title: 'Fixture', message: 'Choose', choices: ['Yes', 'No'], id: 917 });
    const box = document.body.querySelector('.modal').querySelector('.modal-box');
    const [first, last] = box.querySelectorAll('button');
    assert.equal(document.activeElement, first);
    event(box, 'keydown', { key: 'Tab', shiftKey: true });
    assert.equal(document.activeElement, last);
    event(box, 'keydown', { key: 'Tab' });
    assert.equal(document.activeElement, first);
    first.onclick();
    assert.equal(document.activeElement, get('view'));
  });

  await t.test('nullable lists send an explicit null and preserve choices with identical labels', st => {
    st.mock.timers.enable({ apis: ['setTimeout'] });
    const choices = Array.from({ length: 30 }, (_, index) => `choice-${index}`);
    const show = (id, cancelable) => game.prompt({
      t: 'prompt', kind: 'list', title: 'Fixture', message: 'Choose', id, choices,
      labels: choices.map(() => 'Same label'), cancelable,
    });
    show(918, true);
    let box = document.querySelector('.modal').querySelector('.modal-box');
    let list = box.querySelector('select');
    let [ok, cancel] = box.querySelectorAll('button');
    assert.equal(list.selectedIndex, -1);
    assert.equal(ok.disabled, true);
    assert.equal(document.activeElement, list);
    event(box, 'keydown', { key: 'Escape', keyCode: 229 });
    assert.ok(document.querySelector('.modal'));
    event(box, 'keydown', { key: 'Escape' });
    assert.deepEqual(ws.sent.at(-1), { t: 'prompt_reply', id: 918, value: null });
    cancel.onclick();
    assert.equal(ws.sent.filter(packet => packet.t === 'prompt_reply' && packet.id === 918).length, 1);
    st.mock.timers.tick(120);

    show(919, false);
    box = document.querySelector('.modal').querySelector('.modal-box');
    list = box.querySelector('select');
    [ok, cancel] = box.querySelectorAll('button');
    assert.equal(cancel, undefined);
    event(box, 'keydown', { key: 'Escape' });
    assert.ok(document.querySelector('.modal'));
    list.selectedIndex = 29;
    list.onchange();
    assert.equal(ok.disabled, false);
    ok.onclick();
    assert.deepEqual(ws.sent.at(-1), { t: 'prompt_reply', id: 919, value: choices[29] });
    st.mock.timers.tick(120);
  });

  await t.test('file, sound, icon, and color prompts upload via /api/prompt-upload, recover from errors, and support cancel', async st => {
    const requests = [];
    let nextResponse = () => Response.json({ ok: true, name: 'clip.ogg', size: 8 });
    st.mock.method(globalThis, 'fetch', async (url, init) => {
      requests.push({ url, init });
      return nextResponse();
    });

    // 1. Sound prompt sets audio accept filter, retries after server error, then submits upload_token.
    ws.receive({
      t: 'prompt', id: 920, kind: 'sound', title: 'Sound', message: 'Pick audio',
      choices: [], cancelable: true, default: null, upload_token: 'tok-sound-920', max_bytes: 1024,
    });
    let box = document.querySelector('.modal').querySelector('.modal-box');
    let input = box.querySelector('input');
    assert.equal(input.getAttribute('type'), 'file');
    assert.ok(input.getAttribute('accept')?.includes('.ogg'));
    assert.ok(input.getAttribute('accept')?.includes('.flac'));
    let [ok, cancel] = box.querySelectorAll('button');
    let status = box.querySelector('.modal-file-status');

    // Confirming with no file selected shows an error without calling fetch.
    await ok.onclick();
    assert.equal(requests.length, 0);
    assert.equal(status.dataset.state, 'error');

    // Oversized file is rejected client-side without calling fetch.
    input.files = [{ name: 'huge.ogg', size: 2048 }];
    await ok.onclick();
    assert.equal(requests.length, 0);
    assert.equal(status.dataset.state, 'error');

    // Failed HTTP upload re-enables controls so user can retry.
    const fakeFile = { name: 'my clip.ogg', size: 8 };
    input.files = [fakeFile];
    nextResponse = () => new Response(JSON.stringify({ ok: false, error: 'temporary failure' }), { status: 500 });
    await ok.onclick();
    assert.equal(requests.length, 1);
    assert.ok(requests[0].url.includes('/api/prompt-upload?id=920&token=tok-sound-920&name=my%20clip.ogg'));
    assert.equal(requests[0].init.method, 'POST');
    assert.equal(requests[0].init.credentials, 'same-origin');
    assert.equal(requests[0].init.body, fakeFile);
    assert.equal(ok.disabled, false);
    assert.equal(input.disabled, false);
    assert.equal(cancel.disabled, false);
    assert.equal(status.dataset.state, 'error');
    assert.ok(document.querySelector('.modal'));

    // Retry succeeds and replies with upload_token.
    nextResponse = () => Response.json({ ok: true, name: 'my clip.ogg', size: 8 });
    await ok.onclick();
    assert.equal(requests.length, 2);
    assert.deepEqual(ws.sent.at(-1), { t: 'prompt_reply', id: 920, value: 'tok-sound-920' });
    assert.equal(document.querySelector('.modal'), null);
    await new Promise(r => setTimeout(r, 130));

    // 2. Icon prompt sets image/.dmi accept filter; file prompt omits accept and supports cancel.
    ws.receive({
      t: 'prompt', id: 921, kind: 'icon', title: 'Icon', message: 'Pick icon',
      choices: [], cancelable: true, default: null, upload_token: 'tok-icon-921', max_bytes: 1024,
    });
    box = document.querySelector('.modal').querySelector('.modal-box');
    input = box.querySelector('input');
    assert.ok(input.getAttribute('accept')?.includes('.dmi'));
    assert.ok(input.getAttribute('accept')?.includes('.png'));
    box.querySelectorAll('button')[1].onclick();
    assert.deepEqual(ws.sent.at(-1), { t: 'prompt_reply', id: 921, value: null });
    await new Promise(r => setTimeout(r, 130));

    ws.receive({
      t: 'prompt', id: 922, kind: 'file', title: 'File', message: 'Pick any file',
      choices: [], cancelable: true, default: null, upload_token: 'tok-file-922', max_bytes: 1024,
    });
    box = document.querySelector('.modal').querySelector('.modal-box');
    input = box.querySelector('input');
    assert.equal(input.getAttribute('accept'), null);
    box.querySelectorAll('button')[1].onclick();
    assert.deepEqual(ws.sent.at(-1), { t: 'prompt_reply', id: 922, value: null });
    await new Promise(r => setTimeout(r, 130));

    // 3. Color prompt initializes picker + hex input from default and submits #rrggbb.
    ws.receive({
      t: 'prompt', id: 923, kind: 'color', title: 'Color', message: 'Pick color',
      choices: [], cancelable: true, default: '#33AA77',
    });
    box = document.querySelector('.modal').querySelector('.modal-box');
    const [picker, hex] = box.querySelectorAll('input');
    assert.equal(picker.getAttribute('type'), 'color');
    assert.equal(picker.value, '#33aa77');
    assert.equal(hex.value, '#33aa77');
    hex.value = '#123456';
    event(hex, 'input');
    assert.equal(picker.value, '#123456');
    box.querySelectorAll('button')[0].onclick();
    assert.deepEqual(ws.sent.at(-1), { t: 'prompt_reply', id: 923, value: '#123456' });
    await new Promise(r => setTimeout(r, 130));
  });

  await t.test('a busy GPU preserves the latest view and presents its final pose when the queue drains', st => {
    let available = true;
    st.mock.property(game, 'gpuMode', 'webgpu');
    st.mock.property(game, 'gpu', { kind: 'webgpu', canvas: new Element(document, 'canvas'), canPresentFrame: () => available });
    const previousBackend = game.canvas.dataset.renderer;
    game.canvas.dataset.renderer = 'webgpu';
    st.after(() => { game.canvas.dataset.renderer = previousBackend; });
    const rendered = st.mock.method(game, 'drawGPUPipeline', () => true);
    st.mock.method(game, 'drawMaptext', () => {});
    st.mock.method(game, 'canvasPoint', () => [16, 16]);
    st.mock.method(game, 'spriteBox', () => [0, 0]);
    let now = performance.now() + 100;
    const draw = () => game.draw(now += 100);
    const send = id => ws.receive({ t: 'view', cx: 1, cy: 1, rx: 1, ry: 1, wt: id,
      atoms: [[id, 1, 1, 1, 'target', { m: 2 }]], screen: [], pipeline: true });
    const cursor = { clientX: 16, clientY: 16 };
    send(11); draw();
    assert.equal(game.hit(cursor)?.id, 11);
    const previousTime = game.frameNow;
    available = false;
    send(12); draw();
    send(13); draw();
    assert.equal(game.frameNow, previousTime);
    assert.equal(game.hit(cursor)?.id, 11);
    assert.equal(game.view.wt, 13);
    assert.equal(rendered.mock.callCount(), 1);
    available = true;
    draw();
    assert.equal(game.hit(cursor)?.id, 13);
    assert.equal(rendered.mock.callCount(), 2);
    draw();
    assert.equal(rendered.mock.callCount(), 2);
  });

  await t.test('GPU draws while an alpha mask loads and applies it when the DMI arrives', async st => {
    const path = 'generated-mask.dmi';
    const meta = { w: 32, h: 32, cols: 1, states: { '': { o: 0, d: 1, f: 1, delays: [] } } };
    const image = globalThis.Image;
    let loadedImage;
    globalThis.Image = class {
      set src(url) {
        assert.equal(url, '/rsc/' + path);
        loadedImage = this;
      }
    };
    st.after(() => {
      globalThis.Image = image;
      icons.delete(path);
      game.masters.clear();
      game.disposeGpu();
    });
    const fetch = st.mock.method(globalThis, 'fetch', async url => {
      if (url === '/meta-batch?path=' + path || url === '/rsc-batch?path=' + path) {
        return new Response(null, { status: 404 });
      }
      assert.equal(url, '/meta/' + path);
      return Response.json(meta);
    });
    game.view = { cx: 0, cy: 0, rx: 1, ry: 1 };
    game.masters.set(-4, { filters: [{ type: 'alpha', icon: path }] });
    for (const kind of ['webgl', 'webgpu']) {
      game.gpuMode = kind;
      const gpu = {
        kind, canvas: new Element(document, 'canvas'),
        create: (width, height) => ({ width, height }), clear() {}, blend() {}, sprites() {},
        unpremultiply() {}, color() {}, destroy() {}, dispose() {}, mask: st.mock.fn(), present: st.mock.fn(),
      };
      icons.delete(path);
      game.attachGpu(gpu);
      st.mock.method(game.gpuTextures, 'frame', () => ({ image: { width: 32, height: 32 }, uv: [0, 0, 1, 1] }));
      assert.equal(game.drawGPUPipeline(0), true);
      assert.equal(game.canvas.dataset.renderer, kind);
      assert.equal(gpu.mask.mock.callCount(), 0);

      await new Promise(resolve => setImmediate(resolve));
      assert.ok(loadedImage);
      loadedImage.onload();
      loadedImage = undefined;
      await new Promise(resolve => setImmediate(resolve));
      assert.equal(game.drawGPUPipeline(1), true);
      assert.equal(game.canvas.dataset.renderer, kind);
      assert.equal(gpu.mask.mock.callCount(), 1);
      assert.equal(gpu.present.mock.callCount(), 2);
      game.disposeGpu();
    }
    assert.equal(fetch.mock.callCount(), 4);
  });

  await t.test('GPU rejects only the failing frame and disposes a lost device before retry', st => {
    game.gpuMode = 'webgl';
    const gpu = {
      kind: 'webgl', canvas: new Element(document, 'canvas'),
      create: (width, height) => ({ width, height }), clear() {}, blend() {}, color: st.mock.fn(), destroy() {},
      displace: st.mock.fn(), present: st.mock.fn(), dispose: st.mock.fn(),
    };
    game.attachGpu(gpu);
    game.view = { cx: 0, cy: 0, rx: 1, ry: 1 };
    const region = { image: { width: 32, height: 32 }, uv: [0, 0, 1, 1] };
    let iconReady = false;
    st.mock.method(game.gpuTextures, 'filterIcon', () => iconReady ? region : null);
    const fallback = st.mock.method(game.devtools, 'setCanvasFallback');
    game.masters.set(0, { filters: [{ type: 'displace', icon: 'mask.dmi' }] });
    assert.equal(game.drawGPUPipeline(0), false);
    assert.deepEqual(game.gpuFallback, { code: 'missing_resource', detail: 'mask.dmi' });
    iconReady = true;
    assert.equal(game.drawGPUPipeline(1), true);
    assert.equal(gpu.present.mock.callCount(), 1);
    const [, map, plane] = gpu.displace.mock.calls[0].arguments;
    assert.ok(gpu.color.mock.calls.some(({arguments: [target, source]}) => target === map && source === region.image));
    assert.equal(map.width, Math.round(32 * plane.width / game.canvas.width));
    assert.deepEqual(fallback.mock.calls.map(c => c.arguments[0]), ['unsupported_scene', undefined]);
    game.masters.set(0, { rt: 'loop', filters: [{ type: 'alpha', render_source: 'loop' }] });
    assert.equal(game.drawGPUPipeline(2), false);
    assert.equal(game.gpuFallback.code, 'cycle_detected');
    assert.equal(gpu.dispose.mock.callCount(), 0);
    gpu.deviceLost = true;
    assert.equal(game.drawGPUPipeline(3), false);
    assert.equal(game.gpuFallback.code, 'device_lost');
    assert.equal(game.gpu, null);
    assert.equal(game.gpuDisabled, false);
    assert.equal(gpu.dispose.mock.callCount(), 1);
    game.masters.clear();
    st.mock.method(game, 'ensureGpu', () => {
      game.attachGpu({ ...gpu, deviceLost: false });
      return game.gpu;
    });
    assert.equal(game.drawGPUPipeline(4), true);
    assert.equal(gpu.present.mock.callCount(), 2);
  });

  await t.test('guest and ticket handshakes keep per-tab bridge credentials through reloads', st => {
    ws.receive({ t: 'bridge_login' });
    assert.deepEqual(ws.sent.at(-1), { t: 'bridge_login', ticket: '' });
    location.hash = '#bridge-ticket=private-fixture&other=1';
    const previousHistory = Object.getOwnPropertyDescriptor(globalThis, 'history');
    globalThis.history = { state: {}, replaceState(_, __, url) { location.hash = new URL(url, location).hash; } };
    try {
      ws.receive({ t: 'bridge_login' });
      assert.deepEqual(ws.sent.at(-1), { t: 'bridge_login', ticket: 'private-fixture' });
      assert.equal(location.hash, '#other=1');
      ws.receive({ t: 'bridge_login' });
      assert.deepEqual(ws.sent.at(-1), { t: 'bridge_login', ticket: 'private-fixture' });
      st.mock.method(storage, 'setItem', () => { throw new Error('session storage blocked'); });
      location.hash = '#bridge-ticket=still-usable';
      ws.receive({ t: 'bridge_login' });
      assert.deepEqual(ws.sent.at(-1), { t: 'bridge_login', ticket: 'still-usable' });
      assert.equal(location.hash, '#bridge-ticket=still-usable');
    } finally {
      if (previousHistory) Object.defineProperty(globalThis, 'history', previousHistory);
      else delete globalThis.history;
      location.hash = '';
    }
  });

  await t.test('RTT badge smooths samples and localizes quality and renderer information', () => {
    ws.receive({ t: 'bridge_entered' });
    const badge = get('player-rtt');
    game.devtools.setNetworkRtt(60);
    assert.equal(badge.textContent, '60 ms');
    assert.equal(badge.className, 'latency good');
    game.devtools.setNetworkRtt(220);
    assert.equal(badge.textContent, '108 ms');
    assert.equal(badge.className, 'latency warn');
    game.devtools.setNetworkRtt(700);
    assert.equal(badge.className, 'latency lag');
    setLocale('zh-Hans');
    assert.match(badge.title, /延迟过高/);
    assert.match(get('player-metrics').title, /网络往返/);
    game.devtools.setNetworkRtt(null);
    assert.equal(badge.className, 'latency unknown');
    setLocale('en');
  });

  await t.test('Graphics settings and badge report the renderer of the last drawn frame in both locales', () => {
    const previous = game.gpu;
    const badge = get('player-metrics'), diagnostic = get('gpu-diagnostics');
    const label = get('active-gpu'), tip = get('gpu-guidance');
    const renderer = 'NVIDIA GeForce RTX 4070';
    try {
      game.gpu = { gpuInfo: { backend: 'webgl', renderer, tier: 'discrete' } };
      game.recordFrame(0, 'webgl', 2);
      assert.equal(diagnostic.hidden, false);
      assert.equal(label.textContent, `Active GPU: WebGL2 · ${renderer}`);
      assert.match(badge.title, /NVIDIA GeForce RTX 4070/);
      assert.equal(tip.hidden, true);

      game.gpu = { gpuInfo: { backend: 'webgpu', renderer: 'Intel UHD Graphics 770', tier: 'integrated' } };
      game.recordFrame(16, 'webgpu', 2);
      assert.match(tip.textContent, /Using integrated graphics for hardware rendering/);
      assert.match(badge.title, /WebGPU · Intel UHD Graphics 770/);
      assert.equal(tip.hidden, false);
      setLocale('zh-Hans');
      assert.equal(label.textContent, '当前显卡：WebGPU · Intel UHD Graphics 770');
      assert.match(tip.textContent, /核显进行硬件渲染.*nvidia-offload.*--ozone-platform=x11/);

      game.recordFrame(32, 'canvas', 5);
      assert.equal(label.textContent, '当前显卡：Canvas');
      assert.doesNotMatch(tip.textContent, /CPU|严格指纹防护/);
      assert.equal(badge.dataset.tier, 'software');
      assert.doesNotMatch(badge.title, /Intel UHD/);
      setLocale('en');
      assert.equal(label.textContent, 'Active GPU: Canvas');
      assert.doesNotMatch(tip.textContent, /CPU|fingerprinting/);
      assert.ok(badge.title.includes(tip.textContent));

      game.gpu = { gpuInfo: { backend: 'webgl', renderer: 'SwiftShader', tier: 'software' } };
      game.recordFrame(48, 'webgl', 4);
      assert.match(tip.textContent, /CPU.*Auto or Canvas/);
    } finally {
      game.gpu = previous;
      game.reportGpuInfo();
      setLocale('en');
    }
  });

  await t.test('a finite sprite and a flick keep their phase through appearance deltas', st => {
    // Use an exact start time for assertions at cycle boundaries.
    st.mock.method(performance, 'now', () => 1000);
    const path = 'door-animation.dmi';
    icons.set(path, { meta: { w: 32, h: 32, cols: 8, states: {
      closed: { o: 0, d: 1, f: 1, delays: [1] },
      opening: { o: 1, d: 1, f: 3, delays: [1, 2, 1], loop: 1 },
      lights: { o: 4, d: 1, f: 3, delays: [1, 2, 1], loop: 1 },
      open: { o: 7, d: 1, f: 1, delays: [1] },
      flush: { o: 8, d: 1, f: 3, delays: [1, 2, 1] },
    } } });
    const view = { cx: 5, cy: 5, rx: 2, ry: 2, tl: 1, screen: [] };
    const row = (state, extra = {}) => [91, 5, 5, 2, 'airlock', { i: path, s: state, ...extra }];
    const delta = app => ws.receive({ ...view, t: 'view_delta', atoms: [app], atom_order: [91], screen_order: [] });
    const sprite = state => { game.ensureLayout(); return game.ops.find(op => op.id === 91 && op.state === state); };
    const frame = (state, time) => opFrameIndex(icons.get(path).meta.states[state], sprite(state), time);
    ws.receive({ ...view, t: 'view', atoms: [row('closed')] });
    ws.receive({ t: 'flick', id: 91, kind: 'state', value: 'opening', icon: path });
    const start = sprite('opening').playback.start;
    assert.equal(frame('opening', start), 1);
    delta(row('opening', { o: [{ i: path, s: 'lights' }] }));
    assert.equal(frame('opening', start + 110), 2);
    assert.equal(frame('lights', start + 110), 4);
    delta(row('opening', { c: '#aaaaaa', o: [{ i: path, s: 'lights', a: 180 }] }));
    assert.equal(frame('lights', start + 220), 5);
    assert.equal(frame('opening', start + 320), 3);
    assert.equal(game.updateFlicks(start + 400), true);
    game.layout(game.view);
    assert.equal(sprite('opening').oneShot, undefined);
    assert.equal(frame('opening', start + 400), 3);
    delta(row('open'));
    assert.equal(frame('open', start + 500), 7);
    delta(row('opening'));
    assert.equal(frame('opening', start + 600), 1);

    // A cold flick starts when its resource arrives. A loop=0 state still
    // makes just one pass when played over another icon via flick().
    const loaded = icons.get(path);
    const cold = 'disposal-animation.dmi';
    icons.set(cold, null);
    delta(row('closed'));
    ws.receive({ t: 'flick', id: 91, kind: 'state', value: 'flush', icon: cold });
    assert.ok(sprite('closed'));
    icons.set(cold, loaded);
    const ready = start + 900;
    assert.equal(game.updateFlicks(ready), true);
    game.layout(game.view);
    assert.equal(frame('flush', ready + 399), 10);
    assert.equal(game.updateFlicks(ready + 400), true);
    game.layout(game.view);
    assert.ok(sprite('closed'));
    icons.delete(cold);
    icons.delete(path);
  });

  await t.test('flick handles null icon fallback and icon-kind first-state fallback', st => {
    st.mock.method(performance, 'now', () => 2000);
    const basePath = 'flick-null-icon.dmi';
    const iconFlickPath = 'flick-named-only.dmi';
    icons.set(basePath, { meta: { w: 32, h: 32, cols: 4, states: {
      idle: { o: 0, d: 1, f: 1, delays: [1] },
      flash: { o: 1, d: 1, f: 2, delays: [1, 1] },
    } } });
    // DMI with no "" state; icon flick must fall back to its first declared state ("spark").
    icons.set(iconFlickPath, { meta: { w: 32, h: 32, cols: 4, states: {
      spark: { o: 0, d: 1, f: 3, delays: [1, 1, 1] },
    } } });
    const view = { cx: 5, cy: 5, rx: 2, ry: 2, tl: 1, screen: [] };
    ws.receive({ ...view, t: 'view', atoms: [[92, 5, 5, 2, 'beacon', { i: basePath, s: 'idle' }]] });
    const opOf = () => { game.ensureLayout(); return game.ops.find(op => op.id === 92); };

    // JSON "icon": null must fall back to app.i instead of dropping the state flick.
    ws.receive({ t: 'flick', id: 92, kind: 'state', value: 'flash', icon: null });
    const flashOp = opOf();
    assert.equal(flashOp?.icon, basePath);
    assert.equal(flashOp?.state, 'flash');
    assert.equal(flashOp?.oneShot, true);
    assert.equal(game.updateFlicks(2000 + 200), true);
    game.layout(game.view);
    assert.equal(opOf()?.state, 'idle');

    // Icon flick whose DMI has no "" state must fall back to the first state ("spark").
    ws.receive({ t: 'flick', id: 92, kind: 'icon', value: iconFlickPath });
    const sparkOp = opOf();
    assert.equal(sparkOp?.icon, iconFlickPath);
    assert.equal(sparkOp?.state, 'spark');
    assert.equal(sparkOp?.oneShot, true);
    assert.equal(game.updateFlicks(2000 + 150), false);
    assert.equal(game.updateFlicks(2000 + 300), true);
    game.layout(game.view);
    assert.equal(opOf()?.icon, basePath);
    assert.equal(opOf()?.state, 'idle');

    icons.delete(basePath);
    icons.delete(iconFlickPath);
  });

  await t.test('an unchanged secondary map skips its clear until a resize or animation sample', st => {
    const ctx = {clearRect: st.mock.fn()};
    const map = {canvas:{width:64,height:48,getContext:() => ctx}};
    st.mock.property(game, 'subMaps', new Map([['preview',map]]));
    st.mock.property(game, 'subOps', new Map());
    game.drawSubMaps(0);
    game.drawSubMaps(16);
    assert.equal(ctx.clearRect.mock.callCount(), 1);
    map.canvas.width++;
    game.drawSubMaps(32);
    game.drawSubMaps(48, true);
    assert.equal(ctx.clearRect.mock.callCount(), 3);
  });

  await t.test('sparse deltas retain static tiles, update depth order and skip unchanged layouts', st => {
    let now = 1000;
    st.mock.method(performance, 'now', () => now);
    st.mock.property(game, 'clock', null);
    const path = 'static-delta.dmi';
    icons.set(path, { img: {}, meta: { w:32, h:32, cols:1, states: {'':{o:0,f:1,d:1}} } });
    st.after(() => icons.delete(path));
    const header = { cx:1,cy:1,rx:1,ry:1,tl:1,pipeline:true };
    const tile = (id, layer) => [id,1,1,0,'tile',{i:path,l:layer}];
    ws.receive({t:'view', ...header, wt:0, atoms:[tile(11,3),tile(12,1),tile(13,2)], screen:[]});
    assert.deepEqual(game.clock, { wt: 0, at: now });
    game.ensureLayout();
    const first = game.ops;
    const layout = st.mock.method(game,'layout');
    const prefetch = st.mock.method(game.atlasPrefetch, 'update');
    const delta = (atoms, wt) => ws.receive({t:'view_delta', ...header, wt, atoms, atom_order:[11,12,13], screen:[], screen_order:[]});
    now = 1100;
    delta([], 1);
    game.ensureLayout();
    assert.deepEqual(game.clock, { wt: 1, at: now });
    assert.equal(game.ops, first);
    assert.equal(layout.mock.callCount(), 0);
    assert.equal(prefetch.mock.callCount(), 0);
    delta([tile(11,0)]);
    game.ensureLayout();
    assert.deepEqual(game.ops.map(op => op.id), [11,12,13]);
    assert.equal(game.ops[1], first[0]);
    assert.equal(game.ops[2], first[1]);
    assert.equal(layout.mock.callCount(), 1);
    assert.equal(prefetch.mock.callCount(), 1);
  });

  await t.test('static trees and screen slots retain draw and hit identity and rebase group ordering', st => {
    const path = 'layered-layout.dmi';
    icons.set(path, { meta: { w:32, h:32, cols:1, states: {'':{o:0,d:1,f:1}} } });
    st.after(() => icons.delete(path));
    st.mock.property(game, 'departingAtoms', []);
    const row = [31,1,1,1,'tree',{ m:2, o:[{i:path,vi:37}], u:[{i:path}] }];
    const hud = [41,'CENTER,CENTER','HUD',{ i:path, mt:'test', filters:[{type:'blur',size:1}] }];
    const view = { cx:1,cy:1,rx:2,ry:2,atoms:[row],screen:[hud],pipeline:true };
    game.layout(view);
    const original = [...game.ops, ...game.mouseOps, ...game.maptexts];
    game.layout(view);
    [...game.ops, ...game.mouseOps, ...game.maptexts].forEach((op, i) => assert.equal(op, original[i]));
    const drawSlot = game.ops.find(op => op.hitId === 37);
    const hitSlot = game.mouseOps.find(op => op.id === 31 && !op.icon && op.mo === 2);
    const oldSeq = drawSlot.seq;
    const oldOrder = game.opOrder;
    const oldGroup = game.maptexts[0].group;
    game.layout({...view,atoms:[[30,1,1,1,'first',{i:path}],row]});
    assert.equal(game.ops.find(op => op.hitId === 37), drawSlot);
    assert.equal(game.mouseOps.find(op => op.id === 31 && !op.icon && op.mo === 2), hitSlot);
    assert.equal(game.drawSequence(drawSlot), oldSeq + 1);
    assert.equal(oldOrder.get(drawSlot) ?? drawSlot.seq, oldSeq);
    assert.equal(original.find(op => op.hitId === 37).seq, oldSeq);
    assert.equal(game.maptexts[0].group, oldGroup + 1);
    assert.equal(game.pickGroups.get(oldGroup + 1).id, 41);
    assert.equal(game.ops.find(op => game.drawSequence(op) === game.maptexts[0].afterSeq).id, 41);
    assert.ok(game.mouseOps.some(op => op.id === 31 && !op.icon && op.mo === 2));
    const firstPos = game.maptexts[0].abs;
    game.layout({...view,rx:3});
    assert.notDeepEqual(game.maptexts[0].abs, firstPos);
  });

  await t.test('reordering equal-depth slots preserves prior picks and maptext attachment', st => {
    const path = 'order-picking.dmi';
    icons.set(path, { img: {}, meta: { w:32, h:32, cols:1, states: {'':{o:0,d:1,f:1}} } });
    st.after(() => icons.delete(path));
    st.mock.property(game, 'departingAtoms', []);
    st.mock.property(game, 'priorPick', undefined);
    st.mock.method(game, 'canvasPoint', () => [16, 16]);
    st.mock.method(game, 'spriteBox', () => [0, 0]);
    const first = [11,1,1,1,'first',{i:path,l:2,m:2}];
    const second = [12,1,1,1,'second',{i:path,l:2,m:2}];
    const labeled = [13,1,1,1,'label',{i:path,l:2,m:0,mt:'caption'}];
    const view = {cx:1,cy:1,rx:1,ry:1,atoms:[first,labeled,second],screen:[],pipeline:true};
    st.mock.property(game, 'view', view);
    const click = {clientX:16, clientY:16};
    game.layout(view);
    const oldScene = game.sceneIndex();
    const firstSlot = game.ops[0], secondSlot = game.ops[2];
    const prior = { ops: game.mouseOps, masters: game.masters, groups: game.pickGroups, view,
      glides: new Map(), camera: [0, 0], now: 0 };
    assert.equal(game.hit(click).id, 12);
    assert.equal(game.maptextSlots(game.ops, game.maptexts).after.get(game.ops[1])[0].id, 13);

    game.layout({...view,atoms:[second,labeled,first]});
    assert.deepEqual(game.ops.map(op => op.id), [12,13,11]);
    assert.equal(game.ops[0], secondSlot);
    assert.equal(game.ops[2], firstSlot);
    assert.deepEqual(oldScene.ops.map(op => op.id), [11,13,12]);
    assert.equal(game.maptextSlots(game.ops, game.maptexts).after.get(game.ops[1])[0].id, 13);
    assert.equal(game.hit(click).id, 11);
    game.priorPick = prior;
    assert.equal(game.hit(click).id, 12);
  });

  await t.test('visible game relay grades its lit source once with a backdrop and additive effect', async st => {
    const { qualityPreset } = await import('../dist/graphics-quality.js');
    const { PostPass } = await import('../dist/gpu-types.js');
    const title = '*Game rendering plate #0: AUTOGENERATED RENDER TGT #0';
    const hud = title.replace('*Game ', '*Non-Game ');
    const path = 'game-relay.dmi';
    icons.set(path, { img:{}, meta:{ w:32,h:32,cols:1,states:{'':{o:0,d:1,f:1}} } });
    st.after(() => { icons.delete(path); game.disposeGpu(); });
    const view = {cx:1,cy:1,rx:1,ry:1,pipeline:true, atoms: [
      [1,1,1,1,'backdrop',{i:path,p:-1}], [2,1,1,1,'world',{i:path,p:50}],
      [3,1,1,1,'effect',{i:path,p:60}],
    ], screen:[
      [4,'CENTER,CENTER','game',{p:50,rt:title,f:128}], [5,'CENTER,CENTER','hud',{p:55,rt:hud,f:128}],
      [6,'CENTER,CENTER','master',{p:57,f:128}], [7,'CENTER,CENTER','effect',{p:60,f:128,b:2}],
      [8,'CENTER,CENTER','HUD sprite',{p:55,i:path}], [9,'CENTER,CENTER','game relay',{p:57,rs:title}],
      [10,'CENTER,CENTER','HUD relay',{p:57,rs:hud}],
    ]};
    st.mock.property(game, 'view', view);
    st.mock.property(game, 'departingAtoms', []);
    st.mock.property(game, 'gpuMode', 'webgl');
    st.mock.property(game.settings, 'quality', qualityPreset('ultra'));
    const passes = [];
    game.attachGpu({kind:'webgl',canvas:new Element(document,'canvas'),create:(width,height)=>({width,height}),
      post:(_t,_s,_a,pass)=>passes.push(pass), clear(){},sprites(){},blend(){},unpremultiply(){},color(){},present(){},destroy(){},dispose(){}});
    st.mock.method(game.gpuTextures, 'frame', () => ({image:{width:32,height:32},uv:[0,0,1,1]}));
    game.layout(view);
    assert.equal(game.drawGPUPipeline(100), true);
    for (const pass of [PostPass.Plate, PostPass.Material, PostPass.Extract, PostPass.Kawase, PostPass.Combine])
      assert.equal(passes.filter(p => p === pass).length, 1);
    passes.length = 0;
    assert.equal(game.drawGPUPipeline(116), true);
    assert.equal(passes.includes(PostPass.Combine), false);
    const broken = {...view, atoms:[...view.atoms, [11,1,1,1,'broken',{i:path,p:50,tr:[1,0,Infinity,0,1,0]}]]};
    game.layout(broken);
    assert.equal(game.drawGPUPipeline(132), false);
    assert.equal(game.gpuFallback.code, 'non_finite_param');
  });

  await t.test('particle motion interpolates smoothly mid-tick and updates in-place without layout rebuilds', st => {
    let now = 1000;
    st.mock.method(performance, 'now', () => now);
    st.mock.property(game, 'departingAtoms', []);
    st.mock.property(game, 'glides', new Map());
    st.mock.property(game, 'cameraOffset', [0, 0]);
    st.mock.property(game, 'webgpuStartup', undefined);
    st.mock.property(game, 'hoverPoint', undefined);
    const path = 'particle-test.dmi';
    icons.set(path, { img: {}, meta: { w: 1, h: 1, cols: 1, states: { '': { o: 0, f: 1, d: 1 } } } });
    st.after(() => icons.delete(path));
    st.mock.property(game, 'view', { cx: 1, cy: 1, rx: 1, ry: 1, pipeline: true,
      atoms: [[42, 1, 1, 1, 'emitter', { p: 5, particles: { id: 1, icon: path, spawning: 0, lifespan: 2, velocity: [1, 0] } }]], screen: [] });
    st.mock.method(game, 'drawGPUPipeline', () => true);
    const layout = st.mock.method(game, 'layout');
    game.layout(game.view);
    game.emitters.get('42:1').burst(1, now);
    game.layout(game.view);
    const ops = game.ops, particle = ops[0];
    const initialX = particle.px;
    now += 100;
    game.draw(now);
    assert.equal(game.ops, ops);
    assert.equal(particle.px, initialX);
    const rev1 = game.animationRevisions.get(5);
    assert.ok(rev1 > 0);
    assert.equal(layout.mock.callCount(), 2);
    now += 50;
    game.draw(now);
    assert.equal(game.ops, ops);
    assert.equal(particle.px, initialX + 0.5);
    assert.ok(game.animationRevisions.get(5) > rev1);
    assert.equal(layout.mock.callCount(), 2);
    now += 50;
    game.draw(now);
    assert.equal(game.ops.length, 0);
    assert.equal(layout.mock.callCount(), 2);
  });

  await t.test('omitted screen plane remains 0 and explicit HUD plane 40 survives layout', st => {
    const path = 'screen-plane.dmi';
    icons.set(path, { img:{}, meta:{w:32,h:32,cols:1,states:{'':{o:0,d:1,f:1}}} });
    st.after(() => icons.delete(path));
    const view = {cx:1,cy:1,rx:1,ry:1,pipeline:true,atoms:[],screen:[
      [777,'CENTER,CENTER','backdrop',{i:path}],
      [778,'CENTER,CENTER','HUD',{i:path,p:40}],
    ]};
    st.mock.property(game, 'view', view);
    st.mock.property(game, 'departingAtoms', []);
    game.layout(view);
    assert.equal(game.ops.find(op => op.id === 777).plane, 0);
    assert.equal(game.ops.find(op => op.id === 778).plane, 40);
  });

  await t.test('Original preserves native world text through relays and keeps HiDPI HUD text', async st => {
    const { qualityPreset } = await import('../dist/graphics-quality.js');
    const view = { cx: 1, cy: 1, rx: 1, ry: 1, pipeline: true,
      atoms: [[1, 1, 1, 1, 'speaker', { p: 5, mt: '世界' }]],
      screen: [[2, '', 'world master', { p: 5, f: 128, rt: '*world' }],
        [3, 'CENTER,CENTER', 'world relay', { p: 6, rs: '*world' }],
        [4, 'CENTER,CENTER', 'HUD text', { p: 7, mt: '界面' }]] };
    st.mock.property(game, 'view', view);
    st.mock.property(game, 'departingAtoms', []);
    st.mock.property(game.settings, 'quality', qualityPreset('original'));
    game.layout(view);
    const scene = game.sceneIndex();
    const sources = name => `plane:${scene.targets.get(name)}`;
    const plan = () => game.renderNodes(scene, sources, () => null).textSurfaces;
    assert.deepEqual([...plan()], ['plane:7']);
    assert.deepEqual(game.maptexts.map(text => [text.plane, text.html]), [[5, '世界'], [7, '界面']]);
    game.settings.quality = qualityPreset('high');
    assert.deepEqual([...plan()], ['plane:7'], 'sharp-bilinear reconstructs native world pixels');
    game.settings.quality = { ...game.settings.quality, antiAliasing: 'off' };
    assert.deepEqual([...plan()].sort(), ['plane:5', 'plane:6', 'plane:7']);
  });

  await t.test('moving filtered sprites reuse local pixels and draw at the current position', st => {
    const path = 'moving-glow.dmi';
    icons.set(path, { img: {}, meta: { w: 32, h: 32, cols: 1, states: { '': { o: 0, f: 1, d: 1 } } } });
    st.after(() => { icons.delete(path); game.disposeGpu(); });
    st.mock.property(game, 'gpuMode', 'webgl');
    st.mock.property(game, 'view', null);
    st.mock.property(game, 'departingAtoms', []);
    st.mock.property(game, 'glides', new Map());
    st.mock.property(game, 'cameraOffset', [0, 0]);
    const draws = [];
    let blooms = 0;
    game.attachGpu({ kind: 'webgl', canvas: new Element(document, 'canvas'),
      create: (width, height) => ({ width, height }), dispose() {}, destroy() {},
      sprites(_target, sprites) { draws.push(...sprites); },
      clear() {}, blend() {}, color() {}, present() {},
      bloom() { blooms++; } });
    st.mock.method(game.gpuTextures, 'frame', () => ({ image: { width: 32, height: 32 }, uv: [0, 0, 1, 1] }));
    const draw = (x, size) => {
      game.view = { cx: 1, cy: 1, rx: 1, ry: 1, pipeline: true,
        atoms: [[1, x, 1, 1, 'glow', { i: path, p: 5, filters: [{ type: 'bloom', size }] }]], screen: [] };
      game.layout(game.view);
      draws.length = 0;
      assert.equal(game.drawGPUPipeline(100), true);
      return draws.at(-1);
    };
    const first = draw(1, 2);
    const moved = draw(2, 2);
    assert.equal(blooms, 1);
    assert.equal(moved.image, first.image);
    assert.equal(moved.x, first.x + 32);
    draw(2, 3);
    assert.equal(blooms, 2);
  });

  await t.test('pending sprite displace icon stays on GPU without Canvas2D fallback and applies when DMI arrives', st => {
    const spritePath = 'mob-body.dmi';
    const dispPath = 'runtime-disp.dmi';
    icons.set(spritePath, { img: {}, meta: { w: 32, h: 32, cols: 1, states: { '': { o: 0, f: 1, d: 1 } } } });
    icons.delete(dispPath);
    const oldImage = globalThis.Image;
    globalThis.Image = class { set src(_url) {} };
    st.mock.method(globalThis, 'fetch', async () => new Response(null, { status: 404 }));
    st.after(() => {
      globalThis.Image = oldImage;
      icons.delete(spritePath);
      icons.delete(dispPath);
      game.disposeGpu();
    });
    st.mock.property(game, 'gpuMode', 'webgl');
    st.mock.property(game, 'view', null);
    st.mock.property(game, 'departingAtoms', []);
    st.mock.property(game, 'glides', new Map());
    st.mock.property(game, 'cameraOffset', [0, 0]);
    let displaces = 0;
    game.attachGpu({ kind: 'webgl', canvas: new Element(document, 'canvas'),
      create: (width, height) => ({ width, height }), dispose() {}, destroy() {},
      sprites() {}, clear() {}, blend() {}, color() {}, present() {}, unpremultiply() {},
      displace() { displaces++; } });
    st.mock.method(game.gpuTextures, 'frame', () => ({ image: { width: 32, height: 32 }, uv: [0, 0, 1, 1] }));
    st.mock.method(game.gpuTextures, 'filterIcon', p => icons.get(p) ? { image: { width: 32, height: 32 }, uv: [0, 0, 1, 1] } : null);
    game.view = { cx: 1, cy: 1, rx: 1, ry: 1, pipeline: true,
      atoms: [[1, 1, 1, 1, 'mob', { i: spritePath, p: 5, filters: [{ type: 'displace', icon: dispPath, size: 2 }] }]], screen: [] };
    game.layout(game.view);
    assert.equal(game.drawGPUPipeline(100), true, 'pending sprite displace icon must not fall back to 2D Canvas');
    assert.equal(displaces, 0);
    icons.set(dispPath, { img: {}, meta: { w: 32, h: 32, cols: 1, states: { '': { o: 0, f: 1, d: 1 } } } });
    invalidateSpriteFrame(dispPath);
    assert.equal(game.drawGPUPipeline(101), true);
    assert.equal(displaces, 1, 'displace filter applies on GPU once its DMI is loaded');
  });

  await t.test('looping ghost updates its existing draw and hit slots while static GPU planes stay cached', st => {
    let now = 1000;
    st.mock.method(performance, 'now', () => now);
    const path = 'ghost-test.dmi';
    icons.set(path, { img: {}, meta: { w: 32, h: 32, cols: 1, states: { '': { o: 0, f: 1, d: 1 } } } });
    st.after(() => { icons.delete(path); game.disposeGpu(); game.view = null; });
    st.mock.property(game, 'gpuMode', 'webgl');
    st.mock.property(game, 'webgpuStartup', undefined);
    st.mock.property(game, 'view', null);
    st.mock.property(game, 'camera', new CameraFollow());
    st.mock.property(game, 'glides', new Map());
    st.mock.property(game, 'departingAtoms', []);
    st.mock.property(game, 'hoverPoint', undefined);
    st.mock.property(game, 'hovered', 0);
    const gpu = { kind: 'webgl', canvas: new Element(document,'canvas'),
      create: (width,height) => ({ width,height }), dispose() {}, destroy() {},
      sprites() {}, clear() {}, unpremultiply() {}, blend() {}, color() {}, present() {} };
    game.attachGpu(gpu);
    st.mock.method(game.gpuTextures, 'frame', () => ({ image: { width: 32, height: 32 }, uv: [0,0,1,1] }));
    const bob = [{ s: 0, l: -1, st: [
      { t: 2, e: 0, v: [['z',-2,2]] }, { t: 2, e: 0, v: [['z',2,-2]] },
    ] }];
    ws.receive({ t: 'clock', wt: 0 });
    const layout = st.mock.method(game,'layout'), sort = st.mock.method(game,'orderOps');
    ws.receive({ t: 'view', cx: 1, cy: 1, rx: 1, ry: 1, tl: .5, eyeId: 2, mobId: 2, pipeline: true,
      atoms: [[1,1,1,0,'floor',{i:path,p:0,m:0}], [2,1,1,2,'ghost',{p:3,m:2,an:bob,o:[{i:path}]}],
        [3,1,1,1,'lighting',{i:path,p:4,m:0}]], screen: [[90,'','floor master',{p:0,f:128,rt:'floor'}]] });
    game.ensureLayout();
    const ops = game.ops, hits = game.mouseOps, ghost = ops.find(op => op.id === 2);
    const hit = hits.find(op => op.id === 2 && !op.icon);
    assert.ok(hit && ghost);
    game.draw(now);
    assert.equal(game.canvas.dataset.renderer,'webgl');
    const cache = game.gpuGraph.cache;
    const floor = cache.get(0), light = cache.get(4);
    assert.ok(floor && light);
    let ghostRevision = cache.get(3).revision;
    for (const [ms, z] of [[1050,-1],[1150,1],[1250,1],[1400,-2],[1500,0]]) {
      now = ms;
      const previous = ghost.py;
      game.draw(now);
      assert.equal(game.ops,ops);
      assert.equal(game.mouseOps,hits);
      assert.equal(ghost.py,z);
      assert.equal(hit.py,z);
      assert.equal(cache.get(0),floor);
      assert.equal(cache.get(4),light);
      if (previous !== z) assert.notEqual(cache.get(3).revision,ghostRevision);
      ghostRevision = cache.get(3).revision;
    }
    assert.equal(layout.mock.callCount(),1);
    assert.equal(sort.mock.callCount(),1); // hit boxes merge linearly into already-sorted draw ops

    // Keep the pointer half a pixel above the eye's tile edge through a view
    // update and a glide. The bob alone moves the ghost under the pointer.
    const rect = { left: 0, top: 0, right: 96, bottom: 96, width: 96, height: 96 };
    st.mock.method(game.canvas, 'getBoundingClientRect', () => rect);
    const pointer = { clientX: 48, clientY: 63.5 };
    const start = ws.sent.length;
    event(game.canvas, 'mousemove', pointer);
    game.draw(now);
    const press = { ...pointer, button: 0, pointerId: 7 };
    event(game.canvas, 'pointerdown', press);
    const grab = game.mousePress.source;
    assert.equal(grab.id, 2);
    const fade = [{ s: 5, l: 1, st: [{ t: 2, e: 0, v: [['a',255,128]] }] }];
    now = 1550;
    game.draw(now);
    assert.equal(ghost.py, 1);
    assert.equal(grab.op.py, 0);
    const moved = game.view.atoms.map(row => row[0] === 2 ? [2,2,...row.slice(2),32 / 3.25] : row);
    moved.push([5,2,1,2,'override',{ i: path, p: 5, a: 128, an: fade },32 / 3.25,2,-16,-8,0]);
    ws.receive({ ...game.view, cx: 2, atoms: moved });
    game.ensureLayout();
    const movingOps = game.ops, movingHit = game.mouseOps.find(op => op.id === 2 && !op.icon);
    const override = movingOps.find(op => op.plane === 5);
    game.draw(now);
    assert.deepEqual(game.spriteBox(movingHit), [32,33]);
    assert.deepEqual(game.spriteBox(override), [16,24]);
    const alpha = override.alpha;
    assert.ok(game.cameraOffset[0] > 0);
    now = 1700;
    game.draw(now);
    assert.equal(game.ops, movingOps);
    assert.deepEqual(game.spriteBox(movingHit), [32,32]);
    assert.deepEqual(game.spriteBox(override), [16,24]);
    assert.ok(override.alpha < alpha);
    assert.deepEqual(ws.sent.slice(start).filter(m => /^mouse_(entered|exited)$/.test(m.t)).map(m => [m.t, m.id]),
      [['mouse_entered', 2], ['mouse_exited', 2], ['mouse_entered', 2]]);
    assert.equal(game.mousePress.source, grab);
    assert.equal(grab.op.py, 0);
    assert.equal(layout.mock.callCount(), 2);
    event(win, 'pointerup', press);
  });

  await t.test('single-Z screen-anchored parallax plane is not overscanned and stays screen-locked under camera pan', st => {
    const path = 'parallax-overscan-test.dmi';
    const starPath = 'parallax-480.dmi';
    icons.set(path, { img: {}, meta: { w: 32, h: 32, cols: 1, states: { '': { o: 0, f: 1, d: 1 } } } });
    icons.set(starPath, { img: {}, meta: { w: 480, h: 480, cols: 1, states: { '': { o: 0, f: 1, d: 1 } } } });
    st.after(() => { icons.delete(path); icons.delete(starPath); game.disposeGpu(); game.view = null; });
    st.mock.property(game, 'gpuMode', 'webgl');
    st.mock.property(game, 'webgpuStartup', undefined);
    st.mock.property(game.settings.display, 'cameraSmoothing', true);
    st.mock.property(game, 'view', null);
    st.mock.property(game, 'camera', new CameraFollow());
    st.mock.property(game, 'glides', new Map());
    st.mock.property(game, 'departingAtoms', []);
    st.mock.property(game, 'cameraOffset', [13, -8]);
    st.mock.property(game, 'cameraPhase', [0, 0]);
    const gpu = { kind: 'webgl', canvas: new Element(document, 'canvas'),
      create: (width, height) => ({ width, height }), dispose() {}, destroy() {},
      sprites() {}, clear() {}, unpremultiply() {}, blend() {}, color() {}, present() {} };
    game.attachGpu(gpu);
    st.mock.method(game.gpuTextures, 'frame', () => ({ image: { width: 32, height: 32 }, uv: [0, 0, 1, 1] }));
    const gameTitle = '*Game rendering plate #0: AUTOGENERATED RENDER TGT #0';
    const nonGameTitle = gameTitle.replace('*Game ', '*Non-Game ');
    // Single-Z space/lavaland graph:
    // space backdrop (-95) -> unlit (-1) <- parallax (-90) (screen-locked 480x480)
    // unlit (-1) & lighting (15, full-grid) -> game plate (-2, *Game) -> display (100)
    ws.receive({ t: 'view', cx: 5, cy: 5, rx: 1, ry: 1, tl: .5, eyeId: 2, mobId: 2, pipeline: true,
      atoms: [
        [1, 5, 5, 0, 'space', { i: path, p: -95, m: 0 }],
        [2, 5, 5, 2, 'player', { i: path, p: 0, m: 0 }],
      ],
      screen: [
        [90, '1,1', 'space_white', { p: -95, f: 128, rt: '*space' }],
        [91, '1,1', 'parallax_master', { p: -90, f: 128, rt: '*parallax' }],
        [92, 'CENTER-7,CENTER-7', 'parallax_stars', { i: starPath, p: -90, l: 1 }],
        [93, '1,1', 'lighting_master', { p: 15, f: 128, rt: '*lighting' }],
        [94, 'WEST,SOUTH to EAST,NORTH', 'lighting_backdrop', { i: path, p: 15, l: 2, m: 0 }],
        [95, '1,1', 'unlit_game', { p: -1, f: 128, rt: '*unlit' }],
        [96, '1,1', 'game_plate', { p: -2, f: 128, rt: gameTitle }],
        [97, '1,1', 'world_floor', { p: 0, f: 128, rt: '*world' }],
        [98, '1,1', 'non_game_plate', { p: 19, f: 128, rt: nonGameTitle }],
        [99, '1,1', 'display', { p: 100, f: 128 }],
        [100, '1,1', 'r_space', { p: -1, rs: '*space' }],
        [101, '1,1', 'r_world', { p: -1, rs: '*world' }],
        [102, '1,1', 'r_parallax', { p: -1, rs: '*parallax', b: 4 }],
        [103, '1,1', 'r_unlit', { p: -2, rs: '*unlit' }],
        [104, '1,1', 'r_lighting', { p: -2, rs: '*lighting', b: 4 }],
        [105, '1,1', 'r_game', { p: 100, rs: gameTitle }],
        [106, '1,1', 'r_nongame', { p: 100, rs: nonGameTitle }],
      ] });
    assert.equal(game.drawGPUPipeline(100), true);
    let capturedPlanes;
    const origTryRender = game.gpuGraph.tryRender.bind(game.gpuGraph);
    st.mock.method(game.gpuGraph, 'tryRender', (planes, ...rest) => {
      capturedPlanes = new Map(planes.map(p => [p.id, p]));
      return origTryRender(planes, ...rest);
    });
    game.cameraOffset = [14, -9];
    assert.equal(game.drawGPUPipeline(101), true);
    const w = 96;
    const parallaxPlane = capturedPlanes.get(-90);
    const unlitPlane = capturedPlanes.get(-1);
    const lightingPlane = capturedPlanes.get(15);
    const gamePlate = capturedPlanes.get(-2);
    assert.equal(parallaxPlane.width, undefined);
    assert.equal(parallaxPlane.height, undefined);
    assert.equal(unlitPlane.width, w + 128);
    assert.equal(lightingPlane.width, w + 128);
    assert.equal(gamePlate.width, w + 128);
    const parallaxRelay = unlitPlane.operations.find(op => op.type === 'relay' && op.source === -90);
    assert.ok(parallaxRelay);
    assert.equal(parallaxRelay.x, 64 - 14);
    assert.equal(parallaxRelay.y, 64 - (-9));
    const displayPlane = capturedPlanes.get(100);
    const gameRelay = displayPlane.operations.find(op => op.type === 'relay' && op.source === -2);
    assert.ok(gameRelay?.uv);
    assert.ok(Math.abs(gameRelay.uv[0] - (64 - 14) / (w + 128)) < 1e-12);
    assert.ok(Math.abs(gameRelay.uv[1] - (64 + 9) / (w + 128)) < 1e-12);
  });

  await t.test('named HUD tooltip callbacks position a click-through popup under a stationary pointer', st => {
    ws.receive({ t: 'skin', skin: { windows: { mainwindow: { elems: [
      { id: 'mainwindow', type: 'MAIN' },
      { id: 'tooltip', type: 'BROWSER', 'is-visible': 'false' },
    ] } } } });
    const view = { cx: 5, cy: 5, rx: 1, ry: 1, tl: 1, screen: [], mobId: 91 };
    const path = 'tooltip-drag.dmi';
    icons.set(path, { img: { naturalWidth: 32, naturalHeight: 32 }, meta: {
      w: 32, h: 32, cols: 1, states: { '': { o: 0, d: 1, f: 1 } },
    } });
    st.after(() => icons.delete(path));
    const row = [91, 5, 5, 2, 'controlled mob', { i: path, m: 2 }];
    const canvas = get('view');
    st.mock.property(game, 'ctx', { ...game.ctx, fillRect() {} });
    const draw = () => game.draw(performance.now());
    ws.receive({ ...view, t: 'view', atoms: [row] });
    draw();
    const rect = canvas.getBoundingClientRect();
    const pointer = { clientX: rect.left + rect.width / 2, clientY: rect.top + rect.height / 2 };
    const start = ws.sent.length;
    const hover = () => ws.sent.slice(start).filter(m => m.t === 'mouse_entered' || m.t === 'mouse_exited').map(m => [m.t, m.id]);
    event(canvas, 'mousemove', pointer);
    draw();
    assert.deepEqual(hover(), [['mouse_entered', 91]]);
    ws.receive({ t: 'browse', options: 'window=mainwindow.tooltip', html: `
      <script>
        var tooltip = {
          calls: 0,
          update: function () {
            window.location = 'byond://winget?callback=tooltip.updateCallback;id=mapwindow.map;property=size,view-size';
          },
          updateCallback: function (map) {
            this.calls++;
            this.map = map;
            window.location = 'byond://winset?id=mainwindow.tooltip;size=160x40;pos=32,32;is-visible=true';
          }
        };
      </script>` });
    const tooltip = game.findWindow('mainwindow.tooltip');
    const frame = loadBrowseFrame(st, tooltip.frame);
    assert.equal(game.shown(tooltip), false);
    const active = document.activeElement;
    frameMessage(tooltip, { dmrunDocumentLoaded: 1 });
    ws.receive({ t: 'output', control: 'mainwindow.tooltip:tooltip.update', text: '' });
    frame.deliver(tooltip.frame.messages.find(m => m.dmrunOutput));
    frameMessage(tooltip, frame.sent.find(m => m.dmrunCall?.startsWith('byond://winget')));
    const reply = tooltip.frame.messages.find(m => m.dmrunCallback);
    frame.deliver(reply, {});
    frame.deliver({ ...reply, generation: 2 });
    frame.deliver({ ...reply, dmrunCallback: { ...reply.dmrunCallback, name: 'tooltip.updateCallback.constructor' } });
    assert.equal(frame.window.tooltip.calls, 0);
    frame.deliver(reply);
    assert.equal(frame.window.tooltip.calls, 1);
    assert.deepEqual(frame.window.tooltip.map, game.winget('mapwindow.map', ['size', 'view-size']));
    frameMessage(tooltip, frame.sent.find(m => m.dmrunCall?.startsWith('byond://winset')));
    assert.equal(tooltip.box.inert, true);
    assert.equal(tooltip.box.style.pointerEvents, 'none');
    assert.equal(tooltip.frame.tabIndex, -1);
    assert.equal(game.shown(tooltip), true);
    assert.deepEqual(game.winget('mainwindow.tooltip', ['pos', 'size']), { pos: { x: 32, y: 32 }, size: { x: 160, y: 40 } });
    // Tooltip box clips to the requested bounds while the inner iframe keeps at least
    // 999x999 layout room so subsequent synchronous DOM measurements never ratchet narrow.
    assert.equal(tooltip.box.style.width, '160px');
    assert.equal(tooltip.box.style.height, '40px');
    assert.equal(tooltip.box.style.overflow, 'hidden');
    assert.equal(tooltip.frame.style.width, '999px');
    assert.equal(tooltip.frame.style.height, '999px');
    assert.ok(Number(tooltip.box.style.zIndex) > 5);
    assert.equal(document.activeElement, active);
    get('btn-center-windows').onclick();
    assert.deepEqual(game.winget('mainwindow.tooltip', ['pos', 'size']), { pos: { x: 32, y: 32 }, size: { x: 160, y: 40 } });
    ws.receive({ ...view, t: 'view_delta', atoms: [[...row.slice(0, 5), { ...row[5], a: 128 }]], atom_order: [91], screen_order: [] });
    event(canvas, 'mousemove', pointer);
    event(canvas, 'mousemove', { ...pointer, clientX: pointer.clientX + 1 });
    assert.deepEqual(hover(), [['mouse_entered', 91]]);
    assert.equal(game.shown(tooltip), true);
    ws.receive({ ...view, t: 'view_delta', atoms: [], atom_order: [91], screen: [[92, 'CENTER,CENTER', 'HUD action', { m: 2 }]], screen_order: [92] });
    let dragNow = Math.ceil(performance.now()) + 1000;
    st.mock.method(performance, 'now', () => dragNow);
    const pressPoint = { ...pointer, button: 0, pointerId: 1 };
    const dragDx = Math.max(12, Math.ceil(6 * rect.width / canvas.width));
    const dragPoint = { ...pressPoint, clientX: pointer.clientX + dragDx };
    event(canvas, 'pointerdown', pressPoint);
    assert.deepEqual([ws.sent.at(-1).t, ws.sent.at(-1).id], ['mouse_down', 91]);
    const source = game.mousePress.source;
    dragNow += 80;
    event(win, 'pointermove', dragPoint);
    const ghost = document.body.querySelector('.drag-ghost');
    assert.ok(ghost);
    event(canvas, 'mousemove', dragPoint);
    assert.deepEqual(hover(), [['mouse_entered', 91]]);
    // Hover transitions are suppressed while actively dragging (#312).
    draw();
    assert.deepEqual(hover(), [['mouse_entered', 91]]);
    assert.equal(game.mousePress.source, source);
    assert.equal(document.body.querySelector('.drag-ghost'), ghost);
    ws.receive({ ...view, t: 'view_delta', mobId: 93, atoms: [], atom_order: [91], screen: [], screen_order: [92] });
    assert.equal(ghost.isConnected, false);
    assert.equal(document.body.classList.contains('map-dragging'), true);
    event(win, 'pointerup', dragPoint);
    assert.deepEqual(ws.sent.slice(-2).map(m => [m.t, m.id]), [['mouse_drop', 92], ['mouse_up', 92]]);
    assert.equal(document.body.classList.contains('map-dragging'), false);
    // Once the drag ends, the next draw resumes hover tracking cleanly onto 92, then exits when 92 leaves.
    draw();
    assert.deepEqual(hover(), [['mouse_entered', 91], ['mouse_exited', 91], ['mouse_entered', 92]]);
    ws.receive({ ...view, t: 'view_delta', atoms: [[91, 8, 5, ...row.slice(3)]], atom_order: [91], screen_order: [] });
    draw();
    assert.deepEqual(hover(), [['mouse_entered', 91], ['mouse_exited', 91], ['mouse_entered', 92], ['mouse_exited', 92]]);
    event(canvas, 'mouseleave');
    assert.deepEqual(hover(), [['mouse_entered', 91], ['mouse_exited', 91], ['mouse_entered', 92], ['mouse_exited', 92]]);
    winset('mainwindow.tooltip', 'is-visible=false');
    assert.equal(game.shown(tooltip), false);
    assert.deepEqual(frame.errors, []);
    game.closeWindow(tooltip.id);

    winset('goon-hover', 'parent=mapwindow;type=browser;is-disabled=true;is-visible=false');
    winset('goon-hover', 'is-visible=true');
    assert.equal(game.windows.get('goon-hover').box.inert, true);
    assert.equal(game.windows.get('goon-hover').frame.tabIndex, -1);
    winset('goon-hover', 'is-disabled=false');
    assert.equal(game.windows.get('goon-hover').box.inert, false);
    assert.equal(game.windows.get('goon-hover').frame.tabIndex, 0);
    game.closeWindow('goon-hover');
  });

  await t.test('live reload updates sprite caches, skin controls and the page resume ticket', async st => {
    const path = 'hot/fixture.dmi';
    icons.set(path, { img: { src: '/rsc/' + path }, meta: {} });
    const audio = st.mock.method(game.sounds, 'invalidate');
    ws.receive({ t: 'reload_assets', rev: 7, paths: [path] });
    assert.equal(icons.has(path), false);
    assert.deepEqual(audio.mock.calls[0].arguments, [[path]]);
    const load = st.mock.method(globalThis, 'fetch', async () => Response.json({
      windows: { mainwindow: { elems: [{ id: 'mainwindow', type: 'MAIN', macro: 'hot' }] } },
      macros: { hot: { elems: [{ name: 'F8', command: 'Look' }] } },
    }));
    ws.receive({ t: 'reload_skin', rev: 8 });
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(load.mock.calls[0].arguments[0], '/skin?v=8');
    assert.equal(game.macros.get('F8').command, 'Look');
    assert.equal(game.ws, ws);
    let refreshed = 0;
    location.reload = () => { refreshed++; };
    ws.receive({ t: 'reload_client', rev: 9, resume: 'fixture-ticket' });
    assert.equal(storage.getItem('dmrun-resume'), 'fixture-ticket');
    assert.equal(JSON.parse(storage.getItem('dmrun-rejoin')).name, 'Test');
    await new Promise(resolve => setTimeout(resolve, 125));
    assert.equal(refreshed, 1);
  });

  await t.test('a late skin font redraws a static view and reaches an already open tooltip', async st => {
    const download = Promise.withResolvers();
    const fetcher = st.mock.method(globalThis, 'fetch', url => {
      assert.equal(url, '/play/rsc/fonts/pixel.ttf');
      return download.promise;
    });
    const oldPath = location.pathname;
    location.pathname = '/play/';
    st.after(() => { location.pathname = oldPath; });
    const oldFontFace = globalThis.FontFace;
    globalThis.FontFace = class { async load() { return this; } };
    const registered = [];
    document.fonts = { add: face => registered.push(face) };
    st.after(() => { globalThis.FontFace = oldFontFace; delete document.fonts; });
    ws.receive({ t: 'skin', skin: { fonts: ['fonts/pixel.ttf'], windows: {
      mapwindow: { elems: [{ id: 'map', type: 'MAP', 'font-family': 'Game Pixel',
        style: '@font-face { font-family: "Game Pixel"; src: url(fonts/pixel.ttf); }' }] },
    } } });
    game.browse('window=tooltip', '<style>.content{font:bold 12px Arial,sans-serif}</style><div id="wrap" class="wrap"><div id="content" class="content">Tip</div></div>');
    const tooltip = game.findWindow('tooltip');
    const frame = loadBrowseFrame(st, tooltip.frame);
    const source = tooltip.frame.srcdoc;
    frameMessage(tooltip, { dmrunDocumentLoaded: 1 });
    assert.match(source, /\.content\[id="content"\]\{font-family: "Game Pixel"\}/);
    assert.doesNotMatch(source, /\/play\/rsc\/fonts\/pixel\.ttf/);

    const rendered = st.mock.method(game, 'drawMaptext', () => {});
    st.mock.method(game, 'drawPipeline', () => {});
    st.mock.property(game, 'gpuMode', 'canvas');
    st.mock.property(game, 'ctx', { fillRect() {} });
    ws.receive({ t: 'view', cx: 10, cy: 10, rx: 1, ry: 1, atoms: [], screen: [], pipeline: true });
    let now = performance.now() + 100;
    const draw = () => game.draw(now += 100);
    draw();
    draw();
    const before = rendered.mock.callCount();
    assert.equal(before, 1);
    assert.equal(fetcher.mock.callCount(), 1);
    download.resolve(new Response(new Uint8Array(24)));
    await game.skinFontsReady;
    draw();
    assert.equal(registered.length, 1);
    assert.equal(rendered.mock.callCount(), before + 1);
    assert.equal(tooltip.frame.srcdoc, source);
    const update = tooltip.frame.messages.findLast(msg => msg.dmrunTooltipFonts);
    frame.deliver(update);
    assert.match(frame.window.document.getElementById('dmrun-tooltip-fonts').textContent,
      /@font-face.*url\("http:\/\/localhost\/play\/rsc\/fonts\/pixel\.ttf"\)/);
    game.closeWindow(tooltip.id);
  });

  await t.test('ByondUi type=map submap tracks reflow, scroll clipping and repeated reopen cycles without downward drift (#178)', async st => {
    game.browse('window=tgui-window-prefs;file=tgui.html;size=920x780',
      '<html><body><div id="scroll" style="overflow-y:auto"><div id="header">Header</div><div id="slot"><div style="min-height:22px"></div></div></div></body></html>');
    const prefsWin = game.windows.get('tgui-window-prefs');
    assert.ok(prefsWin);
    const frame = loadBrowseFrame(st, prefsWin.frame);
    const { window: fw, sent: fSent, errors } = frame;
    const scrollEl = fw.document.getElementById('scroll');
    const slotEl = fw.document.getElementById('slot');
    let slotRect = { left: 12, top: 180, right: 284, bottom: 452, width: 272, height: 272 };
    let scrollRect = { left: 0, top: 100, right: 920, bottom: 780, width: 920, height: 680 };
    slotEl.getBoundingClientRect = () => slotRect;
    scrollEl.getBoundingClientRect = () => scrollRect;
    Object.defineProperty(fw.document.documentElement, 'clientWidth', { configurable: true, get: () => 920 });
    Object.defineProperty(fw.document.documentElement, 'clientHeight', { configurable: true, get: () => 780 });
    const flushBridge = async () => {
      await new Promise(r => setTimeout(r, 25));
      for (const msg of fSent.splice(0)) {
        frameMessage(prefsWin, msg, msg.generation ?? 1);
      }
    };

    for (let cycle = 0; cycle < 3; cycle++) {
      const id = `character_preview_[0x30000${cycle}]`;
      slotRect = { left: 12, top: 180, right: 284, bottom: 452, width: 272, height: 272 };
      fw.cef_to_byond(`byond://winset?parent=tgui-window-prefs.browser&id=${encodeURIComponent(id)}&type=map&pos=12,180&size=272x272`);
      await flushBridge();
      const sub = game.subMaps.get(id);
      assert.ok(sub, `cycle ${cycle} must attach submap`);
      assert.equal(sub.parent, 'tgui-window-prefs');
      assert.equal(sub.canvas.style.left, '12px');
      assert.equal(sub.canvas.style.top, '180px');

      // Simulate preferences.json / i18n load shifting header height -> slot moves to top: 152.
      slotRect = { left: 12, top: 152, right: 284, bottom: 424, width: 272, height: 272 };
      fw.document.getElementById('header').textContent = `Loaded i18n ${cycle}`;
      await flushBridge();
      assert.equal(sub.canvas.style.top, '152px');
      assert.equal(sub.canvas.style.clipPath, '');

      // Simulate scrolling up past scroll container top (100px): top 20px is clipped.
      slotRect = { left: 12, top: 80, right: 284, bottom: 352, width: 272, height: 272 };
      scrollEl.dispatchEvent(new fw.Event('scroll'));
      await flushBridge();
      assert.equal(sub.canvas.style.top, '80px');
      assert.equal(sub.canvas.style.clipPath, 'inset(20px 0px 0px 0px)');

      // Unmount on close.
      fw.cef_to_byond(`byond://winset?id=${encodeURIComponent(id)}&parent=`);
      await flushBridge();
      assert.equal(game.subMaps.has(id), false);
    }
    assert.deepEqual(errors, []);
    game.closeWindow('tgui-window-prefs');
  });

  await t.test('lighting/emissive plane masters and m=0 client.images are click-through while GAME_PLANE and HUD_PLANE stay clickable (#177/#178/#185)', st => {
    const view = get('view');
    const oldView = game.view;
    const oldOps = game.mouseOps;
    const oldMasters = game.masters;
    const oldModes = game.planeHitModes;
    const { width, height } = view;
    const rect = { left: 0, top: 0, right: 96, bottom: 96, width: 96, height: 96 };
    st.mock.method(view, 'getBoundingClientRect', () => rect);
    Object.assign(view, { width: 96, height: 96 });
    const lightIcon = 'light-hitbox-fixture.dmi';
    const img = { naturalWidth: 32, naturalHeight: 32 };
    const pixels = new Uint8Array(32 * 32 * 4).fill(255);
    rawPixels.set(img, { data: pixels, width: 32, height: 32 });
    icons.set(lightIcon, { img, meta: { w: 32, h: 32, cols: 1, states: { '': { o: 0, d: 1, f: 1 } } } });
    st.after(() => {
      icons.delete(lightIcon);
      rawPixels.delete(img);
      game.view = oldView;
      game.mouseOps = oldOps;
      game.masters = oldMasters;
      game.planeHitModes = oldModes;
      Object.assign(view, { width, height });
    });

    const screen = [
      [1, 'CENTER', 'pm_game', { f: 128, p: -4, rt: '*RENDER_PLANE_GAME' }],
      [2, 'CENTER', 'pm_master', { f: 128, p: 10 }],
      [3, '1,1', 'relay_game', { f: 1024 | 32, p: 10, rs: '*RENDER_PLANE_GAME' }],
      [4, 'CENTER', 'pm_light', { f: 128, p: 11, m: 0, rt: '*RENDER_PLANE_LIGHT' }],
      [5, 'CENTER', 'pm_emissive', { f: 128, p: 13, rt: '*RENDER_PLANE_EMISSIVE' }],
      // Secondary-map popup plane master must NOT clobber main map GAME_PLANE master!
      [6, 'character_preview_1:CENTER', 'popup_pm_game', { f: 128, p: -4, m: 0 }],
      [7, '3,3', 'hud_btn', { i: lightIcon, p: 40, m: 1 }],
    ];
    const atoms = [
      [100, 5, 5, 0, 'Floor', { i: lightIcon, p: -4 }],
      // Mob at (4,5) carrying a huge light overlay on plane 11 and emissive on plane 13 shifted onto (5,5)!
      [200, 4, 5, 2, 'LanternHolder', {
        i: lightIcon, p: -4,
        o: [
          { i: lightIcon, p: 11, x: 32 },
          { i: lightIcon, p: 13, x: 32 },
        ],
      }],
      // client.images entry with explicit m=0 attached to interactive mob 200 (loc_mouse=1) shifted onto (5,5)
      [201, 5, 5, 2, 'ZeroOpacityImage', { i: lightIcon, p: -4, m: 0 }, 0, 200, 0, 0, 1, -4],
    ];
    game.view = { t: 'view', mobId: 200, eyeId: 200, cx: 5, cy: 5, rx: 1, ry: 1, pipeline: true, atoms, screen };
    game.layout(game.view);

    assert.equal(game.masters.get(-4)?.m, undefined, 'secondary popup plane master must not overwrite main GAME_PLANE master');
    assert.equal(game.planeHitModes.get(-4), 'clickable');
    assert.equal(game.planeHitModes.get(11), 'transparent');
    assert.equal(game.planeHitModes.get(13), 'transparent');
    assert.equal(computePlaneHitModes(game.masters, screen, atoms).get(10), 'clickable');

    // Clicking center tile (5,5) hits Floor (100), NOT LanternHolder (200) via its light/emissive overlays or m=0 client.image!
    assert.equal(game.hit({ clientX: 48, clientY: 48 })?.id, 100);
    // Clicking mob's actual tile (4,5) hits LanternHolder (200).
    assert.equal(game.hit({ clientX: 16, clientY: 48 })?.id, 200);
    // Clicking HUD button at (3,3) (top-right) hits hud_btn (7).
    assert.equal(game.hit({ clientX: 80, clientY: 16 })?.id, 7);
  });

  await t.test('alpha=0 atoms with mouse_opacity=1 remain clickable on opaque icon pixels (FB-287)', st => {
    const view = get('view');
    const { width, height } = view;
    const saved = Object.fromEntries(['view', 'mouseOps', 'masters', 'planeHitModes', 'priorPick', 'pickGroups'].map(k => [k, game[k]]));
    st.mock.method(view, 'getBoundingClientRect', () => ({ left: 0, top: 0, bottom: 96, width: 96, height: 96 }));
    Object.assign(view, { width: 96, height: 96 });
    game.priorPick = null;
    const mkImg = (fillFn) => {
      const img = { naturalWidth: 32, naturalHeight: 32 };
      const data = new Uint8Array(32 * 32 * 4);
      for (let py = 0; py < 32; py++) for (let px = 0; px < 32; px++) {
        if (fillFn(px, py)) data.set([255, 255, 255, 255], (py * 32 + px) * 4);
      }
      rawPixels.set(img, { data, width: 32, height: 32 });
      return { img, meta: { w: 32, h: 32, cols: 1, states: { '': { o: 0, d: 1, f: 1 } } } };
    };
    const floorIc = 'fb287-floor.dmi', holoIc = 'fb287-holo.dmi', mobIc = 'fb287-mob.dmi';
    icons.set(floorIc, mkImg(() => true));
    icons.set(holoIc, mkImg((x, y) => x >= 4 && x < 28 && y >= 4 && y < 28));
    icons.set(mobIc, mkImg((x, y) => x >= 12 && x < 20 && y >= 12 && y < 20));
    try {
      const atoms = [
        [100, 10, 10, 0, 'floor', { i: floorIc, s: '', l: 2, p: -4 }],
        [200, 10, 10, 1, 'holofirelock', {
          i: holoIc, s: '', a: 0, l: 3, p: -4, m: 1,
          o: [{ i: holoIc, s: '', a: 255, l: 4.1, p: -4, m: 0, f: 68, vi: 1 }],
        }],
        [300, 10, 10, 2, 'mob', { i: mobIc, s: '', l: 4, p: -4, m: 1 }],
      ];
      game.view = { t: 'view', mobId: 300, eyeId: 300, cx: 10, cy: 10, rx: 1, ry: 1, pipeline: false, atoms, screen: [] };
      game.layout(game.view);
      // Center hits mob (300), non-mob opaque pixel hits alpha=0 holofirelock (200), transparent border hits floor (100).
      assert.equal(game.hit({ clientX: 48, clientY: 48 })?.id, 300);
      assert.equal(game.hit({ clientX: 38, clientY: 58 })?.id, 200);
      assert.equal(game.hit({ clientX: 33, clientY: 63 })?.id, 100);
      // clearview_transparency (mouse_opacity = 0) makes holofirelock click-through.
      const clearAtoms = [atoms[0], [200, 10, 10, 1, 'holofirelock', { ...atoms[1][5], m: 0 }], atoms[2]];
      game.view = { ...game.view, atoms: clearAtoms };
      game.layout(game.view);
      assert.equal(game.hit({ clientX: 38, clientY: 58 })?.id, 100);
    } finally {
      icons.delete(floorIc); icons.delete(holoIc); icons.delete(mobIc);
      Object.assign(view, { width, height });
      Object.assign(game, saved);
    }
  });

  await t.test('wall fixtures pick only their displayed pixels, not light spill or a clipped inset (#214)', st => {
    const view = get('view');
    const { width, height } = view;
    const saved = Object.fromEntries(['view', 'mouseOps', 'masters', 'planeHitModes', 'priorPick', 'pickGroups'].map(k => [k, game[k]]));
    st.mock.method(view, 'getBoundingClientRect', () => ({ left: 8, top: 12, bottom: 156, width: 144, height: 144 }));
    Object.assign(view, { width: 96, height: 96 });
    game.priorPick = null;
    const sprite = 'wall-fixtures-test.dmi', pending = 'wall-fixtures-pending.dmi';
    // Synthetic four-direction atlas (one visible pixel at each wall), then
    // one translucent projection frame. No station assets are required.
    const img = { naturalWidth: 160, naturalHeight: 32 };
    const pixels = new Uint8Array(160 * 32 * 4);
    const marks = [[2, 16, 0], [1, 16, 31], [4, 31, 16], [8, 0, 16]];
    marks.forEach(([, x, y], n) => { pixels[((31 - y) * 160 + n * 32 + x) * 4 + 3] = 255; });
    for (let y = 0; y < 32; y++) for (let x = 128; x < 160; x++) pixels[(y * 160 + x) * 4 + 3] = 90;
    rawPixels.set(img, { data: pixels, width: 160, height: 32 });
    const fixture = { o: 0, d: 4, f: 1 }, spill = { o: 4, d: 1, f: 1 };
    icons.set(sprite, { img, meta: { w: 32, h: 32, cols: 5, states: {
      tube: fixture, camera_on: fixture, unres_1: spill, inset: spill, panel: spill,
    } } });
    icons.set(pending, null);
    st.after(() => {
      for (const path of [sprite, pending]) icons.delete(path);
      rawPixels.delete(img);
      Object.assign(game, saved);
      Object.assign(view, { width, height });
    });
    const draw = app => {
      const atoms = [
        [601, 5, 5, 1, 'Item', { p: -4, m: 2 }],
        [602, 5, 6, 1, 'Item above', { p: -4, m: 2 }],
        [603, 5, 5, 1, 'Wall fixture', { p: -4, l: 4.25, i: sprite, s: 'tube', ...app }],
      ];
      game.view = { t: 'view', cx: 5, cy: 5, rx: 1, ry: 1, pipeline: true, atoms,
        screen: [[604, 'CENTER', 'emissive', { f: 128, p: -46, m: 0 }]] };
      game.layout(game.view);
    };
    const pick = (x, y) => game.hit({ clientX: 8 + (32.5 + x) * 1.5, clientY: 156 - (32.5 + y) * 1.5 })?.id;
    for (const [d, x, y] of marks) {
      for (const [dx, dy] of [[0, 0], [Math.sign(x - 16) * 24, Math.sign(y - 16) * 24]]) {
        draw({ d, x: dx, y: dy, o: [
          { i: sprite, s: 'panel', p: -46, f: 98 },
          { i: sprite, s: 'camera_on' },
          { i: pending },
        ] });
        assert.equal(pick(16, 16), 601, 'transparent tile center remains available');
        assert.equal(pick(x + dx, y + dy), 603, 'visible wall pixel remains interactive');
      }
    }
    draw({ d: 1, f: 32, o: [{ i: sprite, s: 'inset', b: 5 }] });
    assert.equal(pick(16, 16), 601, 'source-atop cannot add alpha outside the silhouette');
    assert.equal(pick(16, 31), 603);
    const glow = { i: sprite, s: 'unres_1', p: 25, y: 32 };
    draw({ o: [glow] });
    assert.equal(pick(16, 33), 602, 'airlock spill on the tile above is visual only');
    draw({ o: [{ ...glow, vi: 605 }] });
    assert.equal(pick(16, 33), 605, 'vis_contents with an input owner keeps its own ID');
    draw({ o: [{ ...glow, s: 'panel' }] });
    assert.equal(pick(16, 33), 603, 'ordinary elevated panels stay clickable');
    draw({ o: [{ ...glow, m: 1 }] });
    assert.equal(pick(16, 33), 603, 'explicit mouse input is respected');
    const cone = { i: sprite, s: 'panel', b: 2, f: 14, p: 11, z: 32 };
    draw({ u: [cone] });
    assert.equal(pick(16, 33), 602, 'detached additive light stays visual without a plane master');
    draw({ o: [{ ...cone, f: 0 }] });
    assert.equal(pick(16, 33), 603, 'ordinary additive objects remain clickable');
    draw({ m: 2, o: [glow] });
    assert.equal(pick(16, 16), 603, 'explicit box still covers its own tile');
    assert.equal(pick(16, 33), 602, 'a projected light does not duplicate the box');
  });

  await t.test('unloaded mouse_opacity=1 sprites remain clickable via lower-priority bbox fallback without overriding loaded sprites (FB-396)', st => {
    const view = get('view');
    const { width, height } = view;
    const saved = Object.fromEntries(['view', 'mouseOps', 'masters', 'planeHitModes', 'priorPick', 'pickGroups'].map(k => [k, game[k]]));
    const rect = { left: 0, top: 0, right: 96, bottom: 96, width: 96, height: 96 };
    st.mock.method(view, 'getBoundingClientRect', () => rect);
    Object.assign(view, { width: 96, height: 96 });
    game.priorPick = null;

    const loadedBase = 'fb396-loaded-base.dmi';
    const loadedOverlay = 'fb396-loaded-overlay.dmi';
    const missingFloor = 'fb396-missing-floor.dmi';
    const missingMob = 'fb396-missing-mob.dmi';
    const missingHud = 'fb396-missing-hud.dmi';

    const baseImg = { naturalWidth: 32, naturalHeight: 32 };
    const basePx = new Uint8Array(32 * 32 * 4).fill(255);
    rawPixels.set(baseImg, { data: basePx, width: 32, height: 32 });
    icons.set(loadedBase, { img: baseImg, meta: { w: 32, h: 32, cols: 1, states: { '': { o: 0, d: 1, f: 1 } } } });

    const ovImg = { naturalWidth: 32, naturalHeight: 32 };
    const ovPx = new Uint8Array(32 * 32 * 4);
    for (let y = 12; y < 20; y++) {
      for (let x = 12; x < 20; x++) {
        const idx = (y * 32 + x) * 4;
        ovPx[idx] = ovPx[idx + 1] = ovPx[idx + 2] = ovPx[idx + 3] = 255;
      }
    }
    rawPixels.set(ovImg, { data: ovPx, width: 32, height: 32 });
    icons.set(loadedOverlay, { img: ovImg, meta: { w: 32, h: 32, cols: 1, states: { '': { o: 0, d: 1, f: 1 } } } });

    // Simulate pending/failed unloaded icons (icons.get(...) === null).
    icons.set(missingFloor, null);
    icons.set(missingMob, null);
    icons.set(missingHud, null);

    st.after(() => {
      for (const path of [loadedBase, loadedOverlay, missingFloor, missingMob, missingHud]) icons.delete(path);
      rawPixels.delete(baseImg);
      rawPixels.delete(ovImg);
      Object.assign(game, saved);
      Object.assign(view, { width, height });
    });

    // 1. All icons unloaded: topmost unloaded HUD button (screen) wins over unloaded mob and floor.
    game.view = {
      t: 'view', cx: 5, cy: 5, rx: 1, ry: 1, pipeline: true,
      atoms: [
        [701, 5, 5, 0, 'Missing floor', { i: missingFloor, p: -4, l: 2.0, m: 1 }],
        [702, 5, 5, 2, 'Missing mob', { i: missingMob, p: -4, l: 4.0, m: 1 }],
      ],
      screen: [
        [703, '2,2', 'Missing HUD', { i: missingHud, p: 20, l: 1.0, m: 1 }],
      ],
    };
    game.layout(game.view);
    assert.equal(game.hit({ clientX: 48, clientY: 48 })?.id, 703, 'topmost unloaded HUD button must be clickable');

    // 2. Without HUD button: topmost unloaded mob (702) wins over unloaded floor (701).
    game.view = { ...game.view, screen: [] };
    game.layout(game.view);
    assert.equal(game.hit({ clientX: 48, clientY: 48 })?.id, 702, 'topmost unloaded mob wins over unloaded floor');

    // 3. Loaded opaque base sprite (704) behind unloaded mob (702) + loaded overlay (705) with transparent border:
    //    - center pixel hits loaded overlay (705)
    //    - transparent border pixel passes through loaded overlay AND unloaded mob to hit loaded base (704)!
    game.view = {
      t: 'view', cx: 5, cy: 5, rx: 1, ry: 1, pipeline: true,
      atoms: [
        [701, 5, 5, 0, 'Missing floor', { i: missingFloor, p: -4, l: 2.0, m: 1 }],
        [704, 5, 5, 0, 'Loaded base', { i: loadedBase, p: -4, l: 2.5, m: 1 }],
        [702, 5, 5, 2, 'Missing mob', { i: missingMob, p: -4, l: 4.0, m: 1 }],
        [705, 5, 5, 2, 'Loaded overlay', { i: loadedOverlay, p: -4, l: 4.5, m: 1 }],
      ],
      screen: [],
    };
    game.layout(game.view);
    assert.equal(game.hit({ clientX: 48, clientY: 48 })?.id, 705, 'opaque pixel on loaded overlay in front wins');
    assert.equal(game.hit({ clientX: 35, clientY: 61 })?.id, 704, 'loaded base sprite behind unloaded mob beats fallback');

    // 4. Icon-less atom with mo=1 must NOT synthesize a fallback hit!
    game.view = {
      t: 'view', cx: 5, cy: 5, rx: 1, ry: 1, pipeline: true,
      atoms: [[706, 5, 5, 1, 'Empty effect', { p: -4, l: 3.0, m: 1 }]],
      screen: [],
    };
    game.layout(game.view);
    assert.equal(game.hit({ clientX: 48, clientY: 48 }), null, 'icon-less mo=1 atom must not hit via missing-icon fallback');
  });

  await t.test('child overlay/underlay with explicit mouse_opacity=0 stays click-through while siblings inherit parent opacity', st => {
    const view = get('view');
    const oldView = game.view;
    const oldOps = game.mouseOps;
    const { width, height } = view;
    const rect = { left: 0, top: 0, right: 96, bottom: 96, width: 96, height: 96 };
    st.mock.method(view, 'getBoundingClientRect', () => rect);
    Object.assign(view, { width: 96, height: 96 });
    const sprite = 'child-mo-fixture.dmi';
    const img = { naturalWidth: 128, naturalHeight: 32 };
    const pixels = new Uint8Array(128 * 32 * 4).fill(255);
    rawPixels.set(img, { data: pixels, width: 128, height: 32 });
    icons.set(sprite, {
      img,
      meta: {
        w: 32, h: 32, cols: 4,
        states: {
          body: { o: 0, d: 1, f: 1 },
          glow: { o: 1, d: 1, f: 1 },
          cap: { o: 2, d: 1, f: 1 },
          shadow: { o: 3, d: 1, f: 1 },
        },
      },
    });
    st.after(() => {
      icons.delete(sprite);
      rawPixels.delete(img);
      game.view = oldView;
      game.mouseOps = oldOps;
      Object.assign(view, { width, height });
    });

    const mob = [501, 4, 5, 2, 'Crewmember', {
      i: sprite, s: 'body', m: 1,
      o: [
        { i: sprite, s: 'glow', m: 0, x: 32 },
        { i: sprite, s: 'cap', y: 32 },
      ],
      u: [
        { i: sprite, s: 'shadow', m: 0, x: 32 },
      ],
    }];
    const floorCenter = [500, 5, 5, 0, 'Floor', { i: sprite, s: 'body', m: 2 }];
    const ops = [], seq = { n: 0 };
    flatten(floorCenter, ops, seq);
    flatten(mob, ops, seq);

    const body = ops.find(o => o.id === 501 && o.state === 'body');
    const cap = ops.find(o => o.id === 501 && o.state === 'cap');
    const glow = ops.find(o => o.id === 501 && o.state === 'glow');
    const shadow = ops.find(o => o.id === 501 && o.state === 'shadow');
    assert.equal(body.mo, 1);
    assert.equal(cap.mo, 1, 'sibling overlay without explicit m must inherit parent opacity');
    assert.equal(glow.mo, 0, 'overlay with explicit m=0 must stay click-through');
    assert.equal(shadow.mo, 0, 'underlay with explicit m=0 must stay click-through');

    game.view = { t: 'view', mobId: 501, eyeId: 501, cx: 5, cy: 5, rx: 1, ry: 1, atoms: [floorCenter, mob], screen: [] };
    game.mouseOps = game.orderOps(ops);
    // Center tile (5,5) is covered by mob's click-through glow+shadow overlays -> hits Floor (500).
    assert.equal(game.hit({ clientX: 48, clientY: 48 })?.id, 500);
    // Tile above mob (4,6) is covered by sibling cap overlay -> hits Mob (501).
    assert.equal(game.hit({ clientX: 16, clientY: 16 })?.id, 501);
  });

  await t.test('client eyePixel and clientAnim shift world sprites and hit-testing while keeping HUD pinned (#190)', st => {
    const view = get('view');
    const oldView = game.view;
    const oldOps = game.mouseOps;
    const oldClock = game.clock;
    const { width, height } = view;
    const rect = { left: 0, top: 0, right: 96, bottom: 96, width: 96, height: 96 };
    st.mock.method(view, 'getBoundingClientRect', () => rect);
    Object.assign(view, { width: 96, height: 96 });
    let now = 1000;
    st.mock.method(performance, 'now', () => now);
    st.mock.property(game, 'glides', new Map());
    st.mock.property(game, 'camera', new CameraFollow());
    st.mock.property(game, 'cameraOffset', [0, 0]);
    st.mock.property(game, 'cameraPhase', [0, 0]);
    st.mock.property(game.settings.display, 'cameraSmoothing', false);
    st.mock.method(game, 'drawGPUPipeline', () => true);
    const sprite = 'lookout-fixture.dmi';
    const img = { naturalWidth: 32, naturalHeight: 32 };
    const pixels = new Uint8Array(32 * 32 * 4).fill(255);
    rawPixels.set(img, { data: pixels, width: 32, height: 32 });
    icons.set(sprite, { img, meta: { w: 32, h: 32, cols: 1, states: { '': { o: 0, d: 1, f: 1 } } } });
    st.after(() => {
      icons.delete(sprite);
      rawPixels.delete(img);
      game.view = oldView;
      game.mouseOps = oldOps;
      game.clock = oldClock;
      Object.assign(view, { width, height });
    });

    const atoms = [
      [1, 5, 5, 0, 'CenterFloor', { i: sprite, m: 2 }],
      [2, 6, 5, 2, 'EastTarget', { i: sprite, m: 1 }],
    ];
    const screen = [
      [9, '3,3', 'HudBtn', { i: sprite, m: 1 }],
    ];
    ws.receive({
      t: 'view', wt: 100, mobId: 1, eyeId: 1, cx: 5, cy: 5, rx: 1, ry: 1, pipeline: true,
      eyePixel: [32, 0], atoms, screen,
    });
    game.draw(now);

    assert.deepEqual(game.clientCameraPixel(now), [32, 0]);
    assert.deepEqual(game.cameraOffset, [-32, 0]);
    assert.equal(game.gliding(now), false, 'steady eyePixel pan must not keep gliding() stuck true');

    const eastOp = game.ops.find(op => op.id === 2);
    const hudOp = game.ops.find(op => op.id === 9);
    // EastTarget at tile (6,5) normally draws at x=64; with eyePixel=[32,0] it shifts left by 32px into center (x=32).
    assert.deepEqual(game.spriteBox(eastOp), [32, 32]);
    // HUD button at screen_loc '3,3' stays 100% pinned at (64, 64).
    assert.deepEqual(game.spriteBox(hudOp), [64, 64]);
    // Clicking center (48, 48) hits shifted EastTarget (2), and top-right (80, 16) still hits pinned HudBtn (9).
    assert.equal(game.hit({ clientX: 48, clientY: 48 })?.id, 2);
    assert.equal(game.hit({ clientX: 80, clientY: 16 })?.id, 9);

    // view_delta changing ONLY eyePixel & clientAnim with identical rows must NOT be skipped as an identical frame.
    const sineTrack = [{ s: 100, l: 1, parallel: false, st: [{ t: 10, e: 1, v: [['x', 0, 160], ['y', 0, -64]] }] }];
    ws.receive({
      t: 'view_delta', wt: 100, mobId: 1, eyeId: 1, cx: 5, cy: 5, rx: 1, ry: 1, pipeline: true,
      eyePixel: [160, -64], clientAnim: sineTrack,
      atoms: [], atom_order: [1, 2], screen: [], screen_order: [9],
    });
    assert.deepEqual(game.view.eyePixel, [160, -64]);
    assert.equal(game.animEnd, 110, 'animEnd must cover clientAnim end time');

    // Sample SINE_EASING across start (wt=100), midpoint (wt=105), and completion (wt=112),
    // and confirm draw() actively redraws as clientAnim advances!
    assert.deepEqual(game.clientCameraPixel(1000), [0, 0]);
    now = 1500;
    game.draw(now);
    assert.equal(game.frameDecision, 'motion', 'advancing clientAnim must trigger a redraw');
    const [midX, midY] = game.clientCameraPixel(1500);
    assert.ok(Math.abs(midX - 80) < 0.01, `expected midpoint x≈80, got ${midX}`);
    assert.ok(Math.abs(midY - -32) < 0.01, `expected midpoint y≈-32, got ${midY}`);
    const [qX] = game.clientCameraPixel(1250);
    assert.ok(qX > 0 && qX < 40, `SINE_EASING ease-in-out at t=0.25 must be below linear 40, got ${qX}`);
    assert.deepEqual(game.clientCameraPixel(2200), [160, -64]);

    // pixel_w / pixel_z animation must not double-count eyePixel.
    ws.receive({
      t: 'view_delta', wt: 120, mobId: 1, eyeId: 1, cx: 5, cy: 5, rx: 1, ry: 1, pipeline: true,
      eyePixel: [80, 40],
      clientAnim: [{ s: 120, l: 1, st: [{ t: 10, e: 0, v: [['w', 0, 80], ['z', 0, 40]] }] }],
      atoms: [], atom_order: [1, 2], screen: [], screen_order: [9],
    });
    now = 1000;
    game.clock = { wt: 120, at: 1000 };
    assert.deepEqual(game.clientCameraPixel(1500), [40, 20]);
    assert.deepEqual(game.clientCameraPixel(2100), [80, 40]);
  });

  await t.test('sidebar splitter aria-valuemin and side controls permit shrinking cleanly to 160px (#181)', () => {
    const html = readFileSync(new URL('../index.html', import.meta.url), 'utf8');
    const nativeCss = readFileSync(new URL('../src/native-shell.css', import.meta.url), 'utf8');
    assert.match(html, /id="vsplit"[^>]*aria-valuemin="160"/);
    assert.doesNotMatch(html, /id="vsplit"[^>]*aria-valuemin="300"/);
    assert.match(html, /#player-metrics,\s*#input-mode,\s*#player-rtt\s*\{[^}]*min-width:\s*0/);
    assert.match(nativeCss, /#side\s*\{[^}]*min-width:\s*160px/);
    assert.match(nativeCss, /#player-rtt,\s*#input-mode\s*\{[^}]*min-width:\s*0/);
  });

  await t.test('right-click combat mode honors :map, map_screen.map defaults over secondary MAPs, and skips double-click after right-drag (#179)', () => {
    ws.receive({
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
    game.controlOverrides.delete('map');
    assert.equal(game.skinWinget('map', 'right-click'), 'true');
    assert.equal(game.skinWinget(':map', 'right-click'), 'true');
    game.winset('', { ':map.right-click': 'false' });
    assert.equal(game.skinWinget('map', 'right-click'), 'false');
    game.winset(':map', { 'right-click': 'true' });
    assert.equal(game.skinWinget('map_screen.map', 'right-click'), 'true');

    // Right-drag sets suppressClick; trailing contextmenu must NOT fire a stray right-click.
    ws.sent.length = 0;
    game.suppressClick = true;
    event(get('view'), 'contextmenu', { clientX: 48, clientY: 48, button: 2 });
    assert.equal(ws.sent.filter(m => m.t === 'click').length, 0);
    assert.equal(game.suppressClick, false);
  });

  await t.test('tainted-canvas SecurityError during movement surface capture never disconnects WebSocket while protocol errors still close 4002 (#182)', st => {
    const sprite = 'tainted-move-fixture.dmi';
    const img = { naturalWidth: 32, naturalHeight: 32 };
    icons.set(sprite, { img, meta: { w: 32, h: 32, cols: 1, states: { '': { o: 0, d: 1, f: 1 } } } });
    st.after(() => icons.delete(sprite));
    const prevClosedLen = ws.closed.length;
    const v1 = {
      t: 'view', mobId: 50, eyeId: 50, cz: 1, cx: 5, cy: 5, rx: 1, ry: 1, pipeline: true,
      atoms: [[1, 4, 5, 0, '', { i: sprite }], [2, 5, 5, 0, '', { i: sprite }], [50, 5, 5, 2, '', { i: sprite }]],
      screen: [],
    };
    ws.receive(v1);
    game.presentedSurfaces = { view: v1, offset: [0, 0], lighting: false, now: performance.now(), webgpu: true };
    // Simulate a tainted canvas throwing SecurityError on getImageData when moving one tile east.
    const origCreate = document.createElement;
    st.mock.method(document, 'createElement', function (tag) {
      const el = origCreate.call(this, tag);
      if (tag === 'canvas') {
        el.getContext = () => ({
          imageSmoothingEnabled: false,
          fillStyle: '',
          globalAlpha: 1,
          globalCompositeOperation: 'source-over',
          fillRect() {},
          drawImage() {},
          save() {},
          restore() {},
          translate() {},
          transform() {},
          getImageData() { throw Object.assign(new Error('The canvas has been tainted by cross-origin data.'), { name: 'SecurityError' }); },
        });
      }
      return el;
    });
    const v2 = {
      t: 'view', mobId: 50, eyeId: 50, cz: 1, cx: 6, cy: 5, rx: 1, ry: 1, pipeline: true,
      atoms: [[2, 5, 5, 0, '', { i: sprite }], [3, 6, 5, 0, '', { i: sprite }], [50, 6, 5, 2, '', { i: sprite }]],
      screen: [],
    };
    ws.receive(v2);
    assert.equal(ws.closed.length, prevClosedLen, 'tainted surface memory readback must NOT close WebSocket');
    assert.equal(game.view.cx, 6, 'movement view update must still apply cleanly');

    // Genuine protocol violation (unknown view_delta atom ID) must still close with 4002.
    ws.receive({
      t: 'view_delta', cx: 6, cy: 5, rx: 1, ry: 1,
      atoms: [], atom_order: [999999], screen: [], screen_order: [],
    });
    assert.equal(ws.closed.length, prevClosedLen + 1);
    assert.equal(ws.closed.at(-1).code, 4002);
    ws.readyState = 1; // restore mock state for remaining teardown assertions
  });

  await t.test('KeyComboModal auto-focus + dmrunRestoreFocus, winget default.* "*", F3/F4/dmrunHotkey, and PLANE_MASTER weather m=0 click-through', async st => {
    // 1) Hidden -> visible TGUI window auto-focuses and posts dmrunRestoreFocus without focus=true;
    //    explicit focus=false still suppresses auto-focus.
    ws.receive({ t: 'skin', skin: {
      windows: {
        mainwindow: { elems: [{ id: 'mainwindow', type: 'MAIN', macro: 'default' }] },
        tgui_window: { elems: [{ id: 'tgui_window', type: 'MAIN', titlebar: 'false', size: '300x200' }, { id: 'browser', type: 'BROWSER' }] },
      },
      macros: {
        default: {
          elems: [
            { id: 'f3bind', name: 'F3', command: 'Use-Skill "Dash"' },
            { id: 'any', name: 'Any', command: 'KeyDown [[*]]' },
            { id: 'anyup', name: 'Any+UP', command: 'KeyUp [[*]]' },
          ],
        },
      },
    } });
    get('view').focus();
    game.winclone('tgui_window', 'tgui-window-keycombo');
    ws.receive({ t: 'browse', options: 'window=tgui-window-keycombo;file=tgui.html;titlebar=0', html: '<div tabindex="-1"></div>' });
    const modal = game.windows.get('tgui-window-keycombo');
    assert.ok(modal);
    assert.equal(game.shown(modal), false);
    frameMessage(modal, { dmrunDocumentLoaded: 1 });
    modal.frame.messages.length = 0;
    winset('tgui-window-keycombo', 'is-visible=true');
    await new Promise(resolve => setTimeout(resolve, 0));
    assert.equal(document.activeElement, modal.frame);
    assert.deepEqual(modal.frame.messages.at(-1), { dmrunRestoreFocus: true, generation: 1 });

    // Non-TGUI floating interactive window opening directly visible auto-focuses on load.
    get('view').focus();
    ws.receive({ t: 'browse', options: 'window=plain-dialog;size=260x140', html: '<p>Dialog</p>' });
    const dlg = game.windows.get('plain-dialog');
    assert.ok(dlg);
    frameMessage(dlg, { dmrunDocumentLoaded: 1 });
    await new Promise(resolve => setTimeout(resolve, 0));
    assert.equal(document.activeElement, dlg.frame);
    game.closeWindow('plain-dialog');
    game.closeWindow('tgui-window-keycombo');

    // 2) winget("default.*", ["*"]) returns flat quoted keys expected by tgui-core/hotkeys.js.
    const wgAll = game.winget('default.*', ['*']);
    assert.equal(wgAll['default.f3bind.name'], '"F3"');
    assert.equal(wgAll['default.f3bind.command'], '"Use-Skill \\"Dash\\""');
    assert.equal(wgAll['default.any.name'], '"Any"');
    assert.equal(wgAll['default.any.command'], '"KeyDown [[*]]"');
    assert.equal(typeof game.winget('default.*', ['command']).command, 'string');

    // 3) F3/F4 are not hijacked by devtools when ANY macro is active; F3 from #cmd & dmrunHotkey from iframe run macros.
    get('view').focus();
    ws.sent.length = 0;
    assert.deepEqual(press('F3', 'F3'), commands('Use-Skill "Dash"', 'KeyUp F3'));
    assert.deepEqual(press('F4', 'F4'), commands('KeyDown F4', 'KeyUp F4'));
    assert.equal(get('telemetry').hidden, true);
    assert.equal(get('inspector').hidden, true);

    // 3b) Feedback #195: Developer Mode reactively reveals debug buttons & renderer readout, and closes overlays when turned off.
    const devInput = get('developer-mode');
    assert.equal(get('btn-telemetry').hidden, true);
    assert.equal(get('btn-inspector').hidden, true);
    assert.equal(get('player-metrics').hidden, true);
    devInput.checked = true;
    devInput.onchange();
    assert.equal(get('btn-telemetry').hidden, false);
    assert.equal(get('btn-inspector').hidden, false);
    assert.equal(get('player-metrics').hidden, false);
    game.devtools.toggleTelemetry(true);
    game.devtools.toggleInspector(true);
    assert.equal(get('telemetry').hidden, false);
    assert.equal(get('inspector').hidden, false);
    devInput.checked = false;
    devInput.onchange();
    assert.equal(get('telemetry').hidden, true);
    assert.equal(get('inspector').hidden, true);
    assert.equal(get('btn-telemetry').hidden, true);
    assert.equal(get('btn-inspector').hidden, true);
    assert.equal(get('player-metrics').hidden, true);

    ws.sent.length = 0;
    const chatWin = game.windows.get('browseroutput') ?? game.createDocked('browseroutput', 'chat');
    if (!game.frameOutput.get(chatWin.frame)) {
      game.browse('window=browseroutput', '<html>chat</html>');
      frameMessage(chatWin, { dmrunDocumentLoaded: 1 });
    }
    const chatGen = game.frameOutput.get(chatWin.frame).gen;
    frameMessage(chatWin, { dmrunHotkey: { kind: 'down', code: 'F4', key: 'F4', shift: false, ctrl: false, alt: false, repeat: false } }, chatGen);
    frameMessage(chatWin, { dmrunHotkey: { kind: 'up', code: 'F4', key: 'F4', shift: false, ctrl: false, alt: false, repeat: false } }, chatGen);
    assert.deepEqual(ws.sent, commands('KeyDown F4', 'KeyUp F4'));

    // 4) Lavaland weather PLANE_MASTER carrier sets m: 0 so clicks pass through to underlying turf/mob.
    const sprite = 'weather-hit-fixture.dmi';
    const img = { naturalWidth: 32, naturalHeight: 32 };
    icons.set(sprite, { img, meta: { w: 32, h: 32, cols: 1, states: { '': { o: 0, d: 1, f: 1 } } } });
    rawPixels.set(img, { data: new Uint8Array(32 * 32 * 4).fill(255), width: 32, height: 32 });
    const viewEl = get('view');
    const oldView = game.view, oldOps = game.mouseOps, oldMasters = game.masters, oldModes = game.planeHitModes, oldPrior = game.priorPick;
    const { width: oldW, height: oldH } = viewEl;
    st.mock.method(viewEl, 'getBoundingClientRect', () => ({ left: 0, top: 0, right: 96, bottom: 96, width: 96, height: 96 }));
    st.mock.property(game, 'glides', new Map());
    st.mock.property(game, 'cameraOffset', [0, 0]);
    st.mock.property(game, 'cameraPhase', [0, 0]);
    Object.assign(viewEl, { width: 96, height: 96 });
    st.after(() => {
      icons.delete(sprite);
      rawPixels.delete(img);
      game.view = oldView;
      game.mouseOps = oldOps;
      game.masters = oldMasters;
      game.planeHitModes = oldModes;
      game.priorPick = oldPrior;
      Object.assign(viewEl, { width: oldW, height: oldH });
    });
    game.priorPick = undefined;
    game.view = {
      t: 'view', mobId: 50, eyeId: 50, cz: 1, cx: 5, cy: 5, rx: 1, ry: 1, pipeline: true,
      atoms: [[101, 5, 5, 0, 'lavaland_turf', { i: sprite, p: 0 }]],
      screen: [
        [200, 'CENTER,CENTER', 'weather_plane_master', { f: 128, p: 10, o: [{ i: sprite, p: 10 }] }],
      ],
    };
    game.layout(game.view);
    const weatherOps = game.ops.filter(op => op.id === 200);
    assert.ok(weatherOps.length >= 1, 'plane master weather carrier op must be emitted');
    assert.ok(weatherOps.every(op => op.mo === 0), 'plane master carrier overlays must be mouse_opacity=0');
    const hit = game.hit({ clientX: 48, clientY: 48 });
    assert.equal(hit?.id, 101, 'clicking through Lavaland weather plane master must hit underlying turf');
    ws.receive({ t: 'skin', skin: { windows: {} } });
  });

  await t.test('DMF infobuttons render in #skin-actions on web client, honor live winset, and run .reconnect locally', () => {
    const html = readFileSync(new URL('../index.html', import.meta.url), 'utf8');
    assert.match(html, /id="skin-actions"/);
    const bar = get('skin-actions');
    ws.receive({
      t: 'skin',
      skin: {
        windows: {
          mainwindow: {
            elems: [
              { id: 'mainwindow', type: 'MAIN', 'is-default': 'true' },
              { id: 'vsplit', type: 'CHILD', left: 'mapwindow', right: 'info_and_buttons' },
            ],
          },
          info_and_buttons: {
            elems: [
              { id: 'info_and_buttons', type: 'MAIN', 'is-pane': 'true' },
              { id: 'hsplit', type: 'CHILD', left: 'infobuttons', right: 'infowindow' },
            ],
          },
          infobuttons: {
            elems: [
              { id: 'infobuttons', type: 'MAIN', 'is-pane': 'true' },
              { id: 'options', type: 'BUTTON', text: 'Menu', command: 'Open-Menu' },
              { id: 'emotes', type: 'BUTTON', text: 'Emotes', command: 'Emote-Panel' },
              { id: 'reconnect', type: 'BUTTON', text: 'Reconnect', command: '.reconnect' },
              { id: 'relay', type: 'BUTTON', text: 'Use Relay', command: 'connect-to-relay' },
            ],
          },
        },
      },
    });
    assert.deepEqual(bar.children.map(b => b.textContent), ['Menu', 'Emotes', 'Reconnect', 'Use Relay']);

    // Clicking Emotes sends server command.
    ws.sent.length = 0;
    event(bar.children[1], 'click');
    assert.deepEqual(ws.sent.filter(m => m.t === 'command').map(m => m.text), ['Emote-Panel']);

    // Live winset hides Use Relay.
    winset('infobuttons.relay', 'is-visible=false');
    assert.deepEqual(bar.children.map(b => b.textContent), ['Menu', 'Emotes', 'Reconnect']);

    // Clicking Reconnect triggers local page reload with dmrun-rejoin instead of sending `.reconnect` verb.
    let reloaded = 0;
    const prevReload = location.reload;
    location.reload = () => { reloaded++; };
    try {
      ws.sent.length = 0;
      event(bar.children[2], 'click');
      assert.deepEqual(ws.sent.filter(m => m.t === 'command'), []);
      assert.equal(reloaded, 1);
      assert.match(storage.getItem('dmrun-rejoin') ?? '', /"name":"Test"/);
    } finally {
      location.reload = prevReload;
      storage.removeItem('dmrun-rejoin');
    }

    ws.receive({ t: 'skin', skin: { windows: {} } });
    assert.deepEqual(bar.children, []);
  });

  await t.test('pong RTT stops at socket callback before local packet work', st => {
    let clock = 4000;
    st.mock.method(performance, 'now', () => clock);
    const rtt = st.mock.method(game.devtools, 'setNetworkRtt');
    st.mock.method(game.devtools, 'recordPacket', () => { clock += 120; });
    const timer = [...intervals.values()].find(v => v.ms === 3000);
    timer.fn();
    const ping = ws.sent.at(-1);
    clock += 18;
    ws.receive({ ...ping, t: 'pong' });
    assert.equal(rtt.mock.calls.at(-1).arguments[0], 18);
    assert.equal(game.lastPongAt, 4018);
    assert.equal(game.pendingPings.has(ping.id), false);
  });

  await t.test('warm round replaces only the socket after 40ms, rejecting late old-round traffic',async st=>{
    st.mock.timers.enable({apis:['setTimeout','Date']});
    st.mock.method(Math,'random',()=>0);
    const old=ws, gpu=game.gpu;
    old.receive({t:'reboot',warm:true,previous_boot:7,retry_after_ms:40,jitter_ms:250});
    assert.equal(game.view,null);
    assert.equal(game.moveSeq,0);
    st.mock.timers.tick(39);
    assert.equal(game.ws,old);
    st.mock.timers.tick(1);
    await new Promise(resolve=>setImmediate(resolve));
    ws=game.ws;
    assert.notEqual(ws,old);
    assert.equal(new URL(ws.url).searchParams.get('rejoin_from'),'7');
    assert.equal(game.gpu,gpu);
    ws.onopen();
    ws.receive({t:'verbs',list:['New']});
    old.receive({t:'verbs',list:['Stale']});
    await old.onclose();
    assert.deepEqual(game.verbs,['New']);
  });

  await t.test('Bug #243: GPU and Canvas2D anchor spatial group filters to atom icon center', st => {
    // Software pixel helpers for verifying exact output alignment on both paths.
    const makeRgba = (w, h, fillFn) => {
      const data = new Uint8ClampedArray(w * h * 4);
      for (let y = 0; y < h; y++) {
        for (let x = 0; x < w; x++) {
          const [r, g, b, a] = fillFn(x, y);
          const i = (y * w + x) * 4;
          data[i] = r; data[i + 1] = g; data[i + 2] = b; data[i + 3] = a;
        }
      }
      return data;
    };
    const displayPath = 'bug243-display.dmi';
    const outlinePath = 'bug243-outline.dmi';
    const tallPath = 'bug243-tall.dmi';
    const dispPath = 'bug243-disp.dmi';
    // Bezel cutout: opaque ONLY in x ∈ [4..27], yTop ∈ [8..23] (same rows in Y-up: 8..23).
    // Note: asymmetric vertical band yTop ∈ [6..17] (Y-up y ∈ [14..25]) also verifies exact vertical orientation!
    const maskPixelsTopDown = makeRgba(32, 32, (x, yTop) =>
      x >= 4 && x < 28 && yTop >= 6 && yTop < 18 ? [255, 255, 255, 255] : [0, 0, 0, 0]);
    const maskPixelsYUp = makeRgba(32, 32, (x, yUp) => {
      const yTop = 31 - yUp;
      const i = (yTop * 32 + x) * 4;
      return [maskPixelsTopDown[i], maskPixelsTopDown[i + 1], maskPixelsTopDown[i + 2], maskPixelsTopDown[i + 3]];
    });
    const displayPixelsTopDown = makeRgba(32, 32, () => [20, 40, 80, 255]);
    const tallPixelsTopDown = makeRgba(32, 96, () => [60, 200, 120, 255]);
    // Displacement map: R=255 (strong +X pull), G=128 (0 Y pull), A=255 across the 32x32 tile.
    const dispPixelsTopDown = makeRgba(32, 32, () => [255, 128, 0, 255]);
    const marqueePixelsTopDown = makeRgba(128, 16, () => [250, 220, 40, 255]);

    const makeIconImg = (w, h, data) => ({ width: w, height: h, naturalWidth: w, naturalHeight: h, _rgba: data });
    icons.set(displayPath, { img: makeIconImg(32, 32, displayPixelsTopDown), meta: { w: 32, h: 32, cols: 1, states: { '': { o: 0, f: 1, d: 1 } } } });
    icons.set(outlinePath, { img: makeIconImg(32, 32, maskPixelsTopDown), meta: { w: 32, h: 32, cols: 1, states: { '': { o: 0, f: 1, d: 1 } } } });
    icons.set(tallPath, { img: makeIconImg(32, 96, tallPixelsTopDown), meta: { w: 32, h: 96, cols: 1, states: { '': { o: 0, f: 1, d: 1 } } } });
    icons.set(dispPath, { img: makeIconImg(32, 32, dispPixelsTopDown), meta: { w: 32, h: 32, cols: 1, states: { '': { o: 0, f: 1, d: 1 } } } });
    st.after(() => {
      for (const p of [displayPath, outlinePath, tallPath, dispPath]) icons.delete(p);
      game.disposeGpu();
      game.masters.clear();
      game.ops = [];
      game.maptexts = [];
      game.view = null;
      game.pipelineCanvases.clear();
      game.pipelineRendered.clear();
    });

    const presSize = { width: 224, height: 160 };
    const testGlides = new Map();
    const testDeparting = [];
    const testCamOffset = [0, 0];
    st.mock.property(game, 'gpuMode', 'webgl');
    st.mock.property(game, 'glides', testGlides);
    st.mock.property(game, 'departingAtoms', testDeparting);
    st.mock.property(game, 'cameraOffset', testCamOffset);
    st.mock.property(game, 'presentationSize', presSize);
    st.mock.property(game.settings.quality, 'resolutionScale', '100%');
    const prevHidpi = game.settings.quality.hidpiMaptext;
    st.after(() => { game.settings.quality.hidpiMaptext = prevHidpi; });
    game.settings.quality.hidpiMaptext = false;

    // --- Part 1: GPU path (buildGroupOperation + GLPlaneGraph) ---
    {
      st.mock.property(game.settings.quality, 'sharpening', 0);
      st.mock.property(game.settings.quality, 'atmosphere', false);
      st.mock.property(game.settings.quality, 'bloom', 'off');
      st.mock.property(game.settings.quality, 'gi2d', false);
      st.mock.property(game.settings.quality, 'smoothLighting', false);
      st.mock.property(game.settings.quality, 'volumetric', false);
      st.mock.property(game.settings.quality, 'antiAliasing', 'off');
      st.mock.property(game.settings.display, 'cameraSmoothing', false);

      // Software Y-up GPU backend implementing the exact GLCompositor / WebGPUCompositor
      // maskBounds and sprite formulas so we verify both arguments and rendered pixels.
      const maskCalls = [];
      const displaceCalls = [];
      const layerSpriteCalls = [];
      let presented = null;
      const makeSurf = (width, height, rgba) => ({
        width, height,
        pixels: rgba ? new Uint8ClampedArray(rgba) : new Uint8ClampedArray(width * height * 4),
      });
      const blitYUp = (dst, sp) => {
        const src = sp.image;
        const dx0 = Math.round(sp.x), dy0 = Math.round(sp.y);
        const sw = Math.round(sp.width), sh = Math.round(sp.height);
        for (let y = 0; y < sh; y++) {
          const ty = dy0 + y;
          if (ty < 0 || ty >= dst.height) continue;
          const sy = Math.min(src.height - 1, Math.floor((y + 0.5) * src.height / sh));
          for (let x = 0; x < sw; x++) {
            const tx = dx0 + x;
            if (tx < 0 || tx >= dst.width) continue;
            const sx = Math.min(src.width - 1, Math.floor((x + 0.5) * src.width / sw));
            const si = (sy * src.width + sx) * 4;
            const di = (ty * dst.width + tx) * 4;
            const sa = (src.pixels[si + 3] / 255) * (sp.alpha ?? 1);
            if (sa <= 0) continue;
            const da = dst.pixels[di + 3] / 255;
            const oa = sa + da * (1 - sa);
            for (let c = 0; c < 3; c++) {
              dst.pixels[di + c] = Math.round((src.pixels[si + c] * sa + dst.pixels[di + c] * da * (1 - sa)) / oa);
            }
            dst.pixels[di + 3] = Math.round(oa * 255);
          }
        }
      };
      const gpu = {
        kind: 'webgl',
        canvas: new Element(document, 'canvas'),
        create: (width, height) => makeSurf(width, height),
        clear: s => s.pixels.fill(0),
        destroy() {},
        dispose() {},
        sprites: (target, sprites, clearFirst = true) => {
          if (clearFirst) target.pixels.fill(0);
          if (sprites.length === 2 && sprites[0].width === target.width && sprites[1].width !== target.width) {
            layerSpriteCalls.push(sprites[1]);
          }
          for (const sp of sprites) blitYUp(target, sp);
        },
        mask: (target, maskSurf, dest, x = 0, y = 0, inverse = false) => {
          maskCalls.push({ tw: target.width, th: target.height, mw: maskSurf.width, mh: maskSurf.height, x, y, inverse });
          const mbX = ((target.width - maskSurf.width) / 2 + x) / target.width;
          const mbY = ((target.height - maskSurf.height) / 2 + y) / target.height;
          const mbW = maskSurf.width / target.width;
          const mbH = maskSurf.height / target.height;
          target.pixels.fill(0);
          for (let py = 0; py < target.height; py++) {
            const uvY = (py + 0.5) / target.height;
            const my = (uvY - mbY) / mbH;
            for (let px = 0; px < target.width; px++) {
              const uvX = (px + 0.5) / target.width;
              const mx = (uvX - mbX) / mbW;
              const inside = mx >= 0 && my >= 0 && mx <= 1 && my <= 1;
              let ma = 0;
              if (inside) {
                const mpx = Math.min(maskSurf.width - 1, Math.floor(mx * maskSurf.width));
                const mpy = Math.min(maskSurf.height - 1, Math.floor(my * maskSurf.height));
                ma = maskSurf.pixels[(mpy * maskSurf.width + mpx) * 4 + 3] / 255;
              }
              if (inverse) ma = 1 - ma;
              const i = (py * target.width + px) * 4;
              const oa = (dest.pixels[i + 3] / 255) * ma;
              if (oa > 0) {
                target.pixels[i] = dest.pixels[i];
                target.pixels[i + 1] = dest.pixels[i + 1];
                target.pixels[i + 2] = dest.pixels[i + 2];
                target.pixels[i + 3] = Math.round(oa * 255);
              }
            }
          }
        },
        displace: (target, mapSurf, dest, x, y, size, flags) => {
          displaceCalls.push({ tw: target.width, th: target.height, mw: mapSurf.width, mh: mapSurf.height, x, y, size, flags });
          target.pixels.set(dest.pixels);
        },
        blend: (target, src, dst) => {
          target.pixels.set(dst.pixels);
          blitYUp(target, { image: src, x: 0, y: 0, width: target.width, height: target.height, alpha: 1 });
        },
        unpremultiply: (target, src) => target.pixels.set(src.pixels),
        color: (target, src) => target.pixels.set(src.pixels),
        present: src => { presented = makeSurf(src.width, src.height, src.pixels); },
      };

      game.canvas.width = 224;
      game.canvas.height = 160;
      game.attachGpu(gpu);
      const yUpFromTopDown = (w, h, td) => makeRgba(w, h, (x, yUp) => {
        const i = ((h - 1 - yUp) * w + x) * 4;
        return [td[i], td[i + 1], td[i + 2], td[i + 3]];
      });
      const displaySurf = makeSurf(32, 32, yUpFromTopDown(32, 32, displayPixelsTopDown));
      const maskSurf = makeSurf(32, 32, maskPixelsYUp);
      const tallSurf = makeSurf(32, 96, yUpFromTopDown(32, 96, tallPixelsTopDown));
      const dispSurf = makeSurf(32, 32, yUpFromTopDown(32, 32, dispPixelsTopDown));
      const marqueeSurf = makeSurf(128, 16, yUpFromTopDown(128, 16, marqueePixelsTopDown));
      const marqueeCanvas = { width: 128, height: 16, _rgba: marqueePixelsTopDown };
      st.mock.method(game.gpuTextures, 'frame', (_img, _raw, _sx, _sy, sw, sh, _colors, path) => {
        const image = path === outlinePath ? maskSurf : path === tallPath ? tallSurf : path === dispPath ? dispSurf : displaySurf;
        return { image, uv: [0, 0, 1, 1] };
      });
      st.mock.method(game.gpuTextures, 'filterIcon', path => path === dispPath ? { image: dispSurf, uv: [0, 0, 1, 1] } : null);
      st.mock.method(game.gpuTextures, 'maptext', () => ({ image: marqueeSurf, uv: [0, 0, 1, 1] }));
      st.mock.method(game.maptextLayer, 'raster', () => ({ canvas: marqueeCanvas, x: 0, y: 0, width: 128, height: 16, pixelated: true }));

      const alphaAtYUp = (surf, x, yUp) => surf.pixels[(yUp * surf.width + x) * 4 + 3];
      const maxAlphaInBox = (surf, x0, x1, y0, y1) => {
        let m = 0;
        for (let y = y0; y < y1; y++) for (let x = x0; x < x1; x++) m = Math.max(m, alphaAtYUp(surf, x, y));
        return m;
      };

      // 1a) Horizontal marquee maptext extending RIGHT (32x32 atom at (32, 32), 128x16 marquee extending to x=160).
      game.view = { cx: 3, cy: 2, rx: 3, ry: 2, pipeline: true, atoms: [], screen: [] };
      const groupFilters = [{ type: 'alpha', icon: outlinePath }];
      game.ops = [
        { id: 10, tx: 1, ty: 1, px: 0, py: 0, plane: 0, layer: 4, sub: 0, seq: 1, icon: displayPath, state: '', dir: 2, alpha: 1, blend: 0, colors: [], group: 1, groupAnchor: true, filters: groupFilters },
        { id: 10, tx: 1, ty: 1, px: 0, py: 0, plane: 0, layer: 4, sub: 0, seq: 2, icon: displayPath, state: '', dir: 2, alpha: 1, blend: 0, colors: [], group: 1 },
      ];
      game.maptexts = [
        { id: 10, tx: 1, ty: 1, px: 0, py: 0, plane: 0, layer: 4, sub: 1, alpha: 1, html: 'SUPPLY SHUTTLE', w: 128, h: 16, mx: 0, my: 16, group: 1 },
      ];
      maskCalls.length = 0;
      assert.equal(game.drawGPUPipeline(10), true);
      assert.equal(maskCalls.length, 1);
      assert.deepEqual(maskCalls[0], { tw: 128, th: 32, mw: 32, mh: 32, x: -48, y: 0, inverse: false });
      // Mask must NOT mutate plan.compiled!
      assert.equal(game.gpuPlan.compiled.get(groupFilters)[0].x, 0);
      assert.equal(game.gpuPlan.compiled.get(groupFilters)[0].y, 0);
      // Pixels inside the atom's 32x32 bezel window [36..59, 46..57] must be visible, while x >= 64 (local x >= 32) must be 0!
      assert.equal(alphaAtYUp(presented, 48, 50), 255, 'GPU bezel interior must remain visible');
      assert.equal(maxAlphaInBox(presented, 64, 160, 32, 64), 0, 'GPU marquee must not spill past atom x>=32');
      assert.equal(maxAlphaInBox(presented, 32, 36, 32, 64), 0, 'GPU left bezel border outside mask must be clipped');

      // Marquee scrolling left (mx = -20) must recompute filterDx = -28 and keep mask locked on atom [32..64].
      game.maptexts = [{ ...game.maptexts[0], mx: -20 }];
      maskCalls.length = 0;
      assert.equal(game.drawGPUPipeline(11), true);
      assert.equal(maskCalls.length, 1);
      assert.equal(maskCalls[0].x, -28);
      assert.equal(maskCalls[0].y, 0);
      assert.equal(alphaAtYUp(presented, 48, 50), 255);
      assert.equal(maxAlphaInBox(presented, 64, 160, 32, 64), 0);
      assert.equal(maxAlphaInBox(presented, 0, 32, 32, 64), 0);

      // 1b) Vertical sign check: child extending UPWARD (y_yup ∈ [32..128], atom in bottom third [32..64]).
      game.maptexts = [];
      game.ops = [
        { id: 11, tx: 1, ty: 1, px: 0, py: 0, plane: 0, layer: 4, sub: 0, seq: 1, icon: displayPath, state: '', dir: 2, alpha: 1, blend: 0, colors: [], group: 2, groupAnchor: true, filters: [{ type: 'alpha', icon: outlinePath }] },
        { id: 11, tx: 1, ty: 1, px: 0, py: 0, plane: 0, layer: 4, sub: 0, seq: 2, icon: displayPath, state: '', dir: 2, alpha: 1, blend: 0, colors: [], group: 2 },
        { id: 12, tx: 1, ty: 1, px: 0, py: 0, plane: 0, layer: 4, sub: 1, seq: 3, icon: tallPath, state: '', dir: 2, alpha: 1, blend: 0, colors: [], group: 2 },
      ];
      maskCalls.length = 0;
      assert.equal(game.drawGPUPipeline(12), true);
      assert.deepEqual([maskCalls[0].tw, maskCalls[0].th, maskCalls[0].x, maskCalls[0].y], [32, 96, 0, -32]);
      assert.equal(alphaAtYUp(presented, 48, 50), 255, 'GPU upward child: atom bezel at bottom [32..64] must be visible');
      assert.equal(maxAlphaInBox(presented, 32, 64, 64, 128), 0, 'GPU upward child: pixels above atom (y>=64) must be masked out');

      // Vertical sign check: child extending DOWNWARD (atom at ty=3 => y_yup ∈ [96..128], tall child at ty=1 => y_yup ∈ [32..128]).
      game.ops = [
        { id: 13, tx: 1, ty: 3, px: 0, py: 0, plane: 0, layer: 4, sub: 0, seq: 1, icon: displayPath, state: '', dir: 2, alpha: 1, blend: 0, colors: [], group: 3, groupAnchor: true, filters: [{ type: 'alpha', icon: outlinePath }] },
        { id: 13, tx: 1, ty: 3, px: 0, py: 0, plane: 0, layer: 4, sub: 0, seq: 2, icon: displayPath, state: '', dir: 2, alpha: 1, blend: 0, colors: [], group: 3 },
        { id: 14, tx: 1, ty: 1, px: 0, py: 0, plane: 0, layer: 4, sub: 1, seq: 3, icon: tallPath, state: '', dir: 2, alpha: 1, blend: 0, colors: [], group: 3 },
      ];
      maskCalls.length = 0;
      assert.equal(game.drawGPUPipeline(13), true);
      assert.deepEqual([maskCalls[0].tw, maskCalls[0].th, maskCalls[0].x, maskCalls[0].y], [32, 96, 0, 32]);
      assert.equal(alphaAtYUp(presented, 48, 114), 255, 'GPU downward child: atom bezel at top [96..128] must be visible');
      assert.equal(maxAlphaInBox(presented, 32, 64, 32, 96), 0, 'GPU downward child: pixels below atom (y<96) must be masked out');

      // 1c) Local displace + layer shift, full-screen plane render_source mask stays unshifted, iconless anchor is no-op.
      game.masters.set(9, { rt: '*plane_mask' });
      game.ops = [
        { id: 15, tx: 1, ty: 1, px: 0, py: 0, plane: 0, layer: 4, sub: 0, seq: 1, icon: displayPath, state: '', dir: 2, alpha: 1, blend: 0, colors: [], group: 4, groupAnchor: true,
          transform: [1, 0, 6, 0, 1, -4],
          filters: [
            { type: 'displace', icon: dispPath, x: 2, y: -3, size: 4 },
            { type: 'layer', icon: outlinePath, x: 1, y: 2, blend_mode: 0 },
            { type: 'alpha', render_source: '*plane_mask', x: 5, y: 7 },
          ] },
        { id: 15, tx: 1, ty: 1, px: 0, py: 0, plane: 0, layer: 4, sub: 0, seq: 2, icon: displayPath, state: '', dir: 2, alpha: 1, blend: 0, colors: [], group: 4 },
        // Iconless group anchor must be a no-op (filterDx=0, filterDy=0).
        { id: 16, tx: 1, ty: 1, px: 0, py: 0, plane: 0, layer: 5, sub: 0, seq: 3, icon: '', state: '', dir: 2, alpha: 1, blend: 0, colors: [], group: 5, groupAnchor: true,
          filters: [{ type: 'alpha', icon: outlinePath, x: 3, y: -2 }] },
      ];
      game.maptexts = [
        { id: 15, tx: 1, ty: 1, px: 0, py: 0, plane: 0, layer: 4, sub: 1, alpha: 1, html: 'WIDE', w: 128, h: 16, mx: 0, my: 16, group: 4 },
        { id: 16, tx: 1, ty: 1, px: 0, py: 0, plane: 0, layer: 5, sub: 1, alpha: 1, html: 'NOICON', w: 128, h: 16, mx: 0, my: 16, group: 5 },
      ];
      maskCalls.length = 0; displaceCalls.length = 0; layerSpriteCalls.length = 0;
      assert.equal(game.drawGPUPipeline(14), true);
      // Displace icon receives authored (2, -3) + (-48, 0) = (-46, -3) even with anchor.transform translation [6, -4].
      assert.deepEqual([displaceCalls[0].x, displaceCalls[0].y], [-46, -3]);
      // Displace(size=4) adds pad=4 around [128x32] => surface is [136x40], atom bottom-left is at [4, 4].
      // Layer icon with authored (1, 2) lands at (136-32)/2 + (1 - 48) = 5 (= 4 + 1), (40-32)/2 + (2 + 0) = 6 (= 4 + 2).
      assert.deepEqual([layerSpriteCalls[0].x, layerSpriteCalls[0].y], [5, 6]);
      // Plane-master render_source mask stays at authored (5, 7) (NOT shifted by -48!).
      assert.deepEqual([maskCalls[0].x, maskCalls[0].y], [5, 7]);
      // Iconless group anchor stays at authored (3, -2) (no-op).
      assert.deepEqual([maskCalls[1].x, maskCalls[1].y], [3, -2]);

      // 1d) Feedback #264-1: AI holopad hologram (`makeHologram()`) with `*HoloScanline 0` sprite
      // render_target overlay on GAME_PLANE (-4) masking a KEEP_TOGETHER hologram on ABOVE_GAME_PLANE (-3).
      game.masters.clear();
      game.maptexts = [];
      game.view = { cx: 3, cy: 2, rx: 3, ry: 2, pipeline: true, atoms: [], screen: [] };
      const holoFilters = [
        { type: 'color', color: [125 / 255, 0, 0, 0, 0, 180 / 255, 0, 0, 0, 0, 225 / 255, 0, 0, 0, 0, 127 / 255, 0, 0, 0, 0], space: 0 },
        { type: 'alpha', render_source: '*HoloScanline 0', x: 0, y: 0, flags: 0 },
      ];
      game.ops = [
        { id: 500, tx: 3, ty: 2, px: 0, py: 0, plane: -4, layer: 2, sub: 0, seq: 1, icon: outlinePath, state: '', dir: 2, alpha: 1, blend: 0, colors: [], target: '*HoloScanline 0' },
        { id: 500, tx: 3, ty: 2, px: 0, py: 0, plane: -3, layer: 5, sub: 0, seq: 2, icon: displayPath, state: '', dir: 2, alpha: 1, blend: 0, colors: [], target: 'HOLOGRAM 0', group: 50, groupAnchor: true, filters: holoFilters },
        { id: 500, tx: 3, ty: 2, px: 0, py: 0, plane: -3, layer: 5, sub: 0, seq: 3, icon: displayPath, state: '', dir: 2, alpha: 1, blend: 0, colors: [], group: 50 },
      ];
      maskCalls.length = 0;
      assert.equal(game.drawGPUPipeline(15), true);
      assert.equal(maskCalls.length, 1, 'holopad *HoloScanline 0 alpha mask must execute');
      assert.deepEqual(maskCalls[0], { tw: 32, th: 32, mw: 32, mh: 32, x: 0, y: 0, inverse: false });
      // Tile (3, 2) maps to [96..128, 64..96] in the 224x160 viewport; interior [100..123, 78..89] must be visible!
      assert.equal(alphaAtYUp(presented, 112, 82), 255, 'AI holopad hologram interior must remain visible on Web GPU');
      assert.equal(alphaAtYUp(presented, 97, 82), 0, 'masked-out scanline border must be clipped on Web GPU');
      game.masters.clear();
      game.disposeGpu();
    }

    // --- Part 2: Canvas2D path (drawPipeline -> renderGroupSurface -> applySpriteFilters) ---
    {
      // Pixel-accurate software Canvas2D context mock backing Element canvases.
      const ctxMap = new WeakMap();
      const ensureBuf = el => {
        const w = Math.max(1, el.width || 1), h = Math.max(1, el.height || 1);
        if (!el._buf || el._bufW !== w || el._bufH !== h) {
          el._buf = new Uint8ClampedArray(w * h * 4);
          el._bufW = w; el._bufH = h;
        }
        return el._buf;
      };
      const getSrcPixels = src => {
        if (src._rgba) return { data: src._rgba, width: src.width, height: src.height };
        return { data: ensureBuf(src), width: src.width, height: src.height };
      };
      const makeCtx = canvas => {
        const stack = [];
        let mat = [1, 0, 0, 1, 0, 0];
        const ctx = {
          canvas,
          globalAlpha: 1,
          globalCompositeOperation: 'source-over',
          imageSmoothingEnabled: false,
          fillStyle: '#000000',
          save() { stack.push([...mat, ctx.globalAlpha, ctx.globalCompositeOperation]); },
          restore() {
            const s = stack.pop();
            if (!s) return;
            mat = s.slice(0, 6);
            ctx.globalAlpha = s[6];
            ctx.globalCompositeOperation = s[7];
          },
          scale(sx, sy) { mat = [mat[0] * sx, mat[1] * sx, mat[2] * sy, mat[3] * sy, mat[4], mat[5]]; },
          translate(tx, ty) { mat[4] += mat[0] * tx + mat[2] * ty; mat[5] += mat[1] * tx + mat[3] * ty; },
          transform(a, b, c, d, e, f) {
            mat = [
              mat[0] * a + mat[2] * b, mat[1] * a + mat[3] * b,
              mat[0] * c + mat[2] * d, mat[1] * c + mat[3] * d,
              mat[0] * e + mat[2] * f + mat[4], mat[1] * e + mat[3] * f + mat[5],
            ];
          },
          resetTransform() { mat = [1, 0, 0, 1, 0, 0]; },
          clearRect(x, y, w, h) {
            const buf = ensureBuf(canvas);
            const x0 = Math.max(0, Math.floor(x)), y0 = Math.max(0, Math.floor(y));
            const x1 = Math.min(canvas.width, Math.ceil(x + w)), y1 = Math.min(canvas.height, Math.ceil(y + h));
            for (let py = y0; py < y1; py++) for (let px = x0; px < x1; px++) {
              const i = (py * canvas.width + px) * 4;
              buf[i] = buf[i + 1] = buf[i + 2] = buf[i + 3] = 0;
            }
          },
          fillRect() {},
          createImageData(w, h) { return { width: w, height: h, data: new Uint8ClampedArray(w * h * 4) }; },
          getImageData(x, y, w, h) {
            const buf = ensureBuf(canvas), out = new Uint8ClampedArray(w * h * 4);
            for (let row = 0; row < h; row++) {
              const sy = y + row;
              if (sy < 0 || sy >= canvas.height) continue;
              for (let col = 0; col < w; col++) {
                const sx = x + col;
                if (sx < 0 || sx >= canvas.width) continue;
                const si = (sy * canvas.width + sx) * 4, di = (row * w + col) * 4;
                out[di] = buf[si]; out[di + 1] = buf[si + 1]; out[di + 2] = buf[si + 2]; out[di + 3] = buf[si + 3];
              }
            }
            return { width: w, height: h, data: out };
          },
          putImageData(img, dx, dy) {
            const buf = ensureBuf(canvas);
            for (let row = 0; row < img.height; row++) {
              const ty = dy + row;
              if (ty < 0 || ty >= canvas.height) continue;
              for (let col = 0; col < img.width; col++) {
                const tx = dx + col;
                if (tx < 0 || tx >= canvas.width) continue;
                const si = (row * img.width + col) * 4, di = (ty * canvas.width + tx) * 4;
                buf[di] = img.data[si]; buf[di + 1] = img.data[si + 1]; buf[di + 2] = img.data[si + 2]; buf[di + 3] = img.data[si + 3];
              }
            }
          },
          drawImage(src, ...args) {
            const sp = getSrcPixels(src);
            let sx = 0, sy = 0, sw = sp.width, sh = sp.height, dx = 0, dy = 0, dw = sw, dh = sh;
            if (args.length === 2) [dx, dy] = args;
            else if (args.length === 4) [dx, dy, dw, dh] = args;
            else if (args.length === 8) [sx, sy, sw, sh, dx, dy, dw, dh] = args;
            const buf = ensureBuf(canvas);
            const mode = ctx.globalCompositeOperation;
            const ddx = dx * mat[0] + mat[4], ddy = dy * mat[3] + mat[5];
            const ddw = dw * mat[0], ddh = dh * mat[3];
            const x0 = Math.max(0, Math.floor(ddx)), y0 = Math.max(0, Math.floor(ddy));
            const x1 = Math.min(canvas.width, Math.ceil(ddx + ddw)), y1 = Math.min(canvas.height, Math.ceil(ddy + ddh));
            if (mode === 'copy') buf.fill(0);
            if (mode === 'destination-in') {
              for (let py = 0; py < canvas.height; py++) for (let px = 0; px < canvas.width; px++) {
                const di = (py * canvas.width + px) * 4;
                let ma = 0;
                if (px >= ddx && px < ddx + ddw && py >= ddy && py < ddy + ddh) {
                  const rx = Math.min(sw - 1, Math.floor((px + 0.5 - ddx) * sw / ddw));
                  const ry = Math.min(sh - 1, Math.floor((py + 0.5 - ddy) * sh / ddh));
                  ma = sp.data[((sy + ry) * sp.width + (sx + rx)) * 4 + 3] / 255;
                }
                buf[di + 3] = Math.round(buf[di + 3] * ma);
                if (buf[di + 3] === 0) buf[di] = buf[di + 1] = buf[di + 2] = 0;
              }
              return;
            }
            for (let py = y0; py < y1; py++) {
              const ry = Math.min(sh - 1, Math.floor((py + 0.5 - ddy) * sh / ddh));
              for (let px = x0; px < x1; px++) {
                const rx = Math.min(sw - 1, Math.floor((px + 0.5 - ddx) * sw / ddw));
                const si = ((sy + ry) * sp.width + (sx + rx)) * 4;
                const di = (py * canvas.width + px) * 4;
                const sa = (sp.data[si + 3] / 255) * ctx.globalAlpha;
                if (mode === 'destination-out') {
                  buf[di + 3] = Math.round(buf[di + 3] * (1 - sa));
                  if (buf[di + 3] === 0) buf[di] = buf[di + 1] = buf[di + 2] = 0;
                  continue;
                }
                if (sa <= 0) continue;
                const da = buf[di + 3] / 255;
                const oa = sa + da * (1 - sa);
                for (let c = 0; c < 3; c++) {
                  buf[di + c] = Math.round((sp.data[si + c] * sa + buf[di + c] * da * (1 - sa)) / oa);
                }
                buf[di + 3] = Math.round(oa * 255);
              }
            }
          },
        };
        return ctx;
      };
      st.mock.method(Element.prototype, 'getContext', function () {
        let c = ctxMap.get(this);
        if (!c) { c = makeCtx(this); ctxMap.set(this, c); }
        return c;
      });
      st.mock.property(game, 'ctx', game.canvas.getContext('2d'));
      testGlides.clear();
      testDeparting.length = 0;
      testCamOffset[0] = 0; testCamOffset[1] = 0;
      game.canvas.width = 224;
      game.canvas.height = 160;
      const marqueeCanvas = { width: 128, height: 16, _rgba: marqueePixelsTopDown };
      st.mock.method(game.maptextLayer, 'raster', () => ({ canvas: marqueeCanvas, x: 0, y: 0, width: 128, height: 16, pixelated: true }));

      const alphaAtTopDown = (el, x, yTop) => ensureBuf(el)[(yTop * el.width + x) * 4 + 3];
      const maxAlphaBoxTD = (el, x0, x1, y0, y1) => {
        let m = 0;
        for (let y = y0; y < y1; y++) for (let x = x0; x < x1; x++) m = Math.max(m, alphaAtTopDown(el, x, y));
        return m;
      };

      // 2a) Canvas2D: 32x32 atom at tx=1, ty=1 (canvas x ∈ [32..64], yTop ∈ [96..128]) + 128x16 marquee extending right.
      // Mask cutout is x ∈ [4..27], yTop ∈ [6..17] inside the atom => canvas x ∈ [36..59], yTop ∈ [102..113].
      game.view = { cx: 3, cy: 2, rx: 3, ry: 2, pipeline: true, atoms: [], screen: [] };
      game.ops = [
        { id: 20, tx: 1, ty: 1, px: 0, py: 0, plane: 0, layer: 4, sub: 0, seq: 1, icon: displayPath, state: '', dir: 2, alpha: 1, blend: 0, colors: [], group: 10, groupAnchor: true, filters: [{ type: 'alpha', icon: outlinePath }] },
        { id: 20, tx: 1, ty: 1, px: 0, py: 0, plane: 0, layer: 4, sub: 0, seq: 2, icon: displayPath, state: '', dir: 2, alpha: 1, blend: 0, colors: [], group: 10 },
      ];
      game.maptexts = [
        { id: 20, tx: 1, ty: 1, px: 0, py: 0, plane: 0, layer: 4, sub: 1, alpha: 1, html: 'SUPPLY SHUTTLE', w: 128, h: 16, mx: 0, my: 16, group: 10 },
      ];
      game.pipelineCanvases.clear();
      game.pipelineRendered.clear();
      game.drawPipeline(20);
      const p0 = game.pipelineCanvases.get(0);
      assert.equal(alphaAtTopDown(p0, 48, 108), 255, 'Canvas2D bezel interior must remain visible');
      assert.equal(maxAlphaBoxTD(p0, 64, 160, 96, 128), 0, 'Canvas2D marquee must not spill past atom x>=32');
      assert.equal(maxAlphaBoxTD(p0, 32, 36, 96, 128), 0, 'Canvas2D left bezel border outside mask must be clipped');

      // 2a-HiDPI) Canvas2D at 2x presentation scale keeps the mask aligned to the atom in physical pixels.
      presSize.width = 448;
      presSize.height = 320;
      game.settings.quality.hidpiMaptext = true;
      game.pipelineCanvases.clear();
      game.pipelineRendered.clear();
      game.drawPipeline(21);
      const p0Hi = game.pipelineCanvases.get(0);
      assert.deepEqual([p0Hi.width, p0Hi.height], [448, 320]);
      assert.equal(alphaAtTopDown(p0Hi, 96, 216), 255, 'Canvas2D 2x HiDPI bezel interior must remain visible');
      assert.equal(maxAlphaBoxTD(p0Hi, 128, 320, 192, 256), 0, 'Canvas2D 2x HiDPI marquee must not spill past atom');
      game.settings.quality.hidpiMaptext = false;
      presSize.width = 224;
      presSize.height = 160;

      // 2b) Canvas2D vertical sign check: upward child (atom at yTop ∈ [96..128], tall child at yTop ∈ [32..128]).
      game.maptexts = [];
      game.ops = [
        { id: 21, tx: 1, ty: 1, px: 0, py: 0, plane: 0, layer: 4, sub: 0, seq: 1, icon: displayPath, state: '', dir: 2, alpha: 1, blend: 0, colors: [], group: 11, groupAnchor: true, filters: [{ type: 'alpha', icon: outlinePath }] },
        { id: 21, tx: 1, ty: 1, px: 0, py: 0, plane: 0, layer: 4, sub: 0, seq: 2, icon: displayPath, state: '', dir: 2, alpha: 1, blend: 0, colors: [], group: 11 },
        { id: 22, tx: 1, ty: 1, px: 0, py: 0, plane: 0, layer: 4, sub: 1, seq: 3, icon: tallPath, state: '', dir: 2, alpha: 1, blend: 0, colors: [], group: 11 },
      ];
      game.pipelineCanvases.clear();
      game.pipelineRendered.clear();
      game.drawPipeline(22);
      const pUp = game.pipelineCanvases.get(0);
      assert.equal(alphaAtTopDown(pUp, 48, 108), 255, 'Canvas2D upward child: atom bezel at bottom [96..128] must be visible');
      assert.equal(maxAlphaBoxTD(pUp, 32, 64, 32, 96), 0, 'Canvas2D upward child: pixels above atom (yTop<96) must be masked out');

      // Canvas2D vertical sign check: downward child (atom at ty=3 => yTop ∈ [32..64], tall child at ty=1 => yTop ∈ [32..128]).
      game.ops = [
        { id: 23, tx: 1, ty: 3, px: 0, py: 0, plane: 0, layer: 4, sub: 0, seq: 1, icon: displayPath, state: '', dir: 2, alpha: 1, blend: 0, colors: [], group: 12, groupAnchor: true, filters: [{ type: 'alpha', icon: outlinePath }] },
        { id: 23, tx: 1, ty: 3, px: 0, py: 0, plane: 0, layer: 4, sub: 0, seq: 2, icon: displayPath, state: '', dir: 2, alpha: 1, blend: 0, colors: [], group: 12 },
        { id: 24, tx: 1, ty: 1, px: 0, py: 0, plane: 0, layer: 4, sub: 1, seq: 3, icon: tallPath, state: '', dir: 2, alpha: 1, blend: 0, colors: [], group: 12 },
      ];
      game.pipelineCanvases.clear();
      game.pipelineRendered.clear();
      game.drawPipeline(23);
      const pDown = game.pipelineCanvases.get(0);
      assert.equal(alphaAtTopDown(pDown, 48, 44), 255, 'Canvas2D downward child: atom bezel at top [32..64] must be visible');
      assert.equal(maxAlphaBoxTD(pDown, 32, 64, 64, 128), 0, 'Canvas2D downward child: pixels below atom (yTop>=64) must be masked out');

      // 2c) Canvas2D displace aligns to atom [0..32] (not group center [48..80]): red-channel pull shifts
      // marquee pixels inside [32..64] off their transparent right edge? Better: paint marquee only at x ∈ [64..160]
      // (yellow) and atom at x ∈ [32..64] (blue), strong +X pull at atom pulls yellow into atom, while x ∈ [80..112] stays untouched!
      game.ops = [
        { id: 25, tx: 1, ty: 1, px: 0, py: 0, plane: 0, layer: 4, sub: 0, seq: 1, icon: displayPath, state: '', dir: 2, alpha: 1, blend: 0, colors: [], group: 13, groupAnchor: true, filters: [{ type: 'displace', icon: dispPath, size: 16 }] },
        { id: 25, tx: 1, ty: 1, px: 0, py: 0, plane: 0, layer: 4, sub: 0, seq: 2, icon: displayPath, state: '', dir: 2, alpha: 1, blend: 0, colors: [], group: 13 },
      ];
      const splitMarquee = makeRgba(128, 16, x => x < 32 ? [0, 0, 0, 0] : [250, 220, 40, 255]);
      st.mock.method(game.maptextLayer, 'raster', () => ({ canvas: { width: 128, height: 16, _rgba: splitMarquee }, x: 0, y: 0, width: 128, height: 16, pixelated: true }));
      game.maptexts = [
        { id: 25, tx: 1, ty: 1, px: 0, py: 0, plane: 0, layer: 4, sub: 1, alpha: 1, html: 'DISP', w: 128, h: 16, mx: 0, my: 16, group: 13 },
      ];
      game.pipelineCanvases.clear();
      game.pipelineRendered.clear();
      game.drawPipeline(24);
      const pDisp = game.pipelineCanvases.get(0);
      // At x=56 (inside atom [32..64], 8px from right edge of atom), +16px pull samples yellow marquee at x=72!
      const diAtom = (104 * pDisp.width + 56) * 4;
      assert.ok(ensureBuf(pDisp)[diAtom] > 200, 'Canvas2D displace must act on atom [32..64] and pull yellow from right');
      // At x=150 (near right end of marquee, where +16px pull would go OOB transparent if displace were wrongly centered/wide):
      // because displace only runs on [32..64], x=150 stays untouched yellow!
      const diFar = (104 * pDisp.width + 150) * 4;
      assert.equal(ensureBuf(pDisp)[diFar + 3], 255, 'Canvas2D displace must not shift pixels outside atom [32..64]');
    }
  });

  await t.test('throttled updateHover avoids rAF spin-loop, coalesces mousemove, gates world turf jitter, and flushes cleanly (#247)', st => {
    let now = 5000;
    st.mock.method(performance, 'now', () => now);
    const path = 'hover-247.dmi';
    icons.set(path, { img: {}, meta: { w: 32, h: 32, cols: 1, states: { '': { o: 0, f: 1, d: 1 } } } });
    st.after(() => {
      icons.delete(path);
      event(game.canvas, 'mouseleave');
    });
    st.mock.property(game, 'gpuMode', 'canvas');
    st.mock.property(game, 'ctx', { ...game.ctx, fillRect() {} });
    st.mock.property(game, 'view', null);
    st.mock.property(game, 'hovered', 0);
    st.mock.property(game, 'hoverPoint', undefined);
    const rect = { left: 0, top: 0, right: 96, bottom: 96, width: 96, height: 96 };
    st.mock.method(game.canvas, 'getBoundingClientRect', () => rect);
    ws.receive({
      t: 'view', cx: 5, cy: 5, rx: 1, ry: 1, tl: 1, pipeline: false,
      atoms: [
        [201, 5, 5, 0, 'floor turf', { i: path, m: 2 }],
      ],
      screen: [
        [301, '1,1', 'sniper scope', { i: path, m: 2 }],
      ],
    });
    game.draw(now);

    const hitSpy = st.mock.method(game, 'hit');
    const start = ws.sent.length;
    const moves = () => ws.sent.slice(start).filter(m => m.t === 'mouse_entered' || m.t === 'mouse_exited' || m.t === 'mouse_move');

    // Multiple mousemove DOM events before rAF must NOT run hit() synchronously.
    event(game.canvas, 'mousemove', { clientX: 10, clientY: 86 });
    event(game.canvas, 'mousemove', { clientX: 12, clientY: 86 });
    assert.equal(hitSpy.mock.callCount(), 0, 'mousemove must not run synchronous hit()');

    // First rAF enters screen object 301 (sniper scope).
    now += 16;
    game.draw(now);
    assert.equal(hitSpy.mock.callCount(), 1, 'rAF runs hit() once for coalesced mousemove');
    assert.deepEqual(moves().map(m => [m.t, m.id, m.ix, m.iy]), [['mouse_entered', 301, 13, 10]]);

    // Move 2px inside sniper scope within the 50ms screen throttle window.
    event(game.canvas, 'mousemove', { clientX: 14, clientY: 86 });
    now += 16;
    game.draw(now);
    assert.equal(hitSpy.mock.callCount(), 2, 'rAF runs hit() once on pointer motion');
    assert.equal(moves().length, 1, 'screen mouse_move must wait for 50ms throttle window');

    // Intermediate stationary rAF frames during throttle window must NOT spin-loop hit()!
    now += 10; game.draw(now);
    now += 10; game.draw(now);
    now += 10; game.draw(now);
    assert.equal(hitSpy.mock.callCount(), 2, 'throttled mouse_move must not re-arm hoverPending spin-loop');
    assert.equal(moves().length, 1, 'still inside 50ms window (elapsed=46ms)');

    // Crossing 50ms flushes the pending screen mouse_move cleanly without extra hit() on stationary scene.
    now += 10; // elapsed = 56ms >= 50ms
    game.draw(now);
    assert.equal(hitSpy.mock.callCount(), 2, 'stationary flush reuses cached move payload without extra hit()');
    assert.deepEqual(moves().map(m => [m.t, m.id, m.ix, m.iy]), [
      ['mouse_entered', 301, 13, 10],
      ['mouse_move', 301, 15, 10],
    ]);

    // Subsequent stationary frames stay completely idle.
    now += 60; game.draw(now);
    assert.equal(hitSpy.mock.callCount(), 2);
    assert.equal(moves().length, 2);

    // Move onto world turf 201 (center tile x=[32..63], y=[32..63] => clientY=[32..63]).
    event(game.canvas, 'mousemove', { clientX: 40, clientY: 48 });
    now += 16; game.draw(now);
    assert.equal(moves().at(-1).t, 'mouse_entered');
    assert.equal(moves().at(-1).id, 201);
    const afterTurfEnter = moves().length;

    // 1px world turf jitter must be ignored (< 2px threshold).
    event(game.canvas, 'mousemove', { clientX: 41, clientY: 48 });
    now += 150; game.draw(now);
    assert.equal(moves().length, afterTurfEnter, 'world turf 1px move must be gated');

    // Cumulative 2px move within 120ms world interval is throttled then flushed after 120ms without spin-loop.
    event(game.canvas, 'mousemove', { clientX: 42, clientY: 48 });
    now += 16; game.draw(now); // elapsed from enter = 166ms -> sends immediately
    assert.equal(moves().at(-1).t, 'mouse_move');
    assert.equal(moves().at(-1).id, 201);
    const afterFirstTurfMove = moves().length;

    event(game.canvas, 'mousemove', { clientX: 45, clientY: 48 });
    now += 20; game.draw(now); // elapsed = 20ms < 120ms
    const hitsBeforeWait = hitSpy.mock.callCount();
    assert.equal(moves().length, afterFirstTurfMove, 'world mouse_move throttled under 120ms');
    now += 40; game.draw(now); // elapsed = 60ms
    now += 40; game.draw(now); // elapsed = 100ms
    assert.equal(hitSpy.mock.callCount(), hitsBeforeWait, 'world throttle window must not spin-loop hit()');
    assert.equal(moves().length, afterFirstTurfMove);
    now += 30; game.draw(now); // elapsed = 130ms >= 120ms -> flushes
    assert.equal(moves().length, afterFirstTurfMove + 1);
    assert.equal(moves().at(-1).t, 'mouse_move');
    assert.equal(moves().at(-1).ix, 14);
  });

  await t.test('visX/visY computes exact row-major [a, b, tx, d, e, ty] transformed coordinates (#247)', st => {
    const path = 'vis-transform-247.dmi';
    icons.set(path, { img: {}, meta: { w: 32, h: 64, cols: 1, states: { '': { o: 0, f: 1, d: 1 } } } });
    st.after(() => icons.delete(path));
    st.mock.property(game, 'view', { cx: 1, cy: 1, rx: 2, ry: 2, atoms: [], screen: [] });
    st.mock.property(game, 'priorPick', undefined);
    st.mock.property(game, 'cameraOffset', [0, 0]);
    st.mock.property(game, 'cameraPhase', [0, 0]);
    st.mock.property(game, 'masters', new Map());
    st.mock.property(game, 'planeHitModes', new Map());
    st.mock.property(game, 'pickGroups', new Map());
    const oldW = game.canvas.width, oldH = game.canvas.height;
    game.canvas.width = 160; game.canvas.height = 160;
    st.after(() => { game.canvas.width = oldW; game.canvas.height = oldH; });

    // 1) Scale (2, 0.5) + translate (tx=10, ty=-6) on 32x64 sprite at abs=[40, 40].
    // Untransformed center: (56, 72). Transformed center: (66, 66).
    // visHalfW = (2*32 + 0*64)/2 = 32, visHalfH = (0*32 + 0.5*64)/2 = 16.
    // Transformed bbox: x in [34, 98), y in [50, 82).
    const scaledOp = {
      id: 701, icon: path, state: '', dir: 2, plane: 0, layer: 2, sub: 0, seq: 0,
      tx: 0, ty: 0, px: 0, py: 0, abs: [40, 40], alpha: 255, colors: [], blend: 0, mo: 2, screen: true,
      transform: [2, 0, 10, 0, 0.5, -6],
    };
    st.mock.property(game, 'mouseOps', [scaledOp]);
    const h1 = game.hit({ clientX: 0, clientY: 0 }, [35, 51]);
    assert.ok(h1);
    assert.equal(h1.vx, 1, 'scaled+translated visX must use tx=transform[2]');
    assert.equal(h1.vy, 1, 'scaled+translated visY must use visHalfH from transform[3..4] and ty=transform[5]');
    const hCenter = game.hit({ clientX: 0, clientY: 0 }, [66, 66]);
    assert.equal(hCenter.vx, 32);
    assert.equal(hCenter.vy, 16);

    // 2) 90° rotation + translate (tx=4, ty=-8): [0, -1, 4, 1, 0, -8] on 32x64 sprite at abs=[40, 40].
    // Untransformed center: (56, 72). Transformed center: (60, 64).
    // visHalfW = (0*32 + 1*64)/2 = 32, visHalfH = (1*32 + 0*64)/2 = 16.
    // Transformed bbox: x in [28, 92), y in [48, 80).
    const rotOp = { ...scaledOp, id: 702, transform: [0, -1, 4, 1, 0, -8] };
    game.mouseOps = [rotOp];
    const hRot = game.hit({ clientX: 0, clientY: 0 }, [30, 50]);
    assert.ok(hRot);
    assert.equal(hRot.vx, 2, 'rotated visX must use visHalfW=32 and tx=4');
    assert.equal(hRot.vy, 2, 'rotated visY must use visHalfH=16 (from transform[3]=1, transform[4]=0) and ty=-8');
  });

  await t.test('burst view and view_delta messages coalesce layout to once per draw while keeping hit() fresh (#247)', st => {
    let now = 8000;
    st.mock.method(performance, 'now', () => now);
    const path = 'burst-247.dmi';
    icons.set(path, { img: {}, meta: { w: 32, h: 32, cols: 1, states: { '': { o: 0, f: 1, d: 1 } } } });
    st.after(() => icons.delete(path));
    st.mock.property(game, 'gpuMode', 'canvas');
    st.mock.property(game, 'ctx', { ...game.ctx, fillRect() {} });
    st.mock.property(game, 'view', null);
    st.mock.property(game, 'painted', false);
    st.mock.property(game, 'priorPick', undefined);
    const rect = { left: 0, top: 0, right: 96, bottom: 96, width: 96, height: 96 };
    st.mock.method(game.canvas, 'getBoundingClientRect', () => rect);

    const layoutSpy = st.mock.method(game, 'layout');
    // Burst of 1 full view + 5 rapid view_deltas before any rAF draw().
    ws.receive({
      t: 'view', cx: 5, cy: 5, rx: 1, ry: 1, tl: 1, pipeline: false,
      atoms: [[801, 5, 5, 1, 'item1', { i: path, m: 2 }]], screen: [],
    });
    for (let k = 2; k <= 6; k++) {
      ws.receive({
        t: 'view_delta', cx: 5, cy: 5, rx: 1, ry: 1, tl: 1, pipeline: false,
        atoms: [[800 + k, 5, 5, 1, `item${k}`, { i: path, m: 2 }]],
        atom_order: [800 + k], screen: [], screen_order: [],
      });
    }
    assert.equal(layoutSpy.mock.callCount(), 0, 'burst view/view_delta must defer layout until draw or demand');
    assert.equal(game.view.atoms[0][0], 806, 'view state stays synchronized with latest delta');

    // draw() runs layout exactly ONCE for the entire 6-message burst.
    now += 16;
    game.draw(now);
    assert.equal(layoutSpy.mock.callCount(), 1, 'draw() runs coalesced layout once');
    assert.equal(game.hit({ clientX: 48, clientY: 48 })?.id, 806);

    // A second burst followed by direct hit() with no priorPick flushes on demand once, and draw() does not duplicate.
    game.painted = false;
    game.priorPick = undefined;
    for (let k = 7; k <= 10; k++) {
      ws.receive({
        t: 'view_delta', cx: 5, cy: 5, rx: 1, ry: 1, tl: 1, pipeline: false,
        atoms: [[800 + k, 5, 5, 1, `item${k}`, { i: path, m: 2 }]],
        atom_order: [800 + k], screen: [], screen_order: [],
      });
    }
    assert.equal(layoutSpy.mock.callCount(), 1);
    assert.equal(game.hit({ clientX: 48, clientY: 48 })?.id, 810, 'hit() triggers ensureLayout() when layoutDirty');
    assert.equal(layoutSpy.mock.callCount(), 2);
    now += 16;
    game.draw(now);
    assert.equal(layoutSpy.mock.callCount(), 2, 'draw() must not re-run layout after ensureLayout()');
  });

  await t.test('gpuAdaptiveFast covers WebGPU slow frames and software Canvas fallback shows one-time dismissible toast (#247)', st => {
    let now = 10000;
    st.mock.method(performance, 'now', () => now);
    const path = 'wgpu-adaptive-247.dmi';
    icons.set(path, { img: {}, meta: { w: 32, h: 32, cols: 1, states: { '': { o: 0, f: 1, d: 1 } } } });
    const prevToast = document.body.querySelector('#gpu-fallback-toast');
    if (prevToast) prevToast.remove();
    st.after(() => {
      icons.delete(path);
      game.disposeGpu();
      game.view = null;
      game.setFallback();
      game.softwareFallbackNotified = false;
      setLocale('zh-Hans');
    });

    // 1) WebGPU slow-frame streak triggers gpuAdaptiveFast, disabling 2x physical raster and enabling graph adaptiveFast.
    st.mock.property(game, 'gpuMode', 'webgpu');
    st.mock.property(game, 'webgpuStartup', undefined);
    st.mock.property(game, 'webgpuGrace', undefined);
    st.mock.property(game, 'gpuDisabled', false);
    st.mock.property(game, 'view', null);
    st.mock.property(game, 'presentationSize', { width: 192, height: 192 });
    const gpu = {
      kind: 'webgpu',
      hardware: true,
      lastGpuMs: 42,
      gpuInfo: { backend: 'webgpu', renderer: 'Mock Discrete', tier: 'discrete' },
      canvas: new Element(document, 'canvas'),
      create: (width, height) => ({ width, height }),
      dispose() {}, destroy() {}, sprites() {}, clear() {}, unpremultiply() {}, blend() {}, color() {}, present() {},
    };
    game.attachGpu(gpu);
    st.mock.method(game.gpuTextures, 'frame', () => ({ image: { width: 32, height: 32 }, uv: [0, 0, 1, 1] }));
    ws.receive({
      t: 'view', cx: 1, cy: 1, rx: 1, ry: 1, tl: 1, eyeId: 1, mobId: 1, pipeline: true,
      atoms: [[1, 1, 1, 2, 'player', { i: path, p: 0 }]],
      screen: [[90, '1,1', 'master', { p: 0, f: 128 }]],
    });
    now += 40;
    game.draw(now);
    const adaptiveCalls = [];
    const origSetAdaptive = game.gpuGraph.setAdaptiveFast.bind(game.gpuGraph);
    st.mock.method(game.gpuGraph, 'setAdaptiveFast', enabled => {
      adaptiveCalls.push(enabled);
      return origSetAdaptive(enabled);
    });
    for (let i = 0; i < 10; i++) {
      now += 40;
      game.lastPipelineOps = null;
      game.draw(now);
    }
    assert.equal(game.gpuAdaptiveFast, true, 'WebGPU slow frames must engage gpuAdaptiveFast');
    assert.deepEqual(game.rasterScale, [1, 1], 'gpuAdaptiveFast must drop 2x supersampling on WebGPU');
    assert.equal(adaptiveCalls.at(-1), true, 'gpuGraph.setAdaptiveFast(true) must activate for WebGPU');

    // 2) Software Canvas 2D fallback displays a one-time localized dismissible toast inside #stage.
    game.softwareFallbackNotified = false;
    game.setFallback();
    setLocale('zh-Hans');
    game.setFallback('software_webgl');
    const toastHost = document.getElementById('stage') ?? document.body;
    const toast = toastHost.children.find(n => n.id === 'gpu-fallback-toast');
    assert.ok(toast, 'software_webgl fallback must render #gpu-fallback-toast');
    assert.equal(toast.children[0].textContent, text('softwareCanvasWarning'));
    setLocale('en');
    assert.match(toast.children[0].textContent, /CPU Canvas 2D/);
    assert.match(toast.children[0].textContent, /Desktop Client/);
    // Clicking dismiss removes the toast and prevents re-showing on subsequent fallback transitions.
    toast.children[1].dispatchEvent(new Event('click'));
    assert.equal(toast.isConnected, false, 'dismiss button must remove fallback toast');
    game.setFallback('gpu_unavailable');
    assert.equal(toastHost.children.some(n => n.id === 'gpu-fallback-toast'), false, 'toast must only display once');
  });

  await t.test('dynamic winset titlebar=true adds a closeable framed titlebar to a frameless TGUI window (BSOD recovery)', () => {
    game.browse('window=tgui-window-bsod;file=tgui-window-bsod.html;titlebar=0', '<html><body><div id="FatalError"></div></body></html>');
    game.winset('tgui-window-bsod', { 'is-visible': 'true', 'on-close': 'uiclose tgui-window-bsod', title: 'IDC-27' });
    const w = game.findWindow('tgui-window-bsod');
    assert.ok(w);
    assert.equal(w.box.classList.contains('framed'), false);
    assert.equal(w.box.querySelector('.win-bar'), null);

    // TGUI FatalError BSOD dynamically requests titlebar=true so the user can close it.
    game.winset('tgui-window-bsod', { titlebar: 'true', size: '600x600' });
    assert.equal(w.box.classList.contains('framed'), true);
    assert.ok(w.box.querySelector('.win-bar'));
    assert.ok(w.closeButton);
    assert.equal(w.closeButton.hidden, false);

    // Restoring titlebar=false cleanly returns the TGUI window to frameless mode.
    game.winset('tgui-window-bsod', { titlebar: 'false' });
    assert.equal(w.box.classList.contains('framed'), false);
    assert.equal(w.box.querySelector('.win-bar'), null);

    // Re-enabling via clientWinset (exact Byond.winset path) and clicking close destroys the window and notifies uiclose.
    game.clientWinset('tgui-window-bsod.titlebar=true');
    assert.equal(w.box.classList.contains('framed'), true);
    const beforeSent = ws.sent.length;
    w.closeButton.onclick();
    assert.equal(!!game.findWindow('tgui-window-bsod'), false);
    assert.ok(ws.sent.slice(beforeSent).some(m => m.t === 'command' && m.text === 'uiclose tgui-window-bsod'));
  });

  await t.test('synthetic sprite target relay on overscanned world plane keeps world position, ignores 0-alpha decoy clobber, and skips outline size 0', st => {
    const bigPath = 'bubblegum-96.dmi';
    const tilePath = 'bubblegum-floor.dmi';
    icons.set(bigPath, { img: {}, meta: { w: 96, h: 96, cols: 1, states: { '': { o: 0, f: 1, d: 1 } } } });
    icons.set(tilePath, { img: {}, meta: { w: 32, h: 32, cols: 1, states: { '': { o: 0, f: 1, d: 1 } } } });
    st.after(() => { icons.delete(bigPath); icons.delete(tilePath); game.disposeGpu(); game.view = null; });
    st.mock.property(game, 'gpuMode', 'webgl');
    st.mock.property(game, 'webgpuStartup', undefined);
    st.mock.property(game.settings.display, 'cameraSmoothing', true);
    st.mock.property(game, 'view', null);
    st.mock.property(game, 'camera', new CameraFollow());
    st.mock.property(game, 'glides', new Map());
    st.mock.property(game, 'departingAtoms', []);
    st.mock.property(game, 'cameraOffset', [13, -8]);
    st.mock.property(game, 'cameraPhase', [0, 0]);
    const gpu = { kind: 'webgl', canvas: new Element(document, 'canvas'),
      create: (width, height) => ({ width, height }), dispose() {}, destroy() {},
      sprites() {}, clear() {}, unpremultiply() {}, blend() {}, color() {}, present() {} };
    game.attachGpu(gpu);
    st.mock.method(game.gpuTextures, 'frame', () => ({ image: { width: 96, height: 96 }, uv: [0, 0, 1, 1] }));
    const gameTitle = '*Game rendering plate #0: AUTOGENERATED RENDER TGT #0';
    const nonGameTitle = gameTitle.replace('*Game ', '*Non-Game ');
    // Bubblegum at (7, 6) on overscanned plane -4 with KEEP_TOGETHER (f=32) and rt='*transparent_bigmob8',
    // rendered via vis_contents relay (rs='*transparent_bigmob8', KEEP_APART=64), plus a 0-alpha decoy
    // sharing the same rt (must not clobber the live mob), plus a blood pool with outline size=0.
    ws.receive({ t: 'view', cx: 5, cy: 5, rx: 3, ry: 3, tl: .5, eyeId: 2, mobId: 2, pipeline: true,
      atoms: [
        [1, 5, 5, 0, 'floor', { i: tilePath, p: -4, l: 2 }],
        [2, 5, 5, 2, 'viewer', { i: tilePath, p: -4, l: 4 }],
        [3, 7, 6, 2, 'bubblegum', {
          i: bigPath, p: -4, l: 4, f: 32, x: -32, rt: '*transparent_bigmob8',
          o: [
            { i: bigPath, s: '', p: -4, l: 4.01 },
            { vi: 4, p: -4, l: 4.02, f: 64, rs: '*transparent_bigmob8' },
          ],
        }],
        [5, 7, 6, 1, 'fading decoy', { i: bigPath, p: -4, l: 4.1, a: 0, rt: '*transparent_bigmob8' }],
        [6, 6, 5, 1, 'blood', { i: tilePath, p: -4, l: 2.05, filters: [{ type: 'outline', size: 0, color: '#000000' }] }],
      ],
      screen: [
        [90, '1,1', 'game_plane', { p: -4, f: 128, rt: '*game' }],
        [91, '1,1', 'game_plate', { p: -2, f: 128, rt: gameTitle }],
        [92, '1,1', 'non_game_plate', { p: 19, f: 128, rt: nonGameTitle }],
        [93, '1,1', 'display', { p: 100, f: 128 }],
        [94, '1,1', 'r_game', { p: -2, rs: '*game' }],
        [95, '1,1', 'r_disp', { p: 100, rs: gameTitle }],
        [96, '1,1', 'r_nongame', { p: 100, rs: nonGameTitle }],
      ] });
    assert.equal(game.drawGPUPipeline(100), true);
    let capturedPlanes;
    const origTryRender = game.gpuGraph.tryRender.bind(game.gpuGraph);
    st.mock.method(game.gpuGraph, 'tryRender', (planes, ...rest) => {
      capturedPlanes = new Map(planes.map(p => [p.id, p]));
      return origTryRender(planes, ...rest);
    });
    game.cameraOffset = [14, -9];
    assert.equal(game.drawGPUPipeline(101), true);
    const w = 7 * 32;
    const gamePlane = capturedPlanes.get(-4);
    assert.ok(gamePlane && gamePlane.width === w + 128, 'game plane -4 is overscanned');
    const relayOp = gamePlane.operations.find(op => op.type === 'relay');
    assert.ok(relayOp, 'synthetic sprite target emits a relay op on overscanned plane -4');
    // Bubblegum is at tile (7, 6) with cx=5, cy=5, rx=3, ry=3 => world tile (5, 4) = (160, 128),
    // pixel_x = -32 on Bubblegum => (128, 128), plus OVERSCAN = 64 => (192, 192), independent of camera pan.
    assert.equal(relayOp.x, (7 - 5 + 3) * 32 - 32 + 64);
    assert.equal(relayOp.y, (6 - 5 + 3) * 32 + 64);
    assert.equal(relayOp.width, 96);
    assert.equal(relayOp.height, 96);
    // Blood pool outline(size=0) must be skipped instead of creating a filtered group op.
    assert.equal(gamePlane.operations.some(op => op.type === 'group' && op.filters?.some(f => f.type === 'outline')), false);
    // Analytic polar FoW guards exact-integer eye seams inside buildFogPolarMap and evaluates
    // the 4096-bin polar shadow map in both WebGL2 and WebGPU shaders.
    const glSrc = readFileSync(new URL('../src/gl-compositor.ts', import.meta.url), 'utf8');
    const wgSrc = readFileSync(new URL('../src/wgpu-shaders.ts', import.meta.url), 'utf8');
    const ssSrc = readFileSync(new URL('../src/sight-shade.ts', import.meta.url), 'utf8');
    assert.match(ssSrc, /if \(fracX < 1e-4\) ex = eyeCellX \+ 1e-4;/);
    assert.match(ssSrc, /if \(fracY < 1e-4\) ey = eyeCellY \+ 1e-4;/);
    assert.match(glSrc, /float evalPolarVis\(vec2 eyeCenter, vec2 pt, int movMode\)/);
    assert.match(wgSrc, /fn eval_polar_vis\(eyeCenter: vec2<f32>, pt: vec2<f32>, movMode: i32\) -> f32/);
  });

  await t.test('multi-Z Floor 1 gates gameColor/world/enhance/walls to active Game #1 and handles missing plane-master render_source on GPU (#298)', async st => {
    const { qualityPreset } = await import('../dist/graphics-quality.js');
    const tilePath = 'catwalk-floor-298.dmi';
    icons.set(tilePath, { img: {}, meta: { w: 32, h: 32, cols: 1, states: { '': { o: 0, f: 1, d: 1 } } } });
    const prevQuality = game.settings.quality;
    st.after(() => {
      icons.delete(tilePath);
      game.settings.quality = prevQuality;
      game.disposeGpu();
      game.masters.clear();
      game.view = null;
    });
    st.mock.property(game, 'gpuMode', 'webgl');
    st.mock.property(game, 'webgpuStartup', undefined);
    st.mock.property(game.settings.display, 'cameraSmoothing', true);
    st.mock.property(game, 'view', null);
    st.mock.property(game, 'camera', new CameraFollow());
    st.mock.property(game, 'glides', new Map());
    st.mock.property(game, 'departingAtoms', []);
    st.mock.property(game, 'cameraOffset', [0, 0]);
    st.mock.property(game, 'cameraPhase', [0, 0]);
    game.settings.quality = qualityPreset('ultra');
    const gpu = {
      kind: 'webgl', canvas: new Element(document, 'canvas'),
      create: (width, height) => ({ width, height }), dispose() {}, destroy() {},
      sprites() {}, clear() {}, unpremultiply() {}, premultiply() {}, blend() {}, blendOpaque() {},
      color() {}, mask() {}, post() {}, displace() {}, present() {},
    };
    game.attachGpu(gpu);
    st.mock.method(game.gpuTextures, 'frame', () => ({ image: { width: 32, height: 32 }, uv: [0, 0, 1, 1] }));

    const g0 = '*Game rendering plate #0: AUTOGENERATED RENDER TGT #0';
    const ng0 = '*Non-Game rendering plate #0: AUTOGENERATED RENDER TGT #0';
    const g1 = '*Game rendering plate #1: AUTOGENERATED RENDER TGT #1';
    const ng1 = '*Non-Game rendering plate #1: AUTOGENERATED RENDER TGT #1';
    const em0 = '*RENDER_PLANE_EMISSIVE #0';
    const em1 = '*RENDER_PLANE_EMISSIVE #1';
    const lt0 = '*Lighting rendering plate #0';
    const lt1 = '*Lighting rendering plate #1';
    const specMask0 = '*RENDER_PLANE_SPECULAR_MASK #0';
    const spec0 = '*Specular plate #0';
    const turf0 = '*Turf #0';
    const turf1 = '*Turf #1';

    // CatwalkStation Floor 1 (offset = 1): Master #1 (-50) is active; upper floor #0 has dead/alpha=0 planes.
    ws.receive({
      t: 'view', cx: 5, cy: 5, rx: 2, ry: 2, tl: 0.5, eyeId: 2, mobId: 2, cz: 1, pipeline: true,
      sightSolidOpaque: '0'.repeat(25),
      atoms: [
        [1, 5, 5, 0, 'floor1', { i: tilePath, p: -111, l: 2 }],
        [2, 5, 5, 2, 'player', { i: tilePath, p: -111, l: 4 }],
        [3, 5, 5, 1, 'lamp1', { i: tilePath, p: -97, l: 2 }],
        [4, 5, 5, 1, 'emissive1', { i: tilePath, p: -93, l: 2 }],
      ],
      screen: [
        // Active Floor 1 (#1)
        [10, '1,1', 'pm_master1', { p: -50, f: 128 }],
        [11, '1,1', 'pm_game1', { p: -57, f: 128, rt: g1 }],
        [12, '1,1', 'pm_ng1', { p: -52, f: 128, rt: ng1 }],
        [13, '1,1', 'pm_turf1', { p: -111, f: 128, rt: turf1 }],
        [14, '1,1', 'pm_lt1', { p: -97, f: 128, rt: lt1, filters: [{ type: 'alpha', render_source: em1, flags: 1 }] }],
        [15, '1,1', 'pm_em1', { p: -93, f: 128, rt: em1 }],
        [16, '1,1', 'r_g1_t1', { p: -57, rs: turf1 }],
        [17, '1,1', 'r_g1_lt1', { p: -57, rs: lt1, b: 4 }],
        [18, '1,1', 'r_m1_g1', { p: -50, rs: g1 }],
        [19, '1,1', 'r_m1_ng1', { p: -50, rs: ng1 }],
        [20, '1,1', 'hud1', { p: -52, i: tilePath }],
        // Inactive Upper Floor 0 (#0)
        [30, '1,1', 'pm_master0', { p: 57, f: 128 }],
        [31, '1,1', 'pm_game0', { p: 50, f: 128, rt: g0 }],
        [32, '1,1', 'pm_ng0', { p: 55, f: 128, rt: ng0 }],
        [33, '1,1', 'pm_turf0', { p: -4, f: 128, rt: turf0 }],
        [34, '1,1', 'pm_lt0', { p: 10, f: 128, a: 0, rt: lt0, filters: [{ type: 'alpha', render_source: em0, flags: 1 }] }],
        [35, '1,1', 'pm_em0', { p: 14, f: 128, rt: em0 }],
        [36, '1,1', 'pm_spec0', { p: 24, f: 128, rt: spec0, filters: [{ type: 'alpha', render_source: specMask0, flags: 0 }] }],
        [37, '1,1', 'pm_specm0', { p: 25, f: 128, rt: specMask0 }],
        [38, '1,1', 'r_g0_t0', { p: 50, rs: turf0 }],
        [39, '1,1', 'r_g0_lt0', { p: 50, rs: lt0, b: 4 }],
        [40, '1,1', 'r_g0_s0', { p: 50, rs: spec0 }],
        [41, '1,1', 'r_em0_em1', { p: 14, rs: em1 }],
        [42, '1,1', 'r_m0_g0', { p: 57, rs: g0 }],
        [43, '1,1', 'r_m0_ng0', { p: 57, rs: ng0 }],
      ],
    });
    assert.equal(game.drawGPUPipeline(200), true);
    const snapshots = [];
    const origTryRender = game.gpuGraph.tryRender.bind(game.gpuGraph);
    st.mock.method(game.gpuGraph, 'tryRender', (planes, ...rest) => {
      snapshots.push(new Map(planes.map(p => [p.id, { ...p, operations: p.operations.slice() }])));
      return origTryRender(planes, ...rest);
    });
    assert.equal(game.drawGPUPipeline(201), true);
    game.cameraOffset = [6, -4];
    assert.equal(game.drawGPUPipeline(202), true);

    const f1 = snapshots[0];
    const f2 = snapshots[1];
    assert.equal(f1.get(-57).world, true, 'active Game #1 (-57) must be classified as world');
    assert.equal(f1.get(-57).overlay, false);
    assert.equal(f1.get(-50).gameRelay, true, 'active Master #1 (-50) must be marked gameRelay');
    assert.equal(f1.get(-50).operations.find(op => op.type === 'relay' && op.source === -57)?.enhance, true,
      'active Master #1 relay of Game #1 must have enhance=true');

    assert.equal(f1.get(50).world, false, 'inactive Game #0 (50) must NOT be classified as world');
    assert.equal(f1.get(50).overlay, false, 'inactive Game #0 (50) must NOT be promoted to overlay/display backing');
    assert.equal(!!f1.get(57).gameRelay, false, 'inactive Master #0 (57) must NOT be marked gameRelay');
    assert.equal(!!f1.get(57).operations.find(op => op.type === 'relay' && op.source === 50)?.enhance, false,
      'inactive Master #0 relay of Game #0 must NOT have enhance=true');
    assert.equal(f1.get(10).revision, f2.get(10).revision, 'alpha=0 Lighting #0 must not churn revisions on camera pan');
    assert.equal(f1.get(24).revision, f2.get(24).revision, 'inactive Specular #0 must not get |walls= revision churn on pan');
    assert.equal(f1.get(57).revision, f2.get(57).revision, 'inactive Master #0 must not churn revisions on camera pan');

    // Bug 3: Hidden multi-Z plane-master render_source (`missing_resource`) must stay on GPU.
    // Non-inverse alpha with missing source masks the plane to empty; inverse alpha / displace / layer drop the missing filter.
    ws.receive({
      t: 'view', cx: 5, cy: 5, rx: 2, ry: 2, tl: 0.5, eyeId: 2, mobId: 2, cz: 1, pipeline: true,
      atoms: [
        [100, 5, 5, 1, 'masked_atom', { i: tilePath, p: 60, l: 3 }],
        [101, 5, 5, 1, 'inv_atom', { i: tilePath, p: 61, l: 3 }],
        [102, 5, 5, 1, 'disp_atom', { i: tilePath, p: 62, l: 3 }],
      ],
      screen: [
        [50, '1,1', 'pm_missing_mask', { p: 60, f: 128, filters: [{ type: 'alpha', render_source: '*HIDDEN_MASK #0', flags: 0 }] }],
        [51, '1,1', 'pm_missing_inv', { p: 61, f: 128, filters: [{ type: 'alpha', render_source: '*HIDDEN_EMISSIVE #0', flags: 1 }] }],
        [52, '1,1', 'pm_missing_disp', { p: 62, f: 128, filters: [{ type: 'displace', render_source: '*HIDDEN_WARP #0', size: 4 }, { type: 'layer', render_source: '*HIDDEN_LAYER #0' }] }],
      ],
    });
    snapshots.length = 0;
    assert.equal(game.drawGPUPipeline(203), true, 'missing plane-master render_source must stay on GPU without Canvas2D fallback');
    assert.equal(game.gpuFallback, undefined);
    const f3 = snapshots[0];
    assert.equal(f3.get(60).empty, true, 'non-inverse alpha mask with missing render_source must mark plane empty');
    assert.equal(f3.get(61).empty, false, 'inverse alpha mask with missing render_source must keep plane visible');
    assert.deepEqual(f3.get(61).filters, []);
    assert.equal(f3.get(62).empty, false, 'displace/layer with missing render_source must drop missing filters and stay on GPU');
    assert.deepEqual(f3.get(62).filters, []);

    // Genuine unsupported filter on a plane master still triggers unsupported_filter fallback.
    game.masters.set(63, { filters: [{ type: 'not_a_real_filter' }] });
    assert.equal(game.drawGPUPipeline(204), false);
    assert.equal(game.gpuFallback?.code, 'unsupported_filter');
  });

  await t.test('client.images without RESET_ALPHA inherits loc static and animated alpha in lockstep (FB-300)', st => {
    const prevView = game.view;
    const prevClock = game.clock;
    const prevNow = performance.now;
    let fakeNow = 1000;
    st.mock.method(performance, 'now', () => fakeNow);
    const floorPath = 'fb300-floor.dmi';
    const humanPath = 'fb300-human.dmi';
    const hudPath = 'fb300-hud.dmi';
    const cloakPath = 'fb300-cloak.dmi';
    for (const [p, states] of [
      [floorPath, { floor: { o: 0, f: 1, d: 1 } }],
      [humanPath, { human: { o: 0, f: 1, d: 1 } }],
      [hudPath, { hudsec: { o: 0, f: 1, d: 1 }, hudreset: { o: 0, f: 1, d: 1 } }],
      [cloakPath, { curse: { o: 0, f: 1, d: 1 } }],
    ]) {
      icons.set(p, { img: {}, meta: { w: 32, h: 32, cols: 1, states } });
    }
    st.mock.property(game, 'gpuMode', 'webgl');
    st.mock.property(game, 'webgpuStartup', undefined);
    st.mock.property(game, 'camera', new CameraFollow());
    st.mock.property(game, 'glides', new Map());
    st.mock.property(game, 'departingAtoms', []);
    const gpu = {
      kind: 'webgl', canvas: new Element(document, 'canvas'),
      create: (width, height) => ({ width, height }), dispose() {}, destroy() {},
      sprites() {}, clear() {}, unpremultiply() {}, blend() {}, color() {}, present() {},
    };
    game.attachGpu(gpu);
    st.mock.method(game.gpuTextures, 'frame', () => ({ image: { width: 32, height: 32 }, uv: [0, 0, 1, 1] }));
    st.after(() => {
      for (const p of [floorPath, humanPath, hudPath, cloakPath]) icons.delete(p);
      game.disposeGpu();
      game.view = prevView;
      game.clock = prevClock;
      performance.now = prevNow;
    });

    // 1. Direct flatten() check: inherits inheritedAlpha unless RESET_ALPHA (4) is set.
    {
      const opsInherit = [];
      flatten([900, 5, 5, 2, '', { i: hudPath, s: 'hudsec', f: 2 | 16 | 64, mt: 'SEC' }, 0, 100, 0, 0, 1],
        opsInherit, { n: 0 }, undefined, undefined, false, false, 0, 20 / 255);
      assert.equal(opsInherit.length, 1);
      assert.ok(Math.abs(opsInherit[0].alpha - 20 / 255) < 1e-6);

      const opsMul = [];
      flatten([901, 5, 5, 2, '', { i: hudPath, s: 'hudsec', a: 128, f: 2 | 16 | 64 }, 0, 100, 0, 0, 1],
        opsMul, { n: 0 }, undefined, undefined, false, false, 0, 50 / 255);
      assert.ok(Math.abs(opsMul[0].alpha - (50 / 255) * (128 / 255)) < 1e-6);

      const opsReset = [];
      flatten([902, 5, 5, 2, '', { i: hudPath, s: 'hudsec', f: 2 | 4 | 16 | 64 }, 0, 100, 0, 0, 1],
        opsReset, { n: 0 }, undefined, undefined, false, false, 0, 20 / 255);
      assert.equal(opsReset[0].alpha, 1);
    }

    // 2. Live MODsuit stealth fade: animate(mob, alpha = 20, time = 15) fades SecHUD (no RESET_ALPHA)
    //    in sync during the 1.5s animation, holds 20/255 after finishing & after static view reuse,
    //    goes to 0 on alpha=0, and restores to 1 on unstealth; RESET_ALPHA & override stay opaque.
    const floor = [1, 5, 5, 0, 'floor', { i: floorPath, s: 'floor' }];
    const mobAnim = [100, 5, 5, 2, 'Agent', {
      i: humanPath,
      s: 'human',
      a: 20,
      an: [{ s: 100, l: 1, st: [{ t: 15, e: 0, v: [['a', 255, 20]] }] }],
    }];
    const secHud = [201, 5, 5, 2, '', { i: hudPath, s: 'hudsec', f: 2 | 16 | 64 }, 0, 100, 0, 0, 1];
    const resetHud = [202, 5, 5, 2, '', { i: hudPath, s: 'hudreset', f: 2 | 4 | 16 | 64 }, 0, 100, 0, 0, 1];
    // Override image on hidden mob 300 (mob 300 absent from atoms) must stay opaque.
    const overrideImg = [203, 5, 5, 2, '', { i: cloakPath, s: 'curse' }, 0, 300, 0, 0, 1];

    ws.receive({ t: 'clock', wt: 100, tl: 0.5 });
    const baseView = { t: 'view', cx: 5, cy: 5, rx: 2, ry: 2, wt: 100, tl: 0.5, pipeline: true, atoms: [floor, mobAnim, secHud, resetHud, overrideImg], screen: [] };
    ws.receive(baseView);
    game.layout(game.view, fakeNow);

    const findState = s => game.ops.find(op => op.state === s);
    // t = 100 (start of fade): both mob and SecHUD start at alpha = 1.0.
    assert.ok(Math.abs(findState('human').alpha - 1) < 1e-6);
    assert.ok(Math.abs(findState('hudsec').alpha - 1) < 1e-6);
    assert.equal(findState('hudreset').alpha, 1);
    assert.equal(findState('curse').alpha, 1);

    // t = 107.5 (+750ms, halfway through 15ds fade): SecHUD tracks mob alpha (~137.5/255).
    fakeNow = 1750;
    game.draw(fakeNow);
    const midExpected = (255 + 20) / 2 / 255;
    assert.ok(Math.abs(findState('human').alpha - midExpected) < 0.01);
    assert.ok(Math.abs(findState('hudsec').alpha - midExpected) < 0.01);
    assert.equal(findState('hudreset').alpha, 1);
    assert.equal(findState('curse').alpha, 1);

    // t = 116 (+1600ms, just after animation ends, BEFORE any new view packet): settles at 20/255.
    fakeNow = 2600;
    game.draw(fakeNow);
    assert.ok(Math.abs(findState('human').alpha - 20 / 255) < 1e-6);
    assert.ok(Math.abs(findState('hudsec').alpha - 20 / 255) < 1e-6);
    assert.equal(findState('hudreset').alpha, 1);

    // Static follow-up view where server prunes mob.an and reuses the EXACT same secHud row reference!
    const mobSettled = [100, 5, 5, 2, 'Agent', { i: humanPath, s: 'human', a: 20 }];
    game.layout({ ...baseView, wt: 120, atoms: [floor, mobSettled, secHud, resetHud, overrideImg] }, fakeNow);
    assert.ok(Math.abs(findState('hudsec').alpha - 20 / 255) < 1e-6);
    assert.equal(findState('hudreset').alpha, 1);

    // Static alpha = 0 (complete invisibility): SecHUD drops to 0 even with same secHud row object!
    const mobZero = [100, 5, 5, 2, 'Agent', { i: humanPath, s: 'human', a: 0 }];
    game.layout({ ...baseView, wt: 125, atoms: [floor, mobZero, secHud, resetHud, overrideImg] }, fakeNow);
    assert.equal(findState('hudsec').alpha, 0);
    assert.equal(findState('hudreset').alpha, 1);

    // Unstealth back to opaque (a omitted = 255): staticRows cache invalidates and restores alpha = 1!
    const mobVisible = [100, 5, 5, 2, 'Agent', { i: humanPath, s: 'human' }];
    game.layout({ ...baseView, wt: 130, atoms: [floor, mobVisible, secHud, resetHud, overrideImg] }, fakeNow);
    assert.equal(findState('hudsec').alpha, 1);
    assert.equal(findState('hudreset').alpha, 1);
  });

  await t.test('RTT uses the matching echo and disconnect releases input and cursor', st => {
    const rtt = st.mock.method(game.devtools, 'setNetworkRtt');
    const cursor = st.mock.method(game.mapCursor, 'set');
    const input = st.mock.method(game.input, 'dispose');
    assert.equal(game.skinWinget('', 'dpi'), '1');
    assert.equal(game.winget('', ['dpi']).dpi, 1);
    assert.match(readFileSync(new URL('../index.html', import.meta.url), 'utf8'), /\.win iframe\s*\{[^}]*color-scheme:\s*light/);
    {
      const ops = [];
      // client.images entry with plane = FLOAT_PLANE inherits locPlane from atom[11].
      flatten([90, 5, 5, 2, '', { i: 'plant.dmi', s: 'potted', p: -32767 }, 0, 42, 0, 0, 1, -4], ops, { n: 0 });
      assert.equal(ops.length, 1);
      assert.equal(ops[0].plane, -4);
      // An image with explicit plane 0 stays on plane 0 even when locPlane is non-zero.
      const ops0 = [];
      flatten([91, 5, 5, 2, '', { i: 'plant.dmi', s: 'potted', p: 0 }, 0, 42, 0, 0, 1, -4], ops0, { n: 0 });
      assert.equal(ops0[0].plane, 0);
    }
    const [id, timer] = [...intervals].find(([, v]) => v.ms === 3000);
    timer.fn();
    const ping = ws.sent.at(-1);
    assert.equal(ping.t, 'ping');
    ws.receive({ ...ping, t: 'pong', id: ping.id + 1 });
    assert.equal(rtt.mock.callCount(), 0);
    timer.fn(); // A slow echo can arrive after the next ping has already left.
    ws.receive({ ...ping, t: 'pong' });
    assert.ok(rtt.mock.calls[0].arguments[0] >= 0);
    ws.receive({ t: 'skin', skin: { windows: { mapwindow: { elems: [
      { id: 'mapwindow', type: 'MAIN', size: '640x480' },
      { id: 'map', type: 'MAP' },
      { id: 'menu', type: 'BROWSER', size: '640x480', anchor1: '0,0', anchor2: '100,100',
        'inner-background-color': 'transparent' },
    ] } } } });
    game.browse('window=mapwindow.menu', '<main>Menu</main>');
    const overlay = game.findWindow('mapwindow.menu');
    assert.equal(overlay.box.classList.contains('overlay-blur'), true);
    ws.receive({ t: 'replaced' });
    ws.onclose();
    assert.equal(overlay.box.classList.contains('overlay-blur'), false);
    assert.equal(rtt.mock.calls.at(-1).arguments[0], null);
    assert.ok(!intervals.has(id));
    assert.deepEqual(cursor.mock.calls.at(-1).arguments, [null]);
    assert.equal(input.mock.callCount(), 1);
    assert.equal(get('view').style.cursor, 'auto');
  });

  await t.test('FB #314: multi-Z AI (!drawsEye) master transform animation settles and backing toggles never cache blank FBO', async st => {
    const { qualityPreset } = await import('../dist/graphics-quality.js');
    const tilePath = 'moon-station-314.dmi';
    icons.set(tilePath, { img: {}, meta: { w: 32, h: 32, cols: 1, states: { '': { o: 0, f: 1, d: 1 } } } });
    const prevQuality = game.settings.quality;
    const prevPres = { ...game.presentationSize };
    const prevRaster = [...game.rasterScale];
    st.after(() => {
      icons.delete(tilePath);
      game.settings.quality = prevQuality;
      game.presentationSize = prevPres;
      game.rasterScale = prevRaster;
      game.gpuAdaptiveFast = false;
      game.disposeGpu();
      game.masters.clear();
      game.view = null;
    });
    st.mock.property(game, 'gpuMode', 'webgl');
    st.mock.property(game, 'webgpuStartup', undefined);
    st.mock.property(game.settings.display, 'cameraSmoothing', true);
    st.mock.property(game, 'view', null);
    st.mock.property(game, 'camera', new CameraFollow());
    st.mock.property(game, 'glides', new Map());
    st.mock.property(game, 'departingAtoms', []);
    st.mock.property(game, 'cameraOffset', [0, 0]);
    st.mock.property(game, 'cameraPhase', [0, 0]);
    game.settings.quality = qualityPreset('original');
    game.presentationSize = { width: 320, height: 320 };
    game.rasterScale = [1, 1];
    game.gpuAdaptiveFast = false;

    const renderedPlanes = [];
    const gpu = {
      kind: 'webgl', canvas: new Element(document, 'canvas'),
      create: (width, height) => ({ width, height, drawnSprites: 0 }),
      dispose() {}, destroy() {},
      sprites(target, list) { target.drawnSprites = (target.drawnSprites ?? 0) + list.length; },
      clear() {}, unpremultiply() {}, premultiply() {},
      blend(target) { target.drawnSprites = (target.drawnSprites ?? 0) + 1; },
      blendOpaque(target) { target.drawnSprites = (target.drawnSprites ?? 0) + 1; },
      color(target) { target.drawnSprites = (target.drawnSprites ?? 0) + 1; },
      mask() {}, post() {}, displace() {}, present() {},
    };
    game.attachGpu(gpu);
    st.mock.method(game.gpuTextures, 'frame', () => ({ image: { width: 32, height: 32 }, uv: [0, 0, 1, 1] }));

    const g0 = '*Game rendering plate #0: AUTOGENERATED RENDER TGT #0';
    const ng0 = '*Non-Game rendering plate #0: AUTOGENERATED RENDER TGT #0';
    // AI view (`eyeId: 999` not present in atoms -> !drawsEye) with Moon Station Z-switch transform animation on plane master 0.
    ws.receive({
      t: 'view', cx: 5, cy: 5, rx: 2, ry: 2, tl: 0.5, wt: 100, eyeId: 999, mobId: 2, cz: 2, pipeline: true,
      atoms: [
        [1, 5, 5, 0, 'floor', { i: tilePath, p: -4, l: 2 }],
      ],
      screen: [
        [10, '1,1', 'pm_master0', {
          p: 0, f: 128,
          an: [{ s: 100, l: 1, st: [{ t: 0.5, e: 0, v: [['tr', [1.05, 0, 0, 0, 1.05, 0], null]] }] }],
        }],
        [11, '1,1', 'pm_game0', { p: -4, f: 128, rt: g0 }],
        [12, '1,1', 'pm_ng0', { p: 1, f: 128, rt: ng0 }],
        [13, '1,1', 'r_m0_g0', { p: 0, rs: g0 }],
        [14, '1,1', 'r_m0_ng0', { p: 0, rs: ng0 }],
        [15, '1,1', 'hud0', { p: 1, i: tilePath }],
      ],
    });

    // Frame 1 at wt=100 (mid-animation, master.tr is non-null -> physicalCameraRelay() returns undefined).
    game.ensureLayout(1000);
    game.updateAnimations(100);
    assert.equal(game.physicalCameraRelay(), undefined, 'animated transform disables physicalCameraRelay while active');
    game.phaseRelay = game.physicalCameraRelay();
    assert.equal(game.drawGPUPipeline(1000), true);
    const revBeforeSettle = game.masterAnimVersion;
    const overscanKeyBefore = game.gpuPlan?.overscan?.key;

    // Frame 2 at wt=101 (after 0.5 ds animation settles -> master.tr becomes undefined/null).
    game.updateAnimations(101);
    assert.ok(game.masterAnimVersion > revBeforeSettle, 'settling plane master transform animation must bump masterAnimVersion');
    const settledRelay = game.physicalCameraRelay();
    assert.ok(settledRelay, 'cachedPhysicalRelay must invalidate once master transform animation settles');
    assert.equal(settledRelay.plane, 0);
    game.phaseRelay = settledRelay;

    // Draw with displayBacking now active on plane 0 -> must render real sprites at 320x320 (NOT blank FBO!).
    assert.equal(game.drawGPUPipeline(1050), true);
    assert.notEqual(game.gpuPlan?.overscan?.key, overscanKeyBefore, 'plan.overscan key must include masterAnimVersion');
    const cached0 = game.gpuGraph.cache.get(0);
    if (cached0?.surface) {
      assert.deepEqual([cached0.surface.width, cached0.surface.height], [320, 320]);
      assert.ok(cached0.surface.drawnSprites > 0, 'displayBacking toggle must not cache a blank FBO');
    }

    // Toggle presentationSize, physicalMotion, and gpuAdaptiveFast across subsequent frames on the same view:
    // every cached plane must stay non-blank and match its expected backing dimensions.
    for (const [pres, raster, fast] of [
      [{ width: 480, height: 480 }, [1, 1], false],
      [{ width: 480, height: 480 }, [2, 2], false],
      [{ width: 480, height: 480 }, [2, 2], true],
      [{ width: 320, height: 320 }, [1, 1], false],
    ]) {
      game.presentationSize = pres;
      game.rasterScale = raster;
      game.gpuAdaptiveFast = fast;
      game.phaseRelay = game.physicalCameraRelay();
      assert.equal(game.drawGPUPipeline(1100), true);
      for (const [pid, entry] of game.gpuGraph.cache) {
        if (entry.surface) {
          assert.ok(entry.surface.drawnSprites > 0, `plane ${pid} must never be cached blank after backing toggle`);
        }
      }
      renderedPlanes.push(game.gpuGraph.cache.size);
    }
    assert.ok(renderedPlanes.length === 4);
  });

  await t.test('FB-390: planeInputs re-resolves render_source targets when multi-Z producer disappears and reappears without consumer layout changes', async st => {
    const { qualityPreset } = await import('../dist/graphics-quality.js');
    const tilePath = 'fb390-reappear.dmi';
    icons.set(tilePath, { img: {}, meta: { w: 32, h: 32, cols: 1, states: { '': { o: 0, f: 1, d: 1 } } } });
    const prevQuality = game.settings.quality;
    const prevPres = { ...game.presentationSize };
    const prevRaster = [...game.rasterScale];
    st.after(() => {
      icons.delete(tilePath);
      game.settings.quality = prevQuality;
      game.presentationSize = prevPres;
      game.rasterScale = prevRaster;
      game.disposeGpu();
      game.masters.clear();
      game.planeHitModes.clear();
      game.priorPick = undefined;
      game.layoutDirty = false;
      game.view = null;
    });
    st.mock.property(game, 'gpuMode', 'webgl');
    st.mock.property(game, 'webgpuStartup', undefined);
    st.mock.property(game.settings.display, 'cameraSmoothing', false);
    st.mock.property(game, 'view', null);
    st.mock.property(game, 'camera', new CameraFollow());
    st.mock.property(game, 'glides', new Map());
    st.mock.property(game, 'departingAtoms', []);
    st.mock.property(game, 'cameraOffset', [0, 0]);
    st.mock.property(game, 'cameraPhase', [0, 0]);
    game.settings.quality = qualityPreset('original');
    game.presentationSize = { width: 160, height: 160 };
    game.rasterScale = [1, 1];

    let presentedSurface = null;
    const spriteTex = { width: 32, height: 32, premultiplied: false, nonBlack: true };
    const gpu = {
      kind: 'webgl', canvas: new Element(document, 'canvas'),
      create: (width, height) => ({ width, height, premultiplied: false, nonBlack: false }),
      dispose() {}, destroy() {},
      clear(target) { target.premultiplied = false; target.nonBlack = false; },
      sprites(target, list, clear = true) {
        if (clear) target.nonBlack = false;
        target.premultiplied = true;
        if (list.some(s => s.image?.nonBlack)) target.nonBlack = true;
      },
      unpremultiply(target, source) { target.premultiplied = false; target.nonBlack = !!source?.nonBlack; },
      premultiply(target, source) { target.premultiplied = true; target.nonBlack = !!source?.nonBlack; },
      blend(target, source, dst) { target.premultiplied = false; target.nonBlack = !!(source?.nonBlack || dst?.nonBlack); },
      blendOpaque(target, source) { target.nonBlack = !!(target.nonBlack || source?.nonBlack); },
      blendOpaqueBatch(target, list) { if (list.some(s => s.image?.nonBlack)) target.nonBlack = true; },
      color(target, source) { target.premultiplied = false; target.nonBlack = !!source?.nonBlack; },
      mask(target, source, maskSurf) { target.premultiplied = false; target.nonBlack = !!(source?.nonBlack && maskSurf?.nonBlack); },
      post(target, source) { target.premultiplied = false; target.nonBlack = !!source?.nonBlack; },
      displace(target, source) { target.premultiplied = false; target.nonBlack = !!source?.nonBlack; },
      present(surface) { presentedSurface = surface; },
    };
    game.attachGpu(gpu);
    st.mock.method(game.gpuTextures, 'frame', () => ({ image: spriteTex, uv: [0, 0, 1, 1] }));

    const baseConsumerScreen = [
      // Consumer plane -10 relays *Multiz_Below_0; its master & ops remain IDENTICAL across all frames.
      [20, '1,1', 'pm_consumer', { p: -10, f: 128, rt: '*Multiz_Relay' }],
      [21, '1,1', 'r_below', { p: -10, rs: '*Multiz_Below_0' }],
      // Filter consumer plane -15 masks against *Multiz_Mask_0 via master.filters (also unchanged across frames).
      [22, '1,1', 'pm_filter_consumer', { p: -15, f: 128, rt: '*Multiz_Masked', filters: [{ type: 'alpha', render_source: '*Multiz_Mask_0' }] }],
      [23, '1,1', 'filter_fill', { p: -15, i: tilePath }],
      // Root visible display plane 0 relays *Multiz_Relay.
      [30, '1,1', 'pm_display', { p: 0, f: 128 }],
      [31, '1,1', 'r_display', { p: 0, rs: '*Multiz_Relay' }],
    ];

    // Frame 1: producer plane -20 (*Multiz_Below_0) and mask producer -25 (*Multiz_Mask_0) exist.
    ws.receive({
      t: 'view', cx: 5, cy: 5, rx: 2, ry: 2, tl: 0.5, wt: 10, eyeId: 999, mobId: 2, cz: 2, pipeline: true,
      atoms: [
        [1, 5, 5, 0, 'lower_floor', { i: tilePath, p: -20, l: 2 }],
        [2, 5, 5, 0, 'mask_tile', { i: tilePath, p: -25, l: 2 }],
      ],
      screen: [
        [10, '1,1', 'pm_prod', { p: -20, f: 128, rt: '*Multiz_Below_0' }],
        [11, '1,1', 'pm_mask_prod', { p: -25, f: 128, rt: '*Multiz_Mask_0' }],
        ...baseConsumerScreen,
      ],
    });
    assert.equal(game.drawGPUPipeline(100), true);
    assert.deepEqual(game.planeInputs.get(-10)?.resolvedSources, ['plane:-20']);
    assert.deepEqual(game.planeInputs.get(-15)?.resolvedSources, ['plane:-25']);
    assert.ok(game.gpuGraph.cache.get(-10)?.surface?.nonBlack, 'Frame 1: consumer plane -10 rendered non-black');
    assert.equal(presentedSurface?.nonBlack, true, 'Frame 1: presented output must be non-black');
    const consumerLayoutRev = game.planeInputs.get(-10).layoutRev;

    // Frame 2: producers removed (simulating outside_bounds() / hide_plane()) while consumer -10 & -15 stay unchanged.
    ws.receive({
      t: 'view', cx: 5, cy: 5, rx: 2, ry: 2, tl: 0.5, wt: 11, eyeId: 999, mobId: 2, cz: 1, pipeline: true,
      atoms: [],
      screen: [...baseConsumerScreen],
    });
    assert.equal(game.drawGPUPipeline(116), true);
    assert.equal(game.planeInputs.get(-10).layoutRev, consumerLayoutRev, 'consumer -10 layoutRev unchanged');
    assert.deepEqual(game.planeInputs.get(-10)?.resolvedSources, ['missing:*Multiz_Below_0']);
    assert.deepEqual(game.planeInputs.get(-15)?.resolvedSources, ['missing:*Multiz_Mask_0']);
    assert.ok(!game.gpuGraph.cache.get(-10)?.surface?.nonBlack, 'Frame 2: missing producer caches blank/null on consumer -10');
    assert.equal(presentedSurface?.nonBlack, false, 'Frame 2: output is black while producer is absent');

    // Frame 2b: verify operationsElided hits while producer remains absent.
    let capturedPlanes = new Map();
    const origTryRender = game.gpuGraph.tryRender.bind(game.gpuGraph);
    st.mock.method(game.gpuGraph, 'tryRender', (planes, ...rest) => {
      capturedPlanes = new Map(planes.map(p => [p.id, p]));
      return origTryRender(planes, ...rest);
    });
    assert.equal(game.drawGPUPipeline(132), true);
    assert.equal(capturedPlanes.get(-10)?.operationsElided, true, 'Frame 2b: cached null consumer is elided while still absent');

    // Frame 3: producers restored with new content while consumer -10 & -15 ops/master stay IDENTICAL!
    ws.receive({
      t: 'view', cx: 5, cy: 5, rx: 2, ry: 2, tl: 0.5, wt: 12, eyeId: 999, mobId: 2, cz: 2, pipeline: true,
      atoms: [
        [3, 4, 5, 0, 'restored_floor', { i: tilePath, p: -20, l: 2 }],
        [4, 4, 5, 0, 'restored_mask', { i: tilePath, p: -25, l: 2 }],
      ],
      screen: [
        [10, '1,1', 'pm_prod', { p: -20, f: 128, rt: '*Multiz_Below_0' }],
        [11, '1,1', 'pm_mask_prod', { p: -25, f: 128, rt: '*Multiz_Mask_0' }],
        ...baseConsumerScreen,
      ],
    });
    assert.equal(game.drawGPUPipeline(148), true);
    assert.equal(game.planeInputs.get(-10).layoutRev, consumerLayoutRev, 'consumer -10 layoutRev still unchanged on restore');
    assert.deepEqual(game.planeInputs.get(-10)?.resolvedSources, ['plane:-20'], 'consumer -10 must re-resolve back to plane:-20');
    assert.deepEqual(game.planeInputs.get(-15)?.resolvedSources, ['plane:-25'], 'filter consumer -15 must re-resolve back to plane:-25');
    assert.ok(!capturedPlanes.get(-10)?.operationsElided, 'restored producer must invalidate consumer revision so operationsElided is false');
    assert.ok(game.gpuGraph.cache.get(-10)?.surface?.nonBlack, 'Frame 3: consumer -10 must recover non-black surface');
    assert.equal(presentedSurface?.nonBlack, true, 'Frame 3: presented output must recover non-black immediately');

    // Frame 4: render_target dynamically moves to a different producer plane (-21) while consumer -10 stays unchanged.
    ws.receive({
      t: 'view', cx: 5, cy: 5, rx: 2, ry: 2, tl: 0.5, wt: 13, eyeId: 999, mobId: 2, cz: 3, pipeline: true,
      atoms: [
        [5, 5, 4, 0, 'relocated_floor', { i: tilePath, p: -21, l: 2 }],
      ],
      screen: [
        [12, '1,1', 'pm_prod_alt', { p: -21, f: 128, rt: '*Multiz_Below_0' }],
        ...baseConsumerScreen,
      ],
    });
    assert.equal(game.drawGPUPipeline(164), true);
    assert.deepEqual(game.planeInputs.get(-10)?.resolvedSources, ['plane:-21'], 'consumer -10 must track reassigned producer plane:-21');
    assert.ok(!capturedPlanes.get(-10)?.operationsElided, 'reassigned producer plane must clear operationsElided');
    assert.equal(presentedSurface?.nonBlack, true, 'Frame 4: presented output stays non-black after producer reassignment');
  });

  await t.test('FB-390: repeated 4-Z-level NorthStar AI Z-switching produces non-black frames and zero stale missing: edges', async st => {
    const { qualityPreset } = await import('../dist/graphics-quality.js');
    const tilePath = 'fb390-northstar-4z.dmi';
    icons.set(tilePath, { img: {}, meta: { w: 32, h: 32, cols: 1, states: { '': { o: 0, f: 1, d: 1 } } } });
    const prevQuality = game.settings.quality;
    const prevPres = { ...game.presentationSize };
    const prevRaster = [...game.rasterScale];
    st.after(() => {
      icons.delete(tilePath);
      game.settings.quality = prevQuality;
      game.presentationSize = prevPres;
      game.rasterScale = prevRaster;
      game.disposeGpu();
      game.masters.clear();
      game.planeHitModes.clear();
      game.priorPick = undefined;
      game.layoutDirty = false;
      game.view = null;
    });
    st.mock.property(game, 'gpuMode', 'webgl');
    st.mock.property(game, 'webgpuStartup', undefined);
    st.mock.property(game.settings.display, 'cameraSmoothing', true);
    st.mock.property(game, 'view', null);
    st.mock.property(game, 'camera', new CameraFollow());
    st.mock.property(game, 'glides', new Map());
    st.mock.property(game, 'departingAtoms', []);
    st.mock.property(game, 'cameraOffset', [0, 0]);
    st.mock.property(game, 'cameraPhase', [0, 0]);
    game.settings.quality = qualityPreset('original');
    game.presentationSize = { width: 160, height: 160 };
    game.rasterScale = [1, 1];

    let presentedSurface = null;
    const spriteTex = { width: 32, height: 32, premultiplied: false, nonBlack: true };
    const gpu = {
      kind: 'webgl', canvas: new Element(document, 'canvas'),
      focusedLighting: true,
      create: (width, height) => ({ width, height, premultiplied: false, nonBlack: false }),
      dispose() {}, destroy() {},
      clear(target) { target.premultiplied = false; target.nonBlack = false; },
      sprites(target, list, clear = true) {
        if (clear) target.nonBlack = false;
        target.premultiplied = true;
        if (list.some(s => s.image?.nonBlack)) target.nonBlack = true;
      },
      unpremultiply(target, source) { target.premultiplied = false; target.nonBlack = !!source?.nonBlack; },
      premultiply(target, source) { target.premultiplied = true; target.nonBlack = !!source?.nonBlack; },
      blend(target, source, dst) { target.premultiplied = false; target.nonBlack = !!(source?.nonBlack || dst?.nonBlack); },
      blendOpaque(target, source) { target.nonBlack = !!(target.nonBlack || source?.nonBlack); },
      blendOpaqueBatch(target, list) { if (list.some(s => s.image?.nonBlack)) target.nonBlack = true; },
      color(target, source) { target.premultiplied = false; target.nonBlack = !!source?.nonBlack; },
      mask(target, source, maskSurf) { target.premultiplied = false; target.nonBlack = !!(source?.nonBlack && maskSurf?.nonBlack); },
      post(target, source) { target.premultiplied = false; target.nonBlack = !!source?.nonBlack; },
      displace(target, source) { target.premultiplied = false; target.nonBlack = !!source?.nonBlack; },
      present(surface) { presentedSurface = surface; },
    };
    game.attachGpu(gpu);
    st.mock.method(game.gpuTextures, 'frame', () => ({ image: spriteTex, uv: [0, 0, 1, 1] }));

    // 4-Z NorthStar AI switching pattern: 0 -> 1 -> 2 -> 3 -> 2 -> 1 -> 0 repeated across 2 full cycles.
    // On each Z-level `z`, lower/adjacent planes dynamically appear/disappear (simulating outside_bounds/hide_plane)
    // and animate `multiz_scaled` transforms while upper/display consumer relays stay invariant in ops/master.
    const zCycle = [0, 1, 2, 3, 2, 1, 0, 1, 2, 3, 2, 1, 0];
    let wt = 200;
    let now = 2000;
    for (let step = 0; step < zCycle.length; step++) {
      const activeZ = zCycle[step];
      const cz = activeZ + 1;
      const atoms = [];
      const screen = [];
      let nextScreenId = 100;
      for (let z = 0; z < 4; z++) {
        const base = -z * 100;
        const worldPlane = base - 4;
        const gamePlane = base - 2;
        const ngPlane = base + 1;
        const gameRt = `*Game rendering plate #${z}: AUTOGENERATED RENDER TGT #${z}`;
        const ngRt = `*Non-Game rendering plate #${z}: AUTOGENERATED RENDER TGT #${z}`;
        const belowRt = `*Game rendering plate #${z - 1}: AUTOGENERATED RENDER TGT #${z - 1}`;
        const inBounds = z <= activeZ; // levels above activeZ are hidden / outside_bounds

        if (inBounds) {
          atoms.push([10 + z, 5, 5, 0, `deck_${z}_floor`, { i: tilePath, p: worldPlane, l: 2 }]);
          screen.push([nextScreenId++, '1,1', `pm_world_${z}`, { p: worldPlane, f: 128, rt: `*World_${z}` }]);
          const scale = z < activeZ ? 1 - (activeZ - z) * 0.04 : 1;
          screen.push([nextScreenId++, '1,1', `pm_game_${z}`, {
            p: gamePlane, f: 128, rt: gameRt,
            an: [{ s: wt, l: 1, st: [{ t: 0.4, e: 0, v: [['tr', [scale * 1.03, 0, 0, 0, scale * 1.03, 0], [scale, 0, 0, 0, scale, 0]]] }] }],
          }]);
          screen.push([nextScreenId++, '1,1', `r_world_${z}`, { p: gamePlane, rs: `*World_${z}` }]);
          if (z > 0) {
            screen.push([nextScreenId++, '1,1', `r_below_${z}`, { p: gamePlane, rs: belowRt }]);
          }
          if (z === activeZ) {
            screen.push([nextScreenId++, '1,1', `pm_ng_${z}`, { p: ngPlane, f: 128, rt: ngRt }]);
            screen.push([nextScreenId++, '1,1', `hud_${z}`, { p: ngPlane, i: tilePath }]);
          }
        } else {
          // Out-of-bounds consumer keeps its unchanged relay referencing belowRt while its producer is hidden/cut.
          screen.push([nextScreenId++, '1,1', `pm_hidden_consumer_${z}`, { p: gamePlane, f: 128, rt: `*Hidden_${z}` }]);
          screen.push([nextScreenId++, '1,1', `r_hidden_below_${z}`, { p: gamePlane, rs: belowRt }]);
        }
      }
      // Persistent root master 0 relays the active game target via a stable consumer relay target `*Active_NorthStar_Game`.
      const activeGameRt = `*Game rendering plate #${activeZ}: AUTOGENERATED RENDER TGT #${activeZ}`;
      const activeNgRt = `*Non-Game rendering plate #${activeZ}: AUTOGENERATED RENDER TGT #${activeZ}`;
      screen.push([nextScreenId++, '1,1', 'pm_bridge', { p: 50, f: 128, rt: '*Active_NorthStar_Game' }]);
      screen.push([nextScreenId++, '1,1', 'r_bridge_active', { p: 50, rs: activeGameRt }]);
      screen.push([nextScreenId++, '1,1', 'pm_root', { p: 0, f: 128 }]);
      screen.push([nextScreenId++, '1,1', 'r_root_game', { p: 0, rs: '*Active_NorthStar_Game' }]);
      screen.push([nextScreenId++, '1,1', 'r_root_ng', { p: 0, rs: activeNgRt }]);

      // AI eyeId=999 absent from atoms -> drawsEye = false; identical (cx, cy) across pure Z-switches!
      ws.receive({
        t: 'view', cx: 5, cy: 5, rx: 2, ry: 2, tl: 0.5, wt, eyeId: 999, mobId: 2, cz, pipeline: true,
        atoms, screen,
      });
      // Advance 2 frames per Z-switch (mid-animation and post-settle).
      for (let sub = 0; sub < 2; sub++) {
        game.ensureLayout(now);
        game.updateAnimations(wt + sub * 0.5);
        assert.equal(game.drawGPUPipeline(now), true, `step ${step} (Z=${activeZ}) sub ${sub}: GPU draw must succeed`);
        assert.equal(presentedSurface?.nonBlack, true, `step ${step} (Z=${activeZ}) sub ${sub}: presented frame must not be black`);
        assert.equal(game.gpuGraph.worldOrigin?.[2], cz, `step ${step} (Z=${activeZ}): worldOrigin[2] must track cz`);
        const scene = game.sceneIndex();
        for (const [pid, input] of game.planeInputs) {
          if (!scene.planeOps.has(pid)) continue;
          for (let i = 0; i < input.rawSources.length; i++) {
            const raw = input.rawSources[i];
            if (scene.targets.has(raw)) {
              assert.equal(
                input.resolvedSources[i],
                `plane:${scene.targets.get(raw)}`,
                `step ${step} (Z=${activeZ}): plane ${pid} must not retain stale missing: edge for live target ${raw}`,
              );
            }
          }
        }
        now += 50;
      }
      wt += 2;
    }
  });

  await t.test('FB #312: web drag parity — 0x0 rect guard, clamped sl, pointer capture, throttling, hover suppression, cancel drop', async st => {
    const view = get('view');
    const { width, height } = view;
    const oldView = game.view;
    const oldOps = game.mouseOps;
    const oldHover = game.hovered;
    let rect = { left: 0, top: 0, right: 192, bottom: 64, width: 192, height: 64 }; // 2x CSS scale over 96x32 logical
    st.mock.method(view, 'getBoundingClientRect', () => rect);
    Object.assign(view, { width: 96, height: 32 });
    game.canvasRect = null;
    const captured = [];
    const released = [];
    view.setPointerCapture = id => captured.push(id);
    view.releasePointerCapture = id => released.push(id);
    const sprite = 'drag-312.dmi';
    const img = { naturalWidth: 32, naturalHeight: 32 };
    st.after(() => {
      game.cancelMousePress();
      delete view.setPointerCapture;
      delete view.releasePointerCapture;
      icons.delete(sprite);
      rawPixels.delete(img);
      game.view = oldView;
      game.mouseOps = oldOps;
      game.hovered = oldHover;
      game.hoverPoint = undefined;
      game.canvasRect = null;
      Object.assign(view, { width, height });
    });
    const pixels = new Uint8Array(32 * 32 * 4).fill(255);
    rawPixels.set(img, { data: pixels, width: 32, height: 32 });
    icons.set(sprite, { img, meta: { w: 32, h: 32, cols: 1, states: { '': { o: 0, d: 1, f: 1 } } } });
    const btnA = [301, '1,1', 'Action A', { i: sprite, m: 2, dp: 1 }];
    const btnB = [302, '2,1', 'Action B', { i: sprite, m: 2, dp: 1 }];
    game.view = { t: 'view', mobId: 1, eyeId: 1, cx: 5, cy: 5, rx: 1, ry: 0, atoms: [], screen: [btnA, btnB] };
    const baseOp = { id: 301, icon: sprite, state: '', dir: 2, layer: 1, plane: 0, seq: 1, tx: 0, ty: 0, px: 0, py: 0,
      alpha: 1, blend: 0, colors: [], mo: 2, screen: true, abs: [0, 0] };
    game.mouseOps = game.orderOps([
      baseOp,
      { ...baseOp, id: 302, seq: 2, abs: [32, 0] },
    ]);

    // 1. 0x0 rect guard in canvasPoint prevents NaN coordinates.
    rect = { left: 0, top: 0, right: 0, bottom: 0, width: 0, height: 0 };
    game.canvasRect = null;
    assert.deepEqual(game.canvasPoint({ clientX: 50, clientY: 50 }), [0, 0]);
    rect = { left: 0, top: 0, right: 192, bottom: 64, width: 192, height: 64 };
    game.canvasRect = null;

    let now = Math.ceil(performance.now()) + 5000;
    st.mock.method(performance, 'now', () => now);
    const pEvent = (target, type, x, y = 32, pointerId = 7) =>
      event(target, type, { clientX: x, clientY: y, button: 0, pointerId });

    // 2. Pointer capture + dual drag threshold at 2x zoom: 8 CSS px (4 logical px <= 5) does NOT start drag.
    ws.sent.length = 0;
    pEvent(view, 'pointerdown', 20, 32, 7);
    assert.deepEqual(captured, [7], 'pointerdown must capture pointer on canvas');
    assert.equal(ws.sent.at(-1).t, 'mouse_down');
    pEvent(win, 'pointermove', 28, 32, 7); // 8 CSS px, 4 logical px
    assert.equal(game.mousePress.dragging, false, '4 logical px at 2x zoom must not start left drag');
    assert.equal(ws.sent.length, 1);

    // 3. Crossing >5 logical px (12 CSS px = 6 logical px) starts drag and sends first mouse_drag immediately.
    pEvent(win, 'pointermove', 32, 32, 7);
    assert.equal(game.mousePress.dragging, true);
    assert.equal(ws.sent.filter(m => m.t === 'mouse_drag').length, 1);

    // 4. Hover (mouse_entered/mouse_exited/mouse_move) is suppressed while dragging.
    game.hovered = 301;
    game.hoverPoint = { clientX: 90, clientY: 32, shiftKey: false, ctrlKey: false, altKey: false };
    game.updateHover(now);
    assert.equal(
      ws.sent.some(m => m.t === 'mouse_entered' || m.t === 'mouse_exited' || m.t === 'mouse_move'),
      false,
      'hover messages must be suppressed while actively dragging',
    );

    // 5. mouse_drag throttling: same target within 33.3ms is throttled; >=33.3ms sends; target change sends immediately.
    now += 10;
    pEvent(win, 'pointermove', 36, 32, 7); // still on btnA (id 301), only 10ms elapsed
    assert.equal(ws.sent.filter(m => m.t === 'mouse_drag').length, 1, 'same-target drag within 33.3ms is throttled');
    now += 25; // total 35ms >= 33.3ms
    pEvent(win, 'pointermove', 40, 32, 7); // still on btnA
    assert.equal(ws.sent.filter(m => m.t === 'mouse_drag').length, 2, 'same-target drag sends once >= 33.3ms elapses');
    now += 5; // only 5ms elapsed, but target changes to btnB (id 302, x=64..128)
    pEvent(win, 'pointermove', 90, 32, 7);
    assert.equal(ws.sent.filter(m => m.t === 'mouse_drag').length, 3, 'target change sends mouse_drag immediately');
    assert.equal(ws.sent.at(-1).id, 302);

    // 6. Dragging outside canvas bounds clamps mouse_drag/mouse_drop screen-loc into [0, canvas] instead of negative/out-of-bounds.
    now += 40;
    pEvent(win, 'pointermove', -50, 200, 7);
    assert.equal(ws.sent.at(-1).t, 'mouse_drag');
    assert.equal(ws.sent.at(-1).sl, '1:1,1:1', 'off-left/off-bottom drag clamps screen-loc to 1:1,1:1');
    pEvent(win, 'pointerup', 500, -50, 7);
    assert.deepEqual(released, [7], 'pointerup must release pointer capture');
    const dropMsg = ws.sent.at(-2);
    assert.equal(dropMsg.t, 'mouse_drop');
    assert.equal(dropMsg.id, 0);
    assert.equal(dropMsg.sl, '3:32,1:32', 'off-right/off-top drop clamps screen-loc inside 96x32 canvas');
    assert.equal(ws.sent.at(-1).t, 'mouse_up');

    // 7. cancelMousePress when NOT dragging sends only mouse_up (no mouse_drop); when dragging sends mouse_drop(id:0) then mouse_up(id:0).
    ws.sent.length = 0;
    pEvent(view, 'pointerdown', 20, 32, 8);
    game.cancelMousePress();
    assert.deepEqual(ws.sent.slice(-1), [{ t: 'mouse_up', id: 0, button: 'left' }]);
    assert.equal(ws.sent.some(m => m.t === 'mouse_drop'), false);
    assert.ok(released.includes(8), 'cancelMousePress must release pointer capture');

    ws.sent.length = 0;
    pEvent(view, 'pointerdown', 20, 32, 9);
    pEvent(win, 'pointermove', 40, 32, 9);
    game.cancelMousePress();
    assert.deepEqual(ws.sent.slice(-2), [
      { t: 'mouse_drop', id: 0, button: 'left' },
      { t: 'mouse_up', id: 0, button: 'left' },
    ]);
    assert.ok(released.includes(9));

    // 8. FB-318: stale mousePress after missed RMB pointerup self-heals on next LMB pointerdown
    //    when e.buttons no longer has the previous button's bit set, while genuine chorded press stays ignored.
    const prevPopupMenus = game.popupMenusEnabled;
    game.popupMenusEnabled = false;
    try {
      ws.sent.length = 0;
      event(view, 'pointerdown', { clientX: 20, clientY: 32, button: 2, buttons: 2, pointerId: 10 });
      assert.equal(game.mousePress?.button, 'right');
      assert.equal(ws.sent.at(-1).t, 'mouse_down');
      // Chorded LMB while RMB is still physically held (buttons = 1 | 2 = 3): must be ignored.
      const beforeChord = ws.sent.length;
      event(view, 'pointerdown', { clientX: 20, clientY: 32, button: 0, buttons: 3, pointerId: 10 });
      assert.equal(ws.sent.length, beforeChord, 'chorded press while RMB held must be ignored');
      assert.equal(game.mousePress?.button, 'right');
      // RMB released outside window (missed pointerup); next LMB pointerdown has buttons=1 (bit 2 unset): must self-heal.
      ws.sent.length = 0;
      event(view, 'pointerdown', { clientX: 20, clientY: 32, button: 0, buttons: 1, pointerId: 10 });
      assert.deepEqual(ws.sent.map(m => [m.t, m.button]), [['mouse_up', 'right'], ['mouse_down', 'left']]);
      assert.equal(game.mousePress?.button, 'left');
      event(win, 'pointerup', { clientX: 20, clientY: 32, button: 0, buttons: 0, pointerId: 10 });
      event(view, 'click', { clientX: 20, clientY: 32, button: 0, buttons: 0 });
      assert.equal(ws.sent.at(-1).t, 'click');
      assert.equal(ws.sent.at(-1).button, 'left');
    } finally {
      game.popupMenusEnabled = prevPopupMenus;
    }

    // 9. FB-318: stale mousePress with real DOM buttons bitmask self-heals on next pointermove when buttons=0.
    ws.sent.length = 0;
    event(view, 'pointerdown', { clientX: 20, clientY: 32, button: 0, buttons: 1, pointerId: 11 });
    assert.equal(game.mousePress?.button, 'left');
    ws.sent.length = 0;
    event(win, 'pointermove', { clientX: 40, clientY: 32, button: 0, buttons: 0, pointerId: 11 });
    assert.equal(game.mousePress, null, 'pointermove with buttons=0 must clear stale mousePress');
    assert.equal(game.suppressClick, false, 'stale pointermove heal must not leave suppressClick dangling');
    assert.deepEqual(ws.sent, [{ t: 'mouse_up', id: 0, button: 'left' }]);

    // 10. FB-318: window blur cancels active non-drag press without leaving suppressClick stuck true.
    ws.sent.length = 0;
    event(view, 'pointerdown', { clientX: 20, clientY: 32, button: 0, buttons: 1, pointerId: 12 });
    assert.equal(game.mousePress?.button, 'left');
    event(win, 'blur');
    assert.equal(game.mousePress, null);
    assert.equal(game.suppressClick, false, 'blur cancel must not swallow next click');
    assert.equal(game.suppressDblClick, false, 'blur cancel must not swallow next dblclick');
    ws.sent.length = 0;
    event(view, 'click', { clientX: 20, clientY: 32, button: 0, buttons: 0 });
    assert.equal(ws.sent.at(-1)?.t, 'click', 'click after blur cancel must not be swallowed');
    await new Promise(r => setTimeout(r, 0));
  });
});

test('cascading hover flyout context menu folds categories, clamps/flips edges, and dismisses cleanly', async t => {
  const { ContextMenu } = await import('../dist/context-menu.js');
  const { get, event } = page(t, Promise.resolve({windows:{}}));
  const selected = [];
  const menu = new ContextMenu(get('view'), (...v) => selected.push(v));
  const panels = () => document.body.querySelectorAll('.map-context');

  // 1. Multi-object hover & click flyout keeps root panel alive and flips left near right edge.
  const multiItems = [4, 7].map(id => ({
    id,
    name: 'Atom ' + id,
    icon: null,
    state: null,
    verbs: [{ holder: id, proc: 'use', name: 'Use ' + id, cat: 'Object' }],
  }));
  menu.show(menu.begin(), 799, 599, multiItems);
  assert.equal(panels().length, 1);
  const root = panels()[0];
  assert.ok(parseInt(root.style.left) + root.offsetWidth <= innerWidth);
  assert.ok(parseInt(root.style.top) + root.offsetHeight <= innerHeight);
  assert.equal(root.children.length, 2);
  assert.match(root.children[0].textContent, /Atom 4/);
  assert.match(root.children[1].textContent, /Atom 7/);
  assert.equal(root.children[1].querySelector('.map-context-arrow').textContent, '›');

  // Hovering sibling row opens flyout without replacing root and flips left when right edge overflows.
  event(root.children[1], 'mouseenter');
  assert.equal(panels().length, 2);
  assert.equal(panels()[0], root);
  assert.ok(panels()[1].classList.contains('map-context-sub'));
  assert.equal(root.children[1].classList.contains('is-open'), true);
  assert.equal(root.children[1].getAttribute('aria-expanded'), 'true');
  assert.equal(root.children[0].classList.contains('is-open'), false);
  const flippedSub = panels()[1];
  assert.ok(parseInt(flippedSub.style.left) >= 0);
  assert.ok(parseInt(flippedSub.style.left) + flippedSub.offsetWidth <= parseInt(root.style.left));
  assert.ok(parseInt(flippedSub.style.top) + flippedSub.offsetHeight <= innerHeight);
  assert.equal(flippedSub.children[0].textContent, 'Use 7');

  // Moving hover to sibling row replaces deeper flyout and swaps active state.
  event(root.children[0], 'mouseenter');
  assert.equal(panels().length, 2);
  assert.equal(root.children[0].classList.contains('is-open'), true);
  assert.equal(root.children[0].getAttribute('aria-expanded'), 'true');
  assert.equal(root.children[1].classList.contains('is-open'), false);
  assert.equal(root.children[1].getAttribute('aria-expanded'), 'false');
  assert.equal(panels()[1].children[0].textContent, 'Use 4');

  // Click on object row also opens its flyout; clicking leaf verb invokes and closes ALL panels.
  event(root.children[1], 'click');
  assert.equal(panels().length, 2);
  assert.equal(panels()[1].children[0].textContent, 'Use 7');
  event(panels()[1].children[0], 'click');
  assert.deepEqual(selected, [[7, 'use', 7]]);
  assert.equal(panels().length, 0);

  // 2. Single-verb / tiny-item fast path stays 1-click direct without category folder wrapping.
  selected.length = 0;
  menu.show(menu.begin(), 40, 40, [{
    id: 12,
    name: 'Table',
    icon: null,
    state: null,
    verbs: [
      { holder: 12, proc: 'examine', name: 'Examine', cat: 'Object' },
      { holder: 12, proc: 'pull', name: 'Pull', cat: 'Object' },
    ],
  }]);
  assert.equal(panels().length, 1);
  assert.deepEqual(panels()[0].children.map(n => n.textContent), ['Examine', 'Pull']);
  assert.equal(panels()[0].querySelectorAll('.map-context-sep').length, 0);
  assert.equal(panels()[0].querySelectorAll('.map-context-arrow').length, 0);
  event(panels()[0].children[0], 'click');
  assert.deepEqual(selected, [[12, 'examine', 12]]);
  assert.equal(panels().length, 0);

  // 3. Two-stage category folding: uncategorized verbs stay direct, categorized verbs fold under folders,
  // dot-prefixed categories (Admin.Game + Admin.Events + Admin) merge under Admin › with sub-headings.
  selected.length = 0;
  const richMob = {
    id: 99,
    name: 'Captain',
    icon: null,
    state: null,
    verbs: [
      { holder: 99, proc: 'examine', name: 'Examine', cat: '' },
      { holder: 99, proc: 'point', name: 'Point to', cat: '' },
      { holder: 1, proc: 'ahelp', name: 'Adminhelp', cat: 'Admin' },
      { holder: 1, proc: 'rejuv', name: 'Rejuvenate', cat: 'Admin.Game' },
      { holder: 1, proc: 'event', name: 'Spawn Event', cat: 'Admin.Events' },
      { holder: 1, proc: 'vv', name: 'View Variables', cat: 'Debug.Inspect' },
      { holder: 99, proc: 'pull', name: 'Pull', cat: 'Object' },
    ],
  };
  const floor = {
    id: 100,
    name: 'Floor',
    icon: null,
    state: null,
    verbs: [{ holder: 100, proc: 'examine', name: 'Examine', cat: '' }],
  };
  menu.show(menu.begin(), 40, 40, [richMob, floor]);
  assert.equal(panels().length, 1);
  const objRoot = panels()[0];
  assert.equal(parseInt(objRoot.style.left), 40);

  // Open Captain's verb panel (depth 1 -> fits right of root: 40 + 300 = 340, 340 + 300 <= 800).
  event(objRoot.children[0], 'mouseenter');
  assert.equal(panels().length, 2);
  const verbPanel = panels()[1];
  assert.equal(parseInt(verbPanel.style.left), 340);
  assert.equal(verbPanel.children[0].textContent, 'Examine');
  assert.equal(verbPanel.children[1].textContent, 'Point to');
  assert.equal(verbPanel.children[2].className, 'map-context-sep');
  assert.match(verbPanel.children[3].textContent, /^Admin/);
  assert.match(verbPanel.children[4].textContent, /^Debug\.Inspect/);
  assert.match(verbPanel.children[5].textContent, /^Object/);

  // Open Admin folder flyout (depth 2 -> overflows right 640 + 300 > 800, flips left cleanly).
  event(verbPanel.children[3], 'mouseenter');
  assert.equal(panels().length, 3);
  const adminPanel = panels()[2];
  assert.ok(adminPanel.classList.contains('map-context-sub'));
  assert.equal(verbPanel.children[3].classList.contains('is-open'), true);
  assert.equal(verbPanel.children[3].getAttribute('aria-expanded'), 'true');
  assert.ok(parseInt(adminPanel.style.left) >= 0);
  assert.ok(parseInt(adminPanel.style.left) + adminPanel.offsetWidth <= innerWidth);
  assert.deepEqual(
    adminPanel.querySelectorAll('.map-context-category').map(n => n.textContent),
    ['Admin', 'Game', 'Events'],
  );
  assert.deepEqual(
    adminPanel.querySelectorAll('button').map(n => n.textContent),
    ['Adminhelp', 'Rejuvenate', 'Spawn Event'],
  );

  // outside() keeps all panels open when clicking inside any child flyout or branch label span.
  menu.outside(adminPanel.querySelectorAll('button')[1]);
  assert.equal(panels().length, 3);
  menu.outside(verbPanel.children[3].children[0]);
  assert.equal(panels().length, 3);

  // Hovering a single-category folder (Object ›) opens flyout with no redundant heading.
  event(verbPanel.children[5], 'mouseenter');
  assert.equal(panels().length, 3);
  assert.equal(verbPanel.children[3].classList.contains('is-open'), false);
  assert.equal(verbPanel.children[5].classList.contains('is-open'), true);
  assert.equal(panels()[2].querySelectorAll('.map-context-category').length, 0);
  assert.deepEqual(panels()[2].querySelectorAll('button').map(n => n.textContent), ['Pull']);

  // Hovering a direct verb closes the deeper category flyout while keeping object panel open.
  event(verbPanel.children[0], 'mouseenter');
  assert.equal(panels().length, 2);
  assert.equal(verbPanel.children[5].classList.contains('is-open'), false);
  assert.equal(verbPanel.children[5].getAttribute('aria-expanded'), 'false');

  // Re-open Admin › and verify switching to sibling object closes BOTH deeper panels cleanly.
  event(verbPanel.children[3], 'click');
  assert.equal(panels().length, 3);
  event(objRoot.children[1], 'mouseenter');
  assert.equal(panels().length, 2);
  assert.equal(objRoot.children[0].classList.contains('is-open'), false);
  assert.equal(objRoot.children[1].classList.contains('is-open'), true);
  assert.equal(panels()[1].children[0].textContent, 'Examine');

  // Re-open Captain -> Admin › and click a leaf verb -> invokes and closes all 3 panels.
  event(objRoot.children[0], 'mouseenter');
  event(panels()[1].children[3], 'click');
  assert.equal(panels().length, 3);
  event(panels()[2].querySelectorAll('button')[2], 'click');
  assert.deepEqual(selected, [[99, 'event', 1]]);
  assert.equal(panels().length, 0);

  // 4. outside() closes all open panels when clicking outside, and escape() closes all panels + focuses map.
  menu.show(menu.begin(), 40, 40, [richMob, floor]);
  event(panels()[0].children[0], 'mouseenter');
  event(panels()[1].children[3], 'mouseenter');
  assert.equal(panels().length, 3);
  menu.outside(document.body);
  assert.equal(panels().length, 0);

  menu.show(menu.begin(), 40, 40, [richMob, floor]);
  event(panels()[0].children[0], 'mouseenter');
  event(panels()[1].children[3], 'mouseenter');
  assert.equal(panels().length, 3);
  assert.equal(menu.escape(), true);
  assert.equal(panels().length, 0);
  assert.equal(document.activeElement, get('view'));
  assert.equal(menu.escape(), false);

  // 5. Fallback placement when getBoundingClientRect() returns zeros and offsetWidth is 0 (JSDOM).
  const origRect = Element.prototype.getBoundingClientRect;
  const origWidthDesc = Object.getOwnPropertyDescriptor(Element.prototype, 'offsetWidth');
  Element.prototype.getBoundingClientRect = () => ({ left: 0, top: 0, right: 0, bottom: 0, width: 0, height: 0 });
  Object.defineProperty(Element.prototype, 'offsetWidth', { configurable: true, get: () => 0 });
  try {
    menu.show(menu.begin(), 50, 60, multiItems);
    const jsdomRoot = panels()[0];
    assert.equal(parseInt(jsdomRoot.style.left), 50);
    assert.equal(parseInt(jsdomRoot.style.top), 60);
    event(jsdomRoot.children[0], 'mouseenter');
    const jsdomSub = panels()[1];
    assert.equal(parseInt(jsdomSub.style.left), 50 + 160);
    assert.equal(parseInt(jsdomSub.style.top), 60);
    menu.close();
  } finally {
    Element.prototype.getBoundingClientRect = origRect;
    Object.defineProperty(Element.prototype, 'offsetWidth', origWidthDesc);
  }
});
