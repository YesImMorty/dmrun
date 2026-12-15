import assert from 'node:assert/strict';
import { sampleParticleValue } from '../dist/particle-generator.js';
import { ParticleEmitter, particleAlpha, particleColor, projectParticle, projectParticleCorners } from '../dist/particles.js';
const rng = () => 0.5;
assert.equal(sampleParticleValue({gen:'num',a:2,b:6,rand:0}, rng), 4);
assert.deepEqual(sampleParticleValue({gen:'box',a:[0,2],b:[4,6],rand:0}, rng), [2,4]);
assert.equal(sampleParticleValue({op:'*',of:{gen:'num',a:2,b:2,rand:0},x:{gen:'num',a:3,b:3,rand:0}}, rng), 6);
const transformed = sampleParticleValue({op:'*',x:2,of:{turn:90,of:{gen:'vector',a:[1,0],b:[1,0],rand:0}}}, rng);
assert.ok(Math.abs(transformed[0]) < 1e-8 && Math.abs(transformed[1] - 2) < 1e-8);
const sphere = sampleParticleValue({gen:'sphere',a:3,b:3,rand:0}, rng);
assert.ok(Math.abs(Math.hypot(...sphere) - 3) < 1e-8);
const cube = sampleParticleValue({gen:'cube',a:2,b:2,rand:0}, rng);
assert.equal(Math.max(...cube.map(Math.abs)), 2);
assert.equal(sampleParticleValue({gen:'color',a:'#000000',b:'#ffffff',rand:0}, rng), '#7f7f7f');
assert.deepEqual(projectParticle([2,3,4], [2,0,1,0,3,-1]), {position:[5,8,4],axes:[2,0,0,0,3,0]});
assert.deepEqual(projectParticle([2,3,4], [1,0,0,0,1,0,0,0,1,5,6,7]), {position:[7,9,11],axes:[1,0,0,0,1,0]});
assert.deepEqual(projectParticle([2,4,10], [1,0,0,0,0,1,0,0,0,0,1,0.1,0,0,0,1]), {position:[1,2,5],axes:[0.5,0,0,0,0.5,0]});
// Non-perspective projections must NOT cull pz > 100 (e.g., ash_storm gravity.z = 0.5).
assert.deepEqual(projectParticle([0,0,101]), {position:[0,0,101],axes:[1,0,0,0,1,0]});
assert.deepEqual(projectParticle([0,0,250], [1,0,0,0,1,0,0,0,1,0,0,0]), {position:[0,0,250],axes:[1,0,0,0,1,0]});
// Active 3D perspective projection DOES cull projected pz outside [-100, 100].
assert.equal(projectParticle([0,0,200], [1,0,0,0,0,1,0,0,0,0,1,0.001,0,0,0,1]), null);
assert.equal(projectParticle([0,0,-9.99], [1,0,0,0,0,1,0,0,0,0,1,0.1,0,0,0,1]), null);
const emitter = new ParticleEmitter({id:1,spawning:0.5,count:2,lifespan:3,fade:2,velocity:[1,0],gravity:[0,1],icon_state:{choices:[['dot',3],['cross',1]]}}, 0, rng);
assert.equal(emitter.advance(100), false);
assert.equal(emitter.particles.length, 0);
emitter.advance(200);
assert.equal(emitter.particles.length, 1);
assert.equal(emitter.particles[0].state, 'dot');
emitter.advance(300);
assert.deepEqual(emitter.particles[0].position, [1,1,0]);
assert.equal(particleAlpha(emitter.particles[0]), 1);
assert.equal(particleColor({...emitter.particles[0],color:0.5}, {id:1,gradient:['#000','#fff']}), '#7f7f7f');
assert.equal(particleColor({...emitter.particles[0],color:1.5}, {id:1,gradient:['#000','#fff','loop']}), '#7f7f7f');
assert.equal(particleColor({...emitter.particles[0],color:0.35}, {id:1,gradient:[0.1,'#ff0000',0.3,'#ffff00',0.4,0.6,'#00ff00',0.7,0.9,'#0000ff']}), '#ffff00');
emitter.advance(400);
assert.equal(emitter.particles.length, 2);
assert.equal(particleAlpha(emitter.particles[0]), 0.5);
emitter.spec = {...emitter.spec, spawning:0};
emitter.advance(500);
assert.equal(emitter.particles.length, 1);
const bounded = new ParticleEmitter({id:2,spawning:1,velocity:[2,0],bound1:[-1,-1,-1],bound2:[1,1,1]}, 0, rng);
bounded.advance(100);
bounded.spec.spawning = 0;
bounded.advance(200);
assert.equal(bounded.particles.length, 0);
assert.equal(bounded.advance(300), false);
const bursts = new ParticleEmitter({id:3,spawning:1,count:3,lifespan:20}, 0, rng);
assert.equal(bursts.burst(2, 0), true);
assert.equal(bursts.particles.length, 2);
bursts.burst(-2, 0);
bursts.advance(100);
bursts.advance(200);
assert.equal(bursts.particles.length, 2);
bursts.advance(300);
assert.equal(bursts.particles.length, 3);
const shrinking = new ParticleEmitter({id:4,spawning:0,scale:[1,1],grow:[-0.5,0]}, 0, rng);
shrinking.burst(1, 0);
shrinking.advance(100);
assert.equal(shrinking.particles.length, 1);
shrinking.advance(200);
assert.equal(shrinking.particles.length, 0);
const projCorners = projectParticleCorners(
  { position: [4, 0, 0], velocity: [0, 0, 0], scale: [1, 1], grow: [0, 0], age: 0, lifespan: 10, fade: 0, fadein: 0, friction: 0, born: 0, rotation: 0, spin: 0, color: '#fff', colorChange: 0, icon: '', state: '' },
  2, 2, [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1], [0, -1, 1, 1, 0, 2],
);
assert.ok(projCorners && Math.abs(projCorners[0] / projCorners[2] - 2) < 1e-6 && Math.abs(projCorners[1] / projCorners[2] - 5) < 1e-6);
console.log('PASS particle generators and simulation');

