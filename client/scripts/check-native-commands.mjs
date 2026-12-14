// Chromium renders the shipped transparent native overlay. The local WebSocket
// fixture stands in for the Rust host; no GPU map or server is required.
import assert from 'node:assert/strict';
import { mkdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { resolve } from 'node:path';
import { chromium } from 'playwright-core';

const dist = fileURLToPath(new URL('../dist/native-shell/', import.meta.url));
const shots = process.env.DMRUN_SCREENSHOTS;
if (shots) mkdirSync(shots, { recursive: true });
const verbs = ['help', 'inventory', 'inspect', 'find', 'join', 'where', 'status', 'quit', 'bytes', '查看'];
const origin = 'http://127.0.0.1';
const files = new Map([['/', 'index.html'], ['/native-shell.js', 'app.js'], ['/native-shell.css', 'style.css']]);
const browser = await chromium.launch({ executablePath: process.env.DMRUN_CHROMIUM || undefined });
try {
  for (const [width, height, side, locale, theme] of [
    [1366, 820, 410, 'zh-Hans', 'dark'], [1024, 720, 160, 'ru', 'light'],
    [720, 450, 300, 'ko', 'dark'], [844, 390, 240, 'es', 'dark'],
    [1280, 720, 360, 'en', 'light'], [900, 550, 240, 'zh-Hant', 'dark'], [900, 550, 240, 'ja', 'light'],
  ]) {
    const compact = width < 900;
    const ctx = await browser.newContext({
      viewport: { width, height }, deviceScaleFactor: width === 720 ? 2 : 1,
      hasTouch: compact, serviceWorkers: 'block',
    });
    const errors = [], sent = [];
    ctx.setDefaultTimeout(5000);
    ctx.on('weberror', e => errors.push(e.error().message));
    await ctx.route('**/*', route => {
      const url = new URL(route.request().url());
      if (url.origin !== origin) return route.abort();
      if (url.pathname === '/status') return route.fulfill({ json: { boot: 1 } });
      const file = files.get(url.pathname);
      return file ? route.fulfill({ path: resolve(dist, file) }) : route.abort();
    });
    let post, close, connected = true;
    await ctx.routeWebSocket('ws://127.0.0.1/ws**', bridge => {
      post = packet => bridge.send(JSON.stringify(packet));
      close = () => bridge.close();
      bridge.onMessage(raw => {
        const packet = JSON.parse(raw);
        if (packet.t === 'shell_ready') {
          post({ t: 'native_init', serverName: 'Orbital Lab', locale });
          post({ t: 'native_settings_state', themeMode: theme });
          post({ t: 'native_status', connected });
          post({ t: 'verbs', list: verbs });
        } else if (packet.t === 'command' || packet.t === 'map_key') {
          sent.push(packet);
          post({ t: 'chat', text: 'Confirmed ' + packet.text });
        }
      });
    });
    const page = await ctx.newPage();
    const capture = async tag => {
      if (shots) await page.locator('#side').screenshot({ path: resolve(shots, tag + '-' + locale + '.png') });
    };
    try {
      await page.goto(origin + '/?mode=ingame');
      const filter = page.locator('.verb-search'), cmd = page.locator('#cmd');
      const button = page.locator('#cmd-send'), jump = page.locator('#jump-latest');
      await filter.waitFor();
      await page.evaluate(value => window.dmrunNativeShell.setSidebarWidth(value), side);
      assert.ok(await button.getAttribute('aria-label'));
      assert.ok(await filter.getAttribute('aria-label'));
      assert.ok(await jump.getAttribute('aria-label'));
      if (side === 160 || compact) {
        await page.locator('#hsplit').press('Home');
        await page.locator('#verbs button').last().click();
        assert.equal(await cmd.inputValue(), '查看 ');
        await filter.click();
        assert.equal(await filter.evaluate(el => document.activeElement === el), true);
        for (let i = 0; i < 7; i++) await page.locator('#hsplit').press('ArrowDown');
      }
      await filter.fill('missing');
      assert.ok(await page.locator('#verbs .muted').isVisible());
      await filter.press('Escape');
      await filter.fill('ByTe');
      await page.evaluate(list => {
        const old = document.activeElement;
        window.dmrunNativeShell.handleHostMessage({ t: 'verbs', list });
        window.dmrunNativeShell.handleHostMessage({ t: 'verbs', list: [...list, 'hide'] });
        if (document.activeElement !== old) throw new Error('search lost focus');
      }, verbs);
      assert.equal(await page.locator('#verbs button:visible').count(), 1);
      await filter.press('Enter');
      assert.equal(await cmd.inputValue(), 'bytes ');
      await cmd.fill('bytes Proof');
      await cmd.dispatchEvent('compositionstart', { bubbles: true });
      await button.click();
      assert.equal(await cmd.inputValue(), 'bytes Proof');
      await cmd.dispatchEvent('compositionend', { bubbles: true });
      if (compact) await button.tap();
      else await button.click();
      await page.getByText('Confirmed bytes Proof').waitFor();
      assert.equal(await cmd.inputValue(), '');
      assert.deepEqual(sent, [{ t: 'command', text: 'bytes Proof' }]);
      const log = page.locator('#out');
      await page.evaluate(() => {
        for (let i = 0; i < 50; i++) window.dmrunNativeShell.print('Orbital Lab · Communications ' + i);
        document.querySelector('#out').scrollTop = 60;
      });
      await jump.waitFor();
      if (side === 160) assert.ok((await jump.boundingBox()).height <= 36);
      post({ t: 'chat', text: 'Incoming' });
      await log.getByText('Incoming').waitFor();
      assert.ok(await log.evaluate(el => Math.abs(el.scrollTop - 60) < 2));
      assert.equal(await page.locator('#cmdbar').evaluate(el => el.scrollWidth - el.clientWidth), 0);
      await capture('history');
      await jump.click();
      await jump.waitFor({ state: 'hidden' });
      assert.ok(await log.evaluate(el => el.scrollHeight - el.scrollTop - el.clientHeight <= 4));
      assert.equal(await page.evaluate(() => document.activeElement.id), 'cmd');
      await cmd.fill('private draft');
      connected = false;
      await close();
      await page.waitForFunction(() => document.getElementById('cmd-send').disabled);
      await cmd.press('Enter');
      await page.waitForFunction(() => window.dmrunNativeShell.bridge.connected);
      assert.equal(await cmd.inputValue(), 'private draft');
      assert.deepEqual(sent, [{ t: 'command', text: 'bytes Proof' }]);
      assert.deepEqual(errors, []);
      console.log('OK native', width, height, side, locale, theme);
    } catch (error) {
      await capture('error');
      console.error({ width, side, errors, sent });
      throw error;
    } finally {
      await ctx.close();
    }
  }
} finally {
  await browser.close();
}
