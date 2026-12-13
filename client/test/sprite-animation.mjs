import assert from 'node:assert/strict';
import { test } from 'node:test';
import { flickDuration, frameIndex } from '../dist/sprites.js';

test('finite DMI loops stop on the terminal frame and keep the facing', () => {
  const state = { o: 8, d: 4, f: 3, delays: [1, 2, 0.5] };
  const frames = loop => [0, 99, 100, 299, 300, 349, 350, 450, 699, 700, 9000]
    .map(time => frameIndex({ ...state, loop }, 4, time));
  assert.deepEqual(frames(0), [10, 10, 14, 14, 18, 18, 10, 14, 18, 10, 14]);
  assert.deepEqual(frames(1), [10, 10, 14, 14, 18, 18, 18, 18, 18, 18, 18]);
  assert.deepEqual(frames(2), [10, 10, 14, 14, 18, 18, 10, 14, 18, 18, 18]);
});

test('rewind reuses the reverse frame delays and holds the first frame after a finite run', () => {
  const state = { o: 0, d: 1, f: 3, delays: [1, 2, 0.5], rewind: true };
  assert.equal(flickDuration(state), 550);
  const times = [0, 100, 300, 350, 549, 550, 650, 850, 900, 1099, 1100, 1200];
  assert.deepEqual(times.map(t => frameIndex(state, 2, t)), [0, 1, 2, 1, 1, 0, 1, 2, 1, 1, 0, 1]);
  assert.deepEqual(times.map(t => frameIndex({ ...state, loop: 2 }, 2, t)), [0, 1, 2, 1, 1, 0, 1, 2, 1, 1, 0, 0]);
  assert.deepEqual(times.map(t => frameIndex(state, 2, t, true)), [0, 1, 2, 1, 1, 0, 0, 0, 0, 0, 0, 0]);
});

test('an explicit zero delay does not add an extra decisecond', () => {
  const state = { o: 0, d: 1, f: 3, delays: [0, 1, 2], loop: 1 };
  assert.equal(flickDuration(state), 300);
  assert.deepEqual([0, 99, 100, 299, 300].map(t => frameIndex(state, 2, t)), [1, 1, 2, 2, 2]);
});

test('diagonal dirs map to EAST/WEST on 4-dir states instead of falling back to SOUTH', () => {
  // DIR_ORDER = [2 (SOUTH), 1 (NORTH), 4 (EAST), 8 (WEST)]
  const st = { o: 0, d: 4, f: 2, delays: [1, 1] };
  assert.equal(frameIndex(st, 5, 0), 2);  // NORTH|EAST -> EAST (idx 2)
  assert.equal(frameIndex(st, 6, 0), 2);  // SOUTH|EAST -> EAST (idx 2)
  assert.equal(frameIndex(st, 9, 0), 3);  // NORTH|WEST -> WEST (idx 3)
  assert.equal(frameIndex(st, 10, 0), 3); // SOUTH|WEST -> WEST (idx 3)
});

test('movement=1 DMI states stay on frame 0 when stationary and animate while moving', () => {
  const bola = { o: 10, d: 1, f: 4, delays: [0.5, 0.5, 0.5, 0.5], movement: true };
  assert.equal(frameIndex(bola, 2, 0, false, false), 10);
  assert.equal(frameIndex(bola, 2, 75, false, false), 10);
  assert.equal(frameIndex(bola, 2, 150, false, false), 10);
  assert.equal(frameIndex(bola, 2, 75, false, true), 11);
  assert.equal(frameIndex(bola, 2, 125, false, true), 12);
});
