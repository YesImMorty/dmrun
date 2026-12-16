import assert from 'node:assert/strict';
import { test } from 'node:test';
import { setImmediate, setTimeout as delay } from 'node:timers/promises';

const metadata = { w: 1, h: 1, cols: 1, states: {} };
const atlasMime = 'application/vnd.dmrun.atlas-batch';

function atlasResponse(members) {
  return new Response(Buffer.concat(members.flatMap(bytes => {
    const length = Buffer.alloc(4);
    length.writeUInt32LE(bytes.length);
    return [length, Buffer.from(bytes)];
  })), {headers: {'Content-Type': atlasMime}});
}

function mockBrowser(t, reply) {
  const fetchBefore = globalThis.fetch;
  const imageBefore = globalThis.Image;
  const locationBefore = globalThis.location;
  const requests = [];
  const sources = [];
  globalThis.location = { pathname: '/ss13/' };
  globalThis.fetch = async (url) => {
    requests.push(url);
    return reply(new URL(url, 'http://localhost'));
  };
  globalThis.Image = class {
    naturalWidth = 1;
    naturalHeight = 1;
    set src(src) {
      this.url = src;
      sources.push(src);
      queueMicrotask(() => this.onload());
    }
    get src() { return this.url; }
  };
  t.after(() => {
    globalThis.fetch = fetchBefore;
    globalThis.Image = imageBefore;
    globalThis.location = locationBefore;
  });
  return { requests, sources };
}

test('coalesces sprites into metadata and atlas batches, including literal + and #', async t => {
  const first = 'icons/x+ #.dmi';
  const second = 'icons/中文.PNG';
  const animatedMetadata = {
    w: 1, h: 1, cols: 3,
    states: { pulse: { o: 0, d: 1, f: 3, loop: 2, rewind: true, delays: [1, 2, 0.5] } },
  };
  const {requests, sources} = mockBrowser(t, url => {
    switch (url.pathname) {
      case '/ss13/meta-batch':
        assert.deepEqual(url.searchParams.getAll('path'), [first, second]);
        return Response.json({[first]: animatedMetadata, [second]: metadata});
      case '/ss13/rsc-batch':
        assert.deepEqual(url.searchParams.getAll('path'), [first, second]);
        return atlasResponse([[1, 2], [3]]);
      case '/ss13/rgba/icons/x%2B%20%23.dmi':
        return new Response(new Uint8Array([1, 0, 0, 0, 1, 0, 0, 0, 246, 17, 31, 9]));
      default: throw new Error(`unexpected fetch ${url}`);
    }
  });
  const sprites = await import('../dist/sprites.js?batch');
  sprites.icon(first);
  sprites.icon(first);
  sprites.icon(second);
  assert.equal(requests.length, 0);
  await setImmediate();
  assert.equal(requests.length, 2);
  assert.ok(requests[0].includes('path=icons/x%2B%20%23.dmi'));
  assert.ok(sources.every(src => src.startsWith('blob:')));
  assert.deepEqual(sprites.icon(second).meta, metadata);
  const {img, meta} = sprites.icon(first);
  assert.deepEqual(meta, animatedMetadata);
  assert.deepEqual([300, 350, 650, 1200].map(t => sprites.frameIndex(meta.states.pulse, 2, t)), [2, 1, 1, 0]);
  sprites.requestRawPixels(img);
  await setImmediate();
  assert.equal(requests[2], '/ss13/rgba/icons/x%2B%20%23.dmi');
  assert.deepEqual([...sprites.rawPixels.get(img).data], [246, 17, 31, 9]);
});

test('falls back for each missing member and to individual URLs on older servers', async t => {
  const {requests, sources} = mockBrowser(t, url => {
    if (url.pathname === '/ss13/meta-batch') return new Response(null, {status: 404});
    if (url.pathname === '/ss13/rsc-batch') return atlasResponse([[], [1]]);
    return Response.json(metadata);
  });
  const sprites = await import('../dist/sprites.js?fallback');
  sprites.icon('a.dmi');
  sprites.icon('b.dmi');
  await setImmediate();
  assert.equal(sources.length, 2);
  assert.ok(sources.includes('/ss13/rsc/a.dmi'));
  assert.ok(sources.some(src => src.startsWith('blob:')));
  assert.ok(sprites.icon('a.dmi') && sprites.icon('b.dmi'));
  assert.ok(requests.includes('/ss13/meta/a.dmi') && requests.includes('/ss13/meta/b.dmi'));
  sprites.icon('c.dmi');
  await setImmediate();
  assert.equal(requests.filter(url => url.includes('/meta-batch')).length, 1);
  assert.ok(requests.includes('/ss13/meta/c.dmi'));
  assert.ok(sources.includes('/ss13/rsc/c.dmi'));
});

