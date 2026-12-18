import assert from 'node:assert/strict';
import { MovementTelemetry } from '../dist/movement-telemetry.js';

const view = (offset, time) => ({ cx: 100, cy: 20, cz: 2, mobId: 4, eyeId: 4, eyeStep: [offset, 0], wt: time });

// New views arrive throughout the closed door wait. No position has arrived
// that is eligible for a camera submission until movement continues.
const door = new MovementTelemetry();
door.hold(100, 4, view(0, 1));
door.submit(100, 3200, 640);
door.receive(150, view(8, 1.5));
door.submit(158, 3208, 640);
for (let t = 200; t < 750; t += 50) door.receive(t, view(8, t / 100));
assert.deepEqual(door.sample(745), {
  active: true, viewGap: 50, positionGap: 595, positionWorldGap: undefined,
  cameraGap: 587, pending: 8, coalesced: 0, callbacks: 0, paced: 0, submissions: 2,
});
door.receive(750, view(16, 7.5));
door.submit(762, 3216, 640);
assert.equal(door.sample(762).positionWorldGap, 600);
door.hold(770, 0);
assert.equal(door.sample(1000).positionGap, 600);
assert.equal(door.sample(6771), undefined);

// Delivery pauses between successive world updates. Two newly received steps
// can precede one submission, so retain the oldest outstanding arrival.
const burst = new MovementTelemetry();
burst.hold(1000, 4, view(0, 1));
burst.submit(1000, 3200, 640);
burst.receive(1050, view(8, 1.5));
burst.submit(1052, 3208, 640);
burst.receive(1500, view(16, 2));
burst.receive(1501, view(24, 2.5));
burst.callback(1508, true);
burst.callback(1524, false);
burst.submit(1530, 3221, 640);
assert.deepEqual(burst.sample(1530), {
  active: true, viewGap: 450, positionGap: 450, positionWorldGap: 50,
  cameraGap: 478, pending: 30, coalesced: 1, callbacks: 2, paced: 1, submissions: 3,
});
burst.hold(1540, 8, view(24, 2.5));
assert.equal(burst.sample(1540).positionGap, 0);
burst.receive(1560, { ...view(24, 3), cz: 3 });
assert.equal(burst.sample(1560).viewGap, 0);
burst.hold(1562, 0);
assert.equal(burst.sample(1563).submissions, 0);

// Match the 17:05 open corridor pattern: uninterrupted callbacks, two
// unchanged camera samples, then a rendered displacement. World time and
// arrival time have independent gaps, and no absolute pose leaves this class.
const corridor = new MovementTelemetry(500);
corridor.hold(500, 4, view(0, 10));
corridor.callback(500, false);
corridor.sampleCamera(501, 3200, 640);
corridor.submit(502, 3200, 640);
corridor.socketCallback(507, true);
corridor.socketCallback(510, true);
corridor.receive(515, view(8, 10.5));
corridor.callback(516, false);
corridor.sampleCamera(517, 3200, 640);
corridor.skipSubmit(518, 'between-pixels');
corridor.callback(533, false);
corridor.sampleCamera(534, 3200, 640);
corridor.skipSubmit(535, 'between-pixels');
corridor.receive(549, view(16, 11));
corridor.callback(550, true);
corridor.callback(566, false);
corridor.sampleCamera(567, 3218, 640);
corridor.submit(569, 3218, 640);
corridor.hold(572, 0);
const trace = JSON.parse(await (await corridor.exportTrace(580)).text());
const type = name => trace.events.filter(e => e.type === name);
assert.deepEqual(type('hold').map(e => [e.msFromStart, e.segment, e.direction]), [[0, 1, 4], [72, 1, 0]]);
assert.deepEqual(type('ws-callback').map(e => [e.msFromStart, e.compressed]), [[7, true], [10, true]]);
assert.deepEqual(type('view-applied').map(e => [e.msFromStart, e.dx, e.positionGapMs, e.worldGapMs]), [[15, 8, 15, undefined], [49, 8, 34, 50]]);
assert.deepEqual(type('callback').map(e => e.paced), [false, false, false, true, false]);
assert.deepEqual(type('camera-sample').map(e => e.dx), [undefined, 0, 0, 18]);
assert.deepEqual(type('no-submit').map(e => e.frame), [2, 3]);
assert.deepEqual(type('client-submit').map(e => [e.frame, e.dx, e.pendingMs]), [[1, undefined, 0], [5, 18, 54]]);
assert.doesNotMatch(JSON.stringify(trace), /3200|3218|mobId|eyeId|payload/);

