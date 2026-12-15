// Exercise the shipped entry points against a throwaway hello world.
import assert from 'node:assert/strict';
import { existsSync, mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { chromium } from 'playwright-core';
import { binary, client, withWorld } from './local-hello.mjs';

const samples = Number(process.env.DMRUN_TIMING_SAMPLES ?? 5);
const screenshots = process.env.DMRUN_SCREENSHOTS;
const timingOnly = process.env.DMRUN_TIMING_ONLY === '1';
assert.ok(Number.isInteger(samples) && samples >= 1 && samples <= 50);
for (
  const file of [
    binary,
    ...['entry.js', 'native-shell/app.js', 'launcher-web/app.js'].map((f) => resolve(client, 'dist', f)),
  ]
) {
  assert.ok(existsSync(file), 'Build missing: ' + file);
}
if (screenshots) mkdirSync(screenshots, { recursive: true });
const round = (value) => Math.round(value * 10) / 10;
const samplesByHost = [], accessibility = [];
const checks = [];

async function contextFor(browser, origin, zoom = 1) {
  const ctx = await browser.newContext({
    viewport: { width: 1440 / zoom, height: 900 / zoom },
    deviceScaleFactor: zoom,
    locale: 'zh-CN',
    serviceWorkers: 'block',
  });
  ctx.setDefaultTimeout(10000);
  const errors = [];
  ctx.on('weberror', (ev) => errors.push(ev.error().message));
  // All HTTP requests outside the test origin are aborted, including Hub lookups.
  await ctx.route(
    '**/*',
    (route) => new URL(route.request().url()).origin === origin ? route.continue() : route.abort(),
  );
  await ctx.addInitScript(() => {
    const marks = window.entryMarks = {};
    const hit = (selector) => {
      const el = document.querySelector(selector);
      if (!el || el.disabled) return false;
      const box = el.getBoundingClientRect();
      return box.width && box.height &&
        el.contains(document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2));
    };
    document.addEventListener('keydown', (event) => {
      if (event.key !== 'Enter' || event.isComposing) return;
      if (event.target.matches('#key,#dm-direct-input')) marks.join = performance.now();
      if (event.target.id === 'cmd') marks.command = performance.now();
    }, true);
    const observe = () => {
      if (
        !marks.form && (hit('#key') && hit('#connect') || hit('#dm-direct-input') && hit('#dm-direct-go'))
      ) {
        marks.form = performance.now();
      }
      const native = document.body?.dataset.nativeMode === 'ingame';
      const game = window.dmrun;
      if (
        !marks.frame && hit('#view') &&
        (native
          ? !!document.querySelector('#conn.ok')
          : game?.painted && game.view?.atoms?.length && game.lastPipelineOps &&
            game.canvas?.dataset.renderer)
      ) {
        marks.frame = performance.now();
        marks.renderer = native ? 'native-shell-only' : game.canvas.dataset.renderer;
      }
      if (
        marks.frame && hit('#cmd') && hit('#side-toggle') &&
        document.querySelector('#verbs')?.textContent.includes('bytes')
      ) {
        marks.operable = performance.now();
      } else if (performance.now() < 30000) requestAnimationFrame(observe);
    };
    requestAnimationFrame(observe);
  });
  return { ctx, errors };
}

