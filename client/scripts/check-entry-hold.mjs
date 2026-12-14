// Hold a private world while the HTTP frontend, authentication and status endpoint work.
// Both an explicit form and a returning player see a real gate, never a mocked WebSocket.
import assert from 'node:assert/strict';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { chromium } from 'playwright-core';
import { waitForPaintedStage, withWorld } from './local-hello.mjs';

const shots = process.env.DMRUN_SCREENSHOTS;
const browser = await chromium.launch({ executablePath: process.env.DMRUN_CHROMIUM || undefined });
let release;
try {
  await withWorld(
    false,
    async (origin) => {
      const sockets = [0, 0, 0], errors = [];
      const [form, auto, paused] = await Promise.all([0, 1, 2].map(async (n) => {
        const page = await browser.newPage({
          locale: 'zh-CN',
          viewport: n ? { width: 390, height: 844 } : { width: 1366, height: 768 },
        });
        page.setDefaultTimeout(12000);
        page.on('websocket', () => sockets[n]++);
        page.on('pageerror', (e) => errors.push(String(e)));
        await page.route('**/*', (route) => {
          const url = new URL(route.request().url());
          return url.origin === origin ? route.continue() : route.abort();
        });
        await page.goto(origin + (n ? '/?autologin=ReturningCrew' + n + '&locale=zh-Hans' : '/'));
        await page.locator('#server-state').getByText(/准备世界和地图.*暂未开放/).waitFor();
        return page;
      }));

      await auto.locator('[data-i18n="admissionAuto"]').waitFor();
      await paused.getByRole('checkbox', { name: /自动进入/ }).uncheck();
      assert.ok(await paused.locator('#connect').isDisabled());
      assert.match(await paused.locator('#entry-choice[role=status]').innerText(), /已取消自动进入/);
      assert.equal(await paused.locator('#connect').innerText(), '进入游戏');
      await form.locator('#key').fill('NewCrew');
      await form.keyboard.press('Enter');
      assert.ok(await form.locator('#connect').isDisabled());
      assert.equal(await form.locator('#connect').innerText(), '等待开放');
      assert.equal((await fetch(origin + '/readyz')).status, 503);
      const held = await (await fetch(origin + '/status')).json();
      assert.equal(held.admission_open, false);
      assert.equal(held.admission_phase, 'booting');
      assert.deepEqual(sockets, [0, 0, 0]);
      assert.match(await form.locator('#login-hint').innerText(), /开放后/);
      if (shots) {
        mkdirSync(shots, { recursive: true });
        await form.screenshot({ path: resolve(shots, 'entry-held.png') });
        await auto.screenshot({ path: resolve(shots, 'entry-auto-held.png') });
        await paused.screenshot({ path: resolve(shots, 'entry-paused.png') });
      }

      release();
      await form.locator('#connect:enabled').waitFor();
      assert.equal(await form.locator('#key').inputValue(), 'NewCrew');
      assert.equal((await fetch(origin + '/readyz')).status, 200);
      assert.equal(sockets[0], 0, 'opening must not submit a partially filled name');
      await form.keyboard.press('Enter');
      await Promise.all([form, auto].map(waitForPaintedStage));
      await paused.locator('#connect:enabled').waitFor();
      assert.deepEqual(sockets, [1, 1, 0]);
      await paused.locator('#connect').click();
      await waitForPaintedStage(paused);
      assert.deepEqual(sockets, [1, 1, 1]);
      assert.deepEqual(errors, []);
      console.log(
        'PASS closed world exposes status, suppresses early sockets, preserves the name, accepts manual, automatic and paused joins once each',
      );
      await Promise.all([form.close(), auto.close(), paused.close()]);
    },
    (cwd) => {
      const file = resolve(cwd, 'code/world.dm');
      const before = readFileSync(file, 'utf8');
      const insert = `var/global/ready_for_crew = 0

/world/New()
\tspawn(1)
\t\twhile(!fexists("open-fixture"))
\t\t\tsleep(1)
\t\tready_for_crew = 1`;
      assert.ok(before.includes('/world/New()'));
      writeFileSync(file, before.replace('/world/New()', insert));
      release = () => writeFileSync(resolve(cwd, 'open-fixture'), 'ready');
    },
    'hello.dme',
    { waitWhileBooting: 'ready_for_crew=1' },
  );
} finally {
  await browser.close();
}
