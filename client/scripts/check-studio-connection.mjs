// Exercise the shipped Studio bundle without a server, token or network access.
import assert from 'node:assert/strict';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { resolve } from 'node:path';
import { mkdir } from 'node:fs/promises';
import { chromium } from 'playwright-core';

const root = fileURLToPath(new URL('../../studio/dist/', import.meta.url));
const browser = await chromium.launch({ executablePath: process.env.DMRUN_CHROMIUM || undefined });
const origin = 'https://studio.test';
const output = process.env.DMRUN_SCREENSHOTS;
if (output) await mkdir(output, { recursive: true });
const issues = [];
try {
  const page = await browser.newPage({
    locale: 'zh-CN',
    viewport: { width: 390, height: 844 },
    serviceWorkers: 'block',
  });
  page.setDefaultTimeout(5000);
  page.on('pageerror', (e) => issues.push(e.message));
  let state = 'unavailable', stale = false, warnings = 0, loads = 0;
  let recovered, savingPort;
  await page.route('**/*', (route) => {
    const url = new URL(route.request().url());
    if (url.origin !== origin) return route.abort();
    const path = url.pathname;
    if (path === '/') return route.fulfill({ path: resolve(root, 'index.html') });
    if (/^\/(app\.(js|css)|tools\.js|assets\/[a-z-]+\.(png|svg))$/.test(path)) {
      if (path === '/tools.js') loads++;
      return route.fulfill({ path: resolve(root, path.slice(1)) });
    }
    if (savingPort && path === '/api/v1/instances/fixture' && route.request().method() === 'PUT') {
      savingPort.push(route.request().postDataJSON());
      return route.fulfill({ json: { ok: true } });
    }
    if (path.endsWith('/configs')) return route.fulfill({ json: { files: [] } });
    if (route.request().method() !== 'GET') issues.push('unexpected write ' + path);
    if (state === 'unavailable') return route.fulfill({ status: 503, body: 'offline' });
    if (state === 'legacy' && path.endsWith('/studio/info')) return route.fulfill({ status: 404 });
    if (state === 'locked' && path.endsWith('/instances')) return route.fulfill({ status: 401, json: {} });
    const instances = state === 'online'
      ? [{
        dme_path: 'station.dme',
        worktree_dir: '/example/station',
        bind_addr: '127.0.0.1',
        extra_args: [],
        extra_env: {},
        auth_mode: 'legacy',
        defines: [],
        server_tags: [],
        id: 'fixture',
        name: '星港一号',
        branch: 'main',
        http_port: 1234,
        webhook_secret: '',
        repo_url: 'https://example.test/station.git',
        test_merges: [],
        auto_pull_interval_mins: 15,
        runtime: {
          state: 'running',
          git_commit: '76109cb42',
          previous_commit: 'a4391fc9a',
          pending_deploy: true,
          last_pull_at_ms: Date.now() - 120000,
          deployment: {
            phase: 'waiting',
            blocked: 'players',
            candidate_commit: 'cb43da9d1',
            active_sha256: 'cd7b76b441',
            candidate_sha256: '351045c243',
            previous_sha256: '3826fef18d',
            last_success_ms: Date.now() - 1010000,
          },
          telemetry: {
            online: true,
            ready: true,
            players: 7,
            save_warnings: warnings,
            runtime_errors: 0,
            sampled_at_ms: Date.now() - (stale ? 60000 : 500),
            round: {
              first_view_ms: 1250,
              fast_init: { ticks: 123, overruns: 2, max_ms: 28.1, input_wait_ms: 3 },
              first: { ticks: 1200, overruns: 8, max_ms: 93.5, input_wait_ms: 41.8 },
              second: { ticks: 1200, overruns: 1, max_ms: 55, input_wait_ms: 16.8 },
              steady: { ticks: 95213, overruns: 0, max_ms: 24.5, input_wait_ms: 12.3 },
            },
          },
        },
      }]
      : [];
    if (instances.length && recovered) Object.assign(instances[0].runtime, recovered);
    return route.fulfill({ json: path.endsWith('/instances') ? { instances } : { mode: 'test' } });
  });
  const banner = page.locator('.demo-banner');
  await page.goto(origin);
  await page.getByRole('heading', { name: '连接中断' }).waitFor();
  assert.equal(await banner.isVisible(), false);
  assert.equal(await page.locator('.fleet-card').count(), 0);
  if (output) await page.screenshot({ path: resolve(output, 'studio-offline.png') });
  await page.getByRole('button', { name: '演示预览' }).click();
  await banner.waitFor();
  await page.locator('.fleet-card').first().waitFor();
  if (output) await page.screenshot({ path: resolve(output, 'studio-demo.png') });
  assert.equal(loads, 1);
  state = 'legacy';
  await banner.locator('button').click();
  await page.locator('.topbar .badge.ok').waitFor();
  assert.equal(await banner.isVisible(), false);
  assert.equal(await page.locator('.fleet-card').count(), 0);
  state = 'unavailable';
  await page.goto(origin + '/?embed=1');
  await page.getByRole('heading', { name: '连接中断' }).waitFor();
  state = 'online';
  await page.getByRole('button', { name: '刷新' }).click();
  await page.locator('.view.overview').waitFor();
  assert.equal(await banner.isVisible(), false);
  await page.locator('.fleet-card').waitFor();
  assert.equal(await page.locator('.hero-stats b').last().innerText(), '07');
  state = 'unavailable';
  await page.getByRole('heading', { name: '连接中断' }).waitFor({ timeout: 9000 });
  assert.equal(await page.locator('.fleet-card, .hero-stats').count(), 0);
  assert.equal(await banner.isVisible(), false);
  state = 'online';
  await page.getByRole('button', { name: '刷新' }).click();
  await page.locator('.fleet-card').waitFor();
  state = 'locked';
  await page.locator('dialog[open]').waitFor({ timeout: 9000 });
  assert.equal(await banner.isVisible(), false);
  assert.equal(await page.locator('.fleet-card').count(), 0);
  state = 'online';
  loads = 0;
  await page.setViewportSize({ width: 1366, height: 874 });
  await page.goto(origin + '/?lang=zh-Hans#operator');
  await page.locator('.window').first().waitFor();
  assert.equal(loads, 0);
  assert.equal(await page.locator('.window').count(), 4);
  assert.equal(await page.locator('.revision').count(), 3);
  assert.ok(await page.getByText('等待玩家离开').isVisible());
  const draft = page.locator('form input').first();
  const save = async (name) => {
    if (output) await page.screenshot({ path: resolve(output, name + '.png') });
  };
  await save('studio-release');
  await page.getByRole('button', { name: '平滑停止' }).click();
  await page.getByText('此操作会断开在线玩家。确定继续吗？').waitFor();
  await page.keyboard.press('Escape');
  await draft.fill('https://example.test/edited');
  warnings = 2;
  await page.getByText('旧档修改未落盘', { exact: false }).waitFor({ timeout: 7000 });
  assert.equal(await draft.inputValue(), 'https://example.test/edited');
  assert.equal(await draft.evaluate((e) => document.activeElement === e), true);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.evaluate(() => window.scrollTo(0, 0));
  await save('studio-release-phone');
  state = 'unavailable';
  await page.locator('[role=alert]').waitFor({ timeout: 7000 });
  assert.equal(await page.locator('.release').isVisible(), false);
  assert.equal(await draft.evaluate((e) => !!e.closest('[inert]')), true);
  state = 'online';
  stale = true;
  await page.locator('[role=alert] button').click();
  await page.locator('.release').getByText('状态未知').waitFor();
  assert.equal(await page.locator('.window').count(), 0);
  assert.equal(await draft.inputValue(), 'https://example.test/edited');
  assert.equal(await draft.evaluate((e) => !!e.closest('[inert]')), false);
  stale = false;
  warnings = 0;
  for (
    const [lang, width] of [['zh-Hans', 320], ['zh-Hant', 390], ['ja', 740], ['ko', 960], ['ru', 680], [
      'es',
      480,
    ], ['en', 1366]]
  ) {
    await page.setViewportSize({ width, height: 844 });
    await page.goto(origin + '/?theme=light&lang=' + lang + '#operator');
    await page.locator('.window').first().waitFor();
    const sizes = await page.evaluate(() => ({ innerWidth, end: document.documentElement.scrollWidth }));
    assert.ok(sizes.end <= width + 1, lang + ' overflow ' + JSON.stringify(sizes));
    if (lang === 'en') await save('studio-release-light');
  }
  await page.setViewportSize({ width: 1366, height: 874 });
  await page.goto(origin + '/?lang=zh-Hans');
  await page.locator('.fleet-card').waitFor();
  await save('studio-overview');
  recovered = {
    state: 'orphaned',
    pending_deploy: false,
    deployment: { phase: 'interrupted', blocked: 'world_lease_held' },
  };
  await page.reload();
  await page.locator('.fleet-card').waitFor();
  assert.deepEqual(await page.locator('.hero-stats b').allTextContents(), ['—', '—']);
  await page.goto(origin + '/?lang=zh-Hans#operator');
  await page.locator('.release-guidance').getByText(/仍可能有玩家在线/).waitFor();
  assert.equal(await page.locator('.release .window').count(), 0);
  assert.deepEqual(await page.locator('.instance-actions button:visible').allTextContents(), ['核查后启动']);
  assert.equal(await page.locator('form input').first().evaluate((el) => !!el.closest('[inert]')), true);
  await save('studio-review');
  await page.getByRole('button', { name: '核查后启动' }).click();
  await page.locator('dialog').getByText(/所选版本与存档/).waitFor();
  await page.keyboard.press('Escape');
  recovered = {
    state: 'stopped',
    pending_deploy: false,
    telemetry: undefined,
    deployment: { phase: 'prepared_offline', candidate_commit: 'abc123' },
  };
  await page.reload();
  await page.locator('.release-guidance').getByText(/实例仍处于停止状态/).waitFor();
  assert.deepEqual(await page.locator('.instance-actions button:visible').allTextContents(), [
    '启动候选版本',
    '取消部署',
  ]);
  recovered = {
    state: 'stopped',
    pending_deploy: false,
    telemetry: undefined,
    deployment: { phase: 'cancelled' },
  };
  await page.reload();
  await page.getByRole('button', { name: '离线准备候选' }).waitFor();
  await page.getByRole('button', { name: '引擎与游戏配置' }).click();
  const httpPort = page.getByLabel('HTTP 端口', { exact: true });
  await httpPort.fill('8081');
  savingPort = [];
  await Promise.all([
    page.waitForResponse((r) => r.request().method() === 'PUT' && r.status() === 200),
    httpPort.locator('xpath=ancestor::form').getByRole('button', { name: '保存配置' }).click(),
  ]);
  assert.deepEqual(savingPort, [{ http_port: 8081 }]);
  savingPort = undefined;
  recovered = undefined;
  // The configuration files panel brings the workbench in once it is scrolled into view.
  await page.evaluate(() => scrollTo(0, document.body.scrollHeight));
  await page.locator('option[value="config/config.txt"]').waitFor({ state: 'attached' });
  assert.equal(loads, 1);
  await page.goto(origin + '/?lang=zh-Hans#developer');
  await page.locator('.view.developer .panel').first().waitFor();
  assert.equal(loads, 1);
  await page.unroute('**/*');
  await page.goto(pathToFileURL(resolve(root, 'index.html')).href + '?tool=dmi#atelier');
  await page.locator('.atelier-layout .pixel-layout').first().waitFor();
  await page.locator('.demo-banner').waitFor();
  await save('studio-file-workbench');
  assert.deepEqual(issues, []);
  console.log(
    'Studio: offline, opt-in preview, legacy API fallback, embedded retry, live disconnect and 401 verified.',
  );
} finally {
  await browser.close();
}
