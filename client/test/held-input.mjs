import assert from 'node:assert/strict';
import { test } from 'node:test';
import { byondKeyName, GameInput, HeldMovement, isBlockedBrowserShortcut, isBlockedNonEditableShortcut, macroCommand } from '../dist/input.js';
import { activeSkinMacros, loadSkinMacros } from '../dist/skin.js';

test('direct movement starts immediately and follows the latest advertised tick', ({ mock }) => {
  mock.timers.enable({ apis: ['setTimeout', 'Date'] });
  mock.method(performance, 'now', () => Date.now());
  const moves = [];
  let tickLag = .4;
  const held = new HeldMovement(dir => moves.push(dir), () => tickLag);
  assert.equal(held.press('KeyQ'), false);
  assert.equal(held.press('ArrowRight'), true);
  held.press('ArrowRight'); // OS key repeat does not send a second command.
  mock.timers.tick(39);
  assert.deepEqual(moves, [4]);
  tickLag = .75;
  mock.timers.tick(1);
  mock.timers.tick(74);
  assert.deepEqual(moves, [4, 4]);
  mock.timers.tick(1);
  assert.deepEqual(moves, [4, 4, 4]);
  assert.equal(held.release('ArrowRight'), true);
  mock.timers.tick(100);
  assert.deepEqual(moves, [4, 4, 4]);
});

test('direct movement tracks physical keys, combines diagonals immediately and can be cleared', ({ mock }) => {
  mock.timers.enable({ apis: ['setTimeout', 'Date'] });
  mock.method(performance, 'now', () => Date.now());
  const moves = [];
  const held = new HeldMovement(dir => moves.push(dir), () => undefined);
  held.press('ArrowRight');
  held.press('KeyD'); // Same-direction alias does not send a duplicate move.
  assert.deepEqual(moves, [4]);
  held.press('ArrowUp'); // Direction change to NE sends immediately and reschedules.
  assert.deepEqual(moves, [4, 5]);
  assert.equal(held.release('ArrowRight'), true);
  assert.equal(held.release('ArrowRight'), false);
  mock.timers.tick(49);
  assert.deepEqual(moves, [4, 5]);
  mock.timers.tick(1);
  assert.deepEqual(moves, [4, 5, 5]);
  held.clear();
  mock.timers.tick(100);
  assert.deepEqual(moves, [4, 5, 5]);
});

test('HeldMovement sends immediately when rolling or changing direction (#239)', ({ mock }) => {
  mock.timers.enable({ apis: ['setTimeout', 'Date'] });
  mock.method(performance, 'now', () => Date.now());
  const moves = [];
  const held = new HeldMovement(dir => moves.push(dir), () => .5);
  held.press('KeyW');
  assert.deepEqual(moves, [1]);
  mock.timers.tick(20);
  // Pressing KeyD mid-tick sends diagonal NE immediately instead of waiting 30 ms.
  held.press('KeyD');
  assert.deepEqual(moves, [1, 5]);
  // Old timer from t=0 (would have fired at t=50) must be cancelled; next repeat is at t=70.
  mock.timers.tick(49);
  assert.deepEqual(moves, [1, 5]);
  mock.timers.tick(1);
  assert.deepEqual(moves, [1, 5, 5]);
  // Releasing W and pressing S immediately changes direction to SE.
  held.release('KeyW');
  held.press('KeyS');
  assert.deepEqual(moves, [1, 5, 5, 6]);
  held.clear();
});

test('opposite held directions cancel out instead of stopping movement', ({ mock }) => {
  mock.timers.enable({ apis: ['setTimeout', 'Date'] });
  mock.method(performance, 'now', () => Date.now());
  const moves = [];
  const held = new HeldMovement(dir => moves.push(dir), () => .5);
  held.press('KeyW');
  held.press('KeyA');
  held.press('KeyD');
  assert.equal(held.direction, 1);
  assert.deepEqual(moves, [1, 9, 1]);
  held.press('KeyS'); // All four held: nothing to send, but the repeat stays alive.
  assert.equal(held.direction, 0);
  mock.timers.tick(100);
  assert.deepEqual(moves, [1, 9, 1]);
  held.release('KeyA');
  mock.timers.tick(50);
  assert.deepEqual(moves, [1, 9, 1, 4]);
  held.release('KeyD');
  held.release('KeyW');
  mock.timers.tick(50);
  assert.deepEqual(moves, [1, 9, 1, 4, 2]);
  held.clear();
});

test('direct movement corrects small timer delays and skips missed commands', ({ mock }) => {
  mock.timers.enable({ apis: ['setTimeout'] });
  let now = 0;
  mock.method(performance, 'now', () => now);
  const moves = [];
  const held = new HeldMovement(() => moves.push(now), () => .4);
  held.press('ArrowRight');
  now = 48; // The 40 ms timer fired 8 ms late.
  mock.timers.tick(40);
  mock.timers.tick(31);
  assert.deepEqual(moves, [0, 48]);
  now = 80;
  mock.timers.tick(1);
  now = 240; // A long stall must not trigger a burst.
  mock.timers.tick(160);
  mock.timers.tick(39);
  assert.deepEqual(moves, [0, 48, 80, 240]);
  now = 280;
  mock.timers.tick(1);
  assert.deepEqual(moves, [0, 48, 80, 240, 280]);
  held.clear();
});

class Control extends EventTarget {
  constructor(ownerDocument, selectors, parent = null) {
    super();
    Object.assign(this, { ownerDocument, selectors, parent });
  }

