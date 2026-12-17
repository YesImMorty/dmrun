import assert from 'node:assert/strict';
import { deflateRawSync } from 'node:zlib';
import { DmrbDecoder, dmrbNeedsInflate, isDmrbFrame } from '../dist/protocol.js';
import { inflateRawBytes } from '../dist/socket.js';
import { applyPoses, applyRows, ViewAppearances } from '../dist/view-delta.js';
import { departingViewEdge } from '../dist/view.js';
import { flatten } from '../dist/sprites.js';
const old = [[1, 'a'], [2, 'b'], [3, 'c']];
assert.deepEqual(applyRows(old, [[2, 'changed'], [4, 'new']], [4, 2, 1, 2]),
  [[4, 'new'], [2, 'changed'], [1, 'a'], [2, 'changed']]);
assert.throws(() => applyRows(old, [], [9]), /unknown object 9/);
const repeated = [[1,'first'],[1,'last']];
const resolved = applyRows(repeated, [], [1,1]);
assert.deepEqual(resolved, [repeated[1], repeated[1]]);
assert.equal(applyRows(resolved, [], [1,1]), resolved);
assert.deepEqual(applyRows(resolved, [[1,'update']], [1,1]), [[1,'update'],[1,'update']]);
console.log('PASS incremental view rows');

const turf = (id, x, y) => [id, x, y, 0, '', { i: 'floor.dmi' }];
const tile = turf(10, 4, 3);
const previous = { cx: 3, cy: 3, rx: 1, ry: 1, atoms: [
  turf(1, 2, 2), turf(2, 2, 3), turf(3, 3, 2), turf(4, 3, 3), tile,
] };
const next = { ...previous, cx: 4, cy: 4, atoms: [tile, turf(11, 5, 4)] };
assert.deepEqual(departingViewEdge(previous, next, 32, 32).map(row => row[0]), [1, 2, 3]);
assert.deepEqual(departingViewEdge(previous, { ...next, cy: 3 }, 32, 0).map(row => row[0]), [1, 2]);
assert.equal(departingViewEdge(previous, { ...next, atoms: [turf(12, 4, 3)] }, 32, 32), null);
const departed = { ...next, edgeForget: [[2, 2]] };
assert.deepEqual(departingViewEdge(previous, departed, 32, 32).map(row => row[0]), [2, 3]);
// Fast-East / fast-North pixel movement: sx=24, eyeX=-8 => gx=-16 while x=+8 (+dx*32).
// Asymmetric spans retain left-1, bottom-1, and simultaneously right+1/top+1 margins.
{
  const dx = 1, dy = 1, sx = 24, sy = 24, eyeX = -8, eyeY = -8;
  const gx = -sx - eyeX, gy = -sy - eyeY; // -16, -16
  const followCameraOffset = [8, 8];
  const x = followCameraOffset[0] + dx * 32, y = followCameraOffset[1] + dy * 32; // +40, +40
  const leftPx = Math.max(0, x, gx, dx > 0 ? dx * 32 : 0);
  const rightPx = Math.max(0, -x, -gx, dx < 0 ? -dx * 32 : 0);
  const bottomPx = Math.max(0, y, gy, dy > 0 ? dy * 32 : 0);
  const topPx = Math.max(0, -y, -gy, dy < 0 ? -dy * 32 : 0);
  const prevFast = {
    cx: 3, cy: 3, rx: 1, ry: 1, atoms: [
      turf(1, 2, 2), turf(2, 2, 3), turf(3, 3, 2), turf(4, 3, 3), tile,
      turf(20, 6, 4), // right + 1
      turf(21, 4, 6), // top + 1
    ],
  };
  const nextFast = { ...prevFast, cx: 4, cy: 4, atoms: [tile, turf(11, 5, 4)] };
  // Old scalar selection (|gx| >= |x| when followCameraOffset=[-24,-24] => x=+8, gx=-16) dropped left-1 & bottom-1.
  const xSmall = -24 + dx * 32, ySmall = -24 + dy * 32; // +8, +8
  const leftSmall = Math.max(0, xSmall, gx, dx > 0 ? dx * 32 : 0);
  const rightSmall = Math.max(0, -xSmall, -gx, 0);
  const bottomSmall = Math.max(0, ySmall, gy, dy > 0 ? dy * 32 : 0);
  const topSmall = Math.max(0, -ySmall, -gy, 0);
  assert.deepEqual(
    departingViewEdge(prevFast, nextFast, leftSmall, rightSmall, bottomSmall, topSmall).map(row => row[0]),
    [1, 2, 3, 20, 21],
  );
  assert.deepEqual(
    departingViewEdge(prevFast, nextFast, leftPx, rightPx, bottomPx, topPx).map(row => row[0]),
    [1, 2, 3, 20, 21],
  );
}
const sprites = [], hits = [];
flatten([15, 0, 0, 3, '', { m: 2 }], sprites, { n: 0 }, [32, 32], hits);
flatten([16, 0, 0, 3, '', { m: 1 }], sprites, { n: 0 }, [32, 32], hits);
assert.equal(sprites.length, 0);
assert.deepEqual(hits.map(op => [op.id, op.abs, op.mo]), [[15, [32, 32], 2]]);
console.log('PASS camera edge clipping and iconless opaque hit boxes');