// Rendering faster or slower than the standard decisecond must produce the
// same birth times. Include binary-inexact rates on both sides of an integer.
for (const rate of [0.01, 0.1, 0.6, 0.7, 1.3]) {
  const spec = { id: 1, spawning: rate, count: 200 };
  const regular = new ParticleEmitter(spec, 0, rng), batched = new ParticleEmitter(spec, 0, rng);
  for (let n = 1; n <= 100; n++) regular.advance(n * 100);
  batched.advance(10000);
  assert.equal(regular.particles.length, rate * 100);
  assert.deepEqual(regular.particles, batched.particles);
}
const capped = new ParticleEmitter({ id: 5, spawning: 0.5, count: 1, lifespan: 5 }, 0, rng);
capped.advance(600);
capped.spec.spawning = 0;
capped.advance(700);
assert.equal(capped.particles.length, 0, 'full emitters do not bank whole spawns');
for (const life of [0, -1]) {
  const empty = new ParticleEmitter({ id: 6, spawning: 1, lifespan: life }, 0, rng);
  assert.equal(empty.burst(1), false);
  assert.equal(empty.advance(100), false);
  assert.deepEqual(empty.particles, []);
}
const midTick = new ParticleEmitter({ id: 7, spawning: 0, lifespan: 1.5, velocity: [1, 0] }, 0, rng);
midTick.burst(1, 350);
midTick.advance(400);
assert.deepEqual([midTick.particles[0].age, ...midTick.particles[0].position], [0, 0, 0, 0]);
midTick.advance(500);
assert.equal(midTick.particles[0].age, 1);
midTick.advance(600);
assert.equal(midTick.particles.length, 0);
const stationary = new ParticleEmitter({ id: 8, spawning: 0, lifespan: 4, fade: 2 }, 0, rng);
assert.equal(stationary.burst(1), true);
assert.equal(stationary.advance(200), false, 'unchanged pixels do not request layout');
assert.equal(stationary.particles[0].age, 2);
assert.equal(stationary.hasInterpolatingParticles(), false, 'stationary particle without fade delta has no motion');
assert.equal(stationary.advance(300), true, 'fading particles are redrawn');
assert.equal(particleAlpha(stationary.particles[0]), 0.5);
assert.equal(stationary.hasInterpolatingParticles(), true, 'fading particle interpolates alpha');
assert.equal(stationary.advance(400), true, 'expiry removes the last pixels');
assert.equal(stationary.hasLiveParticles(), false);