  matches(selector) { return selector.split(', ').some(part => this.selectors.includes(part)); }
  closest(selector) { return this.matches(selector) ? this : this.parent?.closest(selector) ?? null; }
  contains(control) { return control === this || (control?.parent && this.contains(control.parent)); }
}

function inputFixture(mock, options = {}) {
  mock.timers.enable({ apis: ['setTimeout', 'Date'] });
  mock.method(performance, 'now', () => Date.now());
  const doc = new EventTarget();
  const win = new EventTarget();
  const stage = new Control(doc, ['#view']);
  let focused = true;
  let blockingControl = null;
  Object.assign(doc, {
    defaultView: win,
    activeElement: stage,
    hidden: false,
    hasFocus: () => focused,
    querySelector: selector => blockingControl?.closest(selector),
  });
  const commands = [];
  const moves = [];
  const modes = [];
  const macros = new Map();
  const input = new GameInput({
    stage, macros,
    move: dir => moves.push(dir),
    tickLag: () => .5,
    runMacro: (command, key) => commands.push([command, key]),
    onMode: mode => modes.push(mode),
    ...options,
  });

  function key(type, code, attributes = {}, target = doc.activeElement) {
    const event = new Event(type, { cancelable: true });
    Object.assign(event, {
      code,
      key: code.startsWith('Key') ? code.slice(3).toLowerCase() : code,
      composedPath: () => [target, doc, win],
      ...attributes,
    });
    win.dispatchEvent(event);
    return event;
  }

  function focus(target) {
    const event = Object.assign(new Event('focusout'), { relatedTarget: target });
    doc.dispatchEvent(event);
    doc.activeElement = target;
    dispatchFrom('focusin', target);
  }

  function dispatchFrom(type, target) {
    const event = new Event(type);
    Object.defineProperty(event, 'target', { value: target });
    Object.defineProperty(event, 'composedPath', { value: () => [target, doc] });
    doc.dispatchEvent(event);
  }

  return {
    doc, stage, input, macros, moves, modes, commands, focus, dispatchFrom,
    down: (code, attrs, target) => key('keydown', code, attrs, target),
    up: (code, attrs) => key('keyup', code, attrs),
    blur: () => { focused = false; win.dispatchEvent(new Event('blur')); },
    restore: () => { focused = true; win.dispatchEvent(new Event('focus')); },
    hide: hidden => { doc.hidden = hidden; doc.dispatchEvent(new Event('visibilitychange')); },
    block: (control, toggleTarget) => {
      blockingControl = control;
      if (toggleTarget) dispatchFrom('toggle', toggleTarget);
      else input.refresh();
    },
  };
}

function installCatchAll({ macros, input }) {
  macros.set('ANY', { control: 'down', command: '.keydown [[*]]' });
  macros.set('ANY+UP', { control: 'up', command: '.keyup [[*]]' });
  input.refresh();
}

test('direct movement releases on chat, settings, editable controls and dialogs', ({ mock }) => {
  const { doc, input, stage, focus, block, down, up, moves, modes } = inputFixture(mock);
  const chat = new Control(doc, ['#cmd', 'input']);
  const settings = new Control(doc, ['[data-shell-control]', '#player-settings', '#player-settings[open]']);
  const settingButton = new Control(doc, ['button'], settings);
  const editor = new Control(doc, ['[contenteditable]:not([contenteditable="false"])'], stage);
  const modal = new Control(doc, ['.modal']);

  assert.equal(down('KeyW').defaultPrevented, true);
  assert.equal(down('KeyW', { repeat: true }).defaultPrevented, true);
  focus(chat);
  assert.equal(down('ArrowUp').defaultPrevented, false);
  mock.timers.tick(200);
  focus(stage);
  assert.equal(down('KeyW', { repeat: true }).defaultPrevented, false);
  up('KeyW');

  down('KeyA');
  focus(settingButton);
  assert.equal(down('ArrowLeft').defaultPrevented, false);
  mock.timers.tick(200);
  focus(stage);
  focus(editor);
  assert.equal(down('KeyS').defaultPrevented, false);
  focus(stage);

  down('KeyD');
  block(modal); // An alert can appear while the map still owns focus.
  assert.equal(down('KeyS').defaultPrevented, false);
  mock.timers.tick(200);
  block(null);
  down('KeyS');
  block(settings, settings);
  mock.timers.tick(200);
  block(null, settings);
  assert.deepEqual(moves, [1, 8, 4, 2]);
  assert.deepEqual(modes, ['map', 'chat', 'map', 'window', 'map', 'window', 'map', 'window', 'map', 'window', 'map']);
  input.dispose();
});

test('macro releases follow map-owned presses across focus and preserve keydown modifiers', ({ mock }) => {
  const fixture = inputFixture(mock);
  const { stage, doc, input, macros, focus, down, up, commands, modes } = fixture;
  installCatchAll(fixture);
  macros.set('CTRL+W', { control: 'chord', command: 'named down' });
  macros.set('CTRL+W+UP', { control: 'chord-up', command: 'named up' });
  const chatFrame = new Control(doc, ['#chat-pane iframe', 'iframe']);
  const popup = new Control(doc, ['iframe'], stage);

  down('KeyW', { ctrlKey: true });
  down('ArrowRight');
  down('ArrowRight', { repeat: true });
  focus(chatFrame);
  up('KeyW'); // Already flushed even though Ctrl and the map lost focus.
  up('ArrowRight');
  down('KeyQ');
  focus(stage);
  up('KeyQ'); // Never began on the map.
  down('KeyD');
  focus(popup);
  focus(stage);
  assert.deepEqual(commands, [
    ['named down', 'W'], ['.keydown [[*]]', 'East'],
    ['named up', 'W'], ['.keyup [[*]]', 'East'],
    ['.keydown [[*]]', 'D'], ['.keyup [[*]]', 'D'],
  ]);
  assert.deepEqual(modes, ['map', 'macros', 'chat', 'macros', 'window', 'macros']);
  input.dispose();
});