// The production WebView runs unchanged. Playwright stands in for the Rust UI
// host, connects to a real world, and only publishes "connected" after view.
async function mountLauncher(ctx, origin, native) {
  const directory = resolve(client, 'dist', native ? 'native-shell' : 'launcher-web');
  const local = origin + '/launcher/';
  const assets = new Map([
    ['/launcher/', 'index.html'],
    [native ? '/native-shell.js' : '/launcher/app.js', 'app.js'],
    [native ? '/native-shell.css' : '/launcher/style.css', 'style.css'],
    [
      native ? '/hero-station.webp' : '/launcher/brand/hero-station.webp',
      native ? 'hero-station.webp' : 'brand/hero-station.webp',
    ],
  ]);
  const servers = [{ id: 'sample', name: 'Hello', online: true, address: origin }];
  await ctx.route(origin + '/**', (route) => {
    const { pathname } = new URL(route.request().url());
    if (assets.has(pathname)) return route.fulfill({ path: resolve(directory, assets.get(pathname)) });
    if (pathname.endsWith('/launcher-presets.json')) {
      return route.fulfill({ json: { directoryMirrors: [origin + '/directory'] } });
    }
    if (pathname === '/directory') return route.fulfill({ json: { servers } });
    return route.fallback();
  });
  const state = { url: local + (native ? '?mode=launcher' : ''), joins: 0, received: 0, reconnects: 0 };
  if (!native) return state;
  await ctx.routeWebSocket(origin.replace('http:', 'ws:') + '/ws**', (bridge) => {
    const emit = (value) => bridge.send(JSON.stringify(value));
    let socket, pendingCommand;
    const launch = () => {
      const id = ++state.joins;
      socket?.close();
      pendingCommand = undefined;
      const started = performance.now();
      const session = socket = new WebSocket(origin.replace('http:', 'ws:') + '/?key=ShellTest' + id);
      let ready = false;
      session.onmessage = (event) => {
        if (session !== socket) return;
        const packet = JSON.parse(event.data);
        if (!ready && packet.t === 'view' && packet.atoms.length) {
          state.worldViewWait = performance.now() - started;
          ready = true;
          emit({ t: 'native_init', serverName: 'Hello', playerKey: 'ShellTest' + id, locale: 'zh-Hans' });
          emit({ t: 'native_mode', mode: 'ingame' });
          emit({ t: 'native_status', connected: true });
          state.received++;
        } else if (['msg', 'verbs', 'statpanels'].includes(packet.t)) {
          if (pendingCommand && packet.t === 'msg' && pendingCommand.replies.some(s => packet.text.includes(s))) {
            state.worldCommandWait = performance.now() - pendingCommand.started;
            pendingCommand = undefined;
          }
          emit(packet);
        }
      };
      session.onerror = () => {
        if (session === socket) emit({ t: 'native_disconnected' });
      };
    };
    const launcher = () => {
      emit({ t: 'native_mode', mode: 'launcher' });
      emit({
        t: 'launcher_state',
        directory: { servers, loading: false },
        recentAddresses: state.joins ? [origin] : [],
      });
    };
    state.drop = () => {
      const current = socket;
      socket = null;
      current?.close();
      emit({ t: 'native_disconnected', reason: 'local test' });
    };
    bridge.onClose(() => {
      socket?.close();
    });
    bridge.onMessage((raw) => {
      const msg = JSON.parse(raw);
      if (msg.t === 'shell_ready') launcher();
      if (msg.action === 'launcher_launch_game' && msg.payload.address === origin) launch();
      if (msg.action === 'open_launcher_window') {
        emit({ t: 'native_session_reset' });
        launcher();
      }
      if (msg.action === 'reconnect') {
        state.reconnects++;
        launch();
      }
      if (msg.t === 'command' && socket?.readyState === WebSocket.OPEN) {
        const [verb, ...words] = msg.text.split(' ');
        if (verb === 'bytes') pendingCommand = { replies: byteReplies(words.join(' ')), started: performance.now() };
        socket.send(JSON.stringify({ t: 'cmd', verb, arg: words.join(' ') }));
      }
    });
  });
  return state;
}

// Match the actual bytes verb's reply, never an echoed chat command.
function byteReplies(marker) {
  return ['"' + marker + '" is ' + marker.length + ' bytes', '「' + marker + '」占 ' + marker.length + ' 个字节'];
}

async function sendCommand(page, sequence) {
  const marker = 'EntryProof' + sequence;
  await page.locator('#cmd').fill('bytes ' + marker);
  await page.evaluate((replies) => {
    delete window.entryMarks.ack;
    const out = document.getElementById('out');
    const check = () => {
      if (!replies.some(s => out.textContent.includes(s))) return;
      observer.disconnect();
      window.entryMarks.ack = performance.now();
    };
    const observer = new MutationObserver(check);
    observer.observe(out, { childList: true, subtree: true, characterData: true });
    check();
  }, byteReplies(marker));
  await page.keyboard.press('Enter');
  await page.waitForFunction(() => window.entryMarks.ack);
  return page.evaluate(() => window.entryMarks.ack);
}

