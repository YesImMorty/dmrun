import assert from 'node:assert/strict';
import { test } from 'node:test';
import { throwGlide } from '../dist/movement-glide.js';
import { prepareDocument } from '../dist/browse.js';
import { ParticleEmitter } from '../dist/particles.js';

test('throwGlide interpolates multi-tile throws smoothly across 2..8 tiles', () => {
  const g1 = throwGlide(undefined, -3, 0, 80, 50, 1000, 100);
  assert.equal(g1.ox, -96);
  assert.equal(g1.oy, 0);
  assert.ok(g1.ms >= 100 && g1.ms <= 125);
  const g2 = throwGlide(g1, -3, 0, 80, 50, 1050, 101);
  assert.ok(g2.ox < -96 && g2.ox >= -256);
});

test('prepareDocument for TGUI keeps dropdown scroll containment and scrollbar click guard', () => {
  const html = prepareDocument('<html><head></head><body><div>tgui</div></body></html>', undefined, 1, 'tgui-test', true);
  assert.ok(html.includes('overscroll-behavior:contain'));
  assert.ok(html.includes("classList.contains('Dropdown__menu')"));
});

test('ParticleEmitter maxLive scales spawning proportionately so weather stays bounded', () => {
  const e = new ParticleEmitter({ id: 1, count: 8000, spawning: 200, lifespan: 300 }, 0);
  e.maxLive = 1000;
  for (let i = 1; i <= 60; i++) e.advance(i * 50);
  assert.ok(e.particles.length <= 1000, `expected <= 1000 particles, got ${e.particles.length}`);
  assert.ok(e.particles.length > 0, 'expected particles to spawn');
});
