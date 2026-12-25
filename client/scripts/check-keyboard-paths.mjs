// Use actual keyboard events instead of focusing controls via locators. Web
// connects to the disposable hello world. Chromium loads the shipped native
// shell with a simulated Rust host; quitting only records the requested action.
import assert from 'node:assert/strict';
import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { chromium } from 'playwright-core';
import { client, withWorld } from './local-hello.mjs';

const shots = process.env.DMRUN_SCREENSHOTS;
if (shots) mkdirSync(shots, { recursive: true });
const assets = new Map([['/', 'index.html'], ['/native-shell.js', 'app.js'], ['/native-shell.css', 'style.css']]);
const layouts = [[720, 450, 'zh-Hans'], [320, 568, 'ru'], [568, 320, 'es']];
const focused = (page, selector) => page.evaluate(sel => document.activeElement.matches(sel), selector);
async function expectFocus(page, selector) {
  const state = await page.evaluate(sel => {
    const el = document.activeElement, r = el.getBoundingClientRect();
    return {
      id: el.id || el.tagName, match: el.matches(sel),
      visible: r.width > 0 && r.height > 0 && r.left >= -1 && r.right <= innerWidth + 1 &&
        el.contains(document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2)),
    };
  }, selector);
  assert.ok(state.match && state.visible, selector + ': ' + JSON.stringify(state));
}
async function tabTo(page, selector, backwards = false) {
  for (let n = 0; n < 30 && !await focused(page, selector); n++) {
    await page.keyboard.press(backwards ? 'Shift+Tab' : 'Tab');
  }
  await expectFocus(page, selector);
}
async function capture(page, file) {
  if (shots) await page.screenshot({ path: resolve(shots, file + '.png'), scale: 'css' });
}
async function pauseRetry(page, label) {
  const fits = () => page.locator('#toast').evaluate(el => {
    const bounds = el.getBoundingClientRect();
    return el.scrollWidth <= el.clientWidth && [...el.querySelectorAll('button:not([hidden])')].every(button => {
      const r = button.getBoundingClientRect();
      return r.top >= bounds.top - 1 && r.bottom <= bounds.bottom + 1;
    });
  });
  await page.keyboard.press('Tab');
  await expectFocus(page, '#toast-cancel');
  assert.ok(await fits());
  await page.keyboard.press('Enter');
  await expectFocus(page, '#toast-action');
  assert.ok(await page.locator('#toast-cancel').isHidden());
  assert.equal(await page.locator('#toast-countdown').textContent(), '');
  assert.ok(await page.locator('html.dm-last-frame #toast-text[role=status]').isVisible());
  assert.ok(await fits());
  await capture(page, label);
}

async function webKeys(page, origin, width) {
  let failures = 0;
  await page.route(origin + '/auth/config*', route => ++failures <= 2
    ? route.fulfill({ status: 503, json: {} }) : route.fallback());
  await page.goto(origin + '/?quic=0&compress=off&renderer=canvas');
  const key = k => page.keyboard.press(k);
  await page.locator('#auth-retry').waitFor();
  await tabTo(page, '#auth-retry');
  await key('Enter');
  await page.locator('#key').waitFor();
  await expectFocus(page, '#key');
  await key('Enter');
  await page.locator('#key[aria-invalid=true]').waitFor();
  await expectFocus(page, '#key');
  await page.keyboard.type('KeyTest' + width);
  await key('Tab');
  await expectFocus(page, '#connect');
  await key('Enter');
  const ready = () => page.waitForFunction(() => window.dmrun?.painted && window.dmrun.view?.atoms?.length);
  await ready();
  await expectFocus(page, '#view');
  await tabTo(page, '#player-settings summary');
  await key('Enter');
  await expectFocus(page, '#dm-settings-close');
  await key('Shift+Tab');
  assert.ok(await focused(page, '#dm-settings-overlay :focus:not(#dm-settings-close)'));
  await key('Tab');
  await expectFocus(page, '#dm-settings-close');
  await tabTo(page, '[data-settings-tab="audio"]');
  await key('Enter');
  await tabTo(page, '#dm-opt-vol-master');
  await capture(page, 'web-settings-' + width);
  await key('Escape');
  await expectFocus(page, '#player-settings summary');
  await key('Escape');
  await expectFocus(page, '#view');
  await gameButtonKeys(page, false);
  // The live Web client delegates its leave prompt to the browser.
  const pending = page.waitForEvent('dialog');
  await page.close({ runBeforeUnload: true });
  const leave = await pending;
  assert.equal(leave.type(), 'beforeunload');
  await leave.dismiss();
  await page.evaluate(() => window.dmrun.ws.close());
  await page.locator('#toast.on #toast-action').waitFor();
  assert.ok(await focused(page, '#view'));
  await key('Tab');
  await expectFocus(page, '#toast-action');
  await capture(page, 'web-retry-' + width);
  await pauseRetry(page, 'web-paused-' + width);
  await Promise.all([page.waitForEvent('domcontentloaded'), key('Enter')]);
  await ready();
  await expectFocus(page, '#view');
  assert.equal(await page.locator('#toast.on').count(), 0);
}