// A submitted WebGL frame can still be entirely black while DMI assets load.
// Inspect *composited* frames from Chromium, without modifying the renderer or
// enabling preserveDrawingBuffer. The center of hello contains grey floor tiles.
async function observeMap(page) {
  const session = await page.context().newCDPSession(page);
  const frames = [];
  session.on('Page.screencastFrame', ({ data, metadata, sessionId }) => {
    void session.send('Page.screencastFrameAck', { sessionId }).catch(() => {});
    frames.push({ data, timestamp: metadata.timestamp });
  });
  await session.send('Page.startScreencast', {
    format: 'png',
    maxWidth: 288,
    maxHeight: 180,
    everyNthFrame: 1,
  });
  return async () => {
    const info = await page.evaluate(() => ({
      origin: performance.timeOrigin,
      earliest: window.entryMarks.frame,
    }));
    try {
      const deadline = performance.now() + 10000;
      while (performance.now() < deadline) {
        const frame = frames.shift();
        if (!frame) {
          await delay(10);
          continue;
        }
        const at = frame.timestamp * 1000 - info.origin;
        if (!(at >= info.earliest)) continue;
        const visible = await page.evaluate(async (data) => {
          const bytes = Uint8Array.from(atob(data), (c) => c.charCodeAt(0));
          const bitmap = await createImageBitmap(new Blob([bytes], { type: 'image/png' }));
          const rect = document.getElementById('stage').getBoundingClientRect();
          const x = (rect.x + rect.width / 2) / innerWidth * bitmap.width;
          const y = (rect.y + rect.height / 2) / innerHeight * bitmap.height;
          const size =
            Math.min(rect.width / innerWidth * bitmap.width, rect.height / innerHeight * bitmap.height) * .4;
          const ctx = new OffscreenCanvas(32, 32).getContext('2d');
          ctx.drawImage(bitmap, x - size / 2, y - size / 2, size, size, 0, 0, 32, 32);
          bitmap.close();
          const pixels = ctx.getImageData(0, 0, 32, 32).data;
          let tiles = 0;
          for (let i = 0; i < pixels.length; i += 4) {
            const r = pixels[i], g = pixels[i + 1], b = pixels[i + 2];
            if (r >= 68 && r <= 172 && Math.abs(r - g) < 8 && Math.abs(g - b) < 8) tiles++;
          }
          return tiles > 256;
        }, frame.data);
        if (visible) return at;
      }
      assert.fail('No compositor frame containing hello floor tiles');
    } finally {
      await session.send('Page.stopScreencast');
      await session.detach();
    }
  };
}

async function timed(browser, native, warm, n) {
  return withWorld(warm, async (origin, server) => {
    const { ctx, errors } = await contextFor(browser, origin);
    try {
      const host = native && await mountLauncher(ctx, origin, true);
      const page = await ctx.newPage();
      await page.goto(host ? host.url : origin);
      await page.waitForFunction(() => window.entryMarks.form);
      await page.locator(native ? '#dm-direct-input' : '#key').fill(native ? origin : 'BrowserTest');
      const firstMap = !native && await observeMap(page);
      await page.keyboard.press('Enter');
      await page.waitForFunction(() => window.entryMarks.operable);
      const visible = firstMap && await firstMap();
      const ack = await sendCommand(page, n);
      const { form, join, frame, operable, command, renderer } = await page.evaluate(() => window.entryMarks);
      assert.ok(form <= join && join <= frame && frame <= operable && operable <= command && command <= ack);
      if (!native) {
        assert.ok(
          visible >= frame && visible <= command,
          'map presentation outside login-to-command interval',
        );
      }
      if (native) {
        assert.equal(host.received, 1);
        // Subtract durations, never timestamps from separate clock origins.
        // Keep tick waits in the original end-to-end metrics.
        assert.ok(host.worldViewWait >= 0 && host.worldViewWait <= frame - join + 1);
        assert.ok(host.worldCommandWait >= 0 && host.worldCommandWait <= ack - command + 1);
      }
      assert.deepEqual(errors, []);
      return {
        host: native ? 'native-shell' : 'web-game',
        cache: warm ? 'warm' : 'cold',
        n,
        renderer,
        ...server,
        form: round(form),
        navigationJoin: round(join),
        navigationFrame: round(visible || frame),
        ...(native && {
          worldViewWait: round(host.worldViewWait),
          shellFrameOverhead: round(frame - join - host.worldViewWait),
          worldCommandWait: round(host.worldCommandWait),
          shellCommandOverhead: round(ack - command - host.worldCommandWait),
        }),
        submitted: round(frame - join),
        frame: round((visible || frame) - join),
        controls: round(operable - join),
        operable: round(Math.max(visible || frame, operable) - join),
        command: round(ack - command),
        joinAck: round(ack - join),
        navigationAck: round(ack),
      };
    } finally {
      await ctx.close();
    }
  });
}

