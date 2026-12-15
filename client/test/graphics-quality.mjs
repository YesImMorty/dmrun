import assert from 'node:assert/strict';
import { test } from 'node:test';
import { hasNativeWorldSurfaces, loadQuality, overrideQuality, qualityPreset, saveQuality } from '../dist/graphics-quality.js';

test('raytracing quality defaults, legacy Ultra settings and independent overrides', () => {
  let saved = '{"preset":"ultra"}';
  const storage = { getItem: () => saved, setItem: (_, value) => { saved = value; } };
  const ultra = qualityPreset('ultra');
  assert.equal(ultra.gi2d, true);
  assert.equal(ultra.giQuality, 'fast');
  assert.deepEqual(loadQuality(storage), ultra);
  const high = overrideQuality(ultra, 'giQuality', 'high');
  assert.deepEqual(high, {...ultra, preset:'custom', giQuality:'high'});
  saveQuality(high, storage);
  assert.deepEqual(loadQuality(storage), high);
  assert.equal(overrideQuality(high, 'gi2d', false).giQuality, 'high');
  assert.equal(overrideQuality(high, 'giQuality', 'unknown'), high);
});

test('native world surfaces follow the saved resolution and reconstruction choices', () => {
  const original = qualityPreset('original');
  const custom = overrideQuality(original, 'fpsLimit', 'uncapped');
  assert.equal(custom.preset, 'custom');
  const saved = JSON.stringify(custom);
  assert.ok(hasNativeWorldSurfaces(loadQuality({ getItem: () => saved })));

  const high = qualityPreset('high');
  assert.equal(hasNativeWorldSurfaces(high), true);
  assert.equal(hasNativeWorldSurfaces(overrideQuality(high, 'antiAliasing', 'off')), false);
  assert.equal(hasNativeWorldSurfaces(overrideQuality(custom, 'resolutionScale', '125%')), false);
  assert.ok(hasNativeWorldSurfaces(overrideQuality(high, 'antiAliasing', 'xbr-lite')));
});

test('performance preset enables reducePlaneFilters and disables heavy post-FX/bloom/GI', () => {
  const perf = qualityPreset('performance');
  assert.equal(perf.preset, 'performance');
  assert.equal(perf.reducePlaneFilters, true);
  assert.equal(perf.bloom, 'off');
  assert.equal(perf.gi2d, false);
  assert.equal(perf.smoothLighting, false);
  assert.equal(perf.tonemap, 'off');
  assert.equal(perf.reliefSpecular, false);
  assert.equal(perf.volumetric, false);
  assert.equal(perf.hidpiMaptext, false);
  assert.equal(perf.resolutionScale, 'auto-integer');
  assert.deepEqual(qualityPreset('low'), perf);
  let saved = '';
  const storage = { getItem: () => saved, setItem: (_, value) => { saved = value; } };
  saveQuality(perf, storage);
  assert.deepEqual(loadQuality(storage), perf);
  assert.equal(qualityPreset('original').reducePlaneFilters, false);
});
