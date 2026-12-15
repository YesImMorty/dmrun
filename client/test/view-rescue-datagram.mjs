import assert from 'node:assert/strict';
import { test } from 'node:test';
import { deflateRawSync } from 'node:zlib';
import { RescueDatagrams, inflateRescueDatagram } from '../dist/view-rescue-datagram.js';

function shards(text, generation, seq, limit = 1000) {
  const packed = deflateRawSync(text, {level:1});
  const stride = Math.min(limit - 18, packed.length);
  const count = Math.ceil(packed.length / stride);
  assert.ok(count <= 4);
  const xor = new Uint8Array(stride);
  const frame = (index, body) => {
    const bytes = new Uint8Array(18 + body.length);
    bytes.set([0xd7, 1]);
    const header = new DataView(bytes.buffer);
    header.setUint32(2, generation);
    header.setUint32(6, seq);
    bytes.set([index, count], 10);
    header.setUint16(12, packed.length);
    header.setUint16(14, stride);
    header.setUint16(16, Buffer.byteLength(text));
    bytes.set(body, 18);
    return bytes;
  };
  const frames = [];
  for (let i = 0; i < count; i++) {
    const body = packed.subarray(i * stride, (i + 1) * stride);
    body.forEach((byte, j) => { xor[j] ^= byte; });
    frames.push(frame(i, body));
  }
  frames.push(frame(count, xor));
  return frames;
}

const text = JSON.stringify({t:'rescue_packet',seq:41,packet:{t:'view_delta',
  atoms:Array.from({length:240}, (_, i) => Math.imul(i, 0x5ffd907d).toString(16)),
  screen:[['界','灰']], edgeGuard:[889], edgeForget:[[30,42]] }});

test('one erasure, including the short last data shard, reconstructs exact Unicode JSON', async () => {
  const frames = shards(text, 5, 41);
  assert.ok(frames.length >= 3);
  for (let erased = 0; erased < frames.length; erased++) {
    const decoder = new RescueDatagrams(5, () => 41);
    const accepted = frames.filter((_, i) => i !== erased).reverse();
    let completed;
    for (const bytes of accepted) {
      completed = decoder.push(bytes, 10) ?? completed;
    }
    assert.ok(completed);
    assert.equal(completed.recovered, erased !== frames.length - 1);
    assert.equal(await inflateRescueDatagram(completed), text);
    assert.equal(decoder.push(frames[erased], 11), undefined);
  }
});

test('generation, decode length, merge window, and fragment expiry block stale copies', async () => {
  const frames = shards(text, 7, 41);
  const receiver = new RescueDatagrams(7, () => 41);
  assert.equal(receiver.push(shards(text, 6, 41)[0], 7), undefined);
  assert.equal(receiver.push(shards(text, 7, 49)[0], 7), undefined);
  assert.equal(receiver.push(frames[0], 7), undefined);
  for (const frame of frames.slice(1)) assert.equal(receiver.push(frame, 158), undefined);

  const malformed = shards(text, 7, 41);
  for (const bytes of malformed) new DataView(bytes.buffer).setUint16(16, 16);
  const separate = new RescueDatagrams(7, () => 41);
  let complete;
  for (const bytes of malformed) complete = separate.push(bytes, 0) ?? complete;
  assert.ok(complete);
  assert.equal(await inflateRescueDatagram(complete), undefined);
});