test('blur, tab hiding and disconnect cancel direct and macro holds exactly once', ({ mock }) => {
  const fixture = inputFixture(mock);
  const { input, down, up, blur, restore, hide, moves, commands, modes } = fixture;
  down('KeyW');
  hide(true);
  mock.timers.tick(600);
  down('KeyD');
  hide(false);
  down('KeyW', { repeat: true });
  down('KeyS');
  blur();
  mock.timers.tick(600);
  assert.deepEqual(moves, [1, 2]);
  restore();

  installCatchAll(fixture);
  down('KeyA');
  blur();
  hide(true);
  assert.deepEqual(commands, [['.keydown [[*]]', 'A'], ['.keyup [[*]]', 'A']]);
  restore();
  hide(false);
  up('KeyA');
  down('KeyD');
  hide(true);
  up('KeyD');
  hide(false);
  down('KeyW');
  input.dispose();
  input.dispose();
  up('KeyW');
  down('KeyS');
  assert.deepEqual(commands, [
    ['.keydown [[*]]', 'A'], ['.keyup [[*]]', 'A'],
    ['.keydown [[*]]', 'D'], ['.keyup [[*]]', 'D'],
    ['.keydown [[*]]', 'W'], ['.keyup [[*]]', 'W'],
  ]);
  assert.equal(modes.at(-1), 'window');
});

test('document.body or null activeElement still keeps Web WASD on map until chat/iframe/modal focuses', ({ mock }) => {
  const fixture = inputFixture(mock);
  const { doc, input, focus, block, down, up, moves } = fixture;
  const body = new Control(doc, ['body']);
  doc.body = body;
  const chat = new Control(doc, ['#cmd', 'input']);
  const popup = new Control(doc, ['iframe']);
  const modal = new Control(doc, ['.modal']);

  focus(body);
  assert.equal(down('KeyW').defaultPrevented, true, 'WASD must work when focus is on document.body');
  up('KeyW');
  focus(null);
  assert.equal(down('KeyD').defaultPrevented, true, 'WASD must work when activeElement is null');
  up('KeyD');
  focus(chat);
  assert.equal(down('KeyW').defaultPrevented, false, 'chat input still owns keyboard');
  focus(popup);
  assert.equal(down('KeyS').defaultPrevented, false, 'focused iframe still owns keyboard');
  focus(body);
  block(modal);
  assert.equal(down('KeyA').defaultPrevented, false, 'modal dialog still blocks map WASD');
  block(null);
  assert.equal(down('KeyA').defaultPrevented, true);
  up('KeyA');
  assert.deepEqual(moves, [1, 4, 8]);
  input.dispose();
});

test('IME flags allow map-stage hotkeys via physical code, suppress editable controls, and compositionstart cancels holds (#198-1)', ({ mock }) => {
  const fixture = inputFixture(mock);
  const { doc, input, macros, focus, down, up, moves, commands } = fixture;
  const chat = new Control(doc, ['#cmd', 'input']);
  const editor = new Control(doc, ['input']);

  // On the non-editable map stage (#view), CJK IME flags (keyCode=229 / isComposing)
  // still trigger physical WASD movement cleanly.
  down('KeyW', { key: 'Process', keyCode: 229 });
  up('KeyW');
  down('KeyA', { key: 'Process', isComposing: true });
  up('KeyA');
  assert.deepEqual(moves, [1, 8]);

  // Inside editable controls, IME flags are suppressed and release any held movement.
  down('KeyW');
  focus(chat);
  assert.equal(down('F3', { keyCode: 229 }, chat).defaultPrevented, false);
  assert.equal(down('KeyS', { isComposing: true }, editor).defaultPrevented, false);
  focus(fixture.stage);

  // Explicit compositionstart on an editable control suppresses & cancels active holds until compositionend.
  down('KeyD');
  fixture.dispatchFrom('compositionstart', editor);
  down('KeyS', {}, editor);
  mock.timers.tick(500);
  assert.deepEqual(moves, [1, 8, 1, 4]);
  doc.dispatchEvent(new Event('compositionend'));

  installCatchAll(fixture);
  // Direct macroCommand() keeps composition suppression by default unless allowComposition=true.
  assert.equal(macroCommand(macros, { code: 'KeyW', key: 'w', keyCode: 229 }, false), null);
  assert.deepEqual(macroCommand(macros, { code: 'KeyW', key: 'Process', keyCode: 229 }, false, true, true), ['.keydown [[*]]', 'W']);

  // Chinese IME active on the map triggers T, ; (Semicolon), M, O macros cleanly.
  down('KeyT', { key: 'Process', keyCode: 229 });
  up('KeyT');
  down('Semicolon', { key: '；', keyCode: 229, isComposing: true });
  up('Semicolon');
  down('KeyM', { key: 'Process', isComposing: true });
  up('KeyM');
  down('KeyO', { key: 'Process', keyCode: 229 });
  up('KeyO');
  // Pure Process with empty code is ignored rather than emitting literal "Process".
  down('', { key: 'Process', keyCode: 229 });
  assert.deepEqual(commands, [
    ['.keydown [[*]]', 'T'], ['.keyup [[*]]', 'T'],
    ['.keydown [[*]]', ';'], ['.keyup [[*]]', ';'],
    ['.keydown [[*]]', 'M'], ['.keyup [[*]]', 'M'],
    ['.keydown [[*]]', 'O'], ['.keyup [[*]]', 'O'],
  ]);
  input.dispose();
});