const cache = new ViewAppearances();
const firstApp = { i: 'first.dmi' }, nextApp = { i: 'second.dmi' };
const packet = (t, atoms, screen) => ({ t, ac: 1,
  atoms: atoms.map(a => [1, 2, 3, 0, '', a]), screen: screen.map(a => [9, 'CENTER', '', a]) });
const first = packet('view', [[7, firstApp], 7], [[7, nextApp], 7]);
cache.decode(first);
assert.deepEqual(first.atoms.map(r => r[5]), [firstApp, firstApp]);
assert.deepEqual(first.screen.map(r => r[3]), [nextApp, nextApp]);
const delta = packet('view_delta', [7], []);
cache.decode(delta);
assert.deepEqual(delta.atoms[0][5], nextApp);
assert.throws(() => cache.decode(packet('view', [7], [])), /Unknown view appearance/);
assert.throws(() => new ViewAppearances().decode(packet('view_delta', [7], [])), /Unknown view appearance/);
console.log('PASS scoped appearance slots, replacement and full resync');
const orders = new ViewAppearances();
orders.decode({ t: 'view', ac: 1, atoms: [3, 9, 1, 4, 7].map(id => [id, 0, 0, 1, '', {}]), screen: [] });
const copy = { t: 'view_delta', ac: 1, atoms: [], screen: [], atom_runs: [[1, 3], 18, [0, 2]], screen_runs: null };
orders.decode(copy);
assert.deepEqual(copy.atom_order, [9, 1, 4, 18, 3, 9]);
const same = { ...copy, atom_runs: null, screen_runs: [] };
orders.decode(same);
assert.equal(same.atom_order, copy.atom_order);
assert.deepEqual(same.screen_order, []);
assert.throws(() => orders.decode({ ...same, atom_runs: [[6, 1]] }), /Invalid view order range/);
console.log('PASS view order ranges, duplicates, unchanged and removal');

const layers = new ViewAppearances();
const hair = { i: 'hair.dmi' }, hat = { i: 'hat.dmi' };
const layered = packet('view', [[5, { u: [[0, hair], 0], o: [[0, hat], 0] }, 1], 5], []);
layers.decode(layered);
assert.deepEqual(layered.atoms[1][5], { u: [hair, hair], o: [hat, hat] });
const reuseLayer = packet('view_delta', [], [[1, { o: [0] }, 1]]);
layers.decode(reuseLayer);
assert.deepEqual(reuseLayer.screen[0][3].o, [hat]);
assert.throws(() => layers.decode(packet('view', [[1, { u: [0] }, 1]], [])), /Unknown view layer/);
console.log('PASS ordered overlay slots across rows, replacements and full resync');

