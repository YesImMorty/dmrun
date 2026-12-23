import assert from 'node:assert/strict';
import { test } from 'node:test';
import { activeSkinMacros, controlBox, editSkinMacros, isDetachedParent, loadSkinMacros, mapOverlayControls, mapPaneShown, parseWinsetParams, runtimeMapControl, skinMacroProperty, skinMacroWildcardProperties, skinTopActionButtons, skinWindowOptions } from '../dist/skin.js';
import { clampBounds, FloatingWindowManager, raiseWindow, resizeBounds, snapBounds } from '../dist/window-manager.js';

const bounds = { x: 40, y: 50, width: 300, height: 200 };
const viewport = { width: 800, height: 600 };

test('skin flags support DMF and winset values, including empty parent', () => {
  const options = { titlebar: false, canResize: false, canMinimize: false, canClose: false, minimized: true };
  assert.deepEqual(skinWindowOptions({
    titlebar: '0', can_resize: '0', 'can-minimize': 'FALSE', 'can-close': 'false', 'is-minimized': '1',
  }), options);
  assert.equal(skinWindowOptions({ can_resize: '1', 'can-resize': 'false' }).canResize, false);
  for (const spec of ['parent=null', 'parent=NONE', 'parent=""', 'parent=&type=browser']) {
    assert.equal(parseWinsetParams(spec).parent, '');
  }
  assert.equal(isDetachedParent(undefined), false);
  assert.equal(isDetachedParent('mapwindow'), false);

  const [browser] = mapOverlayControls({ windows: { mapwindow: { elems: [
    { id: 'mapwindow', type: 'MAIN', size: '640x480' }, { id: 'map', type: 'MAP' },
    { id: 'tooltip', type: 'BROWSER', pos: '20,40', size: '100x40', anchor1: '50,0', anchor2: '50,0', 'is-visible': '0' },
  ] } } });
  assert.equal(browser.visible, false);
  assert.deepEqual(controlBox(browser, 840, 580), [120, 40, 100, 40]);
});

test('runtime browsers in a lobby pane share the map area while its CHILD shows that pane', () => {
  // CrimsonGrid: mapwindow swaps lobby_screen and map_screen through one CHILD.
  const skin = { windows: {
    mainwindow: { elems: [{ id: 'mainwindow', type: 'MAIN', 'is-default': 'true' }, { id: 'split', type: 'CHILD', left: 'mapwindow', right: 'info' }] },
    mapwindow: { elems: [
      { id: 'mapwindow', type: 'MAIN', size: '640x480', 'is-pane': 'true' },
      { id: 'map_lobby_selector', type: 'CHILD', anchor1: '0,0', anchor2: '100,100', left: 'lobby_screen' },
      { id: 'escape_menu', type: 'BROWSER', 'is-visible': 'false' },
    ] },
    map_screen: { elems: [{ id: 'map_screen', type: 'MAIN', size: '640x480', 'is-pane': 'true' }, { id: 'map', type: 'MAP' }] },
    lobby_screen: { elems: [{ id: 'lobby_screen', type: 'MAIN', size: '640x480', 'is-pane': 'true' }] },
    info: { elems: [{ id: 'info', type: 'MAIN', 'is-pane': 'true' }, { id: 'statbrowser', type: 'BROWSER' }] },
  } };
  assert.deepEqual(mapOverlayControls(skin).map(c => [c.id, c.host]), [['escape_menu', 'mapwindow']]);
  const props = { parent: 'lobby_screen', type: 'BROWSER', pos: '0,0', size: '640x480', anchor1: '0,0', anchor2: '100,100' };
  const lobby = runtimeMapControl(skin, 'lobby_menu', props);
  assert.equal(lobby.host, 'lobby_screen');
  assert.equal(lobby.runtime, true);
  assert.deepEqual(controlBox(lobby, 900, 700), [0, 0, 900, 700]);
  const glass = runtimeMapControl(skin, 'lobby_menu', { ...props, parent: 'map_screen', 'inner-background-color': 'transparent' });
  assert.equal(glass.transparent, true);
  assert.equal(runtimeMapControl(skin, 'lobby_menu', { ...props, parent: 'info' }), undefined);

  assert.equal(mapPaneShown(skin, 'lobby_screen', new Map()), true);
  assert.equal(mapPaneShown(skin, 'lobby_screen', new Map([['mapwindow.map_lobby_selector', { left: 'map_screen' }]])), false);
  assert.equal(mapPaneShown(skin, 'lobby_screen', new Map([['map_lobby_selector', { left: 'LOBBY_SCREEN' }]])), true);
  assert.equal(mapPaneShown(skin, 'map_screen', new Map([['map_lobby_selector', { left: 'lobby_screen' }]])), true);
});

