// Exercise the built Studio 2.0 workbench with synthetic credentials and controlled
// reply ordering. No server, workspace assets or external requests are needed.
import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright-core';

let browser;
before(async () => {
  browser = await chromium.launch({ executablePath: process.env.DMRUN_CHROMIUM || undefined });
});
after(async () => browser?.close());

async function editor(t) {
  const page = await browser.newPage({ viewport: { width: 1366, height: 850 }, serviceWorkers: 'block' });
  t.after(() => page.close());
  page.setDefaultTimeout(5000);
  await page.route('**/*', (route) => {
    const { origin, pathname } = new URL(route.request().url());
    if (origin !== 'https://studio.test') return route.abort();
    const name = pathname === '/' ? 'index.html' : pathname.slice(1);
    if (!/^(index\.html|app\.css|(app|tools|world)\.js|assets\/[\w.-]+)$/.test(name)) return route.abort();
    return route.fulfill({ path: fileURLToPath(new URL('../../studio/dist/' + name, import.meta.url)) });
  });
  await page.addInitScript(() => {
    const qa = window.qa = { maps: [], lists: [] };
    window.fetch = async (url, options = {}) => {
      const { pathname, searchParams } = new URL(url, location.href);
      const bearer = new Headers(options.headers).get('Authorization');
      const reply = (data, status = 200) => Response.json(data, { status });
      const wait = () => new Promise((resolve) => { qa.release = resolve; });
      if (pathname.endsWith('/studio/info')) return reply({ mode: 'test' });
      if (pathname.endsWith('/instances')) {
        if (bearer === 'Bearer hold') await wait();
        return reply({ instances: [] }, bearer === 'Bearer wrong' ? 401 : 200);
      }
      if (pathname.endsWith('/project/dmes')) {
        return reply({ dmes: [], default: null });
      }
      if (pathname.endsWith('/project/index')) {
        return reply({ format: 'dmrun-atelier-project-v2', dme: '', parse_ms: 1, type_count: 0, warnings: [], types: {} });
      }
      if (pathname.endsWith('/dmm/list')) {
        qa.lists.push(bearer);
        if (qa.holdSearch && searchParams.get('q')) await wait();
        const q = searchParams.get('q') || '';
        const files = ['a.dmm', 'b.dmm'].filter((s) => s.includes(q));
        return reply({ files: files.map((path) => ({ path })) });
      }
      if (pathname.endsWith('/dmm/summary')) {
        return reply({
          summary: {
            z_level: Number(searchParams.get('z')) || 1,
            z_levels: qa.multiLevel ? [1, 2] : [1],
            width: qa.multiLevel ? 9 : 4,
            height: qa.multiLevel ? 7 : 4,
            minimap_png_base64: 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
          },
        });
      }
      if (pathname.endsWith('/dmm/map')) {
        const req = JSON.parse(options.body || '{}');
        qa.maps.push(req.path);
        qa.lastMap = req;
        const w = qa.multiLevel ? 9 : 4;
        const h = qa.multiLevel ? 7 : 4;
        return reply({
          path: req.path,
          sha256: '0'.repeat(64),
          tgm: true,
          width: w,
          height: h,
          z: req.z || 1,
          z_levels: qa.multiLevel ? [1, 2] : [1],
          x: 1,
          y: 1,
          keys: Array(w * h).fill('a'),
          dictionary: {
            a: [
              { kind: 'obj', path: '/obj/sample', vars: [] },
              { kind: 'turf', path: '/turf/open/floor', vars: [] },
              { kind: 'area', path: '/area/sample', vars: [] },
            ],
          },
        });
      }
      if (pathname.endsWith('/prefabs')) {
        return reply({ prefabs: [] });
      }
      return reply({}, 404);
    };
  });
  await page.goto('https://studio.test/?token=first&lang=zh-Hans&tool=world#atelier');
  const canvas = page.locator('.wb-map');
  await canvas.waitFor();
  await canvas.evaluate((c) => { window.qa.firstCanvas = c; });
  const click = (name) => page.locator('.wb [data-action="' + name + '"]').first().click();
  const unlock = async (value) => {
    await page.locator('.utilities button.utility:not(.dm-cselect-trigger)').click();
    await page.locator('dialog input[type=password]').fill(value);
    await page.locator('dialog button[type=submit]').click();
  };
  const release = async () => {
    await page.evaluate(async () => {
      window.qa.release?.();
      await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
    });
  };
  return { page, click, canvas, unlock, release };
}

