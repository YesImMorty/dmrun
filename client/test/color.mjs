import assert from 'node:assert/strict';
import { applyColorMatrices, applyColorMatrix, colorMatrix } from '../dist/color.js';

function convert(color, pixel) {
  const matrix = colorMatrix(color);
  assert.ok(matrix);
  const data = new Uint8ClampedArray(pixel);
  applyColorMatrix(data, matrix);
  return [...data];
}

// The four input channels can independently light four corners of a tile.
assert.deepEqual(convert([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 1, 1, 1, 0, 0, 0, 0, 1], [64, 32, 16, 128]), [192, 160, 144, 255]);
assert.deepEqual(convert([0, 1, 0, 1, 0, 0, 0, 0, 1], [10, 20, 30, 255]), [20, 10, 30, 255]);
assert.deepEqual(convert([null, null, null, null, '#333f'], [0, 0, 0, 0]), [51, 51, 51, 255]);
assert.deepEqual(convert('#80ff40', [100, 100, 100, 255]), [50, 100, 25, 255]);
assert.equal(colorMatrix([1, 2]), null);
// Adjacent filters keep their intermediate clamping (tg's light cutoff does
// a negative offset followed by a positive one).
const staged = new Uint8ClampedArray([10, 80, 200, 255]);
const offset = n => [1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1, n,n,n,0];
applyColorMatrices(staged, [offset(-0.2), offset(0.2)]);
assert.deepEqual([...staged], [51, 80, 200, 255]);
// Diagonal scaling/offsets, including alpha and clamping, agree with the
// general matrix product for a broad selection of input pixels.
const diagonal = [0.7,0,0,0, 0,1.2,0,0, 0,0,-0.5,0, 0,0,0,0.25, 0.1,-0.2,0.9,0.3];
const pixels = Uint8ClampedArray.from({ length: 256 * 4 }, (_, i) => (i * 67 + 31) % 256);
const expected = pixels.slice();
for (let i = 0; i < expected.length; i += 4) {
  const channels = [...expected.slice(i, i + 4)];
  for (let c = 0; c < 4; c++) expected[i + c] = channels.reduce((n, value, row) => n + value * diagonal[row * 4 + c], 255 * diagonal[16 + c]);
}
applyColorMatrix(pixels, diagonal);
assert.deepEqual(pixels, expected);
const mixed = [0.2,0.3,-0.1,0.5, 0.5,0.1,0.2,0.3, -0.2,0.4,0.6,0.7, 0.8,-0.1,0.2,0.4, 0.1,-0.2,0.3,-0.1];
const mixedPixels = Uint8ClampedArray.from({ length: 256 * 4 }, (_, i) => (i * 41 + 7) % 256);
const mixedExpected = mixedPixels.slice();
for (let i = 0; i < mixedExpected.length; i += 4) {
  const [r, g, b, a] = mixedExpected.slice(i, i + 4);
  for (let c = 0; c < 4; c++) mixedExpected[i + c] = r * mixed[c] + g * mixed[4 + c] + b * mixed[8 + c] + a * mixed[12 + c] + 255 * mixed[16 + c];
}
applyColorMatrix(mixedPixels, mixed);
assert.deepEqual(mixedPixels, mixedExpected);
const grayscale = [0.2,0.2,0.2,0.5, 0.5,0.5,0.5,0.3, -0.2,-0.2,-0.2,0.7, 0.8,0.8,0.8,0.4, 0.1,0.1,0.1,-0.1];
const grayPixels = Uint8ClampedArray.from({ length: 256 * 4 }, (_, i) => (i * 53 + 17) % 256);
const grayExpected = grayPixels.slice();
for (let i = 0; i < grayExpected.length; i += 4) {
  const [r, g, b, a] = grayExpected.slice(i, i + 4);
  for (let c = 0; c < 4; c++) grayExpected[i + c] = r * grayscale[c] + g * grayscale[4 + c] + b * grayscale[8 + c] + a * grayscale[12 + c] + 255 * grayscale[16 + c];
}
applyColorMatrix(grayPixels, grayscale);
assert.deepEqual(grayPixels, grayExpected);
// Saturating masks must treat transparent black differently from any nonzero
// channel, even if that channel has an alpha of zero.
const boost = [...Array(16).fill(255), 0, 0, 0, 0];
const boosted = new Uint8ClampedArray([0,0,0,0, 0,0,0,1, 0,1,0,0, 10,20,30,40]);
applyColorMatrix(boosted, boost);
assert.deepEqual([...boosted], [0,0,0,0, 255,255,255,255, 255,255,255,255, 255,255,255,255]);
const emissive = [0,0,0,1/3, 0,0,0,1/3, 0,0,0,1/3, 0,0,0,0, 1,1,1,0];
assert.deepEqual(convert(emissive, [30, 60, 90, 0]), [255,255,255,60]);
console.log('PASS color matrices');
