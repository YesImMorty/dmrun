import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
import { request as http } from 'node:http';
import { join } from 'node:path';
import { sample, studioFixture } from './studio-fixture.mjs';

const studio = await studioFixture(process.argv[2] || process.env.DMRUN_BIN);
const { request } = studio;
const call = async (body, expected = 200, auth = true) => {
  const r = await request('atelier/world', body, auth);
  const result = await r.json();
  assert.equal(r.status, expected, JSON.stringify(result));
  return result;
};
const floor = { ground: 'floor', props: [] };
const tile = (kind) => ({ ...floor, props: [{ kind, dir: 2 }] });
const station = {
  op: 'load',
  width: 4,
  height: 2,
  cells: [tile('spawn'), tile('door'), floor, tile('lamp'), floor, tile('console'), floor, floor],
};
const step = (s, op, extra = {}, expected) =>
  call({ session: s.session, seq: s.seq, op, ...extra }, expected);
// Ask the listener about the declared length before sending a large body.
// This also avoids a platform-dependent write error after an early HTTP 413.
const expectTooLarge = (path, bytes, method = 'POST') =>
  new Promise((resolve, reject) => {
    const r = http(studio.origin + '/api/v1/' + path, {
      method,
      signal: AbortSignal.timeout(5000),
      headers: { Authorization: 'Bearer ' + studio.token, 'Content-Length': bytes, Expect: '100-continue' },
    }, (response) => {
      response.resume();
      resolve(response.statusCode);
    });
    r.on('error', reject);
    r.on('continue', () => r.destroy(Error('unexpected upload permission')));
    r.flushHeaders();
  });