test('byondKeyName maps physical punctuation & numpad codes and forwards map-only popup keys (#198-1)', ({ mock }) => {
  const punctuation = [
    ['Semicolon', '；', ';'],
    ['Minus', '—', '-'],
    ['Equal', '=', '='],
    ['Backquote', '·', '`'],
    ['BracketLeft', '【', '['],
    ['BracketRight', '】', ']'],
    ['Backslash', '、', '\\'],
    ['Quote', '’', "'"],
    ['Comma', '，', ','],
    ['Period', '。', '.'],
    ['Slash', '？', '/'],
    ['NumpadAdd', '+', 'Add'],
    ['NumpadSubtract', '-', 'Subtract'],
    ['NumpadMultiply', '*', 'Multiply'],
    ['NumpadDivide', '/', 'Divide'],
    ['NumpadDecimal', '.', 'Decimal'],
    ['NumpadEnter', 'Enter', 'Return'],
  ];
  for (const [code, key, expected] of punctuation) {
    assert.equal(byondKeyName({ code, key }), expected, `${code} (${key}) -> ${expected}`);
  }

  // Blocked browser shortcuts are prevented outside editable inputs without breaking F3/F4/Ctrl+C.
  assert.equal(isBlockedBrowserShortcut({ code: 'ArrowLeft', key: 'ArrowLeft', altKey: true, ctrlKey: false, metaKey: false }), true);
  assert.equal(isBlockedBrowserShortcut({ code: 'ArrowRight', key: 'ArrowRight', altKey: true, ctrlKey: false, metaKey: false }), true);
  assert.equal(isBlockedBrowserShortcut({ code: 'Equal', key: '=', altKey: false, ctrlKey: true, metaKey: false }), true);
  assert.equal(isBlockedBrowserShortcut({ code: 'Minus', key: '-', altKey: false, ctrlKey: true, metaKey: false }), true);
  assert.equal(isBlockedBrowserShortcut({ code: 'Digit0', key: '0', altKey: false, ctrlKey: true, metaKey: false }), true);
  for (const code of ['KeyB', 'KeyD', 'KeyE', 'KeyH', 'KeyJ', 'KeyK', 'KeyL', 'KeyN', 'KeyO', 'KeyT', 'KeyU', 'KeyW']) {
    assert.equal(isBlockedBrowserShortcut({ code, key: code.slice(3).toLowerCase(), altKey: false, ctrlKey: true, metaKey: false }), true);
  }
  for (const code of ['KeyA', 'KeyQ', 'KeyV', 'KeyX', 'KeyY', 'KeyZ']) {
    assert.equal(isBlockedNonEditableShortcut({ code, key: code.slice(3).toLowerCase(), altKey: false, ctrlKey: true, metaKey: false }), true);
  }
  assert.equal(isBlockedNonEditableShortcut({ code: 'KeyC', key: 'c', altKey: false, ctrlKey: true, metaKey: false }), false);

  const fixture = inputFixture(mock);
  const { doc, input, focus, down, up, commands, moves } = fixture;
  const sideBtn = new Control(doc, ['#side', 'button']);
  const editor = new Control(doc, ['input']);
  const mapOnlyWin = new Control(doc, ['.win', '.win[data-map-only="1"]']);
  const mapOnlyInput = new Control(doc, ['input'], mapOnlyWin);

  // Blocked browser & non-editable shortcuts (including Ctrl+A / Ctrl+D) prevented on map & sidebar button, not inside arbitrary editable inputs.
  for (const [code, attrs] of [
    ['ArrowLeft', { altKey: true }],
    ['ArrowRight', { altKey: true }],
    ['Equal', { ctrlKey: true }],
    ['Minus', { ctrlKey: true }],
    ['Digit0', { ctrlKey: true }],
    ['KeyA', { ctrlKey: true }],
    ['KeyB', { ctrlKey: true }],
    ['KeyD', { ctrlKey: true }],
    ['KeyE', { ctrlKey: true }],
    ['KeyH', { ctrlKey: true }],
    ['KeyJ', { ctrlKey: true }],
    ['KeyK', { ctrlKey: true }],
    ['KeyL', { ctrlKey: true }],
    ['KeyN', { ctrlKey: true }],
    ['KeyO', { ctrlKey: true }],
    ['KeyT', { ctrlKey: true }],
    ['KeyU', { ctrlKey: true }],
    ['KeyW', { ctrlKey: true }],
  ]) {
    assert.equal(down(code, attrs).defaultPrevented, true, `map ${code} prevented`);
    up(code, attrs);
    focus(sideBtn);
    assert.equal(down(code, attrs, sideBtn).defaultPrevented, true, `side ${code} prevented`);
    up(code, attrs);
    focus(fixture.stage);
  }
  focus(editor);
  assert.equal(down('KeyA', { ctrlKey: true }, editor).defaultPrevented, false, 'Ctrl+A preserved inside editable input');
  assert.equal(down('KeyC', { ctrlKey: true }, editor).defaultPrevented, false);

  // Focusing a map-only .win popup (like AI 1984 camera) forwards movement and hotkeys to the map handler.
  focus(mapOnlyWin);
  down('KeyW', {}, mapOnlyWin);
  up('KeyW');
  assert.deepEqual(moves, [1]);
  installCatchAll(fixture);
  down('Semicolon', { key: '；', keyCode: 229 }, mapOnlyWin);
  up('Semicolon');
  assert.deepEqual(commands, [['.keydown [[*]]', ';'], ['.keyup [[*]]', ';']]);

  // Editable controls inside a map-only popup are still respected as window controls.
  focus(mapOnlyInput);
  assert.equal(down('KeyT', {}, mapOnlyInput).defaultPrevented, false);
  input.dispose();
});

