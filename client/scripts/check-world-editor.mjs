// End-to-end checks of World Studio 2.0 with a private loopback Studio server.
import assert from 'node:assert/strict';
import { mkdir, readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { setTimeout as delay } from 'node:timers/promises';
import { chromium } from 'playwright-core';
import { studioFixture } from '../../tests/studio-fixture.mjs';
import { binary, client } from './local-hello.mjs';

const out = process.env.DMRUN_SCREENSHOTS;
if (out) await mkdir(out, { recursive: true });
const browser = await chromium.launch({ executablePath: process.env.DMRUN_CHROMIUM || undefined });
let studio;
try {
  studio = await studioFixture(binary);
  const page = await browser.newPage({
    locale: 'zh-CN',
    viewport: { width: 1440, height: 938 },
    acceptDownloads: true,
  });
  await page.route('**/*', (route) => {
    const u = new URL(route.request().url());
    return u.origin === studio.origin || u.protocol === 'file:' ? route.continue() : route.abort();
  });
  const issues = [];
  page.on('pageerror', (e) => {
    issues.push(e.message);
    console.error(e.message);
  });
  page.on('dialog', (d) => d.accept());
  page.setDefaultTimeout(7500);

  const shot = async (name, fullPage = false) => {
    if (out) await page.screenshot({ path: resolve(out, name + '.png'), fullPage });
  };
  const canvas = page.locator('.wb-map');
  const frame = page.locator('.wb');
  const act = (k) => page.locator('.wb [data-action="' + k + '"]').first();
  const click = (k) => act(k).click();

  const worldUrl = studio.origin + '/?token=' + studio.token + '&lang=zh-Hans&tool=world#atelier';
  await page.goto(worldUrl);
  await canvas.waitFor();
  await delay(150);
  assert.equal(page.url().includes(studio.token), false, 'token must be stripped from URL');
  assert.equal(await frame.getAttribute('data-dirty'), 'false');
  await shot('builder', true);

  // 1) Paint, Undo, Redo, dirty state tracking on the starter station template
  await page.locator('.wb [data-tool="brush"]').click();
  await canvas.click();
  await page.locator('.wb[data-dirty=true]').waitFor();
  assert.equal(await page.locator('html').getAttribute('data-world-dirty'), 'true');
  await click('undo');
  assert.equal(await frame.getAttribute('data-dirty'), 'false');
  assert.equal(await page.locator('html').getAttribute('data-world-dirty'), 'false');
  await click('redo');
  await page.locator('.wb[data-dirty=true]').waitFor();
  await click('undo');
  assert.equal(await frame.getAttribute('data-dirty'), 'false');
  console.log('PASS starter station brush paint, dirty tracking, undo and redo');

  // 2) Smart Connect sub-bar, Linter, Expand Focus, Fit Camera, Live Mapping bar
  await page.locator('.wb [data-tool="connect"]').click();
  await page.locator('.wb2-connect-bar').waitFor({ state: 'visible' });
  await page.locator('.wb [data-tool="brush"]').click();
  await page.locator('.wb2-connect-bar').waitFor({ state: 'hidden' });

  await click('lint');
  await page.locator('.wb2-lint-pane').waitFor({ state: 'visible' });

  await click('expand');
  assert.ok(await frame.evaluate((el) => el.classList.contains('wb-focus')));
  await click('expand');
  assert.ok(await frame.evaluate((el) => !el.classList.contains('wb-focus')));
  await click('fit');

  await click('live');
  await page.locator('.wb-live-bar').waitFor({ state: 'visible' });
  await click('live');
  console.log('PASS smart connect bar, linter, focus toggle, fit camera and live mapping bar');

  // 3) Open real multi-Z workspace map (test.dmm), switch Z levels, edit, export full DMM & save in-place
  await click('openMap');
  const openDialog = page.locator('.wb2-open-dialog');
  await openDialog.locator('.file-choice', { hasText: 'test.dmm' }).waitFor();
  await openDialog.locator('.wb2-open-minimap').waitFor();
  await openDialog.locator('button.primary').click();
  await page.locator('.wb-title').getByText('test.dmm').waitFor();
  assert.equal(await frame.getAttribute('data-dirty'), 'false');

  // Switch Z1 -> Z2 -> Z1 via themed custom Z-level dropdown
  const zSelect = page.locator('select.wb2-z-select');
  const zTrigger = page.locator('button.wb2-z-select.dm-cselect-trigger');
  await zTrigger.click();
  await page.locator('.dm-cselect-menu [role="option"][data-value="2"]').click();
  await delay(100);
  assert.equal(await zSelect.inputValue(), '2');
  await zTrigger.click();
  await page.locator('.dm-cselect-menu [role="option"][data-value="1"]').click();
  await delay(100);
  assert.equal(await zSelect.inputValue(), '1');

  // Paint on test.dmm (click lower-center floor tile, since top row y=3 is already walls)
  await page.locator('.wb [data-tool="brush"]').click();
  const box = await canvas.boundingBox();
  await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2 + 64);
  await page.locator('.wb[data-dirty=true]').waitFor();

  await click('export');
  const [dmmDownload] = await Promise.all([
    page.waitForEvent('download'),
    page.locator('.wb-dialog').getByRole('button', { name: /DMM/ }).click(),
  ]);
  assert.match(dmmDownload.suggestedFilename(), /\.dmm$/);
  const exportedDmm = await readFile(await dmmDownload.path(), 'utf8');
  assert.ok(exportedDmm.includes('/turf/closed/wall'), 'exported DMM should include painted wall');
  assert.ok(exportedDmm.includes('/area/research'), 'exported DMM should preserve map area');

  await click('export');
  const [draftDownload] = await Promise.all([
    page.waitForEvent('download'),
    page.locator('.wb-dialog').getByRole('button', { name: /草稿|Draft/i }).click(),
  ]);
  const draftJson = JSON.parse(await readFile(await draftDownload.path(), 'utf8'));
  assert.equal(draftJson.format, 'dmrun-world-doc-v2');
  assert.equal(draftJson.path, 'test.dmm');
  assert.ok(draftJson.edits.length >= 1);

  await click('save');
  await page.locator('.wb[data-dirty=false]').waitFor();
  const savedOnDisk = await readFile(studio.samplePath, 'utf8');
  assert.ok(savedOnDisk.includes('/area/research'), 'saved test.dmm must remain valid on disk');
  console.log('PASS full multi-Z workspace DMM open, Z switch, export, draft export and in-place save');

  // 4) Responsive & localized viewports across 7 locales
  for (const [lang, width, height] of [
    ['en', 1366, 830],
    ['zh-Hans', 1280, 720],
    ['zh-Hant', 980, 710],
    ['ko', 840, 680],
    ['ja', 844, 520],
    ['es', 768, 760],
    ['ru', 640, 650],
  ]) {
    await page.setViewportSize({ width, height });
    await page.goto(
      studio.origin + '/?lang=' + lang + '&theme=' + (lang === 'en' ? 'light' : 'dark') + '&tool=world#atelier',
    );
    await canvas.waitFor();
    await delay(80);
    const size = await page.evaluate(() => ({
      canvasH: document.querySelector('.wb-map').clientHeight,
      canvasW: document.querySelector('.wb-map').clientWidth,
    }));
    assert.ok(size.canvasW >= 120 && size.canvasH >= 120, lang + ' ' + width + ' ' + JSON.stringify(size));
    if (out) await shot('builder-' + lang + '-' + width, true);
  }
  console.log('PASS localized World Studio 2.0 viewports in seven languages');

  // 5) Offline file:// standalone preview + local TGM DMM export
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto(
    pathToFileURL(resolve(client, '../studio/dist/index.html')).href + '?tool=world&lang=zh-Hans#atelier',
  );
  await canvas.waitFor();
  await click('export');
  const [offlineDmm] = await Promise.all([
    page.waitForEvent('download'),
    page.locator('.wb-dialog').getByRole('button', { name: /DMM/ }).click(),
  ]);
  const offlineText = await readFile(await offlineDmm.path(), 'utf8');
  assert.ok(offlineText.includes('/turf/open/floor/iron'), 'offline DMM export should serialize starter station');
  assert.ok(offlineText.includes('/area/station/command/bridge'), 'offline DMM export should include bridge area');
  assert.deepEqual(issues, []);
  console.log('PASS offline file:// standalone World Studio 2.0 and client-side TGM DMM export');
} finally {
  await browser.close();
  await studio?.close();
}
