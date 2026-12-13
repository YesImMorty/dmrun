import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createDeflateRaw, createInflateRaw, deflateRawSync, constants } from 'node:zlib';
import { SocketDecoder, inflateRawBytes, rawInflater, socketUrl } from '../dist/socket.js';

test('WS URL preserves HTTPS, IPv6, subpath, port override and escaped query', () => {
  const params = new URLSearchParams({ key: 'A&B' });
  assert.equal(socketUrl('https://[::1]:8000/ss13/?ws=8443#ticket', '8443', params).href,
    'wss://[::1]:8443/ss13/?key=A%26B');
  assert.equal(socketUrl('http://localhost:8380/index.html', null, params).href,
    'ws://localhost:8380/?key=A%26B');
});

test('raw stream delivers every sync-flushed record before close and starts fresh on reconnect', async () => {
  for (let session = 0; session < 2; session++) {
    const compressor = createDeflateRaw();
    const native = createInflateRaw();
    const unpacked = [];
    native.on('data', part => unpacked.push(part));
    const expected = [], received = [], writes = [];
    let deliver;
    const decoder = new SocketDecoder(rawInflater(), (s, n, receipt) => {
      const i = received.length;
      assert.deepEqual(receipt, i % 4 ? { session, i } : undefined);
      assert.ok(n > 4);
      received.push(s);
      if (deliver?.count === received.length) deliver.resolve();
    }, () => {});
    let output = [];
    compressor.on('data', bytes => output.push(bytes));
    for (let i = 0; i < 1024; i++) {
      const s = JSON.stringify({ i, session, name: '你好', text: '🌍'.repeat(i === 999 ? 131072 : 8) });
      expected.push(s);
      compressor.write(s);
      await new Promise(resolve => compressor.flush(constants.Z_SYNC_FLUSH, resolve));
      const compressed = Buffer.concat(output);
      output = [];
      assert.equal(compressed.subarray(-4).toString('hex'), '0000ffff');
      const frame = new Uint8Array(4 + compressed.length);
      new DataView(frame.buffer).setUint32(0, Buffer.byteLength(s));
      frame.set(compressed, 4);
      native.write(compressed);
      writes.push(decoder.write(frame.buffer, i % 4 ? { session, i } : undefined));
      if (i === 0 || i % 64 === 63) {
        await Promise.all(writes.splice(0));
        if (received.length < i + 1) {
          await new Promise((resolve, reject) => {
            const timeout = setTimeout(() => reject(new Error('Sync flush stalled')), 2000);
            deliver = { count: i + 1, resolve: () => { clearTimeout(timeout); resolve(); } };
          });
        }
        assert.equal(received.length, i + 1);
      }
    }
    await decoder.finish();
    native.end(Buffer.from([3, 0]));
    await new Promise((resolve, reject) => native.once('end', resolve).once('error', reject));
    assert.equal(Buffer.concat(unpacked).toString(), expected.join(''));
    assert.deepEqual(received, expected);
    compressor.destroy();
  }
});

test('inflateRawBytes works with DecompressionStream and with fflate fallback, enforcing exact length cap', async () => {
  const plain = new TextEncoder().encode('hello dmrun movement payload '.repeat(40));
  const compressed = new Uint8Array(deflateRawSync(plain));

  // Native DecompressionStream path.
  const nativeOut = await inflateRawBytes(compressed, plain.byteLength);
  assert.deepEqual(nativeOut, plain);
  await assert.rejects(() => inflateRawBytes(compressed, plain.byteLength - 5), /exceeded expected/);
  await assert.rejects(() => inflateRawBytes(compressed, plain.byteLength + 5), /length mismatch/);

  // Fallback path when DecompressionStream('deflate-raw') is unavailable.
  const prev = globalThis.DecompressionStream;
  globalThis.DecompressionStream = undefined;
  try {
    assert.equal(rawInflater(), undefined);
    const fallbackOut = await inflateRawBytes(compressed, plain.byteLength);
    assert.deepEqual(fallbackOut, plain);
    await assert.rejects(() => inflateRawBytes(compressed, plain.byteLength - 5), /exceeded expected/);
    await assert.rejects(() => inflateRawBytes(compressed, plain.byteLength + 5), /length mismatch/);
    await assert.rejects(() => inflateRawBytes(compressed, 17 * 1024 * 1024), /Invalid inflated length/);
  } finally {
    globalThis.DecompressionStream = prev;
  }
});