async function nativeKeys(page, origin, width, locale) {
  const packets = [];
  let send;
  await page.routeWebSocket(origin.replace('http:', 'ws:') + '/ws**', socket => {
    send = value => socket.send(JSON.stringify(value));
    socket.onMessage(raw => {
      const message = JSON.parse(raw);
      packets.push(message);
      if (message.t === 'shell_ready') {
        send({ t: 'native_init', serverName: 'Test', locale });
        send({ t: 'native_settings_state', locale, themeMode: 'dark' });
        send({ t: 'native_status', connected: true });
      } else if (message.action === 'window_close' && !message.payload?.cancel) {
        send({ t: 'confirm_exit' });
      } else if (message.action === 'reconnect') {
        send({ t: 'native_session_connected' });
      }
    });
  });
  await page.goto(origin + '/?mode=ingame');
  await page.locator('#conn.ok').waitFor({ state: 'attached' });
  const key = k => page.keyboard.press(k);
  const cancel = async (target, open = true) => {
    if (open) send({ t: 'confirm_exit' });
    const modal = page.locator('#confirm-exit-modal');
    await modal.waitFor();
    await expectFocus(page, '#confirm-exit-cancel');
    // Playwright's role locator can include the visually covered dialog.
    // Check the browser's actual accessibility tree for the topmost surface.
    const ax = await page.context().newCDPSession(page);
    try {
      const { nodes } = await ax.send('Accessibility.getFullAXTree');
      const dialogs = nodes.filter(node => !node.ignored && node.role?.value === 'dialog');
      assert.equal(dialogs.length, 1);
      assert.equal(dialogs[0].name?.value, await page.locator('#confirm-exit-title').innerText());
      assert.equal(dialogs[0].description?.value, await page.locator('#confirm-exit-description').innerText());
    } finally {
      await ax.detach();
    }
    await key('Tab');
    await expectFocus(page, '#confirm-exit-ok');
    await key('Shift+Tab');
    await expectFocus(page, '#confirm-exit-cancel');
    await key('Escape');
    await modal.waitFor({ state: 'detached' });
    await expectFocus(page, target);
  };
  await tabTo(page, '#gtb-win-close');
  await key('Enter');
  await cancel('#gtb-win-close', false);
  await tabTo(page, '#gtb-settings', true);
  await key('Enter');
  await expectFocus(page, '#dm-settings-close');
  await key('Shift+Tab');
  assert.ok(await focused(page, '#dm-settings-overlay button:not(#dm-settings-close), #dm-settings-overlay input, #dm-settings-overlay select, #dm-settings-overlay a'));
  await key('Tab');
  await expectFocus(page, '#dm-settings-close');
  await cancel('#dm-settings-close');
  await key('Tab');
  await tabTo(page, '#dm-settings-search');
  const beforeSearch = packets.length;
  await page.keyboard.type('wasd ');
  assert.equal(await page.locator('#dm-settings-search').inputValue(), 'wasd ');
  assert.deepEqual(packets.slice(beforeSearch).filter(m => m.t === 'map_key' || m.t === 'command'), []);
  await key('Escape');
  await expectFocus(page, '#dm-settings-search');
  await key('Escape');
  await expectFocus(page, '#gtb-settings');
  await tabTo(page, '#view');
  await key('Tab');
  await expectFocus(page, '#vsplit');
  await tabTo(page, '#help-toggle');
  await key('Enter');
  await key('Tab');
  await expectFocus(page, '#diagnostic-open');
  await cancel('#diagnostic-open');
  await key('Escape');
  await expectFocus(page, '#view');
  await tabTo(page, '#cmd');
  await page.keyboard.type('draft');
  await cancel('#cmd');
  assert.equal(await page.locator('#cmd').inputValue(), 'draft');
  assert.equal(packets.filter(m => m.action === 'window_close' && m.payload?.cancel).length, 4);
  assert.equal(packets.filter(m => m.action === 'quit').length, 0);
  send({ t: 'native_disconnected' });
  await page.locator('#toast.on').waitFor();
  assert.ok(await focused(page, '#cmd'));
  await key('Escape');
  await key('Tab');
  await expectFocus(page, '#toast-action');
  assert.ok(await page.locator('#toast').evaluate(el => el.scrollWidth <= el.clientWidth &&
    getComputedStyle(el).transitionDuration === '0s'));
  await capture(page, 'native-retry-' + width);
  await pauseRetry(page, 'native-paused-' + width);
  await key('Enter');
  await page.locator('#conn.ok').waitFor({ state: 'attached' });
  await page.locator('#toast').waitFor({ state: 'hidden' });
  await expectFocus(page, '#view');
  assert.equal(packets.filter(m => m.action === 'reconnect').length, 1);
  assert.equal(packets.filter(m => m.t === 'map_key' && m.code === 'Tab').length, 0);
  for (const name of ['Tab', 'Tab+UP', 'Any', 'Any+UP']) {
    const before = packets.length;
    await page.evaluate(name => window.dmrunNativeShell.handleHostMessage({ t: 'skin', skin: {
      windows: { main: { elems: [{ id: 'main', type: 'MAIN', macro: 'test' }, { id: 'map', type: 'MAP', 'is-default': 'true' }] } },
      macros: { test: { elems: [{ id: 'macro', name, command: 'test' }] } }, fonts: [],
    } }), name);
    await key('Tab');
    await expectFocus(page, '#view');
    assert.deepEqual(packets.slice(before).filter(m => m.t === 'map_key' && m.code === 'Tab').map(m => m.kind),
      ['down', 'up'], name);
  }
  await gameButtonKeys(page, true);
  send({ t: 'confirm_exit' });
  await page.locator('#confirm-exit-modal').waitFor();
  await capture(page, 'native-exit-' + width);
  await key('Shift+Tab');
  await key('Enter');
  await page.locator('#confirm-exit-modal').waitFor({ state: 'detached' });
  assert.equal(packets.filter(m => m.action === 'quit').length, 1);
  // A dirty world can also be reached via another Studio tool. The native
  // modal must be visible in launcher mode and cancel must retain the frame.
  send({ t: 'native_mode', mode: 'launcher' });
  send({ t: 'studio_embed_open', url: origin + '/studio-proxy/?tool=dmi#atelier', persona: 'dmi' });
  const frame = page.frameLocator('#dm-studio-embed-frame');
  await frame.locator('html[data-world-dirty=true]').waitFor({ state: 'attached' });
  await tabTo(page, '#dm-studio-embed-back');
  send({ t: 'confirm_exit' });
  await page.locator('#confirm-exit-modal').waitFor();
  assert.equal(await page.locator('#confirm-exit-description').innerText(),
    await page.evaluate(() => window.dmrunNativeShell.launcher.studioDiscardPrompt()));
  await capture(page, 'native-draft-' + width);
  await cancel('#dm-studio-embed-back', false);
  assert.equal(await frame.locator('html[data-world-dirty=true]').count(), 1);
  assert.equal(packets.filter(m => m.action === 'quit').length, 1);
}

