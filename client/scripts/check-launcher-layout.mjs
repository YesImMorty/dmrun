// Offline visual regression for the two shipped bundles. No real Hub, game or IPC.
import assert from 'node:assert/strict';
import { mkdir } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { resolve } from 'node:path';
import { chromium } from 'playwright-core';

const origin = 'https://launcher.test';
const mirror = origin + '/directory';
const servers = [
  { name: '星港一号', tagline: '在近地轨道开始新一轮值班，欢迎新船员。', players: 38, tags: ['简中', 'RP'] },
  { name: 'Kepler Station', tagline: 'Exploration and engineering', players: 16, tags: ['EN'] },
  { name: '远航实验室', tagline: '测试新地图与机制', players: 2, tags: ['Test'] },
].map((entry, i) => ({ ...entry, id: String(i), online: true, address: origin + '/station/' + i, maxPlayers: 64 }));
const output = process.env.DMRUN_SCREENSHOTS;
// Optional full Studio bundle instead of the tiny download fixture. Only
// assets under this directory are used. API responses stay deterministic.
const studio = process.env.DMRUN_STUDIO_DIST;
if (output) await mkdir(output, { recursive: true });
async function capture(page, name) {
  if (output) await page.screenshot({ path: resolve(output, name + '.png'), animations: 'disabled' });
}

// The map is composited by wgpu behind this transparent WebView. Capture the
// real sidebar on its own, with local protocol fixtures and no simulated map.
async function checkGameChrome(page) {
  await page.setViewportSize({ width: 1366, height: 768 });
  await page.evaluate(() => {
    const emit = message => window.dmrunNativeShell.handleHostMessage(message);
    emit({ t: 'native_mode', mode: 'ingame' });
    emit({ t: 'native_init', serverName: '星港一号', playerKey: 'Navigator', locale: 'zh-Hans' });
    emit({ t: 'native_settings_state', locale: 'zh-Hans', themeMode: 'dark' });
    emit({ t: 'native_status', connected: true, pingMs: 24, fps: 60 });
    emit({ t: 'statpanels', active: '空间站', panels: [
      { name: '空间站', lines: [['轮次', '#042 · 远航'], ['时间', '12:42:17'], ['位置', '工程部', 42], ['在线', '38 / 64']] },
      ...['船员', '任务', '动作', '通讯', '设备', '导航', '诊断工具'].map(name => ({ name, lines: [['频道', name]] })),
    ] });
    emit({ t: 'verbs', list: ['检查', '查看地图', '表情', '打招呼', '无线电', '查看任务', '帮助'] });
    for (const text of [
      '<span class="notice">12:40　欢迎乘坐前往星港一号的穿梭机。</span>',
      '<span class="admin">调度台　下一班穿梭机将在 5 分钟后离港。</span>',
      '工程师　我去检查东侧气闸，谁能帮忙测试一下通讯？',
      '<span class="purple">通讯　信号已接通。</span>',
      '<span class="warning">注意　外部气压较低，进入前请穿戴防护服。</span>',
      '导航员　收到，稍后在 <a href="?location=1">工程部</a> 集合。',
    ]) emit({ t: 'chat', text });
    window.dmrunNativeShell.setSidebarWidth(460);
  });
  await page.locator('#stat-tabs button').first().waitFor();
  await page.locator('#cmd').fill('我在路上了');
  const side = page.locator('#side');
  const save = async name => {
    if (output) await side.screenshot({ path: resolve(output, 'native-game-' + name + '.png'), animations: 'disabled' });
  };
  await save('dark');
  await page.evaluate(() => window.dmrunNativeShell.handleHostMessage({ t: 'native_settings_state', themeMode: 'light' }));
  await save('light');
  await page.setViewportSize({ width: 640, height: 480 });
  await page.evaluate(() => window.dmrunNativeShell.setSidebarWidth(160));
  await save('narrow');
  const geometry = await page.evaluate(() => {
    const visible = el => {
      const box = el.getBoundingClientRect();
      return box.height > 0 && box.width > 0 && el.contains(document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2));
    };
    return {
      clear: [...document.querySelectorAll('html,body,#game,#stage,#view')].every(el =>
        getComputedStyle(el).backgroundColor === 'rgba(0, 0, 0, 0)' && getComputedStyle(el).backgroundImage === 'none'),
      controls: [...document.querySelectorAll('#gtb-settings,#cmd,#side-toggle,#quick-mute,#help-toggle,#vsplit,#hsplit')].every(visible),
      stage: document.querySelector('#stage').clientWidth > 0,
      status: document.querySelector('#stat-body').clientHeight > 20,
      chat: document.querySelector('#out').clientHeight > 40,
    };
  });
  assert.deepEqual(geometry, { clear: true, controls: true, stage: true, status: true, chat: true });
  await page.locator('#stat-tabs button').first().focus();
  await page.keyboard.press('End');
  await page.keyboard.press('Enter');
  assert.equal(await page.locator('#stat-tabs .on').textContent(), '诊断工具');
  await page.locator('#vsplit').focus();
  await page.keyboard.press('End');
  assert.equal(await page.locator('#vsplit').getAttribute('aria-valuenow'), '480');
  await page.keyboard.press('Home');
  await page.keyboard.press('Shift+ArrowLeft');
  assert.equal(await page.locator('#vsplit').getAttribute('aria-valuenow'), '161');
  await page.locator('#side-toggle').click();
  assert.equal(await page.locator('#cmd').isVisible(), false);
  await page.locator('#side-toggle').click();
  assert.equal(await page.locator('#cmd').inputValue(), '我在路上了');
  await page.locator('#gtb-locale').focus();
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('End');
  assert.equal(await page.evaluate(() => document.activeElement === document.querySelector('#gtb-locale-menu button:last-child')), true);
  await page.keyboard.press('Escape');
  assert.equal(await page.evaluate(() => document.activeElement.id), 'gtb-locale');
  await page.locator('#gtb-settings').click();
  await page.locator('.dm-settings-backdrop.open').waitFor();
  await capture(page, 'native-game-settings');
  await page.locator('#dm-settings-close').click();
  assert.equal(await page.evaluate(() => document.activeElement.id), 'gtb-settings');
  await page.evaluate(() => window.dmrunNativeShell.handleHostMessage({ t: 'native_session_reset' }));
  assert.equal(await page.locator('#stat-tabs,#stat-body').count(), 0);
  assert.equal(await page.locator('#cmd').inputValue(), '');
}

