// Run after build and build:native-shell. Use an isolated hello server for Web
// and a simulated Rust host for the shipped WebView bundle. Never use a real clipboard.
import assert from 'node:assert/strict';
import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { chromium } from 'playwright-core';
import { client, withWorld } from './local-hello.mjs';

const shots = process.env.DMRUN_SCREENSHOTS;
if (shots) mkdirSync(shots, { recursive: true });
const sizes = [
  [320, 568, 'ru', 'dark'], [568, 320, 'es', 'light'], [720, 450, 'ko', 'dark'],
  [390, 844, 'ja', 'light'], [844, 390, 'zh-Hant', 'dark'],
  [1280, 800, 'zh-Hans', 'dark'], [1024, 768, 'en', 'light'],
];
const files = new Map([['/', 'index.html'], ['/native-shell.css', 'style.css'], ['/native-shell.js', 'app.js']]);

async function check(browser, origin, host, [width, height, locale, theme]) {
  const native = host === 'native';
  const ctx = await browser.newContext({
    viewport: { width, height }, hasTouch: width <= 900, deviceScaleFactor: width === 720 ? 2 : 1,
    serviceWorkers: 'block', locale: 'zh-CN',
  });
  ctx.setDefaultTimeout(6000);
  const errors = [];
  ctx.on('weberror', e => errors.push(e.error().message));
  await ctx.addInitScript(() => {
    window.writes = [];
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: {
      writeText: async value => { window.writes.push(value); },
    } });
  });
  await ctx.route('**/*', route => {
    const url = new URL(route.request().url());
    if (url.origin !== origin) return route.abort();
    if (!native) return route.continue();
    if (url.pathname === '/status') return route.fulfill({ json: { boot: 1 } });
    const file = files.get(url.pathname);
    return file ? route.fulfill({ path: resolve(client, 'dist/native-shell', file) }) : route.abort();
  });
  if (native) await ctx.routeWebSocket(origin.replace('http:', 'ws:') + '/ws**', bridge => {
    const post = packet => bridge.send(JSON.stringify(packet));
    bridge.onMessage(raw => {
      if (JSON.parse(raw).t !== 'shell_ready') return;
      post({ t: 'native_init', serverName: 'SECRET Server', playerKey: 'SecretUser', locale });
      post({ t: 'native_settings_state', locale, themeMode: theme, uiScale: Math.fround(1.15), playerName: 'SecretUser',
        render: { preset: 'balanced', mapScaling: 'integer', resolutionScale: 1.25 },
        audio: { muted: true, backgroundAudio: 'duck', master: .123456, music: 0, sfx: .8, ambience: .5 },
        backends: { audio: 'Rodio + Symphonia + ProTracker MOD (3A Spatial DSP)', gpuBackend: 'DX12',
          gpu: 'SECRET adapter', webview: 'SECRET OS' } });
      post({ t: 'native_status', connected: true, backend: 'DX12', gpu: 'SECRET GPU' });
      post({ t: 'chat', text: 'SECRET message' });
    });
  });
  try {
    const page = await ctx.newPage();
    const uploads = [];
    page.on('websocket', ws => ws.on('framesent', ({payload}) => {
      if (/DMRun client diagnostics/.test(String(payload))) uploads.push('ws');
    }));
    if (native) {
      await page.goto(origin + '/?mode=ingame');
      await page.locator('#conn.ok').waitFor({ state: 'attached' });
    } else {
      await page.goto(origin + '/?quic=0&compress=off&renderer=canvas');
      await page.locator('#login-lang-btn').click();
      await page.locator('#login-lang-menu [data-locale="' + locale + '"]').click();
      await page.locator('#login-theme').selectOption(theme);
      await page.locator('#key').fill('SecretUser' + width);
      await page.locator('#key').press('Enter');
      await page.waitForFunction(() => window.dmrun?.painted && window.dmrun.view?.atoms?.length);
    }
    page.on('request', r => { if (r.method() !== 'GET' || /diagnostics/i.test(r.url())) uploads.push(r.method()); });
    const item = key => page.locator('#diagnostic-' + key);
    const help = page.locator('#controls-help');
    const button = page.locator('#help-toggle');
    const writes = () => page.evaluate(() => window.writes);
    const focus = () => page.evaluate(() => document.activeElement.id);
    await checkBindings(page, native);
    await button.click();
    await help.waitFor();
    const label = await item('open').innerText();
    assert.ok(label);
    await page.keyboard.press('Tab');
    assert.equal(await focus(), 'diagnostic-open');
    await page.keyboard.press('Enter');
    const field = item('text');
    assert.equal(await focus(), 'diagnostic-text');
    assert.equal(await field.getAttribute('aria-label'), label);
    const snapshot = await field.inputValue();
    assert.ok(snapshot.includes('client=' + host + ' connected=yes'), snapshot);
    assert.ok(snapshot.includes('theme=' + theme), snapshot);
    assert.doesNotMatch(snapshot, /SECRET|123456|127\.0|https?:|\\|unknown/i);
    if (native) {
      assert.match(snapshot, /renderer=DX12/);
      assert.match(snapshot, /audio-backend=rodio\nmuted=yes background=duck/);
      assert.match(snapshot, /ui-scale~115% map=integer\nresolution~125% quality=high/);
    } else {
      assert.match(snapshot, /renderer=canvas requested=canvas/);
      assert.match(snapshot, /audio-context=(idle|running|suspended)/);
    }
    assert.deepEqual(await writes(), []);
    assert.ok(await help.evaluate(el => [el, el.firstElementChild, el.querySelector('textarea')]
      .every(node => node.scrollWidth <= node.clientWidth + 1)));
    if (shots) await page.screenshot({ path: resolve(shots, host + '-' + locale + '.png'), animations: 'disabled' });
    await page.keyboard.press('Escape');
    assert.equal(await focus(), 'diagnostic-open');
    assert.equal(await field.inputValue(), '');
    await item('open').click();
    await item('cancel').click();
    assert.deepEqual(await writes(), []);
    await item('open').click();
    const approved = await field.inputValue();
    await item('copy').click();
    await item('copied').waitFor();
    assert.deepEqual(await writes(), [approved]);
    await page.evaluate(() => Object.defineProperty(navigator, 'clipboard', { value: undefined }));
    await item('copy').click();
    await item('manual').waitFor();
    assert.ok(await field.evaluate(el => el === document.activeElement && el.selectionStart === 0 && el.selectionEnd === el.value.length));
    assert.deepEqual(await writes(), [approved]);
    await page.keyboard.press('Escape');
    await page.keyboard.press('Escape');
    await help.waitFor({ state: 'hidden' });
    assert.deepEqual(uploads, []);
    assert.deepEqual(errors, []);
    console.log(host, width, height, locale, label);
    return label;
  } finally {
    await ctx.close();
  }
}