test('local overrides apply to unbound direct keys and never intercept a catch-all macro', ({ mock }) => {
  const fixture = inputFixture(mock, { bindings: { KeyI: 1, KeyW: 0, ArrowLeft: 2 } });
  const { input, macros, down, up, moves, commands } = fixture;
  macros.set('I', { control: 'special', command: 'open inventory' });
  down('KeyI');
  up('KeyI');
  down('KeyW');
  down('ArrowLeft');
  up('ArrowLeft');
  down('ArrowRight');
  up('ArrowRight');
  macros.delete('I');
  down('KeyI');
  assert.deepEqual(moves, [2, 4, 1]);
  installCatchAll(fixture);
  mock.timers.tick(100);
  up('KeyI');
  down('KeyI');
  up('KeyI');
  down('KeyW');
  up('KeyW');
  down('ArrowLeft');
  up('ArrowLeft');
  assert.deepEqual(moves, [2, 4, 1]);
  assert.deepEqual(commands, [
    ['open inventory', 'I'],
    ['.keydown [[*]]', 'I'], ['.keyup [[*]]', 'I'],
    ['.keydown [[*]]', 'W'], ['.keyup [[*]]', 'W'],
    ['.keydown [[*]]', 'West'], ['.keyup [[*]]', 'West'],
  ]);
  input.dispose();
});

test('keyup-only macros and synchronous focus changes follow the original press', ({ mock }) => {
  const fixture = inputFixture(mock, {
    runMacro: (command, key) => {
      fixture.commands.push([command, key]);
      if (command === 'open dialog') fixture.block(new Control(fixture.doc, ['.modal']));
    },
  });
  const { input, macros, down, up, commands, moves } = fixture;
  macros.set('W+UP', { control: 'up', command: 'released W' });
  up('KeyW');
  down('KeyW');
  assert.deepEqual(commands, []);
  assert.deepEqual(moves, []);
  up('KeyW');

  installCatchAll(fixture);
  macros.set('T', { control: 'dialog', command: 'open dialog' });
  down('KeyT');
  up('KeyT');
  assert.deepEqual(commands, [['released W', 'W'], ['open dialog', 'T'], ['.keyup [[*]]', 'T']]);
  input.dispose();
});

test('local shortcuts see only unguarded map presses', ({ mock }) => {
  const shortcuts = [];
  const fixture = inputFixture(mock, {
    shortcut: event => { shortcuts.push(event.code); return event.code === 'F3'; },
  });
  const { doc, input, stage, down, up, commands } = fixture;
  installCatchAll(fixture);
  const editor = new Control(doc, ['input'], stage);
  assert.equal(down('F3', {}, editor).defaultPrevented, false);
  assert.equal(down('F3', { isComposing: true }, editor).defaultPrevented, false);
  assert.equal(down('F3').defaultPrevented, true);
  down('F3', { repeat: true });
  up('F3');
  assert.deepEqual(shortcuts, ['F3']);
  assert.deepEqual(commands, []);
  input.dispose();
});

test('F1-F12 macros fire from sidebar/chat focus and browser shortcuts F1-F12 & Ctrl+F/G/P/R/S are prevented in-game', ({ mock }) => {
  const fixture = inputFixture(mock);
  const { doc, input, focus, down, up, commands } = fixture;
  installCatchAll(fixture);
  const chat = new Control(doc, ['#cmd', 'input']);
  const sideBtn = new Control(doc, ['#side', 'button']);

  // F3 and F5 on map without matching explicit macros still prevent default & run ANY macro.
  assert.equal(down('F5').defaultPrevented, true);
  up('F5');
  // Ctrl+F/G/P/R/S prevented on map & chat; Ctrl+C preserved in chat.
  for (const code of ['KeyF', 'KeyG', 'KeyP', 'KeyR', 'KeyS']) {
    assert.equal(down(code, { ctrlKey: true }).defaultPrevented, true, `map ${code} must be prevented`);
    up(code, { ctrlKey: true });
  }

  commands.length = 0;
  focus(chat);
  assert.equal(down('F3', {}, chat).defaultPrevented, true);
  up('F3');
  assert.deepEqual(commands, [['.keydown [[*]]', 'F3'], ['.keyup [[*]]', 'F3']]);
  assert.equal(down('KeyS', { ctrlKey: true }, chat).defaultPrevented, true);
  assert.equal(down('KeyC', { ctrlKey: true }, chat).defaultPrevented, false);

  commands.length = 0;
  focus(sideBtn);
  assert.equal(down('F4', {}, sideBtn).defaultPrevented, true);
  up('F4');
  assert.deepEqual(commands, [['.keydown [[*]]', 'F4'], ['.keyup [[*]]', 'F4']]);
  input.dispose();
});

