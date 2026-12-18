import assert from 'node:assert/strict';
import { test } from 'node:test';
import { deflateSync } from 'node:zlib';
import { MapCursor, normalizeCursorSpec } from '../dist/map-cursor.js';

function cursorFrame(icon, dimensions = {}) {
  return { url: `/${icon}.png`, width: 32, height: 32, sourceWidth: 32, sourceHeight: 32, ...dimensions };
}

test('cursor specs preserve explicit empty states and normalize paths and optional hotspots', () => {
  assert.deepEqual(normalizeCursorSpec('  icons\\target #1.dmi  '), { icon: 'icons/target #1.dmi' });
  assert.deepEqual(normalizeCursorSpec({ icon: 'admin.dmi', state: '', hotspotX: 0, hotspotY: -2.8 }), {
    icon: 'admin.dmi', state: '', hotspotX: 0, hotspotY: -2.8,
  });
  assert.deepEqual(normalizeCursorSpec({ icon: 'target.dmi', state: ' All ', hotspotX: NaN, hotspotY: '7' }), {
    icon: 'target.dmi', state: ' All ',
  });
  for (const value of [undefined, null, '', '  ', 0, {}, { icon: null }, '/rsc/a.dmi', '../a.dmi', 'https://a/dmi']) {
    assert.equal(normalizeCursorSpec(value), null);
  }
});

test('cursor CSS scales and clamps hotspots and escapes the quoted URL', async () => {
  const css = [];
  const cursor = new MapCursor(value => css.push(value), {
    maxSize: 32,
    load: async (_icon, _state, limit) => {
      assert.equal(limit, 32);
      return cursorFrame('aim', {
        url: '/a"b\\c.png', sourceWidth: 64, sourceHeight: 32, height: 16, hotspotY: 12,
      });
    },
  });
  await cursor.set({ icon: 'aim.dmi', hotspotX: 999 });
  assert.equal(css.at(-1), 'url("/a\\22 b\\5c c.png") 31 6, auto');
  await cursor.set({ icon: 'aim.dmi', hotspotX: 15.9, hotspotY: -4 });
  assert.equal(css.at(-1), 'url("/a\\22 b\\5c c.png") 8 0, auto');
});

test('frame cache is bounded LRU and hotspot-only changes reuse the frame', async () => {
  const calls = [];
  let css;
  const cursor = new MapCursor(value => { css = value; }, {
    cacheSize: 2,
    load: async (icon, state) => {
      calls.push([icon, state]);
      return cursorFrame(icon);
    },
  });
  await cursor.set('a.dmi');
  await cursor.set({ icon: 'a.dmi', state: '' });
  await cursor.set({ icon: 'a.dmi', hotspotX: 12 });
  assert.equal(css, 'url("/a.dmi.png") 12 0, auto');
  await cursor.set('b.dmi');
  await cursor.set('a.dmi');
  await cursor.set({ icon: 'a.dmi', state: '' });
  assert.deepEqual(calls, [
    ['a.dmi', undefined], ['a.dmi', ''], ['b.dmi', undefined], ['a.dmi', ''],
  ]);
});

test('a slow load cannot overwrite a later cursor or a reset', async () => {
  let css;
  const loads = new Map();
  const cursor = new MapCursor(value => { css = value; }, {
    load: (icon, _state, _limit, signal) => new Promise((resolve, reject) => {
      loads.set(icon, { resolve, reject, signal });
    }),
  });
  const slow = cursor.set('slow.dmi');
  await Promise.resolve();
  const fast = cursor.set('fast.dmi');
  await Promise.resolve();
  assert.equal(loads.get('slow.dmi').signal.aborted, true);
  assert.equal(loads.get('fast.dmi').signal.aborted, false);
  loads.get('fast.dmi').resolve(cursorFrame('fast'));
  await fast;
  loads.get('slow.dmi').resolve(cursorFrame('slow')); // Simulate a decoder that cannot cancel.
  await slow;
  assert.equal(css, 'url("/fast.png") 0 0, auto');
  assert.deepEqual(cursor.spec, { icon: 'fast.dmi' });

  const later = cursor.set('later.dmi');
  await Promise.resolve();
  await cursor.set(null);
  assert.equal(loads.get('later.dmi').signal.aborted, true);
  loads.get('later.dmi').reject(new Error('late failure'));
  await later;
  assert.equal(css, 'auto');
  assert.equal(cursor.spec, null);
});

test('pending requests for the same frame share a load and apply the newest hotspot', async () => {
  const css = [];
  let resolve;
  let calls = 0;
  const cursor = new MapCursor(value => css.push(value), {
    load: () => { calls++; return new Promise(done => { resolve = done; }); },
  });
  const first = cursor.set({ icon: 'aim.dmi', hotspotX: 4 });
  const second = cursor.set({ icon: 'aim.dmi', hotspotX: 7 });
  await Promise.resolve();
  resolve(cursorFrame('aim'));
  await Promise.all([first, second]);
  assert.equal(calls, 1);
  assert.deepEqual(css.filter(value => value !== 'auto'), ['url("/aim.png") 7 0, auto']);
});