test('complete atlas members survive a broken tail and only missing entries fall back', async t => {
  let writer;
  const bytes = new Uint8Array(await atlasResponse([[1], [], [3, 4]]).arrayBuffer());
  const {requests, sources} = mockBrowser(t, url => {
    if (url.pathname.endsWith('/meta-batch')) {
      return Response.json(Object.fromEntries(url.searchParams.getAll('path').map(path => [path, metadata])));
    }
    assert.equal(url.pathname, '/ss13/rsc-batch');
    return new Response(new ReadableStream({ start(controller) { writer = controller; } }),
      {headers: {'Content-Type': atlasMime}});
  });
  const sprites = await import('../dist/sprites.js?partial-atlas');
  const small = 'icons/early.dmi', missing = 'icons/missing.dmi', tail = 'icons/tail.dmi';
  for (const path of [small, missing, tail]) sprites.icon(path);
  await setImmediate();
  writer.enqueue(bytes.subarray(0, -1));
  await setImmediate();
  assert.ok(sprites.icons.get(small)?.img.src.startsWith('blob:'));
  assert.equal(sprites.icons.get(missing), null);
  assert.equal(sprites.icons.get(tail), null);
  writer.error(new Error('connection lost'));
  await setImmediate();
  assert.ok(sprites.icons.get(missing)?.img.src.endsWith('/rsc/' + missing));
  assert.ok(sprites.icons.get(tail)?.img.src.endsWith('/rsc/' + tail));
  assert.ok(!sources.some(src => src.endsWith('/rsc/' + small)));
  assert.equal(requests.filter(url => url.includes('/rsc-batch')).length, 1);
});

test('a rate-limited atlas recovers while the view is stationary without expanding the failed batch', async t => {
  const path = 'icons/turf/floors/carpet.dmi';
  let atlasRequests = 0;
  const { requests } = mockBrowser(t, url => {
    if (url.pathname.endsWith('/meta-batch')) return Response.json({ [path]: metadata });
    assert.equal(url.pathname, '/ss13/rsc-batch');
    if (++atlasRequests === 1) return new Response(null, { status: 429, headers: { 'Retry-After': '1' } });
    return atlasResponse([[1]]);
  });
  const sprite = await import('../dist/sprites.js?retry-batch');
  sprite.icon(path);
  await setImmediate();
  for (let i = 0; i < 100; i++) assert.equal(sprite.icon(path), null);
  assert.equal(sprite.failedIcon(path), false);
  assert.equal(requests.length, 2);
  await delay(1250);
  assert.equal(atlasRequests, 2);
  assert.equal(requests.length, 3, 'reuse the successful metadata');
  assert.ok(sprite.icon(path));
  assert.ok(sprite.assetRevision(path) > 0, 'cached planes can redraw');
});

for (const status of [403, 404]) test(`a definitive ${status} waits for hot reload instead of retrying`, async t => {
  const path = 'icons/no-such.dmi';
  const { requests } = mockBrowser(t, url => {
    if (url.pathname.endsWith('/meta-batch')) return Response.json({});
    if (url.pathname.endsWith('/rsc-batch')) return atlasResponse([[]]);
    return new Response(null, { status });
  });
  const sprite = await import('../dist/sprites.js?missing-' + status);
  sprite.icon(path);
  await setImmediate();
  assert.equal(sprite.failedIcon(path), true);
  assert.equal(sprite.icon(path), null);
  assert.equal(requests.length, 3);
  sprite.invalidateSprites([path], 4);
  assert.equal(sprite.failedIcon(path), false);
});

test('parks backoff after leaving a scene and retry resumes on return', async t => {
  const path = 'icons/turf/leave-test.dmi';
  let attempts = 0;
  mockBrowser(t, url => {
    if (url.pathname.endsWith('/meta-batch')) return Response.json({ [path]: metadata });
    assert.equal(url.pathname, '/ss13/rsc-batch');
    if (++attempts === 1) return new Response(null, { status: 429, headers: { 'Retry-After': '2' } });
    return atlasResponse([[1]]);
  });
  const sprite = await import('../dist/sprites.js?park-retry');
  const scene = new sprite.SceneAtlasPrefetch();
  const occupied = { atoms: [[1, 1, 1, 0, '', { i: path }]], screen: [] };
  scene.update(occupied, 0, false, true);
  await setImmediate();
  scene.update({ atoms: [], screen: [] }, 1, false, true);
  await delay(2250);
  assert.equal(attempts, 1, 'an atlas that left the view consumes no new request');
  assert.equal(sprite.failedIcon(path), false);
  scene.update(occupied, 2400, false, true);
  await delay(100);
  assert.equal(attempts, 2);
  assert.ok(sprite.icon(path));
});