const origApp = { i: 'mob.dmi', d: 2, x: 5, y: -3 };
const origRow = [42, 10, 20, 2, 'Alice', origApp];
const baseView = applyRows([], [origRow, [99, 10, 20, 0, '', { i: 'floor.dmi' }]], [42, 99]);
const stepped = applyPoses(baseView, [[42, 11, 20, 8, -4, 4, 6]]);
assert.deepEqual(origRow[5], { i: 'mob.dmi', d: 2, x: 5, y: -3 });
assert.deepEqual(stepped[0], [42, 11, 20, 2, 'Alice', { i: 'mob.dmi', d: 4, x: 13, y: -7, step: [8, -4] }, 6]);
assert.equal(stepped[1], baseView[1]);
const reset = applyPoses(applyRows(stepped, [], [42, 99]), [[42, 11, 20, 0, 0, 1, 0]]);
assert.deepEqual(reset[0], [42, 11, 20, 2, 'Alice', { i: 'mob.dmi', d: 1, x: 5, y: -3 }]);
// Image attachment rows retain loc/anchor/mouse/plane metadata when updated by a pose delta.
const imgRow = [77, 10, 20, 2, '', { i: 'fx.dmi', d: 2 }, 4, 42, 0, 0, 1, -4];
const movedImg = applyPoses([imgRow], [[77, 11, 20, 0, 0, 4, 0]]);
assert.deepEqual(movedImg[0], [77, 11, 20, 2, '', { i: 'fx.dmi', d: 4 }, 0, 42, 0, 0, 1, -4]);
console.log('PASS compact pose deltas preserve pixel offsets, image attachments and immutability');

