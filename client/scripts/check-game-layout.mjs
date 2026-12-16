// Requires the built Web entry, Chromium and a local dmrun binary. Only the disposable hello world receives input.
import assert from 'node:assert/strict';
import { appendFileSync, mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { chromium } from 'playwright-core';
import { waitForPaintedStage, withWorld } from './local-hello.mjs';

const shots = process.env.DMRUN_SCREENSHOTS;
if (shots) mkdirSync(shots, { recursive: true });
const layouts = [
  [1366, 838, 'zh-Hans', 'dark'],
  [390, 844, 'zh-Hans', 'light'],
  [320, 568, 'ru', 'dark'],
  [568, 320, 'es', 'dark'],
  [844, 390, 'ja', 'light'],
  [720, 450, 'ko', 'dark'],
  [1024, 768, 'zh-Hant', 'dark'],
  [1440, 900, 'en', 'light'],
];

function addVerbs(cwd) {
  for (const name of ['inspect', 'interact', 'join', 'help', 'where', 'status', 'inventory', 'about']) {
    appendFileSync(
      resolve(cwd, 'code/mobs.dm'),
      '\n/mob/player/verb/' + name + '()\n\tsrc << "' + name + '"\n',
    );
  }
}
async function capture(page, label) {
  if (shots) await page.screenshot({ path: resolve(shots, label + '.png'), animations: 'disabled' });
}
async function reachable(page, selector) {
  const el = page.locator(selector);
  await el.scrollIntoViewIfNeeded();
  const result = await el.evaluate((node) => {
    const r = node.getBoundingClientRect();
    const target = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2);
    return {
      visible: !!r.width && !!r.height && r.left >= -1 && r.right <= innerWidth + 1 && node.contains(target),
      bounds: [r.x, r.y, r.width, r.height],
      top: target?.id || target?.nodeName,
      name: node.getAttribute('aria-label') || node.textContent.trim() || node.labels?.[0]?.textContent,
    };
  });
  assert.ok(result.visible && result.name, selector + ': ' + JSON.stringify(result));
}