async function checkBindings(page, native) {
  await page.evaluate(native => {
    const { macros } = native ? window.dmrunNativeShell : window.dmrun;
    for (let i = 0; i < 60; i++) macros.set((i % 2 ? 'ALT+CTRL+SHIFT+NUMPAD' : 'SHIFT+F') + i, { control: '', command: 'action-' + i });
    macros.set('NORTHEAST+UP', { control: '', command: 'open-the-nearest-door-and-close-it-behind-you '.repeat(3) });
  }, native);
  await page.locator('#help-toggle').click();
  const layout = await page.locator('#controls-help').evaluate(dialog => {
    const rows = [...dialog.querySelectorAll('.controls-row')].filter(row => !row.hidden);
    const boxes = rows.map(row => [...row.children].map(cell => cell.getBoundingClientRect()));
    return {
      rows: dialog.querySelectorAll('#controls-macros .controls-row').length,
      overflow: [dialog, dialog.firstElementChild, ...dialog.querySelectorAll('dt, dd')].filter(el => el.scrollWidth > el.clientWidth + 1).length,
      overlaps: boxes.filter(([name, key], i) => name.right > key.left + 1 || name.width < 60 ||
        i && Math.max(...boxes[i - 1].map(box => box.bottom)) > name.top + 1).length,
    };
  });
  assert.deepEqual(layout, { rows: 61, overflow: 0, overlaps: 0 });
  await page.locator('#help-close').click();
  await page.evaluate(native => (native ? window.dmrunNativeShell : window.dmrun).macros.clear(), native);
}

const browser = await chromium.launch({ executablePath: process.env.DMRUN_CHROMIUM || undefined, args: ['--mute-audio'] });
try {
  await withWorld(false, async origin => {
    const labels = new Map();
    for (const size of sizes) {
      const web = await check(browser, origin, 'web', size);
      const native = await check(browser, origin, 'native', size);
      assert.equal(native, web);
      labels.set(size[2], web);
    }
    assert.equal(new Set(labels.values()).size, 7);
  });
} finally {
  await browser.close();
}
