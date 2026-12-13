import assert from 'node:assert/strict';
import { alphaMaskOffset } from '../dist/mask.js';

assert.deepEqual(alphaMaskOffset(160, 160, 32, 32), [64, 64]);
assert.deepEqual(alphaMaskOffset(160, 160, 32, 32, 32, 32), [96, 32]);
assert.deepEqual(alphaMaskOffset(161, 159, 32, 32, -2, -3), [62.5, 66.5]);
assert.deepEqual(alphaMaskOffset(160, 160, 160, 160), [0, 0]);
console.log('PASS alpha mask placement');
