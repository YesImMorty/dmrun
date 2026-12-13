import assert from 'node:assert/strict';
import { drawTileGrid, tileGrid } from '../dist/tile-grid.js';

assert.deepEqual(tileGrid([[0,0], [32,0], [64,0], [0,32], [32,32], [64,32]], 32), [3,2]);
assert.deepEqual(tileGrid([[5,6], [5,38]], 32), [1,2]);
assert.equal(tileGrid([[0,0]], 32), null);
assert.equal(tileGrid([[0,0], [64,0]], 32), null);
assert.equal(tileGrid([[0,0], [32,0], [0,32]], 32), null);
assert.equal(tileGrid([[0,0], [32,0], [32,32], [0,32]], 32), null);
const calls = [];
const ctx = {
  createPattern: () => 'pattern',
  save: () => calls.push(['save']),
  translate: (...args) => calls.push(['translate', ...args]),
  fillRect: (...args) => calls.push(['fillRect', ...args]),
  restore: () => calls.push(['restore']),
  drawImage: (...args) => calls.push(['drawImage', ...args.slice(1)]),
};
drawTileGrid(ctx, {}, 10, 40, 32, 32, [2, 3], 32);
assert.deepEqual(calls, [['save'], ['translate', 10, -24], ['fillRect', 0, 0, 64, 96], ['restore']]);
calls.length = 0;
drawTileGrid(ctx, {}, 10, 40, 64, 32, [2, 2], 32);
assert.deepEqual(calls, [['drawImage', 10, 40], ['drawImage', 42, 40], ['drawImage', 10, 8], ['drawImage', 42, 8]]);
console.log('PASS screen tile grids');
