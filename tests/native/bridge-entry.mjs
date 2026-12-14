// Exercise the built browser's connection notices without a renderer.
import assert from 'node:assert/strict';
import { test } from 'node:test';

async function page(scenario, t) {
  const elements = new Map();
  const element = id => {
    if (!elements.has(id)) {
      const classes = new Set();
      elements.set(id, {
        textContent: '',
        dataset: {},
        classList: {
          toggle(name, enabled) { if (enabled) classes.add(name); else classes.delete(name); },
          contains: name => classes.has(name),
        },
        setAttribute(name, value) { this[name] = value; },
        set innerHTML(_) { throw new Error('unexpected HTML sink'); },
      });
    }
    return elements.get(id);
  };
  element('toast-message').prepend = child => elements.set(child.id, child);
  globalThis.document = {
    documentElement: element('root'),
    getElementById: id => id === 'last-frame-note' ? elements.get(id) ?? null : element(id),
    createElement: tag => ({ tagName: tag.toUpperCase(), dataset: {} }),
  };
  const timers = t.mock.method(globalThis, 'setTimeout', () => 0);
  t.mock.method(globalThis, 'setInterval', () => 0);
  const fetches = t.mock.method(globalThis, 'fetch', async () => Response.json({ boot: 1 }));
  const shell = await import(`../../client/dist/shell.js?case=${scenario}`);
  const name = 'BridgeFixture';
  shell.connection(name, 'connecting');
  return { element, shell, name, timers, fetches, frame: shell.trackWorldEntry(name) };
}

test('upstream ban stays visible as plain text after close, with manual retry', async t => {
  const { element, shell, name, timers, fetches, frame } = await page('denied', t);
  const pending = element('conn-text').textContent;
  for (const kind of ['bridge_login', 'cache_scope', 'verbs', 'view', 'denied']) frame(kind);
  assert.equal(element('conn-text').textContent, pending);
  const message = 'Banned by host: <img onerror="x"> 房间已关闭。';
  shell.nameRefused(name, 'world_ban', message);
  shell.connection(name, 'disconnected');
  assert.equal(element('toast-text').textContent, message);
  assert.equal(element('root').classList.contains('dm-last-frame'), false);
  assert.ok(element('toast').classList.contains('on'));
  assert.equal(element('conn').className, 'dot bad');
  assert.equal(element('toast-action').hidden, false);
  assert.equal(typeof element('toast-action').onclick, 'function');
  assert.equal(fetches.mock.callCount(), 0);
  assert.equal(timers.mock.callCount(), 0);
});

test('missing Hub certificate ends login with a reason and manual retry', async t => {
  const { element, shell, name, timers, frame } = await page('certificate', t);
  frame('cache_scope');
  shell.nameRefused(name, 'hub_certificate_required');
  shell.connection(name, 'disconnected');
  assert.match(element('toast-text').textContent, /BYOND Hub/);
  assert.equal(element('conn').className, 'dot bad');
  assert.equal(typeof element('toast-action').onclick, 'function');
  assert.equal(timers.mock.callCount(), 0);
});

test('a game declining client.New leaves a manual reconnect action', async t => {
  const { element, shell, name, timers, frame } = await page('client-new', t);
  frame('world_cache_scope');
  shell.nameRefused(name, 'client_new');
  shell.connection(name, 'disconnected');
  assert.match(element('toast-text').textContent, /游戏服务器拒绝|game server denied/);
  assert.equal(typeof element('toast-action').onclick, 'function');
  assert.equal(timers.mock.callCount(), 0);
});

for (const [route, kinds] of [['gateway', ['cache_scope', 'bridge_entered']], ['direct', ['world_cache_scope', 'view']]]) {
  test(`${route} entry confirms once and ordinary disconnect still schedules retry`, async t => {
    const { element, shell, name, timers, fetches, frame } = await page(route, t);
    for (const kind of [...kinds, ...kinds]) frame(kind);
    assert.equal(element('conn').className, 'dot ok');
    assert.equal(fetches.mock.callCount(), 1);
    const beforeClose = timers.mock.callCount(); // Entry already scheduled the HTTP probe timeout.
    shell.connection(name, 'disconnected');
    assert.ok(element('root').classList.contains('dm-last-frame'));
    assert.match(element('last-frame-note').textContent, /非实时|Not live/);
    assert.equal(timers.mock.callCount(), beforeClose + 1);
    assert.equal(timers.mock.calls.at(-1).arguments[1], 3000);
  });
}