test('direct repeats fall between server cutoffs after an immediate press', ({ mock }) => {
  mock.timers.enable({ apis: ['setTimeout', 'Date'] });
  mock.method(performance, 'now', () => Date.now());
  const phase = Date.now();
  const sent = [];
  const held = new HeldMovement(() => sent.push(Date.now() - phase), () => .5, undefined, () => phase);
  mock.timers.tick(49);
  held.press('ArrowRight');
  mock.timers.tick(26);
  mock.timers.tick(50);
  mock.timers.tick(50);
  held.release('ArrowRight');
  assert.deepEqual(sent, [49, 75, 125, 175]);
});

test('a straight glide carries unfinished travel across early steps and settles on release', async () => {
  const { stepGlide } = await import('../dist/movement-glide.js');
  const { glideAt } = await import('../dist/view.js');
  const a = stepGlide(undefined, 1, 0, 150, 50, 0);
  assert.deepEqual(glideAt(a, 0), [32, 0]);
  assert.equal(a.ms, 162.5); // quarter-tick initial reserve
  const b = stepGlide(a, 1, 0, 150, 50, 130);
  assert.ok(Math.abs(glideAt(b, 130)[0] - 32 - glideAt(a, 130)[0]) < 1e-10);
  assert(b.ms > 150);
  const c = stepGlide(b, -1, 0, 150, 50, 270);
  assert.equal(c.interval, 150);
  assert.ok(Math.abs(glideAt(c, 270)[0] + 32 - glideAt(b, 270)[0]) < 1e-10);
  assert.deepEqual(glideAt(c, 520), [0, 0]);
});

test('a tick of arrival jitter causes fewer visual hitches over a ten-second walk', async () => {
  const { stepGlide } = await import('../dist/movement-glide.js');
  const { glideAt } = await import('../dist/view.js');
  const { movementMetrics } = await import('./movement-metrics.mjs');
  // 150 ms steps on a 50 ms world. Delay every eighth update by one tick.
  function measure(buffered) {
    let glide, x = 0, next = 0;
    const frames = [];
    for (let frame = 0; frame < 1200; ++frame) {
      const now = frame * 1000 / 120;
      if (now >= next) {
        const residual = glideAt(glide, next)[0];
        glide = buffered ? stepGlide(glide, 1, 0, 150, 50, next)
          : { ox: Math.min(32, residual + 32), oy: 0, ms: 150, t0: next };
        ++x;
        next = x * 150 + (x % 8 === 0 ? 50 : 0);
      }
      frames.push({ now, camera: x * 32 - glideAt(glide, now)[0] });
    }
    return movementMetrics(frames);
  }
  const before = measure(false), after = measure(true);
  assert(after.slowFrames < before.slowFrames);
  assert(after.velocitySD < before.velocitySD);
});
test('Alt walking accepts all four physical directions before or after Alt and stops on focus changes', ({ mock }) => {
  const f = inputFixture(mock);
  for (const alt of ['AltLeft', 'AltRight']) {
    f.down(alt, { key: 'Alt', altKey: true });
    for (const [key, dir] of [['A',8], ['S',2], ['W',1], ['D',4]]) {
      const attrs = { altKey: true, key: key === 'A' ? 'Dead' : 'Process', keyCode: 229 };
      const before = f.moves.length;
      assert.ok(f.down('Key'+key, attrs).defaultPrevented, alt+'+'+key);
      f.down('Key'+key, { ...attrs, repeat: true });
      mock.timers.tick(100);
      assert.deepEqual(f.moves.slice(before), [dir, dir]);
      f.up('Key'+key, { altKey: true });
    }
    f.up(alt, { key: 'Alt' });
  }
  f.down('KeyA');
  f.down('AltLeft', { key: 'Alt', altKey: true });
  f.down('KeyS', { altKey: true });
  mock.timers.tick(100);
  assert.equal(f.moves.at(-1), 10);
  f.up('AltLeft', { key: 'Alt' });
  f.up('KeyA');
  mock.timers.tick(100);
  assert.equal(f.moves.at(-1), 2);
  f.focus(new Control(f.doc, ['#cmd','input']));
  const last = f.moves.length;
  f.down('KeyA', { altKey: true });
  mock.timers.tick(200);
  f.focus(f.stage);
  for (const mods of [{ ctrlKey: true }, { metaKey: true }, { getModifierState: k => k === 'AltGraph' }]) {
    f.down('KeyA', { altKey: true, ...mods });
    f.up('KeyA');
  }
  f.down('ArrowLeft', { altKey: true });
  assert.equal(f.moves.length, last);
  f.input.dispose();
});

test('walk button and physical Alt own one macro pair, including modifier-first release', ({ mock }) => {
  const status = [];
  const f = inputFixture(mock, { onWalk: active => status.push(active) });
  installCatchAll(f);
  f.input.toggleWalk();
  f.down('KeyS');
  f.down('AltLeft', { altKey: true, key: 'Alt' });
  f.up('KeyS', { altKey: true });
  f.input.toggleWalk();
  f.down('KeyA', { altKey: true, key: 'Dead' });
  f.up('AltLeft', { key: 'Alt' });
  f.up('KeyA');
  assert.deepEqual(f.commands.map(([cmd,k]) => cmd.split(' ')[0]+' '+k),
    ['.keydown Alt','.keydown S','.keyup S','.keydown A','.keyup Alt','.keyup A']);
  assert.deepEqual(status, [true,false]);
  f.macros.set('ALT+S', { control: 'special', command: 'custom' });
  f.macros.set('ALT+S+UP', { control: 'special', command: 'custom-up' });
  f.input.toggleWalk();
  f.down('KeyS');
  f.blur();
  f.up('KeyS');
  f.input.toggleWalk();
  assert.deepEqual(f.commands.slice(-4), [['.keydown [[*]]','Alt'],['custom','S'],['.keyup [[*]]','Alt'],['custom-up','S']]);
  assert.deepEqual(status, [true,false,true,false]);
  assert.deepEqual(f.moves, []);
  f.input.dispose();
});