test('closing a pending credential check preserves later edits and the active token', async (t) => {
  const { page, canvas, click, unlock, release } = await editor(t);
  await unlock('hold');
  await page.waitForFunction(() => !!window.qa.release);
  await page.keyboard.press('Escape');
  await page.locator('.wb [data-tool="brush"]').click();
  await canvas.click();
  await page.locator('.wb[data-dirty=true]').waitFor();
  await click('openMap');
  await page.locator('.wb2-open-dialog .wb2-open-minimap').waitFor();
  await page.keyboard.press('Escape');
  await release();
  assert.ok(await page.evaluate(() => window.qa.firstCanvas.isConnected));
  assert.deepEqual(await page.evaluate(() => window.qa.lists), ['Bearer first']);
  assert.equal(await page.locator('html').getAttribute('data-world-dirty'), 'true');
  assert.equal(await page.evaluate(() => localStorage.getItem('dmrun_studio_token')), 'first');
});

test('a rejected credential and a same-token check leave the active editor mounted', async (t) => {
  const { page, unlock } = await editor(t);
  await unlock('wrong');
  await page.locator('dialog [role=alert]').waitFor();
  await page.keyboard.press('Escape');
  await unlock('first');
  await page.locator('dialog[open]').waitFor({ state: 'hidden' });
  assert.ok(await page.evaluate(() => window.qa.firstCanvas.isConnected));
  assert.ok(await page.locator('.wb-map').isVisible());
});

test('switching to a new valid token remounts cleanly without locking the new world', async (t) => {
  const { page, unlock } = await editor(t);
  await unlock('second');
  await page.waitForFunction(() => !window.qa.firstCanvas.isConnected);
  assert.equal(await page.locator('dialog[open]').count(), 0);
  assert.ok(await page.locator('.wb-map').isVisible());
  assert.equal(await page.evaluate(() => localStorage.getItem('dmrun_studio_token')), 'second');
});

test('declining to discard a draft after validation leaves credentials and undo intact', async (t) => {
  const { page, canvas, click, unlock } = await editor(t);
  await page.locator('.wb [data-tool="brush"]').click();
  await canvas.click();
  await page.locator('.wb[data-dirty=true]').waitFor();
  let nativeDialogs = 0;
  page.on('dialog', async (d) => {
    nativeDialogs++;
    await d.dismiss();
  });
  await unlock('second');
  const confirmDialog = page.locator('dialog[data-confirm-modal="true"]');
  await confirmDialog.waitFor();
  assert.ok(await confirmDialog.isVisible());
  await confirmDialog.locator('button[data-confirm-cancel="true"]').click();
  await confirmDialog.waitFor({ state: 'hidden' });
  await page.locator('dialog button[type=submit]:enabled').waitFor();
  assert.equal(nativeDialogs, 0);
  await page.keyboard.press('Escape');
  assert.equal(await page.evaluate(() => localStorage.getItem('dmrun_studio_token')), 'first');
  await click('undo');
  assert.equal(await page.locator('.wb').getAttribute('data-dirty'), 'false');
});

test('open map dialog filters maps, selects Z-level, and loads full map into World Studio 2.0', async (t) => {
  const { page, click } = await editor(t);
  await page.evaluate(() => { window.qa.multiLevel = true; });
  await click('openMap');
  const dialog = page.locator('.wb2-open-dialog');
  await dialog.locator('.wb2-open-minimap').waitFor();
  const q = dialog.locator('input[type=search]');
  await q.fill('b');
  await dialog.locator('.file-choice', { hasText: 'b.dmm' }).waitFor();
  await dialog.locator('.file-choice', { hasText: 'b.dmm' }).click();
  await dialog.locator('.wb2-open-minimap').waitFor();
  await dialog.locator('.dm-cselect-trigger').click();
  await dialog.locator('.dm-cselect-menu [role="option"][data-value="2"]').click();
  await dialog.locator('button.primary').click();
  await page.locator('.wb-title').getByText('b.dmm').waitFor();
  assert.deepEqual(await page.evaluate(() => window.qa.lastMap), { path: 'b.dmm', z: 2 });
  assert.equal(await page.locator('.wb').getAttribute('data-dirty'), 'false');
});
