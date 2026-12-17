import assert from 'node:assert/strict';
import { test } from 'node:test';
import { GLCompositor } from '../dist/gl-compositor.js';
import { WebGPUCompositor } from '../dist/wgpu-compositor.js';
import { interpolateColor, particleColorString, sampleParticleValue } from '../dist/particle-generator.js';
import { ParticleEmitter, particleColor, projectParticle, projectParticleCorners, transformParticleSprite } from '../dist/particles.js';
import { canvasSurfaceClip, particleSurfaceClip, placeParticleClip, submapClip, withSurfaceClip } from '../dist/submap-renderer.js';

const rng = () => 0.5;
const fixedVector = (a) => ({ gen: 'vector', a, b: a, rand: 0 });
const approx = (a, b, eps = 1e-6) => {
  assert.equal(a.length, b.length);
  for (let i = 0; i < a.length; i++) assert.ok(Math.abs(a[i] - b[i]) <= eps, `index ${i}: ${a[i]} !== ${b[i]}`);
};

test('projectParticle and transformParticleSprite propagate owner transform onto positions, axes and perspective corners', () => {
  // 2D positions default z to 0 instead of returning null.
  assert.deepEqual(projectParticle([3, 4]), { position: [3, 4, 0], axes: [1, 0, 0, 0, 1, 0] });

  // Owner 90-degree CCW rotation + translation (5, -3) applied after particle affine transform.
  const ownerTr = [0, -1, 5, 1, 0, -3];
  const specTr = [2, 0, 1, 0, 3, -1];
  const projected = projectParticle([2, 4, 0], specTr, ownerTr);
  // After specTr: (5, 11). After ownerTr: (-11 + 5, 5 - 3) = (-6, 2).
  // Axes: ownerLinear * specLinear = [[0,-1],[1,0]] * [[2,0],[0,3]] = [[0,-3],[2,0]].
  assert.deepEqual(projected, { position: [-6, 2, 0], axes: [0, -3, 0, 2, 0, 0] });

  // 20-element transform matrix (from BYOND bridge/color-matrix layout) projects correctly.
  const m20 = [
    2, 0, 0, 0,
    0, 3, 0, 0,
    0, 0, 1, 0,
    0, 0, 0, 1,
    10, 20, 0, 1,
  ];
  assert.deepEqual(projectParticle([1, 2, 3], m20), { position: [12, 26, 3], axes: [2, 0, 0, 0, 3, 0] });

  // Affine particle sprite vs 4x4 perspective corners agree exactly at all 4 corners under owner transform.
  const p = {
    position: [10, 20], velocity: [0, 0, 0], scale: [2, 3], grow: [0, 0],
    age: 0, lifespan: 10, fade: 0, fadein: 0, friction: 0, born: 0,
    rotation: 90, spin: 0, color: '#fff', colorChange: 0, icon: '', state: '',
  };
  const identity16 = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1];
  const full = transformParticleSprite(p, 4, 6, identity16, ownerTr);
  assert.ok(full && full.transform && full.corners);
  approx(full.position, [-15, 7, 0]);
  approx(full.transform, [2, 0, 0, 0, 3, 0]);
  // Corner (u=0,v=0) is (-19, -2), (1,0) is (-11, -2), (0,1) is (-19, 16), (1,1) is (-11, 16).
  const expected = [-19, -2, -11, -2, -19, 16, -11, 16];
  for (let i = 0; i < 4; i++) {
    const w = full.corners[i * 3 + 2];
    approx([full.corners[i * 3] / w, full.corners[i * 3 + 1] / w], [expected[i * 2], expected[i * 2 + 1]]);
  }

  // Uniformly negative homogeneous matrix normalizes to positive w for GPU clip space.
  const negIdentity16 = identity16.map(v => -v);
  const negCorners = projectParticleCorners(p, 4, 6, negIdentity16, ownerTr);
  assert.ok(negCorners);
  for (let i = 0; i < 4; i++) {
    assert.ok(negCorners[i * 3 + 2] > 0);
    approx([negCorners[i * 3] / negCorners[i * 3 + 2], negCorners[i * 3 + 1] / negCorners[i * 3 + 2]],
      [expected[i * 2], expected[i * 2 + 1]]);
  }
});

