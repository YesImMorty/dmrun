import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { JSDOM } from 'jsdom';

test('game buttons that do not fit move into a menu in the game order', async t => {
  const { window } = new JSDOM(readFileSync(new URL('../index.html', import.meta.url), 'utf8'));
  for (const [name, value] of [['window', window], ['document', window.document], ['innerWidth', 1440], ['innerHeight', 900]]) {
    const before = Object.getOwnPropertyDescriptor(globalThis, name);
    Object.defineProperty(globalThis, name, { configurable: true, writable: true, value });
    t.after(() => before ? Object.defineProperty(globalThis, name, before) : delete globalThis[name]);
  }
  const doc = window.document;
  const bar = doc.getElementById('skin-actions'), more = doc.getElementById('skin-more');
  const width = 60;
  let room = 200;
  const shown = () => [...bar.children].filter(button => !button.hidden);
  Object.defineProperty(bar, 'scrollWidth', { get: () => shown().length * width });
  Object.defineProperty(bar.parentElement, 'clientWidth', { get: () => room });
  bar.getBoundingClientRect = () => ({ right: room });
  const ran = [];
  const buttons = names => bar.replaceChildren(...names.map((name, i) => {
    const button = doc.createElement('button');
    button.textContent = name;
    button.setAttribute('aria-pressed', String(name === 'Карта'));
    button.onclick = () => ran.push(name);
    button.getBoundingClientRect = () => ({ right: (i + 1) * width });
    return button;
  }));
  const names = list => list.map(node => node.textContent);
  const rows = () => [...doc.querySelectorAll('.map-context button')];
  const press = key => {
    const event = new window.KeyboardEvent('keydown', { key, bubbles: true, cancelable: true });
    doc.activeElement.dispatchEvent(event);
    return event.defaultPrevented;
  };

  const { skinActionRow } = await import('../dist/skin-action-row.js');
  let returned = 0;
  const fit = skinActionRow(bar, more, () => returned++);

  fit();
  assert.equal(more.hidden, true);
  buttons(['Меню', 'Правила', 'Форум']);
  fit();
  assert.equal(more.hidden, true);

  buttons(['Меню', 'Правила', 'Форум', 'Вики', 'Карта']);
  fit();
  assert.equal(more.hidden, false);
  assert.deepEqual(names(shown()), ['Меню', 'Правила', 'Форум']);
  more.click();
  assert.equal(more.getAttribute('aria-expanded'), 'true');
  assert.deepEqual(names(rows()), ['Вики', 'Карта']);
  assert.deepEqual(rows().map(row => row.getAttribute('aria-pressed')), [null, 'true']);
  rows()[1].click();
  assert.deepEqual(ran, ['Карта']);
  assert.equal(returned, 1);
  assert.equal(rows().length, 0);
  assert.equal(more.getAttribute('aria-expanded'), 'false');

  more.click();
  for (const [key, at] of [['ArrowDown', 1], ['ArrowDown', 0], ['ArrowUp', 1], ['Home', 0], ['End', 1]]) {
    assert.equal(press(key), true);
    assert.equal(doc.activeElement, rows()[at], key);
  }
  buttons(['Меню', 'Правила', 'Форум', 'Discord', 'Вики', 'Карта']);
  fit();
  assert.deepEqual(names(rows()), ['Discord', 'Вики', 'Карта'], 'the open menu follows the skin');
  assert.equal(doc.activeElement, rows()[1]);
  assert.equal(press('Escape'), true);
  assert.equal(rows().length, 0);
  assert.equal(doc.activeElement, more);

  more.click();
  doc.body.dispatchEvent(new window.Event('pointerdown', { bubbles: true }));
  assert.equal(rows().length, 0);
  assert.equal(more.getAttribute('aria-expanded'), 'false');

  more.click();
  room = 1000;
  fit();
  assert.equal(more.hidden, true);
  assert.equal(rows().length, 0);
  assert.equal(shown().length, 6);
});
