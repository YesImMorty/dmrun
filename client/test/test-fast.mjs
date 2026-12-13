import assert from 'node:assert/strict';
import { relative, resolve } from 'node:path';
import { test } from 'node:test';
import {
  buildDependencyGraph,
  classifyClientTestSource,
  clientDir,
  discoverUnitTests,
  repoDir,
  selectAffectedTests,
} from '../scripts/test-fast.mjs';

const rel = p => relative(repoDir, p).replace(/\\/g, '/');

test('classifyClientTestSource separates unit suites from live-server and Playwright scripts', () => {
  assert.equal(classifyClientTestSource(`import { test } from 'node:test';`), true);
  assert.equal(classifyClientTestSource(`import assert from 'node:assert/strict';\nimport { x } from '../dist/x.js';`), true);
  assert.equal(classifyClientTestSource(`import { chromium } from 'playwright-core';\nimport { test } from 'node:test';`), false);
  assert.equal(classifyClientTestSource(`const port = process.env.WS_PORT ?? '8381';`), false);
  assert.equal(classifyClientTestSource(`const [port] = process.argv.slice(2);`), false);
  assert.equal(classifyClientTestSource(`export function helper() { return 1; }`), false);
});

test('discoverUnitTests includes client unit suites + bridge-entry and skips live-server/Playwright scripts', async () => {
  const suites = (await discoverUnitTests()).map(rel);
  for (const expected of [
    'client/test/exit-confirmation.mjs',
    'client/test/color.mjs',
    'client/test/main-integration.mjs',
    'client/test/test-fast.mjs',
    'tests/native/bridge-entry.mjs',
  ]) {
    assert.ok(suites.includes(expected), `expected unit suite ${expected}`);
  }
  for (const skipped of [
    'client/test/smoke.mjs',
    'client/test/join.mjs',
    'client/test/players.mjs',
    'client/test/tgui.mjs',
    'client/test/reconnect.mjs',
    'client/test/observe.mjs',
    'client/test/screenshot.mjs',
    'client/test/movement-metrics.mjs',
  ]) {
    assert.ok(!suites.includes(skipped), `expected non-unit script ${skipped} to be skipped`);
  }
});

test('reverse-import graph selects only transitively affected tests', async () => {
  const unitTests = await discoverUnitTests();
  const reverseDeps = await buildDependencyGraph(unitTests);

  // Leaf module: exit-confirmation.ts -> shell.ts / auth.ts / main.ts -> bridge-entry, player-shell, auth, main-integration, exit-confirmation
  const exitAffected = selectAffectedTests([resolve(clientDir, 'src/exit-confirmation.ts')], unitTests, reverseDeps).map(rel);
  for (const expected of [
    'client/test/exit-confirmation.mjs',
    'client/test/auth.mjs',
    'client/test/player-shell.mjs',
    'client/test/main-integration.mjs',
    'tests/native/bridge-entry.mjs',
  ]) {
    assert.ok(exitAffected.includes(expected), `exit-confirmation change should select ${expected}`);
  }
  assert.ok(!exitAffected.includes('client/test/movement-telemetry.mjs'));
  assert.ok(!exitAffected.includes('client/test/color.mjs'));
  assert.ok(!exitAffected.includes('client/test/held-input.mjs'), 'type-only import from shell.ts should not trigger held-input');

  // Erased `import type` from protocol.ts should not trigger movement-telemetry.mjs
  const protocolAffected = selectAffectedTests([resolve(clientDir, 'src/protocol.ts')], unitTests, reverseDeps).map(rel);
  assert.ok(!protocolAffected.includes('client/test/movement-telemetry.mjs'));

  // Isolated leaf module: tile-grid.ts -> only tile-grid.mjs (+ main-integration via main.ts if imported)
  const tileGridAffected = selectAffectedTests([resolve(clientDir, 'src/tile-grid.ts')], unitTests, reverseDeps).map(rel);
  assert.ok(tileGridAffected.includes('client/test/tile-grid.mjs'));
  assert.ok(!tileGridAffected.includes('client/test/movement-telemetry.mjs'));
  assert.ok(!tileGridAffected.includes('client/test/sprites-assets.mjs'));

  // Shared test helper: movement-metrics.mjs -> held-input.mjs
  const helperAffected = selectAffectedTests([resolve(clientDir, 'test/movement-metrics.mjs')], unitTests, reverseDeps).map(rel);
  assert.deepEqual(
    helperAffected.sort(),
    ['client/test/held-input.mjs'],
  );

  // Asset reference via new URL('../index.html', import.meta.url)
  const htmlAffected = selectAffectedTests([resolve(clientDir, 'index.html')], unitTests, reverseDeps).map(rel);
  assert.ok(htmlAffected.includes('client/test/auth.mjs'));
  assert.ok(htmlAffected.includes('client/test/player-shell.mjs'));
  assert.ok(htmlAffected.includes('client/test/main-integration.mjs'));
  assert.ok(!htmlAffected.includes('client/test/color.mjs'));
});