// DMRB v1 binary view decode test (full + compressed delta with poses, RLE atom order, sightShade, edgeGuard, edgeForget, moveTrace).
{
  const writeVarU32 = (out, v) => {
    let n = v >>> 0;
    while (n >= 0x80) { out.push((n & 0x7f) | 0x80); n >>>= 7; }
    out.push(n);
  };
  const writeVarI32 = (out, v) => writeVarU32(out, ((v << 1) ^ (v >> 31)) >>> 0);
  const writeU16 = (out, v) => out.push(v & 0xff, (v >>> 8) & 0xff);
  const writeI16 = (out, v) => writeU16(out, v & 0xffff);
  const writeU32 = (out, v) => out.push(v & 0xff, (v >>> 8) & 0xff, (v >>> 16) & 0xff, (v >>> 24) & 0xff);
  const writeF32 = (out, v) => {
    const b = new ArrayBuffer(4);
    new DataView(b).setFloat32(0, v, true);
    out.push(...new Uint8Array(b));
  };
  const makeHeader = (flags, seq, cx, cy, cz, rx, ry) => {
    const h = [0x44, 0x4d, 0x52, 0x42, 1, flags];
    writeU32(h, seq);
    writeU32(h, cx | 0); writeU32(h, cy | 0); writeU32(h, cz | 0);
    writeU16(h, rx * 2 + 1); writeU16(h, ry * 2 + 1);
    writeU16(h, 32); writeU16(h, 32);
    writeF32(h, 12.5); writeF32(h, 0.5);
    return h;
  };
  const dec = new DmrbDecoder();

  // Frame 1: Full DMRB with 2 atoms (turf 10, mob 42) + 1 screen object.
  const fullBody = [];
  const strs = ['floor.dmi', 'mob.dmi', 'Alice', 'CENTER'];
  writeVarU32(fullBody, strs.length);
  for (const s of strs) { const b = new TextEncoder().encode(s); writeVarU32(fullBody, b.length); fullBody.push(...b); }
  writeVarU32(fullBody, 0); // layer_defs
  writeVarU32(fullBody, 0); // app_defs
  writeVarU32(fullBody, 2); // atom_count
  // Atom 0: turf 10 at (10,20), app define slot 0 { i: 'floor.dmi' }
  fullBody.push((0 & 3) | (1 << 3)); writeVarU32(fullBody, 10); fullBody.push(0, 0);
  writeU16(fullBody, 0); writeU16(fullBody, 1 << 0); writeVarU32(fullBody, 1);
  // Atom 1: mob 42 at (10,20), name='Alice', app define slot 1 { i: 'mob.dmi', d: 2 }, glide=4
  fullBody.push((2 & 3) | (1 << 2) | (1 << 3) | (1 << 5)); writeVarU32(fullBody, 42); fullBody.push(0, 0);
  writeVarU32(fullBody, 3); writeU16(fullBody, 1); writeU16(fullBody, (1 << 0) | (1 << 2));
  writeVarU32(fullBody, 2); writeVarI32(fullBody, 2); writeF32(fullBody, 4);
  // Screen (FLAG_HAS_SCREEN): 1 item
  writeVarU32(fullBody, 1);
  fullBody.push((1 << 0) | (0 << 2)); writeVarU32(fullBody, 99); writeVarU32(fullBody, 4); writeU16(fullBody, 0);
  const fullPacket = new Uint8Array([...makeHeader((1 << 0) | (1 << 5) | (1 << 7), 1, 10, 20, 1, 7, 7), ...fullBody]);
  assert.equal(isDmrbFrame(fullPacket), true);
  assert.equal(dmrbNeedsInflate(fullPacket), false);
  const fullView = dec.decode(fullPacket);
  assert.equal(fullView.t, 'view');
  assert.equal(fullView.atoms.length, 2);
  assert.equal(fullView.screen.length, 1);

  // Frame 2: Compressed DELTA DMRB moving east (11,20) with pose delta, RLE copy run + new turf 11, sightShade, edgeGuard, edgeForget, moveTrace.
  const deltaBody = [];
  writeVarU32(deltaBody, 0); // strings
  writeVarU32(deltaBody, 0); // layer_defs
  writeVarU32(deltaBody, 0); // app_defs
  writeVarU32(deltaBody, 1); // 1 new turf atom (id 11 at 11,20 -> rel 0,0) reusing slot 0
  deltaBody.push((0 & 3) | (0 << 3)); writeVarU32(deltaBody, 11); deltaBody.push(0, 0); writeU16(deltaBody, 0);
  // Poses: 1 pose for mob 42 at (11,20), step (8,0), glide 6, dir 4
  writeVarU32(deltaBody, 1);
  deltaBody.push(4 | (1 << 4) | (1 << 5)); writeVarU32(deltaBody, 42); deltaBody.push(0, 0);
  writeI16(deltaBody, 8); writeI16(deltaBody, 0); writeF32(deltaBody, 6);
  // Atom order (runs mode 1): copy [0,2] then literal 11
  deltaBody.push(1); writeVarU32(deltaBody, 2);
  writeVarU32(deltaBody, 0 << 1); writeVarU32(deltaBody, 2);
  writeVarU32(deltaBody, (11 << 1) | 1);
  // Extras: mobId, eyeId, sightShade, edgeGuard, edgeForget, moveTrace, cz
  const em = (1 << 0) | (1 << 1) | (1 << 6) | (1 << 8) | (1 << 9) | (1 << 10) | (1 << 11);
  writeU16(deltaBody, em);
  writeVarU32(deltaBody, 42); writeVarU32(deltaBody, 42);
  writeVarU32(deltaBody, 2); writeVarU32(deltaBody, 1); deltaBody.push(0x5a); // sightShade -> 'a5'
  writeVarU32(deltaBody, 1); writeVarU32(deltaBody, 11); // edgeGuard
  writeVarU32(deltaBody, 1); writeVarI32(deltaBody, 9); writeVarI32(deltaBody, 20); // edgeForget
  writeVarU32(deltaBody, 7); deltaBody.push(2); writeVarI32(deltaBody, 1); writeVarI32(deltaBody, 0); // moveTrace grid +1,0
  const rawDeltaBody = new Uint8Array(deltaBody);
  const compDeltaBody = new Uint8Array(deflateRawSync(rawDeltaBody));
  const deltaHeader = makeHeader((1 << 1) | (1 << 2) | (1 << 3) | (1 << 4) | (1 << 5) | (1 << 6), 2, 11, 20, 1, 7, 7);
  const compLen = []; writeU32(compLen, rawDeltaBody.byteLength);
  const deltaPacket = new Uint8Array([...deltaHeader, ...compLen, ...compDeltaBody]);
  assert.equal(dmrbNeedsInflate(deltaPacket), true);

  // Decode using fflate fallback (simulate browser without DecompressionStream deflate-raw).
  const prevDS = globalThis.DecompressionStream;
  globalThis.DecompressionStream = undefined;
  let decodedDelta;
  try {
    decodedDelta = await dec.decodeAsync(deltaPacket, inflateRawBytes);
  } finally {
    globalThis.DecompressionStream = prevDS;
  }
  assert.equal(decodedDelta.t, 'view_delta');
  assert.deepEqual(decodedDelta.atom_order, [10, 42, 11]);
  assert.deepEqual(decodedDelta.poses, [[42, 11, 20, 8, 0, 4, 6]]);
  assert.equal(decodedDelta.sightShade, 'a5');
  assert.deepEqual(decodedDelta.edgeGuard, [11]);
  assert.deepEqual(decodedDelta.edgeForget, [[9, 20]]);
  assert.deepEqual(decodedDelta.moveTrace, { seq: 7, path: 'grid', dx: 1, dy: 0 });
  const merged = applyPoses(applyRows(fullView.atoms, decodedDelta.atoms, decodedDelta.atom_order), decodedDelta.poses);
  assert.equal(merged.length, 3);
  assert.deepEqual(merged[1], [42, 11, 20, 2, 'Alice', { i: 'mob.dmi', d: 4, x: 8, step: [8, 0] }, 6]);
  console.log('PASS DMRB v1 binary full+compressed delta movement decode with fflate fallback');

  // Frame 3: DMRB v1 EXTRA_EYE_PIXEL (1 << 13) + EXTRA_CLIENT_ANIM (1 << 14) decode and validation (#190).
  const expectedClientAnim = [
    { s: 12.5, l: 1, parallel: false, st: [{ t: 5, e: 1, v: [['x', 0, 160], ['y', 0, -64]] }] },
  ];
  const animBytes = new TextEncoder().encode(JSON.stringify(expectedClientAnim));
  const camBody = [];
  writeVarU32(camBody, 0); // strings
  writeVarU32(camBody, 0); // layer_defs
  writeVarU32(camBody, 0); // app_defs
  writeVarU32(camBody, 0); // atoms
  camBody.push(0); // atom_order unchanged
  const camExtrasMask = (1 << 11) | (1 << 13) | (1 << 14);
  writeU16(camBody, camExtrasMask);
  writeF32(camBody, 160);
  writeF32(camBody, -64);
  writeVarU32(camBody, animBytes.byteLength);
  camBody.push(...animBytes);
  const camFlags = (1 << 1) | (1 << 3) | (1 << 5) | (1 << 6); // DELTA | HAS_ORDER_RUNS | PIPELINE | HAS_EXTRAS
  const camPacket = new Uint8Array([...makeHeader(camFlags, 3, 11, 20, 1, 7, 7), ...camBody]);
  const camDecoded = dec.decode(camPacket);
  assert.equal(camDecoded.t, 'view_delta');
  assert.deepEqual(camDecoded.eyePixel, [160, -64]);
  assert.deepEqual(camDecoded.clientAnim, expectedClientAnim);

  // Non-finite eyePixel and oversized clientAnim must be rejected.
  const nanBody = [];
  writeVarU32(nanBody, 0); writeVarU32(nanBody, 0); writeVarU32(nanBody, 0); writeVarU32(nanBody, 0);
  nanBody.push(0);
  writeU16(nanBody, 1 << 13);
  writeF32(nanBody, Number.NaN); writeF32(nanBody, 0);
  assert.throws(
    () => dec.decode(new Uint8Array([...makeHeader(camFlags, 4, 11, 20, 1, 7, 7), ...nanBody])),
    /Non-finite eyePixel/,
  );
  const bigBody = [];
  writeVarU32(bigBody, 0); writeVarU32(bigBody, 0); writeVarU32(bigBody, 0); writeVarU32(bigBody, 0);
  bigBody.push(0);
  writeU16(bigBody, 1 << 14);
  writeVarU32(bigBody, 65537);
  assert.throws(
    () => dec.decode(new Uint8Array([...makeHeader(camFlags, 5, 11, 20, 1, 7, 7), ...bigBody])),
    /clientAnim length/,
  );
  console.log('PASS DMRB v1 EXTRA_EYE_PIXEL and EXTRA_CLIENT_ANIM decode and validation');

  // Frame 4: DMRB v1 EXTRA_SIGHT_TURF_OPAQUE (1 << 15) decode, omission fallback, and length cap.
  const turfBody = [];
  writeVarU32(turfBody, 0); writeVarU32(turfBody, 0); writeVarU32(turfBody, 0); writeVarU32(turfBody, 0);
  turfBody.push(0);
  writeU16(turfBody, (1 << 6) | (1 << 7) | (1 << 15));
  writeVarU32(turfBody, 3); writeVarU32(turfBody, 2); turfBody.push(0x21, 0x03); // sightShade -> '123'
  writeVarU32(turfBody, 3); writeVarU32(turfBody, 2); turfBody.push(0xf7, 0x05); // sightOpaque -> '7f5'
  writeVarU32(turfBody, 3); writeVarU32(turfBody, 2); turfBody.push(0x42, 0x01); // sightTurfOpaque -> '241'
  const turfDecoded = dec.decode(new Uint8Array([...makeHeader(camFlags, 6, 11, 20, 1, 1, 1), ...turfBody]));
  assert.equal(turfDecoded.sightShade, '123');
  assert.equal(turfDecoded.sightOpaque, '7f5');
  assert.equal(turfDecoded.sightTurfOpaque, '241');

  // When bit 15 is unset (older server), sightTurfOpaque remains undefined.
  const legacyBody = [];
  writeVarU32(legacyBody, 0); writeVarU32(legacyBody, 0); writeVarU32(legacyBody, 0); writeVarU32(legacyBody, 0);
  legacyBody.push(0);
  writeU16(legacyBody, 1 << 7);
  writeVarU32(legacyBody, 2); writeVarU32(legacyBody, 1); legacyBody.push(0x3c);
  const legacyDecoded = dec.decode(new Uint8Array([...makeHeader(camFlags, 7, 11, 20, 1, 1, 1), ...legacyBody]));
  assert.equal(legacyDecoded.sightOpaque, 'c3');
  assert.equal(legacyDecoded.sightTurfOpaque, undefined);

  // Oversized sightTurfOpaque must be rejected cleanly.
  const badTurfBody = [];
  writeVarU32(badTurfBody, 0); writeVarU32(badTurfBody, 0); writeVarU32(badTurfBody, 0); writeVarU32(badTurfBody, 0);
  badTurfBody.push(0);
  writeU16(badTurfBody, 1 << 15);
  writeVarU32(badTurfBody, 2); writeVarU32(badTurfBody, 8193);
  assert.throws(
    () => dec.decode(new Uint8Array([...makeHeader(camFlags, 8, 11, 20, 1, 1, 1), ...badTurfBody])),
    /sightTurfOpaque length/,
  );
  console.log('PASS DMRB v1 EXTRA_SIGHT_TURF_OPAQUE decode, fallback and validation');
}