test('caps atlas counts and query lengths before sending batches', async t => {
  const {requests} = mockBrowser(t, url => {
    const paths = url.searchParams.getAll('path');
    assert.ok(url.search.length <= 7001);
    if (url.pathname.endsWith('meta-batch')) {
      return Response.json(Object.fromEntries(paths.map(path => [path, metadata])));
    }
    assert.ok(paths.length <= 48);
    return atlasResponse(paths.map(() => [1]));
  });
  const sprites = await import('../dist/sprites.js?limits');
  const names = Array.from({length: 65}, (_, i) => `a/${'a'.repeat(112)}/${i}.dmi`);
  names.forEach(name => sprites.icon(name));
  await setImmediate();
  assert.equal(requests.filter(url => url.includes('/meta-batch')).length, 2);
  assert.equal(requests.filter(url => url.includes('/rsc-batch')).length, 2);
  assert.ok(names.every(name => sprites.icon(name)));
});

test('initial view prefetches every visible icon in parallel with three atlas batches in flight', async t => {
  const batches = [];
  const { requests } = mockBrowser(t, url => {
    const paths = url.searchParams.getAll('path');
    assert.equal(url.searchParams.has('v'), false);
    if (url.pathname.endsWith('/meta-batch')) {
      return Response.json(Object.fromEntries(paths.map(path => [path, metadata])));
    }
    assert.equal(url.pathname, '/ss13/rsc-batch');
    const gate = Promise.withResolvers();
    batches.push({ paths, finish: () => gate.resolve(atlasResponse(paths.map(() => [1]))) });
    return gate.promise;
  });
  const { SceneAtlasPrefetch, icons } = await import('../dist/sprites.js?prefetch');
  const scene = new SceneAtlasPrefetch();
  const names = Array.from({ length: 150 }, (_, i) => `icons/tile-${i}.dmi`);
  const atoms = names.map((i, id) => [id, 1, 1, 0, '', { i }]);
  atoms[0][5].o = [{ vi: 900, i: 'contents.dmi', u: [{ i: 'underlay.dmi' }] }];
  const screen = [[999, 'CENTER', '', { i: 'hud.dmi', filters: [{ icon: 'mask.dmi' }] }]];
  const view = { atoms, screen };
  const all = [...names, 'contents.dmi', 'underlay.dmi', 'hud.dmi', 'mask.dmi'];
  scene.update(view, 0, false);
  assert.ok(all.every(path => icons.has(path)), 'prefetch starts before any sprite draws');
  await setImmediate();
  assert.equal(requests.length, 4);
  const meta = new URL(requests[0], 'http://localhost');
  assert.equal(meta.pathname, '/ss13/meta-batch');
  assert.deepEqual(new Set(meta.searchParams.getAll('path')), new Set(all));
  assert.deepEqual(batches.map(batch => batch.paths.length), [48, 48, 48]);

  batches[0].finish();
  await setImmediate();
  assert.deepEqual(batches.map(batch => batch.paths.length), [48, 48, 48, 10]);
  for (const batch of batches.slice(1)) batch.finish();
  await setImmediate();
  assert.ok(all.every(path => icons.get(path)));
  assert.ok(scene.burstUploads(2500, false), 'slow downloads get a final burst after the opening window');
  assert.equal(scene.burstUploads(2501, false), false);
});

test('prefetch rechecks reused appearances when an atlas is invalidated', async t => {
  const fixture = 'icons/floor-test.dmi';
  const camera = 'icons/camera-test.dmi';
  const { requests, sources } = mockBrowser(t, url => {
    const paths = url.searchParams.getAll('path');
    if (url.pathname.endsWith('/meta-batch')) return Response.json(Object.fromEntries(paths.map(path => [path, metadata])));
    if (url.pathname.endsWith('/rsc-batch')) return atlasResponse(paths.map(() => [1]));
    assert.equal(url.search, '?v=2');
    return Response.json(metadata);
  });
  const { SceneAtlasPrefetch, icons, invalidateSprites } = await import('../dist/sprites.js?prefetch-reuse');
  const scene = new SceneAtlasPrefetch();
  const view = { atoms: [[1, 1, 1, 0, '', { u: [{ i: fixture }] }]], screen: [] };
  scene.update(view, 0, false);
  await setImmediate();
  assert.ok(icons.get(fixture));
  scene.update(view, 2500, false);
  invalidateSprites([fixture], 2);
  assert.equal(icons.has(fixture), false);
  scene.update(view, 5000, false, true);
  await setImmediate();
  assert.ok(icons.get(fixture));
  assert.ok(requests.includes(`/ss13/meta/${fixture}?v=2`));
  assert.ok(sources.includes(`/ss13/rsc/${fixture}?v=2`));

  // A new view reusing the cache still has to find icons on its screen.
  scene.update({ ...view, screen: [[2, 'CENTER', '', { i: camera }]] }, 5100, false);
  await setImmediate();
  assert.ok(icons.get(camera));
});