test('a TGUI Alt hold belongs to one focused frame and ends on input boundaries', ({ mock }) => {
  const status = [];
  const f = inputFixture(mock, { onWalk: active => status.push(active) });
  installCatchAll(f);
  const a = new Control(f.doc, ['iframe']);
  const b = new Control(f.doc, ['iframe']);
  const press = () => f.input.setFrameWalk(a, true);
  press();
  assert.deepEqual(status, []);
  f.focus(a);
  press();
  press();
  f.focus(b);
  f.input.setFrameWalk(b, true);
  f.input.setFrameWalk(a, false);
  assert.deepEqual(status, [true, false, true]);
  f.blur();
  f.input.setFrameWalk(b, false);
  f.restore();
  f.focus(a);
  press();
  f.hide(true);
  press();
  f.hide(false);
  press();
  f.block(new Control(f.doc, ['.modal']));
  press();
  f.block(null);
  press();
  f.input.dispose();
  press();
  assert.deepEqual(status, Array.from({ length: 5 }, () => [true, false]).flat());
  assert.deepEqual(f.commands, status.map(on => [on ? '.keydown [[*]]' : '.keyup [[*]]', 'Alt']));
  assert.deepEqual(f.moves, []);
});


test('returning to the map with Alt held re-establishes one modifier for WASD', ({ mock }) => {
  const f = inputFixture(mock);
  installCatchAll(f);
  const frame = new Control(f.doc, ['iframe']);
  f.focus(frame);
  f.input.setFrameWalk(frame, true);
  f.focus(f.stage);
  f.down('KeyA', { altKey: true });
  f.up('KeyA', { altKey: true });
  f.down('KeyS', { altKey: true });
  f.up('AltRight', { key: 'Alt' });
  f.up('KeyS');
  assert.deepEqual(f.commands.map(([cmd, key]) => cmd.split(' ')[0] + ' ' + key), [
    '.keydown Alt', '.keyup Alt', '.keydown Alt', '.keydown A', '.keyup A', '.keydown S', '.keyup Alt', '.keyup S',
  ]);
  f.input.dispose();
});

test('GameInput self-heals stuck composing on detached input and never preventDefaults bare Shift/Ctrl (#241)', ({ mock }) => {
  const f = inputFixture(mock);
  const { doc, stage, macros, focus, dispatchFrom, down, up, moves, commands } = f;
  const editor = new Control(doc, ['input']);

  // Non-editable compositionstart on stage must NOT lock up map movement.
  dispatchFrom('compositionstart', stage);
  down('KeyW');
  up('KeyW');
  assert.deepEqual(moves, [1]);

  // Simulate an editable input removed mid-composition (no compositionend or focusout fired).
  focus(editor);
  dispatchFrom('compositionstart', editor);
  editor.isConnected = false;
  doc.activeElement = stage;
  // Next map keydown must self-heal composing and move cleanly instead of permanently locking up.
  down('KeyD');
  up('KeyD');
  assert.deepEqual(moves, [1, 4]);

  // Bare Shift and Ctrl macros still run, but must NEVER call e.preventDefault() so Windows IME
  // Shift / Ctrl+Shift language mode toggles keep working.
  macros.set('SHIFT', { control: 'map', command: '.winset :map.right-click=true' });
  macros.set('SHIFT+UP', { control: 'map', command: '.winset :map.right-click=false' });
  installCatchAll(f);

  const shiftEv = down('ShiftLeft', { key: 'Shift', shiftKey: true });
  assert.equal(shiftEv.defaultPrevented, false);
  up('ShiftLeft', { key: 'Shift', shiftKey: false });

  const shiftImeEv = down('ShiftRight', { key: 'Process', keyCode: 229, shiftKey: true });
  assert.equal(shiftImeEv.defaultPrevented, false);
  up('ShiftRight', { key: 'Shift', shiftKey: false });

  const ctrlEv = down('ControlLeft', { key: 'Control', ctrlKey: true });
  assert.equal(ctrlEv.defaultPrevented, false);
  up('ControlLeft', { key: 'Control', ctrlKey: false });

  // Normal map hotkeys still call preventDefault().
  const wEv = down('KeyW', { key: 'w' });
  assert.equal(wEv.defaultPrevented, true);
  up('KeyW', { key: 'w' });

  assert.deepEqual(commands.slice(0, 6), [
    ['.winset :map.right-click=true', 'Shift'],
    ['.winset :map.right-click=false', 'Shift'],
    ['.winset :map.right-click=true', 'Shift'],
    ['.winset :map.right-click=false', 'Shift'],
    ['.keydown [[*]]', 'Ctrl'],
    ['.keyup [[*]]', 'Ctrl'],
  ]);
  f.input.dispose();
});

function skinMacros(...elems) {
  return activeSkinMacros(loadSkinMacros({
    windows: { main: { elems: [{ id: 'main', type: 'MAIN', 'is-default': 'true', macro: 'keys' }] } },
    macros: { keys: { elems: elems.map(([name, command]) => ({ name, command })) } },
  }));
}

