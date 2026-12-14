// Exercise the built Studio with synthetic credentials and controlled reply
// ordering. No server, workspace assets or external requests are needed.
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
  page.setDefaultTimeout(4500);
  await page.route('**/*', (route) => {
    const { origin, pathname } = new URL(route.request().url());
    if (origin !== 'https://studio.test') return route.abort();
    const name = pathname === '/' ? 'index.html' : pathname.slice(1);
    if (!/^(index\.html|app\.css|(app|tools|world)\.js|assets\/[\w.-]+)$/.test(name)) return route.abort();
    return route.fulfill({ path: fileURLToPath(new URL('../../studio/dist/' + name, import.meta.url)) });
  });
  await page.addInitScript(() => {
    const qa = window.qa = { regions: [], lists: [], closes: [] };
    // Deliberately resolve even after abort, as if headers arrived just
    // before cancellation. The consumer must discard the late result.
    window.fetch = async (url, options) => {
      const { pathname, searchParams } = new URL(url, location.href);
      const bearer = new Headers(options.headers).get('Authorization');
      const reply = (data, status = 200) => Response.json(data, { status });
      const wait = () => new Promise((resolve) => { qa.release = resolve; });
      if (pathname.endsWith('/studio/info')) return reply({ mode: 'test' });
      if (pathname.endsWith('/instances')) {
        if (bearer === 'Bearer hold') await wait();
        return reply({ instances: [] }, bearer === 'Bearer wrong' ? 401 : 200);
      }
      if (pathname.endsWith('/atelier/world')) {
        if (JSON.parse(options.body).op === 'close') {
          qa.closes.push(bearer);
          await wait();
          return reply({}, 401);
        }
        return reply({ session: 'fixture', seq: 1, player: { x: 12, y: 8, dir: 2 } });
      }
      if (pathname.endsWith('/dmm/list')) {
        qa.lists.push(bearer);
        if (qa.holdSearch && searchParams.get('q')) await wait();
        const files = ['a.dmm', 'b.dmm'].filter((s) => s.includes(searchParams.get('q')));
        return reply({ files: files.map((path) => ({ path })) });
      }
      if (pathname.endsWith('/dmm/summary')) {
        return reply({
          summary: {
            z_level: Number(searchParams.get('z')) || 1,
            z_levels: qa.multiLevel ? [1, 2] : [1],
            width: qa.multiLevel ? 9 : 1,
            height: qa.multiLevel ? 7 : 1,
            minimap_png_base64: 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
          },
        });
      }
      if (pathname.endsWith('/dmm/region')) {
        const crop = JSON.parse(options.body);
        qa.regions.push(crop.path);
        qa.lastCrop = crop;
        const entry = (kind) => ({ kind, path: '/' + kind + '/sample', vars: [] });
        return reply({
          ...crop, sha256: '0'.repeat(64), keys: Array(crop.width * crop.height).fill('a'),
          dictionary: { a: ['obj', 'turf', 'area'].map(entry) },
        });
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
    await page.locator('.utilities button.utility').click();
    await page.locator('dialog input[type=password]').fill(value);
    await page.locator('dialog button[type=submit]').click();
  };
  const release = async () => {
    await page.evaluate(async () => {
      window.qa.release();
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
  await click('wall');
  await canvas.press('Space');
  await page.locator('.wb[data-dirty=true]').waitFor();
  await click('openMap');
  await page.locator('.wb-open .wb-minimap').waitFor();
  await page.keyboard.press('Escape');
  await release();
  assert.ok(await page.evaluate(() => window.qa.firstCanvas.isConnected));
  assert.deepEqual(await page.evaluate(() => window.qa.lists), ['Bearer first']);
  assert.equal(await page.locator('html').getAttribute('data-world-dirty'), 'true');
  assert.equal(await page.evaluate(() => localStorage.getItem('dmrun_studio_token')), 'first');
});

test('a rejected credential and a same-token check leave the active playtest mounted', async (t) => {
  const { page, click, unlock } = await editor(t);
  await click('play');
  await page.locator('.wb[data-mode=play]').waitFor();
  await unlock('wrong');
  await page.locator('dialog [role=alert]').waitFor();
  await page.keyboard.press('Escape');
  await unlock('first');
  await page.locator('dialog[open]').waitFor({ state: 'hidden' });
  assert.ok(await page.evaluate(() => window.qa.firstCanvas.isConnected));
  assert.equal(await page.locator('.wb').getAttribute('data-mode'), 'play');
});

test('cleanup stays with its owner and a late 401 cannot lock the new world', async (t) => {
  const { page, click, unlock, release } = await editor(t);
  await click('play');
  await page.locator('.wb[data-mode=play]').waitFor();
  await unlock('second');
  await page.waitForFunction(() => !!window.qa.release && !window.qa.firstCanvas.isConnected);
  await page.locator('.wb[data-mode=build]').waitFor();
  await release();
  assert.deepEqual(await page.evaluate(() => window.qa.closes), ['Bearer first']);
  assert.equal(await page.locator('dialog[open]').count(), 0);
  assert.ok(await page.locator('.wb-map').isVisible());
});

test('declining to discard a draft after validation leaves credentials and undo intact', async (t) => {
  const { page, canvas, click, unlock } = await editor(t);
  await click('wall');
  await canvas.press('Space');
  await page.locator('.wb[data-dirty=true]').waitFor();
  const prompts = [];
  page.once('dialog', async (d) => {
    prompts.push(d.type());
    await d.dismiss();
  });
  await unlock('second');
  await page.locator('dialog button[type=submit]:enabled').waitFor();
  assert.deepEqual(prompts, ['confirm']);
  await page.keyboard.press('Escape');
  assert.equal(await page.evaluate(() => localStorage.getItem('dmrun_studio_token')), 'first');
  await click('undo');
  assert.equal(await page.locator('.wb').getAttribute('data-dirty'), 'false');
});

test('Enter during search cannot submit the old crop', async (t) => {
  const { page, click, release } = await editor(t);
  await page.evaluate(() => { window.qa.holdSearch = true; });
  await click('openMap');
  const q = page.locator('.wb-open input[type=search]');
  await page.locator('.wb-open .wb-minimap').waitFor();
  await q.fill('b');
  await q.press('Enter');
  assert.deepEqual(await page.evaluate(() => window.qa.regions), []);
  await page.waitForFunction(() => !!window.qa.release);
  assert.ok(await page.locator('.wb-open button[type=submit]').isDisabled());
  await release();
  await page.locator('.wb-open .wb-minimap').waitFor();
  assert.equal(await page.locator('.wb-open select').first().inputValue(), 'b.dmm');
});

test('clearing a search retains the selected map in both the menu and the request', async (t) => {
  const { page, click } = await editor(t);
  await click('openMap');
  const q = page.locator('.wb-open input[type=search]');
  const submit = page.locator('.wb-open button[type=submit]');
  const options = page.locator('.wb-open select').first();
  await page.locator('.wb-open .wb-minimap').waitFor();
  await q.fill('b');
  await options.locator('option[value="a.dmm"]').waitFor({ state: 'detached' });
  await page.locator('.wb-open .wb-minimap').waitFor();
  assert.deepEqual(await page.evaluate(() => window.qa.regions), []);
  await q.fill('');
  await options.locator('option[value="a.dmm"]').waitFor({ state: 'attached' });
  await page.locator('.wb-open .wb-minimap').waitFor();
  assert.equal(await options.inputValue(), 'b.dmm');
  await submit.click();
  await page.locator('.wb-title').getByText('b.dmm').waitFor();
  assert.deepEqual(await page.evaluate(() => window.qa.regions), ['b.dmm']);
});

for (const changed of [false, true]) {
  test(changed ? 'a removed floor is not reused when search clears' : 'clearing search keeps the chosen floor and rectangle', async (t) => {
    const { page, click } = await editor(t);
    await page.evaluate(() => { window.qa.multiLevel = true; });
    await click('openMap');
    const form = page.locator('.wb-open form');
    const q = form.locator('input[type=search]');
    const z = form.locator('.wb-crop select');
    const inputs = form.locator('.wb-crop input[type=number]');
    const other = form.locator('option[value="a.dmm"]');
    await form.locator('.wb-minimap').waitFor();
    await q.fill('b');
    await other.waitFor({ state: 'detached' });
    await z.selectOption('2');
    await form.locator('.wb-minimap[title*="Z 2"]').waitFor();
    for (const [index, value] of [[2, '2'], [3, '1'], [0, '5'], [1, '4']]) {
      await inputs.nth(index).fill(value);
    }
    if (changed) await page.evaluate(() => { window.qa.multiLevel = false; });
    await q.fill('');
    await other.waitFor({ state: 'attached' });
    await form.locator('button[type=submit]:enabled').waitFor({ timeout: 3000 });
    const selected = changed ? [1, 1, 1, 1, 1] : [2, 5, 4, 2, 1];
    assert.deepEqual([Number(await z.inputValue()), ...await inputs.evaluateAll((els) => els.map((n) => n.valueAsNumber))], selected);
    await form.locator('button[type=submit]').click();
    await page.locator('.wb-title').getByText('b.dmm').waitFor();
    const [floor, x, y, width, height] = selected;
    assert.deepEqual(await page.evaluate(() => window.qa.lastCrop), { path: 'b.dmm', z: floor, x, y, width, height });
  });
}

test('replacing and removing the icon index refreshes the selected object before rotating', async (t) => {
  const { page, click } = await editor(t);
  await click('openMap');
  await page.locator('.wb-open button[type=submit]').click();
  await page.locator('.wb-title').getByText('a.dmm').waitFor();
  const rotate = page.locator('.wb-inspector [data-action=rotate]');
  const load = async (dir) => {
    await click('projectIcons');
    const data = { format: 'dmrun-atelier-icons-v1', types: [['/obj/sample', 'test.dmi', '', dir]] };
    await page.locator('dialog input[type=file]').setInputFiles({
      name: 'icons.json', mimeType: 'application/json', buffer: Buffer.from(JSON.stringify(data)),
    });
    await page.locator('dialog[open]').waitFor({ state: 'hidden' });
  };
  assert.ok(await rotate.isDisabled());
  await load(1);
  assert.ok(await rotate.isEnabled());
  await load(4);
  await rotate.click();
  assert.match(await page.locator('.wb-inspector').innerText(), /↓/);
  await click('undo');
  await click('projectIcons');
  await page.getByRole('button', { name: '移除索引' }).click();
  assert.ok(await rotate.isDisabled());
  assert.equal(await page.locator('.wb').getAttribute('data-dirty'), 'false');
});