test('a reload during an atlas fetch cannot publish old pixels or metadata', async t => {
  const path = 'icons/changing.dmi';
  const stale = Promise.withResolvers();
  const next = { ...metadata, w: 2 };
  const {requests, sources} = mockBrowser(t, url => {
    if (url.pathname.endsWith('meta-batch')) return stale.promise;
    if (url.pathname.endsWith('rsc-batch')) return atlasResponse([[1]]);
    assert.equal(url.search, '?v=2');
    return Response.json(next);
  });
  const sprites = await import('../dist/sprites.js?reload');
  const alias = 'icons/./changing.dmi';
  sprites.icon(alias);
  await setImmediate();
  sprites.invalidateSprites([path], 2);
  assert.equal(sprites.icons.has(alias), false);
  assert.equal(sprites.resourceQuery(alias), '?v=2');
  sprites.icon(path);
  await setImmediate();
  assert.deepEqual(sprites.icon(path).meta, next);
  stale.resolve(Response.json({[alias]: metadata}));
  await setImmediate();
  assert.deepEqual(sprites.icon(path).meta, next);
  assert.ok(requests.includes('/ss13/meta/icons/changing.dmi?v=2'));
  assert.ok(sources.includes('/ss13/rsc/icons/changing.dmi?v=2'));
});

test('tint LRU keeps a hot frame when the 4001st frame arrives', async t => {
  const { tint } = await import('../dist/sprites.js?lru');
  const old = globalThis.document;
  t.after(() => { globalThis.document = old; });
  globalThis.document = { createElement: () => ({ getContext: () => ({
    drawImage() {}, getImageData: () => ({ data: new Uint8ClampedArray(4) }), putImageData() {},
  }) }) };
  const img = {};
  const frame = i => tint(img, i, 0, 1, 1, ['#aaa']);
  const hot = frame(0), oldest = frame(1);
  for (let i = 2; i < 4000; i++) frame(i);
  assert.equal(frame(0), hot);
  frame(4000);
  assert.equal(frame(0), hot);
  assert.notEqual(frame(1), oldest);
});

test('first pointer probe reads only the hit cell and reuses it on hover', async t => {
  const { alphaAt } = await import('../dist/sprites.js?hit');
  const img = { naturalWidth: 6144, naturalHeight: 6144 };
  const crops = [], reads = [];
  const old = globalThis.document;
  t.after(() => { globalThis.document = old; });
  globalThis.document = { createElement: () => ({ getContext: () => ({
    drawImage: (...args) => crops.push(args),
    getImageData: (x, y, width, height) => {
      reads.push([width, height]);
      const data = new Uint8ClampedArray(width * height * 4);
      data[3] = 128;
      return { width, height, data };
    },
  }) }) };
  assert.equal(alphaAt(img, 3200, 960), 128);
  assert.equal(alphaAt(img, 3201, 960), 0);
  assert.deepEqual(crops, [[img, 3200, 960, 32, 32, 0, 0, 32, 32]]);
  assert.deepEqual(reads, [[32, 32]]);
});

test('SceneAtlasPrefetch prioritizes HUD, followed eye, and inner viewport ahead of outer tiles', async t => {
  const fetchedOrder = [];
  mockBrowser(t, url => {
    const paths = url.searchParams.getAll('path');
    if (url.pathname.endsWith('/meta-batch')) {
      fetchedOrder.push(...paths);
      return Response.json(Object.fromEntries(paths.map(path => [path, metadata])));
    }
    if (url.pathname.endsWith('/rsc-batch')) return atlasResponse(paths.map(() => [1]));
    return new Response(null, { status: 404 });
  });
  const { SceneAtlasPrefetch } = await import('../dist/sprites.js?priority-order');
  const scene = new SceneAtlasPrefetch();
  const view = {
    cx: 10, cy: 10, rx: 10, ry: 10, eyeId: 50,
    atoms: [
      [1, 1, 1, 0, '', { i: 'icons/a_outer.dmi' }],
      [2, 10, 15, 0, '', { i: 'icons/b_mid.dmi' }],
      [3, 11, 11, 0, '', { i: 'icons/c_inner.dmi' }],
      [50, 10, 10, 2, '', { i: 'icons/d_eye.dmi' }],
    ],
    screen: [
      [99, '1,1', '', { i: 'icons/z_hud.dmi' }],
    ],
  };
  scene.update(view, 0, false);
  await setImmediate();
  assert.deepEqual(fetchedOrder, [
    'icons/d_eye.dmi',
    'icons/z_hud.dmi',
    'icons/c_inner.dmi',
    'icons/b_mid.dmi',
    'icons/a_outer.dmi',
  ]);
});