async function checkAuthModal(page, host) {
  const address = 'https://station.example/play';
  const state = {
    t: 'launcher_state',
    probes: { [address]: { online: true, authConfig: {
      mode: 'email', pubkeyAuth: true, passportHub: { enabled: true },
      sso: { enabled: true, providerId: 'Portal', label: '社区账号', labelEn: 'Community', loginUrl: address },
    } } },
    sessions: { [address]: true },
    hubExternalProviders: [{ id: 'portal', label: '社区账号', labelEn: 'Community' }],
    ssoDomains: [{ domainKey: 'site:station.example|portal', providerId: 'portal',
      label: '社区账号', labelEn: 'Community', key: 'Navigator', stations: [address] }],
  };
  const modal = page.locator('#dm-auth-modal');
  for (const [width, height] of [[320, 420], [390, 844], [640, 360], [1440, 900]]) {
    await page.setViewportSize({ width, height });
    for (const theme of ['light', 'dark']) {
      for (const locale of ['zh-Hans', 'zh-Hant', 'en', 'ja', 'ko', 'ru', 'es']) {
        const problems = await page.evaluate(({ theme, locale, address, state }) => {
          const app = window.dmrunWebLauncher ?? window.dmrunNativeShell.launcher;
          app.setLocale(locale);
          app.setThemeMode(theme);
          app.applyLauncherState(state);
          app.openAuthModal(address);
          const errors = [];
          const check = (view, primaries = 1) => {
            const card = document.getElementById('dm-auth-modal');
            const body = card.querySelector('.dm-modal-body');
            const head = card.querySelector('.dm-modal-head');
            const bounds = card.getBoundingClientRect();
            const top = head.getBoundingClientRect();
            const bottom = body.getBoundingClientRect().bottom;
            if (bounds.left < 0 || bounds.right > innerWidth || bounds.top < 0 || bounds.bottom > innerHeight ||
                body.scrollWidth > body.clientWidth + 1 || head.scrollWidth > head.clientWidth + 1) errors.push(view + ' overflow');
            if (body.scrollTop || body.firstElementChild.getBoundingClientRect().top < top.bottom + 5)
              errors.push(view + ' clipped start');
            if (card.querySelectorAll('.dm-btn-primary').length !== primaries) errors.push(view + ' primary count');
            body.scrollTop = body.scrollHeight;
            if (head.getBoundingClientRect().top !== top.top || body.lastElementChild.getBoundingClientRect().bottom > bottom - 5)
              errors.push(view + ' clipped end');
            body.scrollTop = 0;
          };
          check('otp');
          document.getElementById('dm-auth-mode-password').click();
          check('password');
          document.getElementById('dm-auth-mode-reset').click();
          check('reset');
          document.getElementById('dm-auth-mode-otp').click();
          check('otp-return');
          const adv = document.querySelector('#dm-auth-modal .dm-auth-advanced');
          if (!adv) {
            errors.push('missing advanced token details');
          } else {
            adv.open = true;
            check('advanced');
            adv.open = false;
          }
          if (document.querySelectorAll('#dm-auth-modal .dm-auth-provider').length !== 1 ||
              !document.querySelector('#dm-auth-sso-domains') || !document.querySelector('.dm-auth-fallback'))
            errors.push('missing or duplicated SSO');
          if (innerWidth === 320) {
            app.applyLauncherState({ ...state, hubSetupPending: {
              email: 'pilot@example.com', setupToken: 'test-token', isNewAccount: true,
            } });
            check('setup');
            app.applyLauncherState({ ...state, hubByondPending: {
              sessionId: 'test', byondUrl: 'byond://station.example', mode: 'login',
            } });
            check('BYOND');
            app.applyLauncherState({ ...state, hubExternalPending: {
              sessionId: 'test', providerId: 'portal', authorizeUrl: address, mode: 'login',
            } });
            check('external', 0);
            app.applyLauncherState({ ...state, ssoPending: { address } });
            check('SSO', 0);
            app.applyLauncherState({ ...state, hubAccount: { key: 'Navigator', byondVerified: true } });
            document.getElementById('dm-btn-open-bind-dmrun').click();
            check('bind');
            app.applyLauncherState({ ...state, hubAccount: {
              key: 'Navigator', hasDmrunAccount: true, email: 'pilot@example.com', hasPassword: false,
            } });
            document.getElementById('dm-btn-open-set-password').click();
            check('set-password');
          }
          return errors;
        }, { theme, locale, address, state });
        if (problems.length) issues.push({ host, width, theme, locale, problems });
        if (locale === 'zh-Hans' && [390, 1440].includes(width)) {
          await capture(page, host + '-auth-' + theme + '-' + width);
          if (output) {
            await page.locator('#dm-auth-mode-password').click();
            await capture(page, host + '-password-' + theme + '-' + width);
          }
        }
      }
    }
  }
  await page.keyboard.press('Escape');
  assert.equal(await modal.count(), 0);
  await page.evaluate(address => (window.dmrunWebLauncher ?? window.dmrunNativeShell.launcher).openAuthModal(address), address);
  await page.mouse.click(40, 200);
  assert.equal(await modal.count(), 0);
}