test('macro bindings use the default main window and preserve unnamed and disabled entries for queries', () => {
  const state = loadSkinMacros({
    windows: {
      popup: { elems: [{ id: 'popup', type: 'MAIN', macro: 'input_box_macro' }] },
      mainwindow: { elems: [{ id: 'root', type: 'MAIN', 'is-default': 'true', macro: 'BASE_MACRO' }] },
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
    menus: { main: { elems: [{ name: 'File' }] } },
  });
  assert.deepEqual([...activeSkinMacros(state)], [
    ['CTRL+T', { control: 'base_macro.asaymacro', command: 'asay' }],
    ['ANY', { control: 'base_macro.Any', command: '.keydown [[*]]' }],
    ['ANY+UP', { control: 'base_macro.Any+UP', command: '.keyup [[*]]' }],
  ]);
  assert.equal(skinMacroProperty(state, 'base_macro', 'children'), 'asaymacro;Any;Any+UP;paused');
  assert.equal(skinMacroProperty(state, 'base_macro.any+up', 'is-disabled'), 'false');
  assert.equal(skinMacroProperty(state, 'paused', 'is-disabled'), 'true');
  const next = editSkinMacros(state, 'MAINWINDOW.Root', { macro: 'input_box_macro' });
  assert.deepEqual([...activeSkinMacros(next)], []);
  assert.equal(skinMacroProperty(next, 'mainwindow', 'macro'), 'input_box_macro');
  assert.equal(skinMacroProperty(state, 'mainwindow', 'macro'), 'BASE_MACRO');
  assert.equal(editSkinMacros(state, 'popup', { macro: 'input_box_macro' }), undefined);
});

test('winset edits, detaches, and recreates macro entries without mutating the DMF', () => {
  const skin = { windows: {}, macros: { default: { elems: [
    { id: 'Shift', name: 'SHIFT', command: 'KeyDown Shift\nsecond "a;b&c"' },
    { name: 'Any+UP', command: 'KeyUp [[*]]' },
  ] } } };
  const original = structuredClone(skin);
  let state = loadSkinMacros(skin);
  state = editSkinMacros(state, 'default.Shift', { command: 'changed', 'is-disabled': '1' });
  assert.deepEqual([...activeSkinMacros(state).keys()], ['ANY+UP']);
  state = editSkinMacros(state, 'Shift', { 'is-disabled': 'false' });
  assert.equal(activeSkinMacros(state).get('SHIFT').command, 'changed');
  state = editSkinMacros(state, 'default.Any+UP', { parent: 'none' });
  assert.equal(skinMacroProperty(state, 'default', 'children'), 'Shift');
  state = editSkinMacros(state, 'default', { parent: 'null' });
  assert.equal(skinMacroProperty(state, 'default.*', 'command'), '');
  state = editSkinMacros(state, 'default-[0x1]', { parent: 'default', name: 'Any+UP', command: 'one\ntwo a;b&c' });
  assert.deepEqual([...new URLSearchParams(skinMacroProperty(state, 'default.*', 'command'))], [
    ['default.default-[0x1].command', 'one\ntwo a;b&c'],
  ]);
  assert.equal(editSkinMacros(state, 'map', { parent: 'default', type: 'map', name: 'M' }), undefined);
  state = editSkinMacros(state, 'default-[0x1]', { parent: '' });
  assert.deepEqual([...activeSkinMacros(state)], []);
  assert.deepEqual(skin, original);
});

test('winget wildcard default.* with property "*" expands quoted flat keys for tgui-core hotkeys', () => {
  const state = loadSkinMacros({
    windows: { mainwindow: { elems: [{ id: 'mainwindow', type: 'MAIN', macro: 'default' }] } },
    macros: {
      default: {
        elems: [
          { id: 'f3macro', name: 'F3', command: 'Use-Skill "Heal"' },
          { id: 'any', name: 'Any', command: 'KeyDown "[[*]]"' },
          { id: 'muted', name: 'F9', command: 'Mute', 'is-disabled': 'true' },
        ],
      },
    },
  });
  const expanded = skinMacroWildcardProperties(state, 'default.*');
  assert.deepEqual(expanded, {
    'default.f3macro.name': '"F3"',
    'default.f3macro.command': '"Use-Skill \\"Heal\\""',
    'default.f3macro.is-disabled': 'false',
    'default.any.name': '"Any"',
    'default.any.command': '"KeyDown \\"[[*]]\\""',
    'default.any.is-disabled': 'false',
    'default.muted.name': '"F9"',
    'default.muted.command': '"Mute"',
    'default.muted.is-disabled': 'true',
  });
  // Verify tgui-core/hotkeys.js unquoting round-trips embedded quotes cleanly.
  const unquote = (s) => s.substring(1, s.length - 1).replace(/\\"/g, '"');
  assert.equal(unquote(expanded['default.f3macro.name']), 'F3');
  assert.equal(unquote(expanded['default.f3macro.command']), 'Use-Skill "Heal"');
  assert.equal(unquote(expanded['default.any.command']), 'KeyDown "[[*]]"');
  // Explicit property query preserves existing URLSearchParams behavior; "*" uses expanded keys.
  assert.deepEqual([...new URLSearchParams(skinMacroProperty(state, 'default.*', 'command'))], [
    ['default.f3macro.command', 'Use-Skill "Heal"'],
    ['default.any.command', 'KeyDown "[[*]]"'],
    ['default.muted.command', 'Mute'],
  ]);
  const starParams = new URLSearchParams(skinMacroProperty(state, 'default.*', '*'));
  assert.equal(starParams.get('default.f3macro.name'), '"F3"');
  assert.equal(starParams.get('default.f3macro.command'), '"Use-Skill \\"Heal\\""');
  assert.equal(skinMacroWildcardProperties(state, 'missing.*'), undefined);
  assert.equal(skinMacroWildcardProperties(state, 'default'), undefined);
});

test('stack order tracks focus, game visibility, removal, and minimization', () => {
  assert.deepEqual(raiseWindow(['a', 'b', 'c'], 'b'), ['a', 'c', 'b']);
  const manager = new FloatingWindowManager(viewport, 100);
  manager.register('a', bounds);
  manager.register('b', bounds);
  manager.register('c', bounds, { visible: false });
  assert.equal(manager.activeId, 'b');
  assert.equal(manager.getZIndex('a'), 100);
  assert.equal(manager.getZIndex('b'), 101);
  assert.equal(manager.getZIndex('c'), undefined);
  manager.focus('a');
  assert.equal(manager.getZIndex('a'), 101);
  assert.equal(manager.getZIndex('b'), 100);
  manager.setVisible('c', true);
  assert.equal(manager.activeId, 'c');
  manager.minimize('c');
  manager.bringToFront('c');
  manager.focus('missing');
  assert.equal(manager.activeId, 'a');
  assert.equal(manager.restore('c'), true);
  assert.equal(manager.getZIndex('c'), 102);
  manager.setVisible('c', false);
  manager.unregister('a');
  assert.equal(manager.activeId, 'b');
  assert.equal(manager.getZIndex('b'), 100);
});

test('clamping and snapping keep the titlebar reachable after viewport shrink', () => {
  assert.deepEqual(clampBounds({ ...bounds, x: -20, y: -20 }, viewport), { ...bounds, x: 0, y: 0 });
  assert.deepEqual(snapBounds({ ...bounds, x: 6, y: 394 }, viewport), { ...bounds, x: 0, y: 400 });
  assert.deepEqual(snapBounds(bounds, viewport), bounds);
  const manager = new FloatingWindowManager(viewport);
  manager.register('a', { ...bounds, x: 500, y: 400 });
  manager.setViewport({ width: 400, height: 300 });
  assert.deepEqual(manager.getBounds('a'), { ...bounds, x: 100, y: 100 });
  manager.setViewport({ width: 200, height: 100 });
  assert.deepEqual(manager.getBounds('a'), { ...bounds, x: 100, y: 64 });
  manager.move('a', -999, -999);
  assert.deepEqual(manager.getBounds('a'), { ...bounds, x: -204, y: 0 });
  manager.setViewport({ width: 32, height: 16 });
  assert.deepEqual(manager.getBounds('a'), { ...bounds, x: -204, y: 0 });
  manager.move('a', 999, 999);
  assert.deepEqual(manager.getBounds('a'), { ...bounds, x: 0, y: 0 });
});

test('resize honors minimums, fixed edges, edge snapping, and can-resize', () => {
  const min = { width: 180, height: 140 };
  assert.deepEqual(resizeBounds(bounds, 'w', 999, 10, min), { ...bounds, x: 160, width: 180 });
  assert.deepEqual(resizeBounds(bounds, 'n', 10, 999, min), { ...bounds, y: 110, height: 140 });
  assert.deepEqual(resizeBounds(bounds, 'e', 20, 30, min), { ...bounds, width: 320 });
  assert.deepEqual(resizeBounds(bounds, 's', 20, 30, min), { ...bounds, height: 230 });
  assert.deepEqual(resizeBounds(bounds, 'se', -999, -999, min), { ...bounds, ...min });

  const manager = new FloatingWindowManager(viewport);
  manager.register('a', bounds, { canResize: false, minSize: min });
  manager.resize('a', 'se', 450, 345);
  assert.deepEqual(manager.getBounds('a'), bounds);
  manager.setCanResize('a', true);
  manager.resize('a', 'se', 450, 345);
  assert.deepEqual(manager.getBounds('a'), { ...bounds, width: 760, height: 550 });
  manager.setBounds('a', bounds);
  manager.resize('a', 'w', -35, 0);
  assert.deepEqual(manager.getBounds('a'), { ...bounds, x: 0, width: 340 });
});

class Element extends EventTarget {
  ownerDocument = { createElement: () => new Element() };
  children = [];
  style = {};
  dataset = {};
  parent = null;
  captured = [];
  append(child) { child.parent = this; this.children.push(child); }
  remove() { this.parent.children = this.parent.children.filter(child => child !== this); }
  setAttribute() {}
  contains() { return false; }
  setPointerCapture(id) { this.captured.push(id); }
  closest() { return null; }
}

const pointer = (target, name, x, y, id = 1) =>
  target.dispatchEvent(Object.assign(new Event(name, { cancelable: true }), {
    button: 0, pointerId: id, clientX: x, clientY: y,
  }));

test('pointer handles resize and drag, and minimize keeps the embedded element', () => {
  const box = new Element();
  box.style.visibility = 'inherit';
  const content = new Element(), bar = new Element();
  box.append(bar);
  box.append(content);
  const changes = [];
  const manager = new FloatingWindowManager(viewport);
  manager.register('chat', bounds, { box, titlebar: bar, onMinimizedChange: value => changes.push(value) });
  manager.register('map', bounds, { canMinimize: false });
  assert.equal(manager.minimize('map'), false);
  assert.deepEqual(box.children.slice(2).map(child => child.dataset.resizeEdge), ['n', 's', 'e', 'w', 'ne', 'nw', 'sw', 'se']);
  const se = box.children.at(-1);
  pointer(se, 'pointerdown', 0, 0);
  pointer(se, 'pointermove', 60, 60, 2);
  assert.deepEqual(manager.getBounds('chat'), bounds);
  pointer(se, 'pointermove', 60, 60);
  pointer(se, 'lostpointercapture', 60, 60);
  pointer(se, 'pointermove', 80, 80);
  assert.deepEqual(se.captured, [1]);
  assert.deepEqual(manager.getBounds('chat'), { ...bounds, width: 360, height: 260 });
  assert.equal(manager.activeId, 'chat');
  pointer(bar, 'pointerdown', 0, 0);
  pointer(bar, 'pointermove', -35, -46);
  pointer(bar, 'lostpointercapture', -35, -46);
  assert.equal(box.style.left, '0px');
  assert.equal(box.style.top, '0px');

  assert.equal(manager.minimize('chat'), true);
  assert.equal(manager.minimize('chat'), false);
  assert.equal(box.style.visibility, 'hidden');
  assert.equal(content.parent, box);
  assert.equal(manager.restore('chat'), true);
  assert.equal(box.style.visibility, 'inherit');
  assert.equal(content.parent, box);
  assert.deepEqual(changes, [true, false]);
  manager.setCanResize('chat', false);
  assert.deepEqual(box.children, [bar, content]);
  manager.unregister('chat');
  assert.equal(bar.style.touchAction, '');
});

test('a self-managed TGUI window keeps its own geometry and chrome', () => {
  const manager = new FloatingWindowManager(viewport);
  const box = new Element(), titlebar = new Element();
  box.append(titlebar);
  manager.register('tgui', bounds, {
    box, titlebar, selfManaged: true, canResize: true,
    applyBounds: () => assert.fail('TGUI controls its own geometry'),
  });
  manager.setCanResize('tgui', true);
  manager.setViewport({ width: 40, height: 40 });
  manager.resize('tgui', 'se', 20, 20);
  manager.move('tgui', 0, 0);
  assert.deepEqual(manager.getBounds('tgui'), bounds);
  assert.deepEqual(box.children, [titlebar]);
  assert.deepEqual(titlebar.style, {});
  assert.equal(manager.activeId, 'tgui');
  assert.equal(manager.minimize('tgui'), false);
  assert.equal(manager.restore('tgui'), false);
});

test('viewport fitting preserves requested geometry and reserves room for narrow-screen controls', () => {
  const rendered = [];
  const manager = new FloatingWindowManager(viewport);
  manager.register('tgui', { x: 1100, y: 930, width: 590, height: 420 }, {
    selfManaged: true, fitViewport: true, applyBounds: value => rendered.push(value),
  });
  assert.deepEqual(rendered.at(-1), { x: 210, y: 180, width: 590, height: 420 });
  manager.setViewport({ width: 340, height: 300, top: 64 });
  assert.deepEqual(rendered.at(-1), { x: 0, y: 64, width: 340, height: 236 });
  manager.setViewport(viewport);
  assert.deepEqual(rendered.at(-1), { x: 210, y: 180, width: 590, height: 420 });
  manager.recenter('tgui');
  assert.deepEqual(rendered.at(-1), { x: 105, y: 90, width: 590, height: 420 });
});

test('pointer capture guards all iframes until cancel, release, hide, blur or removal', () => {
  const guarded = new Set();
  const host = new EventTarget();
  const doc = { defaultView: host, body: { classList: {
    add: name => guarded.add(name), remove: name => guarded.delete(name),
  } } };
  const element = () => Object.assign(new Element(), { ownerDocument: doc });
  doc.createElement = element;
  const box = element(), bar = element();
  box.append(bar);
  let focused = 0;
  box.focus = () => focused++;
  const manager = new FloatingWindowManager(viewport);
  manager.register('first', bounds, { box, titlebar: bar, fitViewport: true });
  manager.register('second', bounds);
  const edge = box.children.at(-1);
  pointer(bar, 'pointerdown', 0, 0);
  assert.equal(manager.activeId, 'first');
  assert.equal(focused, 1);
  assert.ok(guarded.has('floating-drag'));
  pointer(edge, 'pointerdown', 0, 0, 2);
  assert.deepEqual(edge.captured, []);
  pointer(bar, 'pointercancel', 0, 0);
  assert.equal(guarded.size, 0);
  pointer(bar, 'pointermove', 25, 25);
  assert.deepEqual(manager.getBounds('first'), bounds);
  pointer(edge, 'pointerdown', 0, 0);
  pointer(edge, 'pointermove', 25, 30);
  pointer(edge, 'pointerup', 25, 30);
  assert.equal(guarded.size, 0);
  assert.equal(manager.getBounds('first').width, bounds.width + 25);
  pointer(bar, 'pointerdown', 0, 0);
  manager.setVisible('first', false);
  assert.equal(guarded.size, 0);
  assert.equal(manager.activeId, 'second');
  manager.setVisible('first', true);
  pointer(bar, 'pointerdown', 0, 0);
  host.dispatchEvent(new Event('blur'));
  assert.equal(guarded.size, 0);
  pointer(edge, 'pointerdown', 0, 0);
  manager.setCanResize('first', false);
  assert.equal(guarded.size, 0);
  pointer(bar, 'pointerdown', 0, 0);
  manager.unregister('first');
  assert.equal(guarded.size, 0);
});

test('skinTopActionButtons projects embedded toolbar panes, filters input pushboxes, and honors live winset overrides', () => {
  const skin = {
    windows: {
      mainwindow: {
        elems: [
          { id: 'mainwindow', type: 'MAIN', 'is-default': 'true' },
          { id: 'mainvsplit', type: 'CHILD', left: 'mapwindow', right: 'info_and_buttons' },
        ],
      },
      info_and_buttons: {
        elems: [
          { id: 'info_and_buttons', type: 'MAIN', 'is-pane': 'true' },
          { id: 'split', type: 'CHILD', left: 'infobuttons', right: 'inputbuttons' },
        ],
      },
      infobuttons: {
        elems: [
          { id: 'infobuttons', type: 'MAIN', 'is-pane': 'true' },
          { id: 'options', type: 'BUTTON', text: 'Menu', command: '.winset "escape_menu.is-visible=true"', 'background-color': 'none' },
          { id: 'emotes', type: 'BUTTON', text: 'Emotes', command: 'Emote-Panel' },
          { id: 'reconnect', type: 'BUTTON', text: 'Reconnect', command: '.reconnect' },
          { id: 'relay', type: 'BUTTON', text: 'Use Relay', command: 'connect-to-relay' },
          { id: 'saytoggle', type: 'BUTTON', text: 'Say', 'button-type': 'pushbox', command: '.winset "input.command=Say"' },
          { id: 'hidden_btn', type: 'BUTTON', text: 'Hidden', command: 'Hidden-Cmd', 'is-visible': 'false' },
        ],
      },
      inputbuttons: {
        elems: [
          { id: 'inputbuttons', type: 'MAIN', 'is-pane': 'true' },
          { id: 'sayb', type: 'BUTTON', text: 'Say', command: 'Say' },
        ],
      },
      detached_popup: {
        elems: [
          { id: 'detached_popup', type: 'MAIN' },
          { id: 'popup_btn', type: 'BUTTON', text: 'PopupBtn', command: 'Popup-Cmd' },
        ],
      },
    },
  };

  const initial = skinTopActionButtons(skin);
  assert.deepEqual(
    initial.map((b) => [b.id, b.label, b.command, b.backgroundColor]),
    [
      ['options', 'Menu', '.winset "escape_menu.is-visible=true"', undefined],
      ['emotes', 'Emotes', 'Emote-Panel', undefined],
      ['reconnect', 'Reconnect', '.reconnect', undefined],
      ['relay', 'Use Relay', 'connect-to-relay', undefined],
    ],
  );

  // Live winset overrides: hide relay, highlight emotes with background-color, check options.
  const overrides = new Map([
    ['infobuttons.relay', { 'is-visible': 'false' }],
    ['infobuttons.emotes', { 'background-color': '#20a020', text: 'Emotes!' }],
    ['infobuttons.options', { 'is-checked': 'true', tooltip: 'Open Menu' }],
  ]);
  const updated = skinTopActionButtons(skin, overrides);
  assert.deepEqual(
    updated.map((b) => ({ id: b.id, label: b.label, checked: b.isChecked, bg: b.backgroundColor, tip: b.tooltip })),
    [
      { id: 'options', label: 'Menu', checked: true, bg: undefined, tip: 'Open Menu' },
      { id: 'emotes', label: 'Emotes!', checked: false, bg: '#20a020', tip: undefined },
      { id: 'reconnect', label: 'Reconnect', checked: false, bg: undefined, tip: undefined },
    ],
  );
});
