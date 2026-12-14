import assert from 'node:assert/strict';
import { test } from 'node:test';
import { FloatingWindowManager } from '../dist/window-manager.js';
import { SkinWindows } from '../dist/skin-windows.js';

test('showing a clone fires its input focus command and blur uses the current command', (t) => {
  const { mock } = t;
  mock.timers.enable({ apis: ['setTimeout'] });
  class Element extends EventTarget {
    style = {};
    dataset = {};
    children = [];
    parent = null;
    get ownerDocument() { return document; }
    contains(node) { return node === this || this.children.some(child => child.contains(node)); }
    get isConnected() { return this === document.body || Boolean(this.parent?.isConnected); }
    append(...children) {
      for (const child of children) {
        child.parent = this;
        this.children.push(child);
      }
    }
    remove() {
      this.parent.children = this.parent.children.filter(child => child !== this);
      this.parent = null;
    }
    setAttribute() {}
  }
  class Button extends Element {}
  class Input extends Element {
    value = '';
    focus() {
      if (document.activeElement === this) return;
      document.activeElement?.blur();
      document.activeElement = this;
      this.dispatchEvent(new Event('focus'));
    }
    blur() {
      if (document.activeElement !== this) return;
      document.activeElement = null;
      this.dispatchEvent(new Event('blur'));
    }
  }
  const document = {
    activeElement: null,
    body: new Element(),
    querySelector: selector => {
      assert.equal(selector, '#btn-center-windows svg');
      return null; // A skin can be used without the shell's toolbar.
    },
    createElement: tag => tag === 'input' ? new Input() : tag === 'button' ? new Button() : new Element(),
  };
  const globals = { document, HTMLInputElement: Input, HTMLButtonElement: Button };
  const before = new Map(Object.keys(globals).map(key => [key, Object.getOwnPropertyDescriptor(globalThis, key)]));
  Object.assign(globalThis, globals);
  t.after(() => {
    for (const [key, descriptor] of before) {
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else delete globalThis[key];
    }
  });

  const commands = [];
  const manager = new FloatingWindowManager({ width: 800, height: 600 });
  const windows = new SkinWindows({ windows: { tplwin: { elems: [
    { id: 'tplwin', type: 'MAIN', 'is-visible': 'true', macro: 'base_macro', menu: 'menu', 'can-resize': 'false' },
    { id: 'tplwin.editor', type: 'INPUT', 'on-focus': 'template_focus', 'on-blur': 'template_blur' },
  ] } } }, command => commands.push(command), manager);

  windows.set('tplwin.editor', { 'on-focus': 'original_focus' });
  assert.equal(windows.clone('tplwin', 'cloned1'), true);
  assert.equal(windows.get('cloned1', 'is-visible'), 'false');
  assert.equal(windows.get('cloned1', 'macro'), 'base_macro');
  assert.equal(windows.get('cloned1', 'menu'), 'menu');
  assert.equal(windows.get('cloned1', 'can-resize'), 'false');
  assert.equal(windows.clone('tplwin', 'TplWin'), true);
  assert.equal(windows.get('tplwin', 'is-visible'), 'true');
  windows.set('cloned1.editor', { focus: 'true' });
  mock.timers.tick(1);
  assert.deepEqual(commands, []);
  assert.equal(windows.get('cloned1.editor', 'focus'), 'false');

  windows.set('cloned1', { 'is-visible': 'true' });
  mock.timers.tick(1);
  assert.equal(windows.get('cloned1.editor', 'focus'), 'true');
  assert.deepEqual(commands, ['template_focus']);

  assert.equal(manager.activeId, 'skin:cloned1');
  const input = document.activeElement;
  const key = fields => input.dispatchEvent(Object.assign(new Event('keydown', { cancelable: true }), {
    key: 'Enter', ...fields,
  }));
  input.value = '中文';
  input.dispatchEvent(new Event('compositionstart'));
  key();
  assert.equal(input.value, '中文');
  input.dispatchEvent(new Event('compositionend'));
  key({ keyCode: 229 });
  assert.equal(input.value, '中文');
  key({ repeat: true });
  assert.equal(input.value, '中文');
  key();
  assert.equal(input.value, '');
  assert.equal(commands.pop(), '中文');

  windows.set('cloned1', { pos: '2000,800', size: '510x430' });
  assert.deepEqual(manager.getBounds('skin:cloned1'), { x: 288, y: 132, width: 512, height: 468 });
  manager.setViewport({ width: 300, height: 200, top: 40 });
  assert.deepEqual(manager.getBounds('skin:cloned1'), { x: 0, y: 40, width: 300, height: 160 });
  manager.setViewport({ width: 800, height: 600 });
  assert.deepEqual(manager.getBounds('skin:cloned1'), { x: 288, y: 132, width: 512, height: 468 });

  windows.set('cloned1.editor', { 'on-blur': 'clone_blur' });
  document.activeElement.blur();
  assert.equal(windows.get('cloned1.editor', 'focus'), 'false');
  assert.deepEqual(commands, ['template_focus', 'clone_blur']);
  assert.equal(windows.get('tplwin.editor', 'on-focus'), 'original_focus');
  assert.equal(windows.get('tplwin.editor', 'on-blur'), 'template_blur');

  for (const parent of ['NoNe', 'NuLl', '']) {
    windows.set('cloned1.editor', { focus: 'true', text: 'stale' });
    const box = document.body.children[0];
    const child = box.children[1].children[0];
    assert.equal(windows.set('CLONED1', { parent, 'is-visible': 'true' }), true);
    assert.equal(box.isConnected, false);
    assert.equal(child.isConnected, false);
    mock.timers.tick(1);
    assert.equal(document.activeElement, null, 'removed controls must not take queued focus');
    assert.equal(windows.has('cloned1'), false);
    assert.equal(windows.has('cloned1.editor'), false);
    assert.equal(windows.has('tplwin.editor'), true);
    assert.equal(windows.clone('tplwin', 'cloned1'), true);
    assert.equal(windows.get('cloned1.editor', 'on-blur'), 'template_blur');
    assert.equal(windows.get('cloned1.editor', 'text'), '');
    windows.set('cloned1', { 'is-visible': 'TRUE' });
  }
  assert.equal(windows.destroy('tplwin'), false);
  assert.equal(windows.destroy('cloned1.cloned1'), true);
  assert.equal(document.body.children.length, 0);
  assert.equal(manager.activeId, undefined);
});

test('a clone detached before it opens drops the queued control changes', () => {
  const windows = new SkinWindows({ windows: { tpl: { elems: [
    { id: 'tpl', type: 'MAIN' },
    { id: 'label', type: 'LABEL', text: 'template' },
  ] } } }, () => {});
  windows.clone('tpl', 'clone');
  windows.set('clone.label', { text: 'pending' });
  windows.set('clone', { parent: 'null' });
  assert.equal(windows.get('clone.label', 'text'), undefined);
  windows.clone('tpl', 'clone');
  assert.equal(windows.get('clone.label', 'text'), 'template');
});