async function gameButtonKeys(page, native) {
  const key = k => page.keyboard.press(k);
  const show = count => page.evaluate(({ native, count }) => {
    const app = native ? window.dmrunNativeShell : window.dmrun;
    window.buttonCommands = [];
    app.runCommand = command => window.buttonCommands.push(command);
    app.skin = { windows: { infobuttons: { elems: [{ id: 'infobuttons', type: 'MAIN' }, ...Array.from({ length: count }, (_, i) =>
      ({ id: 'b' + i, type: 'BUTTON', text: 'Кнопка номер ' + i, command: 'press-' + i }))] } }, macros: {} };
    app.renderSkinActionButtons();
    const row = document.getElementById('skin-action-row');
    return { height: row.offsetHeight, overflow: row.scrollWidth > row.clientWidth, more: !document.getElementById('skin-more').hidden };
  }, { native, count });
  const one = await show(1);
  assert.equal(one.more, false);
  assert.deepEqual(await show(12), { height: one.height, overflow: false, more: true });
  const item = place => page.locator('.map-context button')[place]().evaluate(el => el === document.activeElement);
  await page.locator('#skin-more').focus();
  await page.evaluate(native => (native ? window.dmrunNativeShell : window.dmrun).fitSkinActions(), native);
  await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
  await expectFocus(page, '#skin-more');
  await key('Enter');
  assert.ok(await item('first'));
  await key('End');
  assert.ok(await item('last'));
  await key('ArrowDown');
  assert.ok(await item('first'));
  await key('ArrowUp');
  await key('Escape');
  await page.locator('.map-context').waitFor({ state: 'detached' });
  await expectFocus(page, '#skin-more');
  await key('Space');
  await key('End');
  await key('Enter');
  await expectFocus(page, '#view');
  assert.deepEqual(await page.evaluate(() => window.buttonCommands), ['press-11']);
  await show(0);
  await page.evaluate(native => delete (native ? window.dmrunNativeShell : window.dmrun).runCommand, native);
}