const browser = await chromium.launch({ executablePath: process.env.DMRUN_CHROMIUM || undefined });
const issues = [];
let layouts = 0;
try {
  for (const native of [false, true]) {
    const host = native ? 'native-shell' : 'launcher-web';
    const assets = fileURLToPath(new URL('../dist/' + host + '/', import.meta.url));
    const page = await browser.newPage({ locale: 'zh-CN', reducedMotion: 'reduce', serviceWorkers: 'block' });
    page.setDefaultTimeout(5000);
    page.on('pageerror', (e) => issues.push(host + ': ' + e.message));
    const files = new Map([
      ['/', 'index.html'],
      [native ? '/native-shell.js' : '/app.js', 'app.js'],
      [native ? '/native-shell.css' : '/style.css', 'style.css'],
      [native ? '/hero-station.webp' : '/brand/hero-station.webp', native ? 'hero-station.webp' : 'brand/hero-station.webp'],
    ]);
    let unavailable = false;
    await page.route('**/*', async (route) => {
      const url = new URL(route.request().url());
      if (url.origin !== origin) return route.abort();
      const file = files.get(url.pathname);
      if (file) return route.fulfill({ path: resolve(assets, file) });
      if (url.pathname === '/launcher-presets.json') return route.fulfill({ json: { directoryMirrors: [mirror] } });
      if (studio && url.pathname.startsWith('/studio-proxy/')) {
        const path = url.pathname.slice('/studio-proxy/'.length) || 'index.html';
        if (!/^(?:index\.html|app\.css|(?:app|tools|world)\.js|assets\/[\w.-]+)$/.test(path)) return route.abort();
        return route.fulfill({ path: resolve(studio, path) });
      }
      if (studio && url.pathname === '/api/v1/studio/info') return route.fulfill({ json: { info: {} } });
      if (studio && url.pathname === '/api/v1/atelier/dmi/tree') return route.fulfill({ json: { files: [] } });
      if (studio && url.pathname === '/api/v1/atelier/dmm/list') return route.fulfill({ json: { files: [] } });
      if (studio && url.pathname === '/api/v1/instances') return route.fulfill({ json: { instances: [] } });
      if (studio && url.pathname === '/api/v1/atelier/dmm/export' && route.request().method() === 'POST') {
        return route.fulfill({ contentType: 'application/octet-stream', body: '// QA map' });
      }
      if (url.pathname === '/studio-proxy/') return route.fulfill({ contentType: 'text/html', body:
        url.searchParams.get('tool') === 'world' ? '<main><button>Save DMM</button></main><script src="./world.js"></script>' : '<main>Studio</main>' });
      if (url.pathname === '/studio-proxy/world.js') return route.fulfill({ contentType: 'text/javascript', body: `
        document.querySelector('button').onclick = () => {
          const a = document.createElement('a');
          a.href = URL.createObjectURL(new Blob(['// QA map']));
          a.download = 'fixture.dmm'; a.click();
          setTimeout(() => URL.revokeObjectURL(a.href), 500);
        };
      ` });
      if (url.pathname === '/directory' && !unavailable) return route.fulfill({ json: { servers } });
      if (url.pathname.endsWith('/status')) return route.fulfill({ json: {} });
      return route.fulfill({ status: 503, body: '' });
    });
    if (native) await page.addInitScript(() => {
      window.draftMessages = [];
      window.WebSocket = class {
        readyState = 1;
        constructor() { queueMicrotask(() => this.onopen?.({})); }
        send(data) {
          const packet = JSON.parse(data);
          if (packet.action === 'studio_draft_dirty') window.draftMessages.push(packet.payload);
        }
        close() { this.readyState = 3; }
      };
    });
    // The time origin is navigation, not test setup. Sample the first frame with
    // the enabled direct-connect field visible, independently of directory I/O.
    await page.addInitScript(() => {
      const measure = () => {
        const direct = document.querySelector('#dm-direct-input:enabled');
        if (direct?.getClientRects().length) window.directReady = Math.round(performance.now());
        else requestAnimationFrame(measure);
      };
      requestAnimationFrame(measure);
    });
    await page.goto(origin + (native ? '/?mode=launcher' : '/'));
    if (native) {
      await page.evaluate(({ servers, mirror }) => window.dmrunNativeShell.handleHostMessage({
        t: 'launcher_state', version: '0.1.0', directory: { servers, activeMirror: mirror, loading: false },
      }), { servers, mirror });
    }
    await page.locator('[data-ribbon-station]').first().waitFor();
    await page.waitForFunction(() => Number.isFinite(window.directReady));
    assert.equal(await page.evaluate(() => new Set([...document.querySelectorAll('[data-station-view]')].map(img => img.dataset.stationView)).size), 3);
    console.log(host + ' navigation to first direct-connect frame (offline, ms): ' + await page.evaluate(() => window.directReady));
    await page.locator('#dm-hero-art-img').evaluate((img) => img.decode());
    const widths = native ? [640, 820, 941, 1100, 1366] : [320, 360, 390, 500, 640, 820, 941, 1061, 1366];
    for (const locale of ['zh-Hans', 'zh-Hant', 'en', 'ja', 'ko', 'ru', 'es']) {
      await page.evaluate((locale) => (window.dmrunWebLauncher ?? window.dmrunNativeShell.launcher).setLocale(locale), locale);
      for (const width of widths) {
        const height = width === 390 ? 844 : width === 640 ? 480 : 768;
        await page.setViewportSize({ width, height });
        await page.locator('#dm-lbar-locale').click();
        const errors = await page.evaluate(() => {
          const problems = [];
          const selectors = '.dm-lbar button, .dm-lbar a.icon-btn, .dm-lbar-popover, .dm-hero-actions button, .dm-hero-carousel, .dm-direct-row > *, .dm-sites-toolbar > *, .dm-station-foot button';
          for (const el of document.querySelectorAll(selectors)) {
            const rect = el.getBoundingClientRect();
            if (!rect.width || rect.left < -0.5 || rect.right > innerWidth + 0.5) {
              problems.push((el.id || el.className) + ' x=' + Math.round(rect.left) + '..' + Math.round(rect.right));
            }
          }
          const bar = document.getElementById('dm-launcher-bar');
          if (bar.scrollWidth > bar.clientWidth) problems.push('titlebar overflow');
          const rail = document.querySelector('.dm-ribbon-rail');
          if (innerWidth >= 1200 && rail.scrollWidth > rail.clientWidth + 1) problems.push('four cards clipped');
          if ((rail.scrollWidth > rail.clientWidth + 1) !== !!document.querySelector('.dm-ribbon-scroll-btn')?.offsetWidth) {
            problems.push('ribbon arrow visibility');
          }
          const go = document.getElementById('dm-direct-go').getBoundingClientRect();
          if (go.bottom > innerHeight) problems.push('connect below fold at ' + Math.round(go.bottom));
          return problems;
        });
        if (errors.length) issues.push({ host, locale, width, errors });
        await page.locator('#dm-lbar-locale').click();
        layouts++;
        if (locale === 'zh-Hans' && [390, 640, 1366].includes(width)) await capture(page, host + '-' + width);
      }
      await page.locator(native ? '#dm-tab-studio' : '#dm-tab-features').click();
      const world = page.locator('button[data-studio-persona="world"]');
      for (const width of [native ? 640 : 320, 941, 1366]) {
        await page.setViewportSize({ width, height: width === 640 ? 480 : 768 });
        await world.scrollIntoViewIfNeeded();
        assert.ok(await world.evaluate(button => {
          const r = button.getBoundingClientRect(), card = button.closest('article');
          return r.left >= 0 && r.right <= innerWidth && card.scrollWidth <= card.clientWidth + 1 &&
            button.contains(document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2));
        }), host + ' builder inaccessible ' + locale + ' ' + width);
        if (locale === 'zh-Hans') await capture(page, host + '-world-' + width);
      }
      await page.locator('#dm-tab-home').click();
    }
    await page.evaluate(() => (window.dmrunWebLauncher ?? window.dmrunNativeShell.launcher).setLocale('zh-Hans'));
    // Establish the real interaction target, not only the tab's dimensions.
    await page.locator('#dm-lbar-locale').focus();
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('End');
    assert.equal(await page.evaluate(() => document.activeElement === document.querySelector('#dm-locale-menu button:last-child')), true);
    await page.keyboard.press('Escape');
    assert.equal(await page.evaluate(() => document.activeElement.id), 'dm-lbar-locale');
    await page.locator('#dm-lbar-theme').click();
    await page.locator('#dm-lbar-search').click();
    await page.locator('#dm-quick-input').waitFor();
    await page.keyboard.press('ArrowDown');
    assert.equal(await page.evaluate(() => document.activeElement.classList.contains('dm-palette-item')), true);
    await page.keyboard.press('Escape');
    assert.equal(await page.evaluate(() => document.activeElement.id), 'dm-lbar-search');

    const sizes = native ? [[640, 480], [680, 384]] : [[740, 360], [320, 568], [360, 740]];
    for (const [width, height] of sizes) {
      await page.setViewportSize({ width, height });
      await page.locator('#dm-direct-input').fill('https://station.test');
      await page.locator('#dm-direct-input').evaluate(el => el.setSelectionRange(3, 8));
      if (native) {
        await page.evaluate(({ servers, mirror }) => window.dmrunNativeShell.handleHostMessage({
          t: 'launcher_state', version: '0.1.0', recentAddresses: [servers[0].address, servers[1].address],
          directory: { servers, activeMirror: mirror, loading: false },
        }), { servers, mirror });
      }
      const hit = await page.locator('#dm-direct-go').evaluate(button => {
        const rect = button.getBoundingClientRect();
        return button.contains(document.elementFromPoint(rect.x + rect.width / 2, rect.y + rect.height / 2));
      });
      if (!hit) issues.push({ host, width, height, message: 'direct connect obscured' });
      if (native) {
        assert.equal(await page.evaluate(() => document.activeElement.selectionStart), 3);
        await page.locator('#dm-resume').waitFor();
      }
      await page.locator('#dm-direct-input').fill('');
      await capture(page, host + '-short-' + width);
    }
    await page.setViewportSize({ width: 1366, height: 768 });
    await page.locator('#dm-hero-next').click();
    assert.equal(await page.locator('#dm-hero-rotate-toggle').getAttribute('aria-pressed'), 'false');
    await page.locator('#dm-hero-prev').click();
    await page.setViewportSize(native ? { width: 640, height: 480 } : { width: 390, height: 844 });
    await page.locator('#dm-lbar-theme').click();
    await page.locator('#dm-theme-menu [data-theme-option="light"]').click();
    await capture(page, host + '-light');
    await page.locator('#dm-lbar-settings').click();
    await page.locator('.dm-settings-backdrop.open').waitFor();
    await capture(page, host + '-settings');
    assert.equal(await page.evaluate(() => document.activeElement.id), 'dm-settings-close');
    await page.keyboard.press('Shift+Tab');
    assert.equal(await page.evaluate(() => !!document.activeElement.closest('.dm-settings-drawer')), true);
    await page.keyboard.press('Tab');
    assert.equal(await page.evaluate(() => document.activeElement.id), 'dm-settings-close');
    await page.keyboard.press('Escape');
    assert.equal(await page.evaluate(() => document.activeElement.id), 'dm-lbar-settings');
    await page.locator('#dm-lbar-theme').click();
    await page.locator('#dm-theme-menu [data-theme-option="dark"]').click();
    if (!native) {
      await page.locator('#dm-ribbon-dir-link').click();
      assert.deepEqual(await page.evaluate(() => {
        const list = document.querySelector('.dm-lbody'), bar = document.querySelector('.dm-lbar').getBoundingClientRect();
        const jump = { scrolled: list.scrollTop > 0, bar: bar.top, covered: document.querySelector('.dm-sites-toolbar').getBoundingClientRect().top < bar.bottom - 1 };
        list.scrollTop = 0;
        return jump;
      }), { scrolled: true, bar: 0, covered: false }, 'the jump to the directory must scroll only the page below the bar');
      await page.locator('#dm-lbar-account').click();
      await page.locator('.dm-modal-card').waitFor();
      await capture(page, host + '-account');
      await page.keyboard.press('Escape');
      await page.locator('.dm-modal-card').waitFor({ state: 'hidden' });
      unavailable = true;
      await page.locator('#dm-dir-refresh').click();
      await page.locator('.dm-directory-notice[data-state=stale]').waitFor();
      assert.equal(await page.locator('.dm-station-card').count(), servers.length);
      assert.equal(await page.locator('.dm-ribbon-count').count(), 0);
      assert.equal(await page.locator('.dm-station-card .online').count(), 0);
      await capture(page, 'launcher-web-stale');
      await page.reload();
      await page.locator('.dm-directory-notice[data-state=error]').waitFor();
      await page.locator('#dm-hero-play').click();
      assert.equal(await page.evaluate(() => document.activeElement.id), 'dm-direct-input');
      await capture(page, 'launcher-web-offline');
      unavailable = false;
      await page.locator('#dm-directory-retry').click();
      await page.locator('.dm-station-card').first().waitFor();
      assert.equal(await page.locator('.dm-directory-notice').count(), 0);
      await page.evaluate(addresses => localStorage.setItem('dmrun-web-launcher:recents', JSON.stringify(addresses)),
        servers.map(server => server.address));
      await page.reload();
      await page.locator('#dm-resume').waitFor();
      await page.locator('[data-ribbon-station]').first().waitFor();
      await page.locator('#dm-hero-art-img').evaluate(img => img.decode());
      await capture(page, 'launcher-web-return');
      await page.locator('.dm-chip-btn:not(#dm-resume)').nth(1).click();
      assert.equal(await page.locator('#dm-direct-input').inputValue(), servers[1].address);
    } else {
      await page.evaluate(() => window.dmrunNativeShell.handleHostMessage({
        t: 'studio_embed_open', url: '/studio-proxy/?tool=world#atelier', persona: 'atelier-world',
        rawUrl: 'http://127.0.0.1:8394/?tool=world#atelier', title: '世界建造',
      }));
      await page.locator('#dm-studio-world-browser').waitFor();
      const frame = page.frameLocator('#dm-studio-embed-frame');
      if (studio) {
        await page.setViewportSize({ width: 1366, height: 900 });
        await frame.locator('.wb-map').waitFor();
        await capture(page, 'native-shell-world-editor');
        await frame.locator('[data-action=export]').click();
      }
      const save = studio
        ? frame.locator('.wb-dialog').getByRole('button', { name: /DMM/ })
        : frame.getByRole('button', { name: 'Save DMM' });
      const [file] = await Promise.all([page.waitForEvent('download'), save.click()]);
      assert.match(file.suggestedFilename(), /\.dmm$/);
      assert.equal(await file.failure(), null);
      await file.delete();
      // A dirty embedded world must survive cancelled navigation. An iframe
      // removed from the DOM does not necessarily receive beforeunload.
      if (studio) {
        await frame.locator('[data-tool=brush]').click();
        await frame.locator('.wb-map').click();
        await frame.locator('.wb[data-dirty=true]').waitFor();
        await frame.getByRole('button', { name: /DMM 地图速览|DMM map inspector/ }).click();
        await frame.locator('.wb').waitFor({ state: 'detached' });
      } else await frame.locator('body').evaluate(body => {
        const editor = body.querySelector('.wb') ?? body.appendChild(document.createElement('section'));
        editor.classList.add('wb');
        editor.dataset.dirty = 'true';
        body.ownerDocument.documentElement.dataset.worldDirty = 'true';
      });
      await page.locator('#dm-tab-home').click();
      await page.locator('#dm-confirm-discard-modal').waitFor({ state: 'visible' });
      await page.locator('#dm-confirm-discard-cancel').click();
      await page.locator('#dm-confirm-discard-modal').waitFor({ state: 'hidden' });
      await frame.locator('html[data-world-dirty=true]').waitFor({ state: 'attached' });
      await page.locator('#dm-studio-embed-back').click();
      await page.locator('#dm-confirm-discard-modal').waitFor({ state: 'visible' });
      await page.locator('#dm-confirm-discard-confirm').click();
      await page.locator('#dm-confirm-discard-modal').waitFor({ state: 'hidden' });
      assert.equal(await page.evaluate(() => document.activeElement.dataset.studioPersona), 'world');
      await page.evaluate(() => window.dmrunNativeShell.handleHostMessage({
        t: 'studio_embed_open', url: '/studio-proxy/?persona=dmi#atelier', persona: 'dmi', title: 'DMI',
      }));
      const back = page.locator('#dm-studio-embed-back');
      await back.waitFor();
      for (const width of [640, 1366, 820]) {
        await page.setViewportSize({ width, height: width === 640 ? 480 : 768 });
        assert.equal(await back.evaluate((button) => {
          const bar = document.getElementById('dm-launcher-bar').getBoundingClientRect();
          const rect = button.getBoundingClientRect();
          const hit = document.elementFromPoint(rect.x + rect.width / 2, rect.y + rect.height / 2);
          return rect.top >= bar.bottom && button.contains(hit);
        }), true, 'Studio back button covered at width ' + width);
      }
      await capture(page, 'native-shell-studio');
      if (studio) {
        await page.setViewportSize({ width: 1366, height: 900 });
        await frame.getByRole('button', {name: /世界建造|World Builder/}).click();
        await frame.locator('[data-tool=brush]').click();
        await frame.locator('.wb-map').click();
        await frame.locator('.wb[data-dirty=true]').waitFor();
        await page.waitForFunction(() => window.draftMessages.at(-1)?.dirty === true);
        await back.click();
        await page.locator('#dm-confirm-discard-modal').waitFor({ state: 'visible' });
        await page.locator('#dm-confirm-discard-cancel').click();
        await page.locator('#dm-confirm-discard-modal').waitFor({ state: 'hidden' });
        await frame.locator('.wb[data-dirty=true]').waitFor();
        await page.evaluate(() => window.dmrunNativeShell.handleHostMessage({ t: 'confirm_exit' }));
        await page.locator('#confirm-exit-modal').waitFor();
        assert.match(await page.locator('#confirm-exit-description').textContent(), /未导出|discard changes/i);
        await capture(page,'native-draft-exit');
        await page.keyboard.press('Escape');
        await page.locator('#confirm-exit-modal').waitFor({ state: 'hidden' });
        await frame.locator('.wb[data-dirty=true]').waitFor();
        await frame.locator('[data-action=undo]').click();
        await page.waitForFunction(() => window.draftMessages.at(-1)?.dirty === false);
        assert.deepEqual(await page.evaluate(() => window.draftMessages),
          [{dirty:true},{dirty:false},{dirty:true},{dirty:false}]);
      }
      await back.click();
      await page.locator('#dm-studio-embed').waitFor({ state: 'hidden' });
      await page.locator('.dm-lbody').waitFor();
    }
    await checkAuthModal(page, host);
    if (native) await checkGameChrome(page);
    await page.close();
  }
} finally {
  await browser.close();
}
assert.deepEqual(issues, []);
console.log('Verified ' + layouts + ' offline launcher layouts, authentication in both themes, mirror failure, retry, native game controls and transparent viewport.');