// Inspect the browser's computed accessibility tree, including labels inferred
// from controls and hidden/disabled semantics. Never retain values or page HTML.
async function visibleControls(page, stage, controls) {
  const session = await page.context().newCDPSession(page);
  try {
    await session.send('Accessibility.enable');
    const { root } = await session.send('DOM.getDocument');
    const nodes = [];
    for (const [selector, expected] of Object.entries(controls)) {
      const locator = page.locator(selector);
      await locator.waitFor();
      await locator.scrollIntoViewIfNeeded();
      const clickable = await locator.evaluate((el) => {
        const rect = el.getBoundingClientRect();
        return rect.x >= -0.5 && rect.right <= innerWidth + 0.5 &&
          el.contains(document.elementFromPoint(rect.x + rect.width / 2, rect.y + rect.height / 2));
      });
      assert.ok(clickable, stage + ' obscured: ' + selector);
      const { nodeId } = await session.send('DOM.querySelector', { nodeId: root.nodeId, selector });
      const result = await session.send('Accessibility.getPartialAXTree', { nodeId, fetchRelatives: false });
      const node = result.nodes[0];
      const role = node?.role?.value, name = node?.name?.value;
      assert.ok(node && !node.ignored && name?.trim(), stage + ' unnamed or ignored: ' + selector);
      assert.ok(expected.split('|').includes(role), stage + ' unexpected role ' + role + ': ' + selector);
      assert.ok(
        !node.properties?.some((p) => p.name === 'disabled' && p.value.value),
        stage + ' disabled: ' + selector,
      );
      nodes.push({ selector, role, name });
    }
    accessibility.push({ stage, nodes });
  } finally {
    await session.detach();
  }
}

async function capture(page, name) {
  if (screenshots) {
    await page.screenshot({ path: resolve(screenshots, name + '.png'), animations: 'disabled' });
  }
}

