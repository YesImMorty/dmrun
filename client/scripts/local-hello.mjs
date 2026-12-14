// Isolated local fixture shared by the entry and pixel-picking regressions.
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { once } from 'node:events';
import { cpSync, mkdtempSync, rmSync } from 'node:fs';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';

const repo = fileURLToPath(new URL('../../', import.meta.url));
export const client = resolve(process.env.DMRUN_TIMING_CLIENT || resolve(repo, 'client'));
export const binary = resolve(process.env.DMRUN_BIN || resolve(repo, 'target/dev-fast/dmrun'));
const round = (value) => Math.round(value * 10) / 10;

export async function withWorld(warm, run, setup, entry = 'hello.dme', { waitWhileBooting } = {}) {
  const cwd = mkdtempSync(resolve(tmpdir(), 'dmrun-entry-'));
  const env = Object.fromEntries(Object.entries(process.env).filter(([key]) => !key.startsWith('DMRUN_')));
  env.DMRUN_CLIENT_DIR = client;
  env.DMRUN_BIND = '127.0.0.1';
  env.HOME = cwd;
  if (waitWhileBooting) env.DMRUN_READY_WHEN = waitWhileBooting;
  let child, closed;
  try {
    if (entry === 'hello.dme') {
      for (const file of ['code', 'icons', 'i18n', 'maps', 'dmrun.json', 'hello.dme']) {
        cpSync(resolve(repo, 'examples/hello', file), resolve(cwd, file), { recursive: true });
      }
    }
    setup?.(cwd);
    const listener = createServer().listen(0, '127.0.0.1');
    await once(listener, 'listening');
    const origin = 'http://127.0.0.1:' + listener.address().port;
    await new Promise((done) => listener.close(done));
    let prepare = 0;
    if (warm) {
      const start = performance.now();
      const prep = spawnSync(binary, ['prewarm', entry], { cwd, env, timeout: 20000, encoding: 'utf8' });
      assert.equal(prep.status, 0, 'hello prewarm failed');
      assert.match(prep.stderr, /\[cache\] stored/);
      prepare = round(performance.now() - start);
    }
    const start = performance.now();
    child = spawn(binary, ['run', entry, '--http', new URL(origin).port], {
      cwd,
      env,
      stdio: ['ignore', 'ignore', 'pipe'],
    });
    closed = once(child, 'close');
    let diagnostics = '';
    child.stderr.setEncoding('utf8').on('data', (text) => {
      diagnostics = (diagnostics + text).slice(-65536);
    });
    for (;;) {
      const state = await fetch(origin + '/readyz', { signal: AbortSignal.timeout(700), redirect: 'error' })
        .then((res) => res.json()).catch(() => null);
      if (waitWhileBooting ? state?.phase === 'booting' : state?.ready === true) break;
      assert.ok(
        child.exitCode === null && performance.now() - start < 15000,
        entry + ' did not reach /readyz ' + diagnostics.slice(-1000),
      );
      await delay(5);
    }
    const ready = round(performance.now() - start);
    assert.ok(
      diagnostics.includes(warm ? '[cache] hit' : '[cache] stored'),
      'unverified compile cache state',
    );
    return await run(origin, { prepare, ready });
  } finally {
    if (child && child.exitCode === null) {
      child.kill('SIGTERM');
      const timer = setTimeout(() => child.kill('SIGKILL'), 2500);
      try {
        await closed;
      } finally {
        clearTimeout(timer);
      }
    }
    rmSync(cwd, { recursive: true, force: true });
  }
}

// Composited screenshots catch a black canvas before the atlas finishes loading.
// Reading a WebGL drawing buffer can miss a frame discarded after presentation.
export async function waitForPaintedStage(page) {
  const stage = page.locator('#stage');
  await page.locator('#login').waitFor({ state: 'hidden' });
  const end = performance.now() + 9500;
  do {
    const png = await stage.screenshot({ animations: 'disabled' });
    const painted = await page.evaluate(async (encoded) => {
      const bytes = Uint8Array.from(atob(encoded), (c) => c.charCodeAt(0));
      const bitmap = await createImageBitmap(new Blob([bytes], { type: 'image/png' }));
      const ctx = new OffscreenCanvas(80, 80).getContext('2d');
      ctx.drawImage(bitmap, 0, 0, 80, 80);
      bitmap.close();
      const rgba = ctx.getImageData(8, 8, 64, 64).data;
      const colors = new Set();
      let count = 0;
      for (let i = 0; i < rgba.length; i += 4) {
        if (Math.max(rgba[i], rgba[i + 1], rgba[i + 2]) < 56) continue;
        count++;
        colors.add(rgba[i] << 16 | rgba[i + 1] << 8 | rgba[i + 2]);
      }
      return count >= 220 && colors.size >= 16;
    }, png.toString('base64'));
    if (painted) return;
    await delay(25);
  } while (performance.now() < end);
  assert.fail('No textured game map appeared in the composited Web viewport');
}