test('generator matrix arithmetic expands 9/12/16 matrices to 20 entries and multiplies as 5x4 affine matrices', () => {
  // 3D vector * 2D /matrix zeroes z (matching BYOND 516.1689).
  assert.deepEqual(sampleParticleValue({ op: '*', x: [1, 2, 3, 4, 5, 6], of: fixedVector([1, 2, 3]) }, rng), [8, 20, 0]);

  // 9-element and 12-element color matrices expand to 20 entries and interpolate cleanly.
  const m9 = [1, 0, 0, 0, 1, 0, 0, 0, 1];
  const m12 = [1, 0, 0, 0, 1, 0, 0, 0, 1, 0.2, 0.4, 0.6];
  const lerped = sampleParticleValue({ gen: 'color', a: m9, b: m12, rand: 0 }, rng);
  approx(lerped, [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0.1, 0.2, 0.3, 0]);

  // True 5x4 affine color matrix composition: ma * mb.
  const ma = [0, 1, 0, 1, 0, 0, 0, 0, 1, 1, 2, 3];
  const mb = [2, 0, 0, 0, 3, 0, 0, 0, 4, 10, 20, 30];
  const composed = sampleParticleValue({ op: '*', x: mb, of: { gen: 'color', a: ma, b: ma, rand: 0 } }, rng);
  approx(composed, [0, 3, 0, 0, 2, 0, 0, 0, 0, 0, 4, 0, 0, 0, 0, 1, 12, 26, 42, 0]);

  // Color matrix * 2D /matrix expands /matrix to 20 entries.
  const m12b = [1, 0, 0, 0, 1, 0, 0, 0, 1, 0.1, 0.2, 0.3];
  const withAffine = sampleParticleValue({ op: '*', x: [2, 0, 1, 0, 3, 2], of: { gen: 'color', a: m12b, b: m12b, rand: 0 } }, rng);
  approx(withAffine, [2, 0, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1.2, 2.6, 0, 0]);

  // Componentwise + and - on 12-element color matrices expand both sides to 20 entries.
  const m1 = [1, 0, 0, 0, 1, 0, 0, 0, 1, 1, 2, 3];
  const m2 = [2, 0, 0, 0, 2, 0, 0, 0, 2, 4, 5, 6];
  approx(sampleParticleValue({ op: '+', x: m2, of: { gen: 'color', a: m1, b: m1, rand: 0 } }, rng),
    [3, 0, 0, 0, 0, 3, 0, 0, 0, 0, 3, 0, 0, 0, 0, 2, 5, 7, 9, 0]);
  approx(sampleParticleValue({ op: '-', x: m2, of: { gen: 'color', a: m1, b: m1, rand: 0 } }, rng),
    [-1, 0, 0, 0, 0, -1, 0, 0, 0, 0, -1, 0, 0, 0, 0, 0, -3, -3, -3, 0]);
});

test('non-RGB gradients and named colors match BYOND 516.1689 including forward HCY weights', () => {
  assert.equal(particleColorString('maroon'), '#800000');
  assert.equal(particleColorString('teal'), '#008080');
  assert.equal(particleColorString('silver'), '#c0c0c0');
  assert.equal(particleColorString('olive'), '#808000');
  assert.equal(particleColorString('gold'), '#808000');
  assert.equal(particleColorString('navy'), '#000080');
  assert.equal(particleColorString('none'), '#00000000');
  assert.equal(particleColorString('transparent'), '#00000000');

  assert.equal(interpolateColor('maroon', 'teal', 0.5, 0), '#404040');
  // BYOND 516.1689 forward HCY uses 0.557 green weight: red->green = #848400, green->blue = #008585.
  assert.equal(interpolateColor('#ff0000', '#00ff00', 0.5, 3), '#848400');
  assert.equal(interpolateColor('#00ff00', '#0000ff', 0.5, 3), '#008585');
  assert.equal(interpolateColor('#ff0000', '#0000ff', 0.5, 3), '#800080');
  assert.equal(particleColor({ color: 0.5 }, { id: 1, gradient: { stops: ['red', 'lime'], space: 3 } }), '#848400');
  assert.equal(particleColor({ color: 2.5 }, { id: 1, gradient: { stops: [0, '#ff0000', 1, '#00ff00', 2, '#0000ff', 'loop'], space: 1 } }), '#ffff00');
});