// Relative tile and step components survive a tile-boundary crossing, while
// a followed-eye discontinuity emits flags without exposing identity or position.
const detail = new MovementTelemetry(1000);
detail.hold(1000, 4, { ...view(29, 20), eyeId: 123456, mobId: 654321 });
detail.callback(1001, false, 998);
detail.receive(1004, { ...view(3, 20.5), cx: 101, eyeId: 123456, mobId: 654321,
  moveTrace: { seq: 7, path: 'pixel-cross', dx: 6, dy: 0 } });
detail.callback(1008, false, 1003);
detail.sampleCamera(1009, 3235, 640, 1003, true, [0.25, -0.125], 'prior');
detail.callback(1017, false, 1016);
detail.sampleCamera(1018, 3236, 640, 1016, false);
detail.callback(1025, false, 1024);
detail.sampleCamera(1026, 3236, 640, 1024, false);
detail.receive(1040, { ...view(0, 21), cx: 600, cz: 4, eyeId: 123457, mobId: 654321 });
const detailTrace = JSON.parse(await (await detail.exportTrace(1050)).text());
const positionDetails = detailTrace.events.filter(event => !!event.viewDetail);
assert.deepEqual(positionDetails.map(event => [event.dx, event.viewDetail]), [
  [6, { sample: 1, tile: [32, 0], step: [-26, 0], worldGapMs: 50, path: 'pixel-cross', moveSeq: 7 }],
  [undefined, { sample: 2, reset: 2 | 8 | 16 }],
]);
assert.deepEqual(detailTrace.events.filter(event => event.cameraDetail).map(event => [event.frame, event.cameraDetail]), [
  [2, { sample: 1, rafFromViewMs: -1, previousRafFromViewMs: -6, glideActive: true, glideSample: 'prior', path: 'phase-relay', phase: [0.25, -0.125] }],
  [3, { sample: 1, rafFromViewMs: 12, previousRafFromViewMs: -6, glideActive: false, path: 'rounded' }],
]);
assert.doesNotMatch(JSON.stringify(detailTrace), /123456|123457|654321|3235|3236|mobId|eyeId/);

// Backend is read once, at local export, regardless of slow frames. A device
// name or unevaluated renderer preference cannot leak through the enum.
let actualRenderer = 'webgl';
const backendTrace = new MovementTelemetry(1000, () => actualRenderer);
assert.equal(JSON.parse(await (await backendTrace.exportTrace(1001)).text()).renderer, 'webgl');
actualRenderer = 'device model';
assert.equal(JSON.parse(await (await backendTrace.exportTrace(1002)).text()).renderer, undefined);

// Recording retains the opening seconds through a multi-minute session.
const longSession = new MovementTelemetry(100);
for (let frame = 0; frame < 20_000; frame++) {
  longSession.callback(100 + frame * 16, false);
  if (frame % 256 === 0) await new Promise(resolve => setTimeout(resolve, 0));
}
const full = JSON.parse(await (await longSession.exportTrace(320_101)).text());
assert.equal(full.durationMs, 320_001);
assert.equal(full.droppedEvents, 0);
assert.equal(full.events.length, 20_000);
assert.equal(full.events[0].msFromStart, 0);
assert.equal(full.events.at(-1).frame, 20_000);
assert.ok(full.events.every((e, index, all) => index === 0 || e.msFromStart >= all[index - 1].msFromStart));