const browser = await chromium.launch({ executablePath: process.env.DMRUN_CHROMIUM || undefined, args: ['--mute-audio'] });
try {
  await withWorld(false, async origin => {
    for (const [width, height, locale] of layouts) {
      for (const native of [false, true]) {
        const errors = [];
        const ctx = await browser.newContext({
          viewport: { width, height }, deviceScaleFactor: 2, serviceWorkers: 'block', locale, reducedMotion: 'reduce',
        });
        ctx.setDefaultTimeout(6000);
        ctx.on('weberror', event => errors.push(event.error().message));
        await ctx.route('**/*', route => {
          const url = new URL(route.request().url());
          if (url.origin !== origin) return route.abort();
          if (!native) return route.continue();
          if (url.pathname === '/status') return route.fulfill({ json: { boot: 1 } });
          if (url.pathname === '/studio-proxy/') return route.fulfill({
            contentType: 'text/html', body: '<html data-world-dirty="true"><body>Draft</body></html>',
          });
          const file = assets.get(url.pathname);
          return file ? route.fulfill({ path: resolve(client, 'dist/native-shell', file) }) : route.abort();
        });
        try {
          const page = await ctx.newPage();
          console.log(native ? 'native shell' : 'web', width, height, locale);
          if (native) await nativeKeys(page, origin, width, locale);
          else await webKeys(page, origin, width);
          assert.deepEqual(errors, []);
        } finally {
          await ctx.close();
        }
      }
    }
  });
} finally {
  await browser.close();
}
