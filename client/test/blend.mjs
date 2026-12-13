import assert from 'node:assert/strict';
import { isOpaque, multiplyPixels } from '../dist/blend.js';

// Transparent destinations stay transparent; a source cannot create a mask.
const destination = new Uint8ClampedArray([
  0, 0, 0, 0,
  200, 160, 120, 255,
  200, 160, 120, 64,
  200, 160, 120, 128,
]);
const source = new Uint8ClampedArray([
  255, 255, 255, 255,
  128, 64, 255, 255,
  128, 64, 255, 255,
  0, 128, 255, 128,
]);
multiplyPixels(destination, source);
assert.deepEqual([...destination], [
  0, 0, 0, 0,
  100, 40, 120, 255,
  100, 40, 120, 64,
  100, 120, 120, 128,
]);
assert.equal(isOpaque(new Uint8ClampedArray([1, 2, 3, 255, 4, 5, 6, 255])), true);
assert.equal(isOpaque(new Uint8ClampedArray([1, 2, 3, 255, 4, 5, 6, 254])), false);
// Every source alpha/color pair agrees exactly with the direct formula.
const allSources = new Uint8ClampedArray(256 * 256 * 4);
const allDestinations = new Uint8ClampedArray(allSources.length);
const expected = new Uint8ClampedArray(allSources.length);
for (let alpha = 0; alpha < 256; alpha++) for (let color = 0; color < 256; color++) {
  const i = (alpha * 256 + color) * 4;
  const amount = alpha / 255;
  allSources.set([color, color, color, alpha], i);
  allDestinations.set([173, 91, 42, 255], i);
  expected.set([173 * (1 - amount + amount * color / 255), 91 * (1 - amount + amount * color / 255), 42 * (1 - amount + amount * color / 255), 255], i);
}
multiplyPixels(allDestinations, allSources);
assert.deepEqual(allDestinations, expected);
console.log('PASS masked multiply');