// One synchronous burst cannot grow the live allocation without bound.
const limited = new MovementTelemetry();
for (let frame = 0; frame < 17_000; frame++) limited.callback(frame, false);
const capped = JSON.parse(await (await limited.exportTrace(17_000)).text());
assert.ok(capped.droppedEvents > 0);
assert.equal(capped.events.length + capped.droppedEvents, 17_000);

// Simulate a 240 Hz display generating 3 records per callback while the
// network temporarily rejects batches. Catch-up must beat the live event rate.
const inputRate = new MovementTelemetry(0);
const saved = [];
let rejected;
let retry = true;
let active = 0;
const originalFetch = globalThis.fetch;
globalThis.fetch = async (_url, { body }) => {
  assert.equal(active++, 0, 'upload requests must not overlap');
  try {
    const batch = JSON.parse(await body.text());
    if (retry) {
      rejected ??= batch;
      return new Response(null, { status: 503 });
    }
    saved.push(batch);
    return new Response(null, { status: 204 });
  } finally {
    active--;
  }
};
try {
  inputRate.trace.setUpload(true);
  for (let block = 0; block < 120; block++) {
    for (let f = 0; f < 6; f++) {
      const now = (block * 6 + f) * (1000 / 240);
      inputRate.callback(now, false);
      inputRate.socketCallback(now, true);
      inputRate.receive(now, view(0, now / 100));
    }
    await new Promise(resolve => setTimeout(resolve, 25));
    if (block === 49) {
      assert.equal(inputRate.trace.uploadState, 'retrying');
      retry = false;
    }
  }
  const deadline = performance.now() + 8000;
  while (saved.reduce((total, batch) => total + batch.events.length, 0) < 2160 && performance.now() < deadline) {
    await new Promise(resolve => setTimeout(resolve, 100));
  }
  assert.deepEqual(saved[0], rejected);
  assert.deepEqual(saved.map(batch => batch.sequence), saved.map((_, index) => index));
  assert.equal(saved.reduce((total, batch) => total + batch.events.length, 0), 2160, 'backfill did not catch up');
  const downloaded = JSON.parse(await (await inputRate.exportTrace(3000)).text());
  assert.equal(downloaded.uploadSessionId, saved[0].sessionId);
  assert.equal(downloaded.events.length, 2160);
  assert.equal(downloaded.droppedEvents, 0);
} finally {
  inputRate.trace.close();
  globalThis.fetch = originalFetch;
}

// Slow-frame events supplement, rather than replace, the camera ledger.
const slow = new MovementTelemetry(100);
const stages = {
  beforeCameraMs: 2, assetsMs: 3, hoverMs: 1, gpuPipelineMs: 24,
  gpuGraphMs: 12, gpuPresentMs: 5, canvasMs: 0, maptextMs: 0,
};
slow.slowFrame(99, 'webgl', 30, 28, stages);
assert.equal(slow.timingFrame, false);
slow.hold(100, 4, view(0, 1));
slow.callback(101, false);
assert.equal(slow.timingFrame, true);
slow.slowFrame(123, 'webgl', 22, 20, stages);
slow.slowFrame(131, 'webgl', 30, 28, { ...stages, privateValue: 'omit me' });
assert.deepEqual(JSON.parse(await (await slow.exportTrace(140)).text()).events.filter(event => event.type === 'slow-frame'), [
  { type: 'slow-frame', frame: 1, direction: 4, segment: 1, msFromStart: 31,
    backend: 'webgl', totalMs: 30, afterCameraMs: 28, ...stages },
]);

