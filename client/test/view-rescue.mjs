import assert from 'node:assert/strict';
import { ViewRescue } from '../dist/view-rescue.js';

const OriginalSocket = globalThis.WebSocket;
const originalDocument = globalThis.document;
const originalPerformance = globalThis.performance;
let packetTime = 0;
const endpoint = new URL('ws://localhost:8380/?rescue=aux');
const sockets = [];
globalThis.document = { hidden: false };
globalThis.WebSocket = class {
  static OPEN = 1;
  static CLOSING = 2;
  readyState = 1;
  sent = [];

  constructor(url) { this.url = url; sockets.push(this); }
  send(text) { this.sent.push(JSON.parse(text)); }
  close() { this.readyState = 2; }
  message(value) { this.onmessage({ data: JSON.stringify(value) }); }
};

let direction = 4;
let offers = 0;
let revision = 0;
const rescue = new ViewRescue(endpoint, () => direction, () => offers++, {getIntentRevision: () => revision});
const delivered = [];
const wrapped = (seq, packet) => ({ t: 'rescue_packet', seq, packet });
const delta = { t: 'view_delta', atoms: [] };
const clock = { t: 'clock', wt: 5 };
const step = (cx) => ({ cx, cy: 1, cz: 1, atoms: [] });

try {
  // Callbacks and poll() must use the same clock, independent of Node startup
  // time. A busy runner can exceed the entire lease before importing this test.
  globalThis.performance = { now: () => packetTime };
  rescue.poll(0);
  assert.equal(offers, 0);
  rescue.capable = true;
  rescue.poll(10);
  rescue.poll(20);
  assert.equal(offers, 1);
  rescue.offer('00000000-0000-4000-a000-000000000001', 'private-token', packet => delivered.push(packet));
  const [socket] = sockets;
  socket.onopen();
  assert.deepEqual(socket.sent[0], { t: 'rescue_pair',
    ticket: '00000000-0000-4000-a000-000000000001', session: 'private-token' });
  assert.equal(socket.url, endpoint.href);
  socket.message({ t: 'rescue_ready' });
  assert.deepEqual(rescue.primary(wrapped(1, clock), 100), clock);
  rescue.noteView(50, step(0), step(1));
  rescue.noteView(100, step(1), step(2));
  packetTime = 165;
  rescue.poll(packetTime);
  assert.deepEqual(socket.sent.at(-1), { t: 'rescue_get', from: 2, grace: 0 });

  // A future packet must wait; it cannot seed an appearance or view cache.
  socket.message(wrapped(3, clock));
  assert.deepEqual(delivered, []);
  socket.message(wrapped(2, delta));
  assert.deepEqual(delivered, [delta, clock]);
  assert.equal(rescue.primary(wrapped(2, delta), 166), undefined);
  assert.equal(rescue.primary(wrapped(3, clock), 170), undefined);
  const orderedEffect = { t: 'msg', text: 'normal event' };
  assert.deepEqual(delivered, [delta, clock]);
  assert.deepEqual(rescue.primary(wrapped(4, orderedEffect), 195), orderedEffect);

  rescue.noteView(195, step(2), step(3));
  packetTime = 285;
  rescue.poll(packetTime);
  assert.equal(rescue.stats.requests, 2);
  // A key release and re-press can take place between two animation frames.
  // A delayed side response belongs to the old hold even if its direction matches.
  revision += 2;
  socket.message(wrapped(5, delta));
  assert.deepEqual(delivered, [delta, clock]);
  assert.deepEqual(rescue.primary(wrapped(5, clock), 293), clock);
  // A late copy cannot update the view even with unchanged input.
  rescue.noteView(360, step(3), step(4));
  packetTime = 450;
  rescue.poll(packetTime);
  assert.equal(rescue.stats.requests, 3);
  packetTime += 200;
  socket.message(wrapped(6, delta));
  assert.deepEqual(delivered, [delta, clock]);
  direction = 0;
  rescue.poll(packetTime);
  assert.equal(rescue.stats.timeouts, 1);
  socket.message(wrapped(6, orderedEffect));
  assert.deepEqual(delivered, [delta, clock]);
  assert.deepEqual(rescue.primary(wrapped(6, orderedEffect), 655), orderedEffect);
  assert.equal(rescue.stats.auxiliary, 2);
  assert.equal(rescue.stats.duplicate, 2);
  rescue.close();
  socket.message(wrapped(5, delta));
  assert.deepEqual(delivered, [delta, clock]);

  // Proactive QUIC mode delivers without a RescueGet lease, dedupes primary, and falls back silently.
  const proactiveDelivered = [];
  packetTime = 0;
  let closed = false;
  const pRescue = new ViewRescue(endpoint, () => 0, () => offers++, { failDelivery: () => { closed = true; } });
  pRescue.capable = true;
  pRescue.proactive = true;
  pRescue.poll(0);
  pRescue.offer('00000000-0000-4000-a000-000000000002', 'tok', packet => proactiveDelivered.push(packet));
  const pSocket = sockets.at(-1);
  pSocket.onopen();
  pSocket.message({ t: 'rescue_ready' });
  pSocket.message(wrapped(1, delta));
  pSocket.message(wrapped(2, clock));
  assert.deepEqual(proactiveDelivered, [delta, clock]);
  assert.equal(pRescue.primary(wrapped(1, delta), 10), undefined);
  assert.equal(pRescue.primary(wrapped(2, clock), 12), undefined);
  assert.deepEqual(pRescue.primary(wrapped(3, delta), 15), delta);
  pSocket.onclose();
  assert.equal(pRescue.quicStatus().state, 'primary');
  assert.equal(closed, false);
  pRescue.close();

  // Binary DMRB full-frame resync: recover cleanly if a server resets binary_seq to 1
  // (e.g. admin spawn / leave body on older servers) or skips dropped frames before a full resync.
  const makeDmrb = (seq, flags) => {
    const buf = new Uint8Array(40);
    buf.set([0x44, 0x4d, 0x52, 0x42, 1, flags], 0);
    new DataView(buf.buffer).setUint32(6, seq, true);
    return buf;
  };
  const bRescue = new ViewRescue(endpoint, () => 0, () => offers++);
  bRescue.capable = true;
  assert.equal(bRescue.primaryBinary(makeDmrb(1, 1), 10), true); // FULL seq=1
  assert.equal(bRescue.primaryBinary(makeDmrb(2, 2), 20), true); // DELTA seq=2
  assert.equal(bRescue.primaryBinary(makeDmrb(3, 2), 30), true); // DELTA seq=3
  // Server resets binary_seq to 1 on mob transfer -> FULL seq=1 must resync instead of freezing!
  assert.equal(bRescue.primaryBinary(makeDmrb(1, 1), 40), true);
  assert.equal(bRescue.primaryBinary(makeDmrb(2, 2), 50), true);
  // Server skips dropped stale frames before sending FULL resync -> FULL seq=9 must resync!
  assert.equal(bRescue.primaryBinary(makeDmrb(9, 1), 60), true);
  assert.equal(bRescue.primaryBinary(makeDmrb(10, 2), 70), true);
  // Delta frames still enforce strict sequence rules: duplicate dropped, gap throws.
  assert.equal(bRescue.primaryBinary(makeDmrb(10, 2), 80), false);
  assert.throws(() => bRescue.primaryBinary(makeDmrb(12, 2), 90), /Invalid primary view sequence/);
  bRescue.close();
} finally {
  rescue.close();
  globalThis.WebSocket = OriginalSocket;
  globalThis.document = originalDocument;
  globalThis.performance = originalPerformance;
}
