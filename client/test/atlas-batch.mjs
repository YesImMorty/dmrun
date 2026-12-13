import assert from 'node:assert/strict';
import test from 'node:test';
import { readAtlasBatch } from '../dist/atlas-batch.js';

const contentType = 'application/vnd.dmrun.atlas-batch';
const headers = { 'Content-Type': contentType };
const encoded = members => Buffer.concat(members.flatMap(member => {
  const length = Buffer.alloc(4);
  length.writeUInt32LE(member.length);
  return [length, Buffer.from(member)];
}));
const tick = () => new Promise(resolve => setImmediate(resolve));

test('a split header and PNG payload resolve before the response finishes', async () => {
  let controller;
  const response = new Response(new ReadableStream({ start(value) { controller = value; } }), { headers });
  const arrived = [];
  const bytes = encoded([[137, 80, 78, 71], [], [9, 8]]);
  const reading = readAtlasBatch(response, 3, (i, value) => arrived.push([i, value]));
  controller.enqueue(bytes.subarray(0, 2));
  await tick();
  assert.deepEqual(arrived, []);
  controller.enqueue(bytes.subarray(2, 9));
  await tick();
  assert.deepEqual(arrived.map(([i]) => i), [0]);
  assert.deepEqual(Buffer.from(await arrived[0][1].arrayBuffer()), bytes.subarray(4, 8));
  controller.enqueue(bytes.subarray(9, 12));
  await tick();
  assert.deepEqual(arrived.map(([i]) => i), [0]);
  controller.enqueue(bytes.subarray(12));
  controller.close();
  await reading;
  assert.deepEqual(Buffer.from(await arrived[1][1].arrayBuffer()), Buffer.from([9, 8]));
});

test('truncated and errored streams retain complete entries only', async () => {
  const bytes = encoded([[1], [], [2, 3]]);
  for (const failed of [false, true]) {
    let controller;
    const arrived = [];
    const response = new Response(new ReadableStream({ start(value) { controller = value; } }), { headers });
    const reading = readAtlasBatch(response, 3, (i, value) => arrived.push([i, value]));
    controller.enqueue(bytes.subarray(0, bytes.length - 1));
    await tick();
    if (failed) controller.error(new Error('connection closed'));
    else controller.close();
    await assert.rejects(reading, failed ? /connection closed/ : /truncated/);
    assert.deepEqual(arrived.map(([i]) => i), [0]);
  }
});

test('buffered browsers use the same positional format and bytes', async () => {
  const bytes = encoded([[11, 22, 33], [], [45]]);
  const response = {
    body: null,
    headers: new Headers(headers),
    arrayBuffer: async () => bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.length),
  };
  const arrived = [];
  await readAtlasBatch(response, 3, (i, value) => arrived.push([i, value]));
  assert.deepEqual(await Promise.all(arrived.map(async ([i, blob]) =>
    [i, blob && Array.from(new Uint8Array(await blob.arrayBuffer()))])), [[0, [11, 22, 33]], [2, [45]]]);
});

test('unexpected content and impossible lengths cannot resolve a bogus atlas', async () => {
  const bad = new Response('not an atlas', { headers: { 'Content-Type': 'text/plain' } });
  await readAtlasBatch(bad, 1, () => assert.fail('unexpected member'));
  await assert.rejects(readAtlasBatch(new Response(Buffer.from([0xff, 0xff, 0xff, 0xff]), { headers }), 1,
    () => assert.fail('unexpected member')), /oversized atlas member/);
});
