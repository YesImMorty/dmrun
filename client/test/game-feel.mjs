import assert from 'node:assert/strict';
import { test } from 'node:test';
import { JSDOM } from 'jsdom';
import { deflateRawSync } from 'node:zlib';
import { CameraFollow, clickPulseFrame, MapFeedback, FrameClock, FramePacer, PerformanceMeter, wireBytes } from '../dist/game-feel.js';
import { TILE } from '../dist/sprites.js';

test('a discrete camera step converges without overshoot at a variable frame rate', () => {
  const camera = new CameraFollow();
  camera.setCenter(0, 0);
  assert.deepEqual(camera.sample(0, 0, 0, true), [0, 0]);
  assert.equal(camera.setCenter(TILE, -TILE), false);
  assert.deepEqual(camera.sample(0, 0, 0, true), [TILE, -TILE]);
  const offsets = [8, 16, 24, 39, 85, 120].map(now => camera.sample(now, 0, 0, true));
  assert.ok(offsets[0][0] > 0 && offsets[0][0] < TILE);
  for (let i = 0; i < offsets.length; i++) {
    const [x, y] = offsets[i];
    assert.ok(x >= 0 && x <= (offsets[i - 1]?.[0] ?? TILE));
    assert.equal(y, -x || 0);
  }
  assert.deepEqual(offsets.at(-1), [0, 0]);
});

test('reversing a discrete center change begins immediately without carrying velocity', () => {
  const camera = new CameraFollow();
  camera.setCenter(0, 0);
  camera.sample(0, 0, 0, true);
  camera.setCenter(TILE, 0);
  const moving = camera.sample(5, 0, 0, true)[0];
  const worldBefore = TILE - moving;
  camera.setCenter(0, 0);
  const worldAfter = -camera.sample(6, 0, 0, true)[0];
  assert.ok(worldAfter > 0 && worldAfter < worldBefore);
  assert.deepEqual(camera.sample(150, 0, 0, true), [0, 0]);
});

test('walking follows the exact fractional glide in both camera modes', () => {
  const camera = new CameraFollow();
  camera.setCenter(0, 0);
  camera.sample(0, 0, 0, true);
  camera.setCenter(TILE, 0);
  assert.deepEqual(camera.sample(16, 21.35, 0, true, true), [21.35, 0]);
  assert.deepEqual(camera.sample(17, 20, 0, false), [20, 0]);
  assert.deepEqual(camera.sample(18, 20, 0, true), [20, 0]);
  assert.deepEqual(camera.sample(400, 0, 0, true), [0, 0]);
});

test('the camera snaps beyond four tiles and resets for a viewport discontinuity', () => {
  const camera = new CameraFollow();
  camera.setCenter(0, 0);
  camera.sample(0, 0, 0, true);
  assert.equal(camera.setCenter(3 * TILE, 0), false);
  assert.equal(camera.sample(10, 0, 0, true)[0] > 0, true);
  assert.equal(camera.setCenter(-TILE - 1, 0), true);
  assert.deepEqual(camera.sample(20, 0, 0, true), [0, 0]);
  camera.setCenter(-2 * TILE, 0);
  assert.equal(camera.sample(30, 0, 0, true)[0] < 0, true);
  camera.setCenter(-2 * TILE, 0, true);
  assert.deepEqual(camera.sample(31, 0, 0, true), [0, 0]);
});

test('a click ring expands and eases out over 180 ms, with reduced motion skipping it', () => {
  const first = clickPulseFrame(0, false);
  const middle = clickPulseFrame(90, false);
  const last = clickPulseFrame(179, false);
  assert.ok(first.scale < middle.scale && middle.scale < last.scale);
  assert.ok(first.opacity > middle.opacity && middle.opacity > last.opacity);
  assert.equal(clickPulseFrame(180, false), null);
  assert.equal(clickPulseFrame(0, true), null);
});