test('failed and invalid frames fall back to default and can be retried', async () => {
  let css;
  let calls = 0;
  const cursor = new MapCursor(value => { css = value; }, {
    load: async icon => {
      calls++;
      if (calls === 1) throw new Error('network error');
      if (calls === 2) return cursorFrame(icon, { width: 256 });
      return cursorFrame(icon);
    },
  });
  for (let attempt = 0; attempt < 2; attempt++) {
    await cursor.set('aim.dmi');
    assert.equal(css, 'auto');
    assert.equal(cursor.spec, null);
  }
  await cursor.set('aim.dmi');
  assert.equal(css, 'url("/aim.dmi.png") 0 0, auto');
  assert.equal(calls, 3);
  await cursor.set({ icon: '' });
  assert.equal(css, 'auto');
  assert.equal(cursor.spec, null);
});

// The bitmap decoder is mocked, so only the signature and Description chunk are needed.
function cursorDescription(description) {
  const chunk = Buffer.concat([Buffer.from('Description\0\0'), deflateSync(description)]);
  const bytes = Buffer.alloc(8 + 12 + chunk.length);
  bytes.writeBigUInt64BE(0x89504e470d0a1a0an);
  bytes.writeUInt32BE(chunk.length, 8);
  bytes.write('zTXt', 12);
  chunk.copy(bytes, 16);
  return bytes;
}

test('browser loader crops the selected DMI cell, preserves its hotspot, and bounds canvas size', async t => {
  const { mock } = t;
  const description = [
    '# BEGIN DMI', 'version = 4.0', 'state = "first"', 'hotspot = 1,3,1',
    'state = ""', 'hotspot = 10,12,1', 'state = "all"', 'hotspot = 15,15,1', '# END DMI',
  ].join('\n');
  const urls = [];
  mock.method(globalThis, 'fetch', async (url, { signal }) => {
    assert.equal(signal.aborted, false);
    urls.push(url);
    if (url.startsWith('/rsc/')) return new Response(cursorDescription(description));
    return Response.json({ w: 128, h: 64, cols: 2, states: { first: { o: 0 }, '': { o: 1 }, all: { o: 2 } } });
  });
  const atlas = { width: 256, height: 128, close: mock.fn() };
  const ctx = { drawImage: mock.fn() };
  const canvas = { getContext: () => ctx, toDataURL: () => 'data:image/png;base64,eA==' };
  const globals = {
    createImageBitmap: async png => {
      assert(png instanceof Blob);
      return atlas;
    },
    document: { createElement: tag => { assert.equal(tag, 'canvas'); return canvas; } },
  };
  for (const [name, value] of Object.entries(globals)) {
    const descriptor = Object.getOwnPropertyDescriptor(globalThis, name);
    Object.defineProperty(globalThis, name, { configurable: true, value });
    if (descriptor) t.after(() => Object.defineProperty(globalThis, name, descriptor));
    else t.after(() => delete globalThis[name]);
  }
  let css;
  const cursor = new MapCursor(value => { css = value; }, { maxSize: 64 });
  const icon = 'icons/target #1.dmi';
  await cursor.set(icon);
  assert.deepEqual(urls, ['/meta/icons/target%20%231.dmi', '/rsc/icons/target%20%231.dmi']);
  assert.deepEqual(ctx.drawImage.mock.calls[0].arguments, [atlas, 0, 64, 128, 64, 0, 0, 64, 32]);
  assert.equal(ctx.imageSmoothingEnabled, false);
  assert.equal(css, 'url("data:image/png;base64,eA==") 8 8, auto');
  await cursor.set({ icon, state: '', hotspotX: 5 });
  assert.deepEqual(ctx.drawImage.mock.calls[1].arguments, [atlas, 128, 0, 128, 64, 0, 0, 64, 32]);
  assert.equal(css, 'url("data:image/png;base64,eA==") 3 6, auto');
  await cursor.set({ icon, state: 'missing' });
  assert.deepEqual(ctx.drawImage.mock.calls[2].arguments, [atlas, 0, 0, 128, 64, 0, 0, 64, 32]);
  assert.equal(css, 'url("data:image/png;base64,eA==") 1 2, auto');
  assert.equal(atlas.close.mock.callCount(), 3);
});

test('redundant identical cursor CSS updates are skipped to avoid unnecessary DOM repaints', async () => {
  const applied = [];
  const cursor = new MapCursor(value => applied.push(value), {
    load: async icon => cursorFrame(icon),
  });
  await cursor.set(null);
  await cursor.set('');
  await cursor.set({ icon: '' });
  assert.deepEqual(applied, ['auto']);

  await cursor.set('aim.dmi');
  await cursor.set('aim.dmi');
  await cursor.set({ icon: 'aim.dmi' });
  assert.deepEqual(applied, ['auto', 'url("/aim.dmi.png") 0 0, auto']);

  await cursor.set(null);
  await cursor.set(null);
  assert.deepEqual(applied, ['auto', 'url("/aim.dmi.png") 0 0, auto', 'auto']);
});