// Smooth sub-decisecond interpolation: 60-144Hz mid-tick motion while preserving 10 Hz physics.
const smooth = new ParticleEmitter({
  id: 9, spawning: 0, count: 10, lifespan: 10, fadein: 2,
  position: [100, -50, 0], velocity: [40, -20, 0],
  scale: [1, 1], grow: [0.4, -0.2], rotation: 10, spin: 20,
}, 0, rng);
assert.equal(smooth.burst(1, 0), true);
assert.equal(smooth.hasLiveParticles(), true);
// Newly spawned particle starts cleanly at birth position (100, -50), NEVER jumping from (0, 0).
for (const t of [0, 25, 50, 75]) {
  const ops = smooth.ops(t);
  assert.equal(ops.length, 1);
  assert.deepEqual(ops[0].position, [100, -50, 0], `newly spawned particle must hold birth pos at t=${t}`);
  assert.deepEqual(ops[0].scale, [1, 1]);
  assert.equal(ops[0].rotation, 10);
  assert.equal(ops[0].alpha, 0);
}
// Step 1 decisecond: prev=(100, -50) -> curr=(140, -70), scale=(1,1)->(1.4,0.8), rot=10->30, alpha=0->0.5.
assert.equal(smooth.advance(100), true);
assert.equal(smooth.hasInterpolatingParticles(), true);
const at100 = smooth.ops(100)[0];
const at125 = smooth.ops(125)[0];
const at150 = smooth.ops(150)[0];
const at175 = smooth.ops(175)[0];
assert.deepEqual(at100.position, [100, -50, 0]);
assert.deepEqual(at125.position, [110, -55, 0]);
assert.deepEqual(at150.position, [120, -60, 0]);
assert.deepEqual(at175.position, [130, -65, 0]);
assert.ok(Math.abs(at125.scale[0] - 1.1) < 1e-9 && Math.abs(at125.scale[1] - 0.95) < 1e-9);
assert.ok(Math.abs(at150.rotation - 20) < 1e-9);
assert.ok(Math.abs(at175.alpha - 0.375) < 1e-9);
// Calling advance(150) mid-tick updates interpolationFrac without stepping physics early.
assert.equal(smooth.advance(150), false);
assert.equal(smooth.interpolationFrac, 0.5);
assert.deepEqual(smooth.ops()[0].position, [120, -60, 0]);
// Crossing tick boundary mid-frame (e.g. t=225) steps tick 2 AND sets frac=0.25 immediately.
assert.equal(smooth.advance(225), true);
assert.equal(smooth.interpolationFrac, 0.25);
assert.deepEqual(smooth.ops()[0].position, [150, -75, 0]);

// Zero-allocation fast-path iterator matches ops(now) exactly.
const visited = [];
smooth.forEachInterpolated(250, (sample) => visited.push([...sample.position, sample.rotation, sample.alpha]));
assert.deepEqual(visited, [[160, -80, 0, 40, 0.75]]);

// Non-perspective ash_storm gravity.z = 0.5 pushes pz > 100 without culling visible particles.
const ashZ = new ParticleEmitter({
  id: 10, spawning: 0, count: 10, lifespan: 300,
  position: [0, 0, 0], velocity: [0, 0, 0], gravity: [0, 0, 0.5], friction: 0.3,
  bound1: [-1000, -1000, -1000], bound2: [1000, 1000, 1000],
}, 0, rng);
ashZ.burst(1, 0);
ashZ.advance(8000); // 80 ticks -> pz > 125
assert.equal(ashZ.particles.length, 1);
assert.ok(ashZ.particles[0].position[2] > 100, `expected pz > 100, got ${ashZ.particles[0].position[2]}`);
const ashOps = ashZ.ops(8050);
assert.equal(ashOps.length, 1, 'non-perspective particle with pz > 100 must NOT be culled');
assert.ok(ashOps[0].position[2] > 100);

// World-camera-locked PLANE_MASTER weather emitters counter-shift opposite camera motion,
// wrap seamlessly across the emitter box without interpolation streaks, and ignore teleports/z-jumps.
const weather = new ParticleEmitter({
  id: 20, width: 800, height: 800, spawning: 0, count: 10, lifespan: 300,
  position: { gen: 'box', a: [-510, -256, 0], b: [400, 512, 0], rand: 0 },
  bound1: [-1000, -1000, -1000], bound2: [1000, 1000, 1000],
  icon: 'icons/effects/smoke.dmi', icon_state: 'chill_1',
}, 0, rng);
weather.worldCameraLocked = true;
weather.burst(2, 0);
weather.particles[0].position = [100, 50, 0];
weather.particles[0].prevPosition = [104, 52, 0];
weather.particles[0].justSpawned = false;
weather.particles[1].position = [-500, 0, 0];
weather.particles[1].prevPosition = [-496, 0, 0];
weather.particles[1].justSpawned = false;

// First sync only establishes baseline camera without shifting.
assert.equal(weather.syncWorldCamera(320, 640, 2), false);
assert.deepEqual(weather.particles[0].position, [100, 50, 0]);

// Camera moves (+32, +16) -> particles counter-shift (-32, -16); trailing particle wraps by +910
// from -532 to +378 and prevPosition shifts identically to +382 so frac=0.5 lands at +380 (no streak).
assert.equal(weather.syncWorldCamera(352, 656, 2), true);
assert.deepEqual(weather.particles[0].position, [68, 34, 0]);
assert.deepEqual(weather.particles[0].prevPosition, [72, 36, 0]);
assert.deepEqual(weather.particles[1].position, [378, -16, 0]);
assert.deepEqual(weather.particles[1].prevPosition, [382, -16, 0]);
const wrappedOps = weather.ops(50);
assert.equal(wrappedOps.length, 2);
assert.ok(Math.abs(wrappedOps[1].position[0] - 380) < 1e-6);

// Teleport (> 512px) and Z-level change do not shift live particles.
const frozenPos = weather.particles[0].position.slice();
assert.equal(weather.syncWorldCamera(1200, 656, 2), false);
assert.deepEqual(weather.particles[0].position, frozenPos);
assert.equal(weather.syncWorldCamera(1232, 656, 3), false);
assert.deepEqual(weather.particles[0].position, frozenPos);