async function checkGame(page, native, zoom, firstMap) {
  const label = (native ? 'native' : 'web') + '-' + zoom + 'x';
  await page.waitForFunction(() =>
    document.body.dataset.nativeMode === 'ingame'
      ? document.querySelector('#conn.ok') !== null
      : !!window.dmrun?.painted && !!window.dmrun.canvas?.dataset.renderer
  );
  const compact = zoom > 1 && !native;
  if (compact) await page.locator('#side-tabs [data-panel=map]').press('Enter');
  if (firstMap) {
    await page.waitForFunction(() => window.entryMarks.frame);
    await firstMap();
  }
  await visibleControls(page, label + '-map', {
    '#view': native ? 'application' : 'Canvas|image',
    '#side-toggle': 'button',
    [native ? '#gtb-settings' : '#player-settings summary']: native ? 'button' : 'DisclosureTriangle|button',
  });
  await capture(page, label + '-map');
  await page.locator('#side-toggle').press('Enter');
  await page.locator('#side.collapsed').waitFor();
  await page.keyboard.press('Enter');
  await page.locator('#side:not(.collapsed)').waitFor();
  if (compact) await page.locator('#side-tabs [data-panel=chat]').press('Enter');
  await visibleControls(page, label + '-chat', { '#cmd': 'textbox' });
  await page.locator('#cmd').fill('输入法');
  await page.locator('#cmd').evaluate((el) => {
    el.dispatchEvent(new CompositionEvent('compositionstart', { bubbles: true }));
    el.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'Enter', code: 'Enter', isComposing: true, bubbles: true }),
    );
    el.dispatchEvent(new CompositionEvent('compositionend', { bubbles: true }));
  });
  assert.equal(await page.locator('#cmd').inputValue(), '输入法');
  await page.waitForFunction(() => document.getElementById('verbs').textContent.includes('bytes'));
  await sendCommand(page, 'Check' + zoom);
  await capture(page, label + '-chat');
  await page.keyboard.press('Escape');
  assert.equal(await page.evaluate(() => document.activeElement.id), 'view');
  if (native) {
    await page.locator('#gtb-settings').press('Enter');
    await visibleControls(page, label + '-settings', { '#dm-settings-close': 'button' });
    await page.keyboard.press('Escape');
    assert.equal(await page.evaluate(() => document.activeElement.id), 'gtb-settings');
  } else {
    const toggle = page.locator('#player-settings summary');
    await toggle.press('Enter');
    await visibleControls(page, label + '-settings', { '#volume-master': 'slider', '#mute-all': 'checkbox' });
    await toggle.press('Enter');
    assert.equal(await page.locator('#player-settings').evaluate((el) => el.open), false);
  }
}

async function inspect(browser) {
  for (const native of [false, true]) {
    for (const zoom of [1, 2]) {
      const label = (native ? 'native' : 'web') + '-' + zoom + 'x';
      console.error('Checking', label);
      await withWorld(false, async (origin) => {
        const { ctx, errors } = await contextFor(browser, origin, zoom);
        try {
          const host = await mountLauncher(ctx, origin, native);
          const page = await ctx.newPage();
          await page.goto(host.url);
          await visibleControls(page, label + '-direct', {
            '#dm-direct-input': 'textbox',
            '#dm-direct-go': 'button',
          });
          assert.deepEqual(await page.evaluate(() => [innerWidth, innerHeight, devicePixelRatio]), [
            1440 / zoom,
            900 / zoom,
            zoom,
          ]);
          await page.locator('#dm-direct-input').fill(origin);
          if (native) {
            await page.locator('#dm-direct-auth').press('Enter');
            await visibleControls(page, label + '-auth', {
              '#dm-auth-modal': 'dialog',
              '#dm-auth-modal .dm-auth-target-row button': 'button',
            });
            await page.locator('#dm-auth-modal .dm-auth-target-row button').press('Enter');
            await visibleControls(page, label + '-auth-target', {
              '#dm-auth-target': 'textbox',
            });
            await page.keyboard.press('Escape');
            await page.locator('#dm-auth-modal').waitFor({ state: 'detached' });
            await page.locator('#dm-direct-input').press('Enter');
            await checkGame(page, true, zoom);
            host.drop();
            await visibleControls(page, label + '-retry', { '#toast-action': 'button' });
            await page.locator('#toast-action').press('Enter');
            await page.locator('#conn.ok').waitFor();
            assert.equal(host.reconnects, 1);
            await sendCommand(page, 'Reconnected' + zoom);
            await page.locator('#gtb-launcher').press('Enter');
            await visibleControls(page, label + '-return', { '#dm-resume': 'button' });
            await page.locator('#dm-resume').press('Enter');
            await page.locator('#conn.ok').waitFor();
            assert.equal(host.received, 3);
            await sendCommand(page, 'Returning' + zoom);
          } else {
            // Force both attempts of the first auth-config request to fail. The
            // retry control must recover using the real local server on attempt 3.
            let failures = 0;
            await ctx.route(origin + '/auth/config*', (route) => {
              if (failures >= 2) return route.fallback();
              failures++;
              return route.fulfill({ status: 503, json: {} });
            });
            const open = async (selector) => {
              const [game] = await Promise.all([
                ctx.waitForEvent('page'),
                page.locator(selector).press('Enter'),
              ]);
              await game.waitForURL(origin + '/');
              return game;
            };
            const game = await open('#dm-direct-input');
            await visibleControls(game, label + '-retry', { '#auth-retry': 'button' });
            assert.equal(failures, 2);
            await game.locator('#auth-retry').press('Enter');
            await visibleControls(game, label + '-login', { '#key': 'textbox', '#connect': 'button' });
            await capture(game, label + '-login');
            await game.locator('#key').press('Enter');
            assert.equal(await game.locator('#key').getAttribute('aria-invalid'), 'true');
            await game.locator('#key').fill('BrowserTest');
            const firstMap = await observeMap(game);
            await game.keyboard.press('Enter');
            await checkGame(game, false, zoom, firstMap);
            await game.close();
            await page.reload();
            await visibleControls(page, label + '-return', { '#dm-resume': 'button' });
            const again = await open('#dm-resume');
            await again.locator('#key').waitFor();
            assert.equal(await again.locator('#key').inputValue(), 'BrowserTest');
            await again.locator('#key').press('Enter');
            await again.waitForFunction(() =>
              window.dmrun?.painted && document.getElementById('verbs').textContent.includes('bytes')
            );
            if (zoom > 1) await again.locator('#side-tabs [data-panel=chat]').press('Enter');
            await sendCommand(again, 'Returning' + zoom);
          }
          assert.deepEqual(errors, []);
          checks.push({
            host: label,
            direct: true,
            keyboard: true,
            ime: true,
            commandReply: true,
            revisit: true,
            recovery: native ? 'bridge disconnect' : 'auth config 503 twice',
          });
        } finally {
          await ctx.close();
        }
      });
    }
  }
}