test('map feedback repositions and clears click rings', t => {
  const { window } = new JSDOM('<div id="layer"></div>');
  t.after(() => window.close());
  let reduce = false;
  const original = Object.getOwnPropertyDescriptor(globalThis, 'matchMedia');
  Object.defineProperty(globalThis, 'matchMedia', {
    configurable: true,
    value(query) {
      assert.equal(query, '(prefers-reduced-motion: reduce)');
      return { matches: reduce };
    },
  });
  t.after(() => {
    if (original) Object.defineProperty(globalThis, 'matchMedia', original);
    else delete globalThis.matchMedia;
  });
  const layer = window.document.getElementById('layer');
  const feedback = new MapFeedback(layer);
  let left = 21;
  feedback.pulse(0, () => [left, 40]);
  const pulse = layer.querySelector('.click-pulse');
  assert.equal(pulse.style.left, '');
  assert.match(pulse.style.transform, /^translate3d\(21cqw, 40cqh, 0\) translate\(-50%, -50%\) scale\(/);
  left = 33;
  feedback.update(90);
  assert.match(pulse.style.transform, /^translate3d\(33cqw, 40cqh, 0\) translate\(-50%, -50%\) scale\(/);
  reduce = true;
  feedback.update(91);
  feedback.pulse(91, () => [1, 2]);
  assert.equal(layer.querySelector('.click-pulse'), null);

  reduce = false;
  feedback.pulse(100, () => [10, 20]);
  feedback.update(280);
  assert.equal(layer.querySelector('.click-pulse'), null);
});

test('performance meter uses UTF-8 and compressed message bytes, elapsed time and idle windows', () => {
  const message = JSON.stringify({ t: 'msg', text: '你好 🚀' });
  assert.equal(wireBytes(message), Buffer.byteLength(message, 'utf8'));
  assert.ok(wireBytes(message) > message.length);
  const compressed = deflateRawSync(Buffer.from(message.repeat(100)));
  const framed = new ArrayBuffer(compressed.length + 4);
  new DataView(framed).setUint32(0, Buffer.byteLength(message) * 100);
  new Uint8Array(framed).set(compressed, 4);
  assert.equal(wireBytes(framed), compressed.length + 4);

  const meter = new PerformanceMeter();
  assert.equal(meter.frame(0), undefined);
  meter.receive(wireBytes(message));
  meter.receive(wireBytes(framed));
  // 100 callbacks, 50 actual draws. A cached frame still samples frame cadence.
  for (let i = 1; i < 100; i++) assert.equal(meter.frame(i * 10, i % 2 ? undefined : 2), undefined);
  assert.deepEqual(meter.frame(1000, 2), {
    fps: 100, drawnFps: 50, frameMs: 10, drawMs: 2, downlinkKB: (Buffer.byteLength(message) + compressed.length + 4) / 1000,
  });
  meter.receive(2500);
  const idle = meter.frame(2250);
  assert.equal(idle.drawnFps, 0);
  assert.equal(idle.fps, 1000 / idle.frameMs);
  assert.equal(idle.drawMs, 0);
  assert.equal(idle.downlinkKB, 2);
  meter.reset();
  assert.equal(meter.frame(8000), undefined);
  assert.equal(meter.frame(9000).downlinkKB, 0);
});

test('capped rAF pacing holds its phase under jitter and drops missed slots', () => {
  for (const cap of [30,60,120,144]) {
    const pacer = new FramePacer(), times = [];
    for (let i=0; i<1441; i++) {
      const now = i*1000/144 + Math.sin(i)*0.12;
      if (pacer.allows(now,String(cap))) times.push(now);
    }
    assert.equal(times.length, cap*10+1);
    times.forEach((now,i) => assert.ok(Math.abs(now-i*1000/cap) < 7.2));
    assert.equal(pacer.allows(30000, String(cap)), true);
    assert.equal(pacer.allows(30001, String(cap)), false);
    for (const mode of ['vsync','uncapped']) assert.equal(pacer.allows(30002,mode), true);
  }
});

test('rounded display timestamps preserve frame slots and reduce velocity ripple', () => {
  for (const hz of [60, 120, 144]) for (const quantum of [1, 2, 4]) {
    const clock = new FrameClock(), pacer = new FramePacer();
    const period = 1000 / hz;
    let rawError = 0, filteredError = 0, last = 0, previous = 0, accepted = 0;
    for (let i = 0; i < 600; ++i) {
      const stamp = quantum * Math.floor(i * period / quantum);
      const now = clock.at(stamp);
      if (i > 40) {
        rawError += Math.abs(stamp - previous - period);
        filteredError += Math.abs(now - last - period);
      }
      assert(now >= last && Math.abs(now - stamp) <= quantum);
      if (pacer.allows(now, String(hz))) accepted++;
      previous = stamp;
      last = now;
    }
    assert(filteredError < rawError * 0.6, `${hz} Hz, ${quantum} ms clock`);
    assert(accepted >= 598, `${hz} Hz, ${quantum} ms clock lost ${600 - accepted} slots`);
  }
});

test('display clock neither advances twice nor replays missed frames after a stall', () => {
  const clock = new FrameClock();
  for (const stamp of [0, 16, 32, 32, 64, 80, 96, 4000, 4008, 4016]) {
    assert.equal(clock.at(stamp), stamp);
  }
});