// Keep slow samples in local export, but upload only after a 204 announces
// support. A server without the header still receives ordinary batches.
const featureTrace = new MovementTelemetry(100);
const featureBatches = [];
const oldFetch = globalThis.fetch;
globalThis.fetch = async (_url, { body }) => {
  featureBatches.push(JSON.parse(await body.text()));
  return new Response(null, {
    status: 204,
    headers: featureBatches.length >= 2 ? { 'X-DMRun-Movement-Features': 'slow-frame-v1, view-transport-v1' } : {},
  });
};
try {
  const record = at => {
    featureTrace.hold(at, 4, view(0, 1));
    featureTrace.callback(at + 1, false);
    featureTrace.slowFrame(at + 30, 'webgl', 30, 28, stages);
    const sample = { seq: at, generatedMs: 1, enqueuedMs: 2, writeStartMs: 3, encodedMs: 4, flushedMs: 5 };
    featureTrace.transportFlushed(at + 31, featureTrace.transportCapture - 1, [sample]);
    featureTrace.transportFlushed(at + 32, featureTrace.transportCapture,
      [{ ...sample, encodedMs: 7 }, { ...sample, username: 'discard' }, sample]);
    const wire = { ...view(0, 1), transportCapture: featureTrace.transportCapture, transportSeq: at };
    featureTrace.viewTextReady(wire, featureTrace.socketCallback(at + 33, true), at + 34);
    featureTrace.receive(at + 35, wire);
  };
  const waitForBatches = async count => {
    const deadline = performance.now() + 3000;
    while (featureBatches.length < count && performance.now() < deadline) {
      await new Promise(resolve => setTimeout(resolve, 25));
    }
    assert.equal(featureBatches.length, count);
  };
  record(100);
  featureTrace.trace.setUpload(true);
  await waitForBatches(1);
  record(200);
  await waitForBatches(2);
  record(300);
  await waitForBatches(3);
  assert.deepEqual(featureBatches.map(batch => batch.sequence), [0, 1, 2]);
  assert.deepEqual(featureBatches.map(batch => batch.events.some(e => e.type === 'slow-frame')), [false, false, true]);
  const locallyRecorded = JSON.parse(await (await featureTrace.exportTrace(400)).text()).events;
  assert.equal(locallyRecorded.filter(e => e.type === 'slow-frame').length, 3);
  assert.deepEqual(locallyRecorded.filter(e => e.type === 'transport-flush').map(e => e.transport.seq), [100, 200, 300]);
  for (const event of locallyRecorded.filter(e => e.type === 'transport-flush')) {
    assert.deepEqual(Object.keys(event.transport).sort(), ['encodedMs', 'enqueuedMs', 'flushedMs', 'generatedMs', 'seq', 'writeStartMs']);
  }
  assert.deepEqual(featureBatches.map(batch => batch.events.some(e => e.type === 'transport-flush')), [false, false, true]);
  assert.deepEqual(featureBatches.map(batch => batch.events.some(e => e.transportSeq)), [false, false, true]);
} finally {
  featureTrace.trace.close();
  globalThis.fetch = oldFetch;
}

// Join the original delta even after it becomes a hydrated view. Plain text
// is ready at onmessage. A pending record from an earlier F3 panel is ignored.
const timing = new MovementTelemetry(1000);
const prior = new MovementTelemetry(900);
const plain = view(0, 1);
const delta = view(11, 1.5);
const delayed = view(22, 2);
timing.viewTextReady(plain, timing.socketCallback(1010, false), 0);
timing.viewTextReady(delta, timing.socketCallback(1011, true), 1022);
timing.viewTextReady(delayed, prior.socketCallback(999, true), 1023);
timing.receive(1030, plain);
timing.hold(1031, 4, plain);
timing.receive(1032, { ...delta }, delta);
timing.receive(1040, delayed);
const timedEvents = JSON.parse(await (await timing.exportTrace(1041)).text()).events;
assert.deepEqual(timedEvents.filter(e => e.type === 'ws-callback').map(e => e.socketSeq), [1, 2]);
assert.deepEqual(timedEvents.filter(e => e.type === 'view-applied').map(e => [e.msFromStart, e.delivery]), [
  [30, { seq: 1, socketMs: 10, textReadyMs: 10 }],
  [32, { seq: 2, socketMs: 11, textReadyMs: 22 }],
  [40, undefined],
]);