function summary(rows) {
  const result = {};
  for (
    const field of [
      'prepare',
      'ready',
      'form',
      'navigationJoin',
      'navigationFrame',
      ...(rows[0].host === 'native-shell'
        ? ['worldViewWait', 'shellFrameOverhead', 'worldCommandWait', 'shellCommandOverhead']
        : []),
      'submitted',
      'frame',
      'controls',
      'operable',
      'command',
      'joinAck',
      'navigationAck',
    ]
  ) {
    const sorted = rows.map((row) => row[field]).sort((a, b) => a - b);
    const mid = (sorted.length - 1) / 2;
    result[field] = {
      min: sorted[0],
      median: round((sorted[Math.floor(mid)] + sorted[Math.ceil(mid)]) / 2),
      max: sorted.at(-1),
    };
  }
  return result;
}

const browser = await chromium.launch({ executablePath: process.env.DMRUN_CHROMIUM || undefined });
try {
  const summarize = {};
  for (let n = 1; n <= samples; n++) {
    for (const native of n % 2 ? [false, true] : [true, false]) {
      for (const warm of n % 2 ? [true, false] : [false, true]) {
        console.error('Trial', n, native ? 'native-shell' : 'web-game', warm ? 'warm' : 'cold');
        samplesByHost.push(await timed(browser, native, warm, n));
      }
    }
  }
  for (const host of ['web-game', 'native-shell']) {
    for (const cache of ['cold', 'warm']) {
      summarize[host + '/' + cache] = summary(
        samplesByHost.filter((row) => row.host === host && row.cache === cache),
      );
    }
  }
  if (!timingOnly) await inspect(browser);
  console.log(JSON.stringify(
    {
      world: 'examples/hello',
      browser: browser.version(),
      units: 'ms',
      samples,
      timingOnly,
      cache: 'fresh browser context, cold or prewarmed world compiler cache',
      frame: {
        'web-game': 'first sampled compositor frame with floor tiles',
        'native-shell': 'connected UI after first world view, no wgpu surface',
      },
      summary: summarize,
      trials: samplesByHost,
      checks,
      accessibility,
    },
    null,
    2,
  ));
} finally {
  await browser.close();
}