try {
  await call(station, 401, false);
  await call(undefined, 405);
  await call({ op: 'load', file: 'ignored.dme' }, 422);
  await call({ ...station, source: 'unexpected' }, 422);
  await call({ op: 'load', width: 1, height: 1, cells: [{ ground: 'space', props: [] }] }, 422);
  let a = await call(station), b = await call(station);
  assert.ok(a.session !== b.session && a.seq === 1 && b.seq === 1);
  assert.deepEqual(a.player, { x: 1, y: 1, dir: 2 });
  const old = a;
  a = await step(a, 'move', { dir: 4 });
  assert.equal(a.event, 'blocked');
  assert.equal((await step(old, 'look', {}, 409)).error, 'stale_revision');
  await step(a, 'move', { dir: 3 }, 422);
  a = await step(a, 'use', { x: 2, y: 1 });
  assert.equal(a.event, 'door_opened');
  assert.equal(a.changes[0].cell.props[0].open, true);
  b = await step(b, 'move', { dir: 4 });
  assert.equal(b.event, 'blocked');
  a = await step(a, 'move', { dir: 4 });
  assert.deepEqual(a.player, { x: 2, y: 1, dir: 4 });
  a = await step(a, 'use', { x: 2, y: 1 });
  assert.equal(a.event, 'occupied');
  a = await step(a, 'use', { x: 2, y: 2 });
  a = await step(a, 'use', { x: 2, y: 2 });
  assert.equal(a.event, 'console_off');
  assert.ok(a.changes.some((c) => c.x === 4 && c.y === 1 && c.cell.props[0].lit === false));
  a = await step(a, 'patch', { edits: [{ x: 2, y: 1, cell: { ...floor, ground: 'wall' } }] });
  assert.equal(a.event, 'relocated');
  assert.equal(a.player.x, 1);
  a = await step(a, 'patch', { edits: [{ x: 2, y: 1, cell: floor }] });
  a = await step(a, 'move', { dir: 4 });
  assert.equal(a.event, 'moved');
  const attempts = await Promise.all(
    [0, 1].map(() => request('atelier/world', { session: a.session, seq: a.seq, op: 'look' })),
  );
  assert.deepEqual(attempts.map((r) => r.status).sort(), [200, 409]);
  a = await attempts.find((r) => r.status === 200).json();
  const furnished = { ...floor, props: [{ kind: 'chair', dir: 2 }, { kind: 'lamp', dir: 4 }] };
  const large = { op: 'load', width: 128, height: 128, cells: Array(128 * 128).fill(furnished) };
  assert.ok(Buffer.byteLength(JSON.stringify(large)) > 1 << 20);
  const big = await call(large);
  const extra = await call(station);
  await call(station, 429);
  for (const world of [a, b, big, extra]) assert.equal((await step(world, 'close')).closed, true);
  await step(a, 'look', {}, 410);
  console.log(
    'PASS authenticated DM playtests, input validation, revision race, 4 isolated worlds, 128² tiles, live patch and cleanup',
  );

  const crop = { path: 'test.dmm', x: 1, y: 1, z: 1, width: 5, height: 3 };
  const get = async (args) => {
    const r = await request('atelier/dmm/region', args);
    const v = await r.json();
    assert.equal(r.status, 200, JSON.stringify(v));
    return v.data ?? v;
  };
  const original = await get(crop);
  assert.equal(original.keys.join(''), 'aaaaaaabacccccc');
  const edit = {
    path: crop.path,
    sha256: original.sha256,
    edits: [
      {
        x: 3,
        y: 2,
        z: 1,
        objects: [{ source_index: 0, dir: 4 }, { source_index: 1 }, { path: '/obj/chair', dir: 8 }],
      },
      { x: 1, y: 1, z: 1, key: 'b', turf: '/turf/open/grate' },
    ],
  };
  const out = await request('atelier/dmm/export', edit);
  assert.equal(out.status, 200);
  const text = await out.text();
  assert.ok(text.includes('(1,1,2) = {"\r\naabca\r\n"}'));
  assert.equal(await readFile(studio.samplePath, 'utf8'), sample);
  await writeFile(join(studio.root, 'copy.dmm'), text);
  const copy = await get({ ...crop, path: 'copy.dmm' });
  const items = copy.dictionary[copy.keys[7]];
  assert.equal(items[1].vars[0].value, '"Q"');
  assert.ok(items[1].vars.some((v) => v.key === 'dir' && v.value === '5'));
  assert.ok(items[0].vars.some((v) => v.key === 'name' && v.value === '"箱子"'));
  assert.ok(items[0].vars.some((v) => v.key === 'dir' && v.value === '4'));
  assert.equal(items[2].path, '/obj/chair');
  assert.equal(copy.dictionary[copy.keys[0]].find((p) => p.kind === 'turf').path, '/turf/open/grate');
  await writeFile(studio.samplePath, sample + '\r\n');
  assert.equal((await request('atelier/dmm/export', edit)).status, 409);
  assert.equal((await request('instances')).status, 200);
  console.log(
    'PASS DMM import, clone, protected variables, independent download, preserved level and SHA conflict',
  );

  const edits = Array.from({ length: 128 * 128 }, (_, i) => ({
    x: i % 128 + 1,
    y: Math.floor(i / 128) + 1,
    z: 1,
    turf: '/turf/atelier/floor',
    area: '/area/atelier',
  }));
  edits.at(-1).turf = '/turf/atelier/wall';
  const full = { width: 128, height: 128, edits };
  const payload = JSON.stringify(full);
  assert.ok(Buffer.byteLength(payload) > 1 << 20);
  const exported = await request('atelier/dmm/export', full);
  assert.equal(exported.status, 200);
  const dmm = await exported.text();
  await writeFile(join(studio.root, 'large.dmm'), dmm);
  const readback = await get({ ...crop, path: 'large.dmm', width: 128, height: 128 });
  assert.equal(readback.keys.length, 128 * 128);
  assert.equal(readback.dictionary[readback.keys.at(-1)][0].path, '/turf/atelier/wall');
  assert.equal(readback.dictionary[readback.keys[0]][0].path, '/turf/atelier/floor');
  const streamed = await fetch(studio.origin + '/api/v1/atelier/dmm/export?download=1', {
    method: 'POST',
    signal: AbortSignal.timeout(15000),
    duplex: 'half',
    headers: { Authorization: 'Bearer ' + studio.token, 'Content-Type': 'application/json' },
    body: (async function* () {
      yield payload.slice(0, 700000);
      yield payload.slice(700000);
    })(),
  });
  assert.equal(streamed.status, 200);
  assert.equal(await streamed.text(), dmm);
  assert.equal(await expectTooLarge('atelier/dmm/export', (4 << 20) + 1), 413);
  assert.equal(await expectTooLarge('atelier/world', (8 << 20) + 1), 413);
  assert.equal(await expectTooLarge('atelier/dmm/region', (1 << 20) + 1), 413);
  assert.equal(await expectTooLarge('atelier/world', (1 << 20) + 1, 'PUT'), 413);
  assert.equal(await expectTooLarge('instances', (1 << 20) + 1), 413);
  console.log('PASS 128² DMM fixed and streamed round trips, large preview and route-specific body limits');
} finally {
  await studio.close();
}