const browser = await chromium.launch({ executablePath: process.env.DMRUN_CHROMIUM || undefined });
try {
  await withWorld(false, async (origin) => {
    const errors = [];
    for (const [width, height, locale, theme] of layouts) {
      const compact = width <= 900;
      const label = [width, locale, theme].join('-');
      const ctx = await browser.newContext({
        viewport: { width, height },
        locale: 'zh-CN',
        hasTouch: compact,
        serviceWorkers: 'block',
        deviceScaleFactor: width === 720 ? 2 : 1,
      });
      ctx.setDefaultTimeout(8500);
      ctx.on('weberror', (ev) => errors.push(label + ' ' + ev.error().message));
      await ctx.route('**/*', (r) => new URL(r.request().url()).origin === origin ? r.continue() : r.abort());
      const page = await ctx.newPage();
      try {
        await page.goto(origin + '/?quic=0&compress=off');
        await page.locator('#key').waitFor();
        await page.locator('#login-lang-btn').click();
        await page.locator('#login-lang-menu [data-locale="' + locale + '"]').click();
        await page.locator('[data-select-id="login-theme"]').click();
        await page.locator('.dm-cselect-menu [role="option"][data-value="' + theme + '"]').click();
        await page.waitForFunction(
          ([l, t]) => document.documentElement.lang === l && document.documentElement.dataset.theme === t,
          [locale, theme],
        );
        assert.equal(await page.locator('#login-address').textContent(), new URL(origin).host);
        await page.locator('.brand-art img').evaluate((img) => img.decode());
        assert.equal(await page.locator('#login').evaluate((node) => node.scrollWidth - node.clientWidth), 0);
        await page.locator('#login').evaluate((node) => node.scrollTop = 0);
        await capture(page, 'login-' + label);
        for (const selector of ['[data-select-id="login-theme"]', '#login-lang-btn', '#key', '#connect']) {
          await reachable(page, selector);
        }
        await page.locator('#key').fill('Player' + width);
        await page.locator('#key').press('Enter');
        await page.waitForFunction(() => window.dmrun?.painted && window.dmrun.view?.atoms?.length);
        if (compact) await page.locator('#side-tabs [data-panel="map"]').click();
        await page.locator('#view').waitFor();
        await reachable(page, '#walk-toggle');
        await page.locator('#walk-toggle').click();
        assert.equal(await page.locator('#walk-toggle').getAttribute('aria-pressed'), 'true');
        await waitForPaintedStage(page);
        await capture(page, 'map-' + label);
        await page.locator('#walk-toggle').click();
        if (compact) await page.locator('#side-tab-verbs').click();
        const filter = page.locator('#verbs .verb-search');
        await filter.waitFor();
        await reachable(page, '#verbs .verb-search');
        await filter.fill('no-such-command');
        assert.equal(await page.locator('#verbs button:visible').count(), 0);
        assert.ok(await page.locator('#verbs .muted').isVisible());
        await filter.press('Escape');
        assert.equal(await filter.inputValue(), '');
        await filter.fill('ByTe');
        assert.equal(await page.locator('#verbs button:visible').count(), 1);
        await filter.press('Enter');
        const cmd = page.locator('#cmd');
        assert.equal(await cmd.inputValue(), 'bytes ');
        await reachable(page, '#cmd-send');
        await cmd.fill('bytes StudioProof');
        await cmd.evaluate((input) =>
          input.dispatchEvent(new CompositionEvent('compositionstart', { bubbles: true }))
        );
        await page.locator('#cmd-send').click();
        assert.equal(await cmd.inputValue(), 'bytes StudioProof');
        await cmd.evaluate((input) =>
          input.dispatchEvent(new CompositionEvent('compositionend', { bubbles: true }))
        );
        if (compact) await page.locator('#cmd-send').tap();
        else await page.locator('#cmd-send').click();
        assert.equal(await cmd.inputValue(), '');
        if (compact) await page.locator('#side-tabs [data-panel="chat"]').click();
        const log = page.locator('#out');
        await log.getByText(/StudioProof/).first().waitFor();
        assert.equal(await log.getByText(/StudioProof/).count(), 1);
        await page.evaluate(() => {
          for (let i = 0; i < 82; i++) window.dmrun.print('Session ' + i);
        });
        // History appends coalesce their scroll write into the next frame.
        // Verify the initial follow before simulating a reader scrolling away.
        await page.waitForFunction(() => {
          const el = document.getElementById('out');
          return el.scrollTop > 0 && el.scrollHeight - el.clientHeight - el.scrollTop < 4;
        });
        await log.evaluate(el => el.scrollTop = 0);
        const jump = page.locator('#jump-latest');
        await jump.waitFor();
        await page.evaluate(() => {
          window.dmrun.print('Latest message');
          return new Promise(resolve => requestAnimationFrame(() => resolve()));
        });
        assert.ok(await log.evaluate((el) => el.scrollTop < 4));
        await reachable(page, '#jump-latest');
        await capture(page, 'history-' + label);
        await jump.click();
        await jump.waitFor({ state: 'hidden' });
        await page.waitForFunction(() => {
          const el = document.getElementById('out');
          return el.scrollHeight - el.clientHeight - el.scrollTop < 4;
        });
        assert.equal(await page.locator('#side-head').evaluate((el) => el.scrollWidth - el.clientWidth), 0);
        assert.equal(await page.locator('#cmdbar').evaluate((el) => el.scrollWidth - el.clientWidth), 0);
        assert.equal(await page.evaluate(() => document.activeElement.id), 'cmd');
        await cmd.fill('bytes LostConnection');
        assert.deepEqual(
          await page.evaluate(() => {
            window.dmrun.ws.close();
            document.querySelector('#cmd-send').click();
            return document.querySelector('#cmd').value;
          }),
          'bytes LostConnection',
        );
        console.log('OK', label, 'login, map, walk, verbs, composition, command, history, closed socket');
      } catch (error) {
        await capture(page, 'failure-' + label);
        throw error;
      } finally {
        await ctx.close();
      }
    }
    assert.deepEqual(errors, []);
  }, addVerbs);
} finally {
  await browser.close();
}