test('macro modifiers match in any order and keep the release suffix', () => {
  const event = (code, mods = '') => ({ code, key: '', altKey: mods.includes('a'), ctrlKey: mods.includes('c'), shiftKey: mods.includes('s') });
  for (const name of ['CTRL+ALT+X', 'ALT+CTRL+X', 'Ctrl+Alt+x']) {
    assert.deepEqual(macroCommand(skinMacros([name, 'go']), event('KeyX', 'ac'), false), ['go', 'X'], name);
  }
  assert.deepEqual(macroCommand(skinMacros(['SHIFT+CTRL+ALT+X+UP', 'go']), event('KeyX', 'acs'), true), ['go', 'X']);
  assert.equal(macroCommand(skinMacros(['SHIFT+CTRL+X', 'go']), event('KeyX', 'c'), false), null);
  // A modifier can be the key itself.
  assert.deepEqual(macroCommand(skinMacros(['SHIFT+UP', 'go']), event('ShiftLeft', 's'), true), ['go', 'Shift']);
  assert.deepEqual([...skinMacros(['+', 'a'], ['CTRL++', 'b'], ['Any+UP', 'c'], ['Shift+Alt', 'd']).keys()], ['+', 'CTRL++', 'ANY+UP', 'SHIFT+ALT']);
});

test('+REP macros fire at once and repeat every tick until release', ({ mock }) => {
  const { input, down, up, commands, moves } = inputFixture(mock, {
    macros: skinMacros(['Space+REP', 'fire'], ['Space+UP', 'stop'], ['F', 'once'], ['F+REP', 'never']),
  });
  down('Space');
  down('Space', { repeat: true }); // The OS repeat rate does not matter.
  assert.deepEqual(commands.splice(0), [['fire', 'Space']]);
  mock.timers.tick(50);
  mock.timers.tick(50);
  assert.deepEqual(commands.splice(0), [['fire', 'Space'], ['fire', 'Space']]);
  up('Space');
  mock.timers.tick(200);
  assert.deepEqual(commands.splice(0), [['stop', 'Space']]);
  down('KeyF');
  mock.timers.tick(200);
  assert.deepEqual(commands.splice(0), [['once', 'F']]);
  up('KeyF');
  down('Space');
  input.resetRound();
  commands.length = 0;
  mock.timers.tick(200);
  assert.deepEqual(commands, []);
  assert.deepEqual(moves, []);
  input.dispose();
});

test('+REP macros bound to a direction walk like the arrow keys', ({ mock }) => {
  const { input, down, up, commands, moves } = inputFixture(mock, {
    macros: skinMacros(['W+REP', '.north'], ['W+UP', 'stopped'], ['E+REP', '".NorthEast"'], ['Q+REP', '.north\\nsay hi']),
  });
  down('KeyW');
  mock.timers.tick(50);
  assert.deepEqual(moves.splice(0), [1, 1]);
  down('KeyD'); // An unbound movement key joins in.
  assert.deepEqual(moves.splice(0), [5]);
  up('KeyD');
  up('KeyW');
  assert.deepEqual(commands.splice(0), [['stopped', 'W']]);
  down('KeyE');
  assert.deepEqual(moves.splice(0), [5]);
  up('KeyE');
  mock.timers.tick(200);
  assert.deepEqual(moves, []);
  down('KeyQ');
  assert.deepEqual(commands, [['.north\\nsay hi', 'Q']]);
  assert.deepEqual(moves, []);
  input.dispose();
});

test('+REP direction and command macros work alongside Any/Any+UP and cancel opposite axes', ({ mock }) => {
  const { doc, input, down, up, block, commands, moves } = inputFixture(mock, {
    macros: skinMacros(
      ['Any', '.keydown [[*]]'],
      ['Any+UP', '.keyup [[*]]'],
      ['W+REP', '.north'],
      ['A+REP', '.west'],
      ['D+REP', '.east'],
      ['Space+REP', 'fire'],
    ),
  });
  assert.equal(input.gameMode, 'macros');

  down('KeyW');
  assert.equal(input.movementDirection, 1);
  mock.timers.tick(50);
  assert.deepEqual(moves.splice(0), [1, 1]);

  // Opposite axes cancel out in both HeldMovement and GameInput.movementDirection.
  down('KeyA');
  assert.equal(input.movementDirection, 0); // diagonal NW is not a single cardinal direction
  down('KeyD');
  assert.equal(input.movementDirection, 1); // W + A + D cancels A/D -> North
  assert.deepEqual(moves.splice(0), [9, 1]);
  up('KeyA');
  up('KeyD');
  up('KeyW');
  assert.equal(input.movementDirection, 0);

  // Unbound movement keys still go through Any/Any+UP instead of fallback HeldMovement.
  down('ArrowDown');
  up('ArrowDown');
  assert.deepEqual(moves, []);
  assert.deepEqual(commands.splice(0), [
    ['.keyup [[*]]', 'A'],
    ['.keyup [[*]]', 'D'],
    ['.keyup [[*]]', 'W'],
    ['.keydown [[*]]', 'South'],
    ['.keyup [[*]]', 'South'],
  ]);

  // Non-direction +REP macros repeat in macros mode and stop if a blocking modal appears.
  const modal = new Control(doc, ['.modal']);
  down('Space');
  mock.timers.tick(50);
  assert.deepEqual(commands.splice(0), [['fire', 'Space'], ['fire', 'Space']]);
  block(modal);
  mock.timers.tick(150);
  assert.deepEqual(commands, [['.keyup [[*]]', 'Space']]);
  input.dispose();
});