test('bound1/bound2 clipping and empty/oriented clips behave consistently on Canvas, WebGL2 and WebGPU', () => {
  // 2D bound1/bound2 keeps z=0 particles alive while clipping x/y.
  const emitter = new ParticleEmitter({ id: 10, spawning: 0, velocity: [15, 0], bound1: [-10, -10], bound2: [10, 10] }, 0, rng);
  emitter.burst(1, 0);
  assert.equal(emitter.particles.length, 1);
  emitter.advance(100);
  assert.equal(emitter.particles.length, 0);

  // Canvas oriented clip vs singular clip.
  const rotatedOwner = { id: 1, tx: 0, ty: 0, abs: [10, 10], transform: [0, -1, 4, 1, 0, -2] };
  const clip = particleSurfaceClip(rotatedOwner, 16, 16, 20, 10);
  assert.deepEqual([clip.px, clip.py, clip.w, clip.h], [15, 4, 10, 20]);
  const canvasClip = canvasSurfaceClip(placeParticleClip(clip, 25, 14), 64);
  assert.deepEqual(canvasClip, submapClip({ clip }, 0, 64));

  const singular = particleSurfaceClip({ ...rotatedOwner, transform: [1, 2, 0, 2, 4, 0] }, 16, 16, 20, 10);
  let canvasDraws = 0;
  const mockCtx = { save() {}, restore() {}, beginPath() {}, rect() {}, clip() {} };
  withSurfaceClip(mockCtx, placeParticleClip(singular, 0, 0), () => { canvasDraws++; });
  assert.equal(canvasDraws, 0);

  // WebGL2 skips empty clips and clamps disjoint clip/damage scissors to (0, 0, 0, 0).
  const glCalls = { scissors: [], draws: 0 };
  const gl = {
    ARRAY_BUFFER: 1, STREAM_DRAW: 2, FRAMEBUFFER: 3, COLOR_BUFFER_BIT: 4, BLEND: 5,
    FUNC_ADD: 6, SCISSOR_TEST: 7, TEXTURE0: 8, TEXTURE_2D: 9, ONE: 10, ONE_MINUS_SRC_ALPHA: 11,
    TRIANGLE_STRIP: 12, FLOAT: 13, RGBA32F: 14, RGBA: 15,
    isContextLost: () => false, useProgram() {}, bindVertexArray() {}, bindBuffer() {},
    bufferData() {}, bufferSubData() {}, bindFramebuffer() {}, viewport() {},
    clearColor() {}, clear() {}, enable() {}, disable() {}, blendEquation() {},
    blendFuncSeparate() {}, uniform1iv() {}, activeTexture() {}, bindTexture() {}, bindSampler() {},
    vertexAttribPointer() {}, texImage2D() {}, texSubImage2D() {},
    scissor: (...args) => glCalls.scissors.push(args),
    drawArraysInstanced: () => { glCalls.draws++; },
  };
  const glComp = Object.create(GLCompositor.prototype);
  Object.assign(glComp, {
    gl, runs: [], damageBounds: [0,0,0,0], spriteProgram: {}, spriteVao: {}, spriteBuffer: {}, spriteCap: 8, spriteOffset: 0,
    spriteVertices: new Float32Array(8 * 20), textureSlots: 8, batchTextures: [], batchSmooth: [],
    recordTexture: {}, recordCap: 64, recordCount: 0, recordTexAllocated: true, records: new Float32Array(64 * 20),
    matrixIds: new Map(), boundSpriteBase: -1,
    scissor: [0, 0, 0, 0], activeSlots: 0, samplerUnits: {}, samplerMaps: Array.from({ length: 9 }, () => new Int32Array(8)),
    linearSampler: {}, regionLighting: false, writes: new WeakMap(), nextContentRevision: 0,
  });
  const glTarget = { texture: { id: 'target' }, framebuffer: {}, width: 64, height: 64, premultiplied: true };
  const glSpriteTex = { texture: { id: 'sprite' }, framebuffer: {}, width: 8, height: 8, premultiplied: false };
  glComp.sprites(glTarget, [
    { image: glSpriteTex, x: 0, y: 0, width: 8, height: 8, alpha: 1, blend: 0, clip: [10, 10, 0, 10] },
    { image: glSpriteTex, x: 2, y: 2, width: 8, height: 8, alpha: 1, blend: 0, clip: [40, 40, 10, 10] },
  ], true, 1, 1, [0, 0, 20, 20]);
  assert.equal(glCalls.draws, 1, 'empty-clipped sprite is skipped before draw');
  assert.deepEqual(glCalls.scissors.at(-1), [0, 0, 0, 0], 'disjoint clip & damage scissor clamps cleanly to origin');

  // WebGPU skips empty clips and clamps disjoint clip/damage scissors to (0, 0, 0, 0).
  const wgpuCalls = { scissors: [], draws: 0 };
  const pass = {
    setScissorRect: (...args) => wgpuCalls.scissors.push(args),
    setPipeline() {}, setVertexBuffer() {}, setBindGroup() {},
    draw: () => { wgpuCalls.draws++; }, end() {},
  };
  const wgpuComp = Object.create(WebGPUCompositor.prototype);
  Object.assign(wgpuComp, {
    regionLighting: false, writes: new WeakMap(), nextContentRevision: 0,
    slots: [], vertexBuffer: { size: 65536 }, vertexBytes: 0, vertexStaging: new Float32Array(16384),
    encoderSurfaces: new Set(), scissor: [0, 0, 0, 0],
    spritePipelines: new Map([[0, {}]]),
    regionClearPipeline: {},
    getEncoder: () => ({ beginRenderPass: () => pass }),
    timestampWrites: () => undefined,
    getSpriteBindGroup: () => ({}),
  });
  const wgpuTarget = { tex: { id: 'target' }, view: {}, width: 64, height: 64, premultiplied: true };
  const wgpuSpriteTex = { tex: { id: 'sprite' }, view: {}, width: 8, height: 8, premultiplied: false };
  wgpuComp.sprites(wgpuTarget, [
    { image: wgpuSpriteTex, x: 0, y: 0, width: 8, height: 8, alpha: 1, blend: 0, clip: [10, 10, 0, 10] },
    { image: wgpuSpriteTex, x: 2, y: 2, width: 8, height: 8, alpha: 1, blend: 0, clip: [40, 40, 10, 10] },
  ], true, 1, 1, [0, 0, 20, 20]);
  // 1 draw for region clear + 1 draw for non-empty clipped sprite (empty clip skipped).
  assert.equal(wgpuCalls.draws, 2);
  assert.deepEqual(wgpuCalls.scissors.at(-1), [0, 0, 0, 0]);
});
