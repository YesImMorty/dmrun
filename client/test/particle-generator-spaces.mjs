import assert from 'node:assert/strict';
import { interpolateColor, sampleParticleValue } from '../dist/particle-generator.js';
import { particleColor } from '../dist/particles.js';

const rng = () => 0.5;
const fixedVector = (a) => ({gen:'vector',a,b:a,rand:0});
assert.deepEqual(sampleParticleValue({op:'*',x:[2,0,1,0,3,-1],of:fixedVector([2,3])}, rng), [5,8,0]);
assert.deepEqual(sampleParticleValue({op:'*',x:[1,0,0,0,1,0,0,0,1,10,20,30],of:fixedVector([1,2,3])}, rng), [11,22,33]);
const rgba = [0,1,0,0, 0,0,1,0, 1,0,0,0, 0,0,0,1, 1,2,3,0];
assert.deepEqual(sampleParticleValue({op:'*',x:rgba,of:fixedVector([2,3,4])}, rng), [5,4,6]);
assert.deepEqual(sampleParticleValue({op:'*',x:2,of:{gen:'color',a:rgba,b:rgba,rand:0}}, rng), rgba.map(x => x * 2));
assert.deepEqual(sampleParticleValue({op:'/',x:2,of:{gen:'color',a:rgba,b:rgba,rand:0}}, rng), rgba.map(x => x / 2));

assert.equal(interpolateColor('#ff0000', '#0000ff', 0.5), '#7f007f');
assert.equal(interpolateColor('#ff0000', '#0000ff', 0.5, 1), '#ff00ff');
assert.equal(interpolateColor('#ff0000', '#0000ff', 0.5, 2), '#ff00ff');
assert.equal(interpolateColor('#ff0000', '#0000ff', 0.5, 3), '#800080');
assert.equal(interpolateColor('#000000', '#ffffff', 0.5), '#7f7f7f');
assert.equal(interpolateColor('#000000', '#ffffff', 0.5, 3), '#808080');
assert.equal(interpolateColor('#ff000080', '#0000ffff', 0.5, 2), '#ff00ffbf');
assert.equal(particleColor({color:0.5}, {id:1,gradient:['#000','#fff']}), '#7f7f7f');
assert.equal(particleColor({color:0.5}, {id:1,gradient:{stops:['#ff0000','#0000ff'],space:1}}), '#ff00ff');
assert.equal(particleColor({color:0.5}, {id:1,gradient:{stops:['#ff0000','#0000ff'],space:3}}), '#800080');
console.log('PASS particle generator matrices and gradient color spaces');

for (const space of [0, 1, 2, 3]) {
  // Colors either side of hue zero use the short arc. Transparent endpoints
  // keep their own RGB while alpha interpolates independently.
  assert.equal(interpolateColor('#ff001100', '#ff1100ff', -1, space), '#ff001100');
  assert.equal(interpolateColor('#ff001100', '#ff1100ff', 2, space), '#ff1100ff');
  assert.equal(interpolateColor('#ff001100', '#ff1100ff', 0.5, space).slice(7), space === 3 ? '80' : '7f');
  const sample = (index, stops) => particleColor({ color: index }, { id: 1, gradient: { stops, space } });
  const stops = [0, 1, '#000000', 2, '#ffffff', 'loop'];
  assert.equal(sample(-0.5, stops), sample(1.5, stops));
  assert.equal(sample(0.5, stops), '#000000');
  assert.equal(sample(2, stops), '#000000');
  const shifted = [2, '#000000', 3, '#ffffff', 'loop'];
  assert.equal(sample(-0.5, shifted), sample(2.5, shifted));
  assert.equal(sample(3, shifted), '#000000');
  assert.equal(sample(Infinity, stops), undefined);
  assert.equal(sample(0.1, [0.5, '#00ff00', 0.5, '#000000', 'loop']), '#00ff00');
  assert.equal(sample(1.9, [0.5, '#00ff00', 0.5, '#000000', 'loop']), '#000000');
}
assert.equal(interpolateColor('#ff0011', '#ff1100', 0.5, 1), '#ff0000');
assert.equal(interpolateColor('#ff0011', '#ff1100', 0.5, 2), '#ff0000');
