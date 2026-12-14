// End-to-end checks of the served editor with a private loopback Studio.
import assert from 'node:assert/strict';
import { mkdir, readFile } from 'node:fs/promises';
import { writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { once } from 'node:events';
import { setTimeout as delay } from 'node:timers/promises';
import { chromium } from 'playwright-core';
import { unzipSync } from 'fflate';
import { sample, studioFixture } from '../../tests/studio-fixture.mjs';
import { binary, client, waitForPaintedStage, withWorld } from './local-hello.mjs';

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
  const isMove = (req) =>
    new URL(req.url()).pathname === '/api/v1/atelier/world' && req.postDataJSON()?.op === 'move';
  let holdFirstMove = true, release;
  const pending = new Promise((resolve) => {
    release = resolve;
  });
  await page.route('**/*', async (route) => {
    const u = new URL(route.request().url());
    if (u.origin === studio.origin && holdFirstMove && isMove(route.request())) {
      holdFirstMove = false;
      await pending;
    }
    return u.origin === studio.origin || u.protocol === 'file:' ? route.continue() : route.abort();
  });
  const issues = [], packets = [], dialogs = [];
  page.on('pageerror', (e) => {
    issues.push(e.message);
    console.error(e.message);
  });
  page.on('dialog', (d) => {
    dialogs.push(d.type());
    return d.accept();
  });
  page.on('response', async (r) => {
    if (new URL(r.url()).pathname === '/api/v1/atelier/world') {
      try {
        const v = await r.json();
        packets.push({ event: v.event, ok: v.ok, closed: v.closed, error: v.error });
      } catch {}
    }
  });
  page.setDefaultTimeout(6500);
  const shot = async (name, fullPage = false) => {
    if (out) await page.screenshot({ path: resolve(out, name + '.png'), fullPage });
  };
  const canvas = page.locator('.wb-map');
  const frame = page.locator('.wb');
  const act = (k) => page.locator('.wb [data-action="' + k + '"]').first();
  const click = (k) => act(k).click();
  const press = (k) => page.keyboard.press(k);
  const mode = (m) => page.locator('.wb[data-mode="' + m + '"]').waitFor();
  const actor = (x, y) => page.locator('.wb[data-player^="' + x + ',' + y + ',"]').waitFor();
  const download = async (label, confirm = true) => {
    await click('export');
    const done = page.waitForEvent('download');
    await page.locator('dialog').getByRole('button', { name: new RegExp(label) }).click();
    const file = await done;
    if (await page.locator('.wb-dialog[open]').count()) {
      const received = page.getByRole('button', { name: '我已保存副本' });
      await received.waitFor();
      if (confirm) await received.click();
      else await press('Escape');
    }
    return readFile(await file.path());
  };
  const worldUrl = studio.origin + '/?token=' + studio.token + '&lang=zh-Hans&tool=world#atelier';
  await page.goto(worldUrl);
  await canvas.waitFor();
  await delay(150);
  assert.equal(page.url().includes(studio.token), false);
  await shot('builder', true);
  await click('checkMap');
  await page.locator('.wb-checks').getByText(/未发现通行或交互问题/).waitFor();
  await press('Escape');
  const pathInput = page.locator('.wb-palette input[list]');
  await pathInput.focus();
  for (const init of [{ isComposing: true, keyCode: 13 }, { isComposing: false, keyCode: 229 }]) {
    assert.ok(
      await pathInput.evaluate((el, init) => {
        const event = new KeyboardEvent('keydown', {
          bubbles: true,
          cancelable: true,
          key: 'Enter',
          code: 'Enter',
          ...init,
        });
        return el.dispatchEvent(event) && document.activeElement === el;
      }, init),
    );
  }
  await press('Enter');
  assert.ok(await canvas.evaluate((el) => document.activeElement === el));
  await click('play');
  await mode('play');
  await actor(12, 8);
  const step = page.waitForRequest(isMove);
  try {
    await press('a');
    await step;
    await press('Alt+s');
    await actor(12, 8);
  } finally {
    release();
  }
  await actor(11, 7);
  console.log('PASS composing Enter, two short taps while the first VM request is pending');
  await shot('play');
  // The pointer is outside the canvas. The player, not the map centre,
  // is the inspector's current tile for keyboard sampling and placement.
  await page.mouse.move(1, 1);
  await canvas.focus();
  const playerTile = /X 11\s+Y 7\s+Z 1/;
  assert.match(await page.locator('.wb-inspector').innerText(), playerTile);
  assert.match(await canvas.getAttribute('aria-label'), /方向键移动/);
  await press('p');
  assert.match(await pathInput.inputValue(), playerTile);
  assert.match(await canvas.getAttribute('aria-label'), /角色脚下/);
  await press('Space');
  assert.equal(await frame.getAttribute('data-dirty'), 'false');
  console.log('PASS live keyboard sample and stamp use the player tile shown by the inspector');
  await click('stop');
  assert.match(await canvas.getAttribute('aria-label'), /方向键选格/);
  const tile = async (x, y, w = 23, h = 15) => {
    const box = await canvas.boundingBox();
    const size = Math.min(64, Math.floor(Math.min((box.width - 12) / w, (box.height - 12) / h)));
    return [
      box.x + box.width / 2 + (x - (w + 1) / 2) * size,
      box.y + box.height / 2 + ((h + 1) / 2 - y) * size,
    ];
  };
  const event = async (key) => {
    for (let i = 0; i < 100; i++) {
      if (packets.some((p) => p.event === key)) return;
      await delay(30);
    }
    throw Error(key + ' absent ' + JSON.stringify(packets));
  };
  const paint = async (x, y, w, h) => page.mouse.click(...await tile(x, y, w, h));
  // Removing the first object must not reset the live state of the second one.
  await click('lamp');
  await paint(11, 8);
  await click('door');
  await paint(11, 8);
  await click('play');
  await actor(12, 8);
  await paint(11, 8);
  await event('door_opened');
  await press('a');
  await actor(11, 8);
  await click('inspect');
  await paint(11, 8);
  const removals = page.locator('.wb-inspector [data-action=remove]');
  assert.equal(await removals.count(), 2);
  await removals.first().click();
  await page.getByText('改动已同步到试玩').waitFor();
  await actor(11, 8);
  assert.equal(packets.some((p) => p.event === 'relocated'), false);
  await click('stop');
  for (let i = 0; i < 3; i++) await click('undo');
  assert.equal(await frame.getAttribute('data-dirty'), 'false');
  packets.length = 0;
  console.log('PASS removing the lamp preserves the open door under the player');
  await click('play');
  await actor(12, 8);
  await click('wall');
  await paint(11, 8);
  await event('patched');
  await press('a');
  await event('blocked');
  await actor(12, 8);
  await press('Control+z');
  await page.getByText('改动已同步到试玩').waitFor();
  await press('a');
  await actor(11, 8);
  await press('a');
  await actor(10, 8);
  await press('a');
  await actor(9, 8);
  await press('e');
  await event('door_opened');
  await press('a');
  await actor(8, 8);
  packets.length = 0;
  await click('area');
  await paint(8, 8);
  await page.getByText('改动已同步到试玩').waitFor();
  await actor(8, 8);
  await press('a');
  await actor(7, 8);
  await click('undo');
  await press('d');
  await actor(8, 8);
  assert.equal(packets.some((p) => p.event === 'relocated' || p.event === 'patched'), false);
  assert.equal(await frame.getAttribute('data-dirty'), 'false');
  await press('d');
  await actor(9, 8);
  await click('lamp');
  await paint(9, 7);
  await page.getByText('改动已同步到试玩').waitFor();
  await click('pilot');
  await paint(9, 7);
  await event('lamp_off');
  await click('stop');
  await click('undo');
  assert.equal(await frame.getAttribute('data-dirty'), 'false');
  await click('play');
  await actor(12, 8);
  await click('place');
  await paint(8, 8);
  await page.getByText('通行受阻').waitFor();
  await actor(12, 8);
  await click('stop');
  console.log('PASS in-place wall, collision, undo, airlock, lamp, playtest reset');
  const archive = await download('ZIP');
  if (out) writeFileSync(resolve(out, 'station.zip'), archive);
  const zip = unzipSync(archive);
  assert.deepEqual(Object.keys(zip).sort(), ['station.dme', 'station.dmi', 'station.dmm']);
  assert.ok(Buffer.from(zip['station.dmi']).includes(Buffer.from('zTXtDescription')));
  assert.match(Buffer.from(zip['station.dme']).toString(), /用 WASD 移动/);
  await withWorld(false, async (origin) => {
    const ws = new WebSocket(origin.replace('http', 'ws') + '/?key=WorldEditorQA');
    const frames = [];
    ws.addEventListener('message', (e) => {
      if (typeof e.data === 'string') frames.push(JSON.parse(e.data));
    });
    const check = async (f) => {
      for (let i = 0; i < 110; i++) {
        if (f()) return;
        await delay(40);
      }
      throw Error('missing game frame ' + JSON.stringify(frames.slice(-3)).slice(0, 420));
    };
    try {
      await once(ws, 'open', { signal: AbortSignal.timeout(7500) });
      await check(() => frames.some((f) => f.t === 'view' || f.t === 'delta'));
      const v = frames.find((f) => f.t === 'view');
      assert.deepEqual([v.cx, v.cy], [12, 8]);
      const door = v.atoms.find((r) => r[1] === 16 && r[2] === 8 && r[5].s === 'door');
      assert.ok(door);
      const move = (x) => {
        ws.send(JSON.stringify({ t: 'move', dir: 4 }));
        return check(() => frames.some((f) => f.cx === x));
      };
      await move(13);
      await move(14);
      await move(15);
      const operate = async (input, state) => {
        const start = frames.length;
        ws.send(JSON.stringify(input));
        await check(() =>
          frames.slice(start).some((f) => f.atoms?.some((r) => r[0] === door[0] && r[5].s === state))
        );
      };
      await operate({ t: 'click', id: door[0] }, 'open');
      await operate({ t: 'command', text: 'use' }, 'door');
      await operate({ t: 'command', text: 'use' }, 'open');
      await move(16);
      console.log(
        'PASS exported DME, DMM and DMI boot with spawn, walk, click and keyboard airlock controls',
      );
      const game = await browser.newPage({ viewport: { width: 1280, height: 862 } });
      await game.goto(origin + '/?compress=off&quic=0');
      await game.locator('#key').fill('BuilderQA');
      await game.keyboard.press('Enter');
      await game.waitForFunction(() => window.dmrun?.painted && window.dmrun.view?.atoms?.length);
      await waitForPaintedStage(game);
      await game.locator('#out').getByText(/用 WASD 移动/).waitFor();
      if (out) await game.screenshot({ path: resolve(out, 'exported-game.png') });
      await game.close();
    } finally {
      ws.close();
    }
  }, (cwd) => {
    for (const [name, data] of Object.entries(zip)) writeFileSync(resolve(cwd, name), data);
  }, 'station.dme');
  await click('wall');
  await paint(12, 8);
  await click('checkMap');
  await shot('map-checks');
  await page.locator('[data-check="spawnBlocked"] button').click();
  await page.locator('.wb-layers').getByText(/X 12 +Y 8 +Z 1/).waitFor();
  assert.equal(await frame.getAttribute('data-tool'), 'inspect');
  await click('undo');
  await click('fit');
  assert.equal(await frame.getAttribute('data-dirty'), 'false');
  await click('plate');
  const drag = async (key, a, b) => {
    if (key) await page.keyboard.down(key);
    await page.mouse.move(...await tile(...a));
    await page.mouse.down();
    await page.mouse.move(...await tile(...b), { steps: 3 });
    await page.mouse.up();
    if (key) await page.keyboard.up(key);
  };
  await press('b');
  await drag(null, [3, 11], [6, 9]);
  assert.equal(await frame.getAttribute('data-tool'), 'paste');
  await page.locator('[data-piece="0"]').getByText('4×3').waitFor();
  await page.mouse.move(...await tile(10, 11));
  await shot('copy-room', true);
  const turn = page.locator('.wb-palette [data-action=rotate]');
  await press('r');
  await turn.getByText('3×4').waitFor();
  await shot('turn-room', true);
  assert.equal(await frame.getAttribute('data-dirty'), 'false');
  await turn.click();
  await turn.getByText('4×3').waitFor();
  await press('r');
  await press('r');
  await turn.getByText('4×3').waitFor();
  await paint(22, 3);
  await page.locator('.toast').getByText(/选区超出边界/).waitFor();
  assert.equal(await frame.getAttribute('data-dirty'), 'false');
  await paint(10, 11);
  assert.equal(await frame.getAttribute('data-dirty'), 'true');
  await press('Escape');
  assert.equal(await frame.getAttribute('data-tool'), 'inspect');
  await press('Control+z');
  assert.equal(await frame.getAttribute('data-dirty'), 'false');
  await click('play');
  await actor(12, 8);
  await page.locator('[data-piece="0"]').click();
  packets.length = 0;
  await paint(10, 11);
  await event('patched');
  await actor(12, 8);
  packets.length = 0;
  await press('Control+z');
  await event('patched');
  assert.equal(await frame.getAttribute('data-dirty'), 'false');
  // The clockwise room now puts a terminal over the original spawn.
  // Relocate the live actor rather than trapping it under the pasted object.
  await press('r');
  await turn.getByText('3×4').waitFor();
  packets.length = 0;
  await paint(10, 11);
  await event('relocated');
  await page.getByText('脚下被占用，已转移角色').waitFor();
  assert.ok(!(await frame.getAttribute('data-player')).startsWith('12,8,'));
  await press('Escape');
  assert.equal(await frame.getAttribute('data-tool'), 'pilot');
  await press('Control+z');
  await page.getByText('改动已同步到试玩').waitFor();
  await click('stop');
  await click('plate');
  await page.mouse.move(...await tile(3, 9));
  await page.mouse.down();
  await page.mouse.move(...await tile(7, 9));
  await press('Escape');
  await page.mouse.up();
  assert.equal(await frame.getAttribute('data-dirty'), 'false');
  console.log(
    'PASS region preview, rotation, bounds rejection, live paste, single undo and drag cancellation',
  );
  await drag('Shift', [5, 9], [6, 9]);
  await drag('Control', [18, 9], [19, 10]);
  await click('undo');
  await click('redo');
  const unconfirmed = await download('JSON', false);
  assert.equal(await frame.getAttribute('data-dirty'), 'true');
  const data = await download('JSON');
  assert.deepEqual(data, unconfirmed);
  assert.equal(await frame.getAttribute('data-dirty'), 'false');
  const saved = JSON.parse(data);
  assert.equal(saved.format, 'dmrun-world-v2');
  const tiles = saved.edits.flatMap((e) => [e, ...(e.repeat || []).map(([x, y, z]) => ({ ...e, x, y, z }))]);
  assert.equal(
    tiles.filter((e) => e.x >= 18 && e.x <= 19 && e.y >= 9 && e.y <= 10 && e.turf.endsWith('/plate')).length,
    4,
  );
  assert.equal(tiles.filter((e) => e.x >= 5 && e.x <= 6 && e.y === 9 && e.turf.endsWith('/plate')).length, 2);
  await click('new');
  await page.locator('dialog input').nth(0).fill('14');
  await page.locator('dialog button[type=submit]').click();
  await page.locator('.wb-title').getByText('新地图').waitFor();
  assert.equal(await page.locator('[data-piece]').count(), 0);
  await click('openMap');
  await page.locator('dialog summary').click();
  await page.locator('dialog textarea').fill('{"format":"invalid"}');
  await page.locator('dialog details button').click();
  await page.locator('.wb-feedback').getByText(/草稿无效/).waitFor();
  await page.locator('dialog input[type=file]').setInputFiles({
    name: 'test.json',
    mimeType: 'application/json',
    buffer: data,
  });
  await page.locator('dialog').waitFor({ state: 'detached' });
  const restored = await download('JSON');
  assert.deepEqual(JSON.parse(restored), saved);
  console.log('PASS brush modifiers, history, draft download and re-import');
  await click('openMap');
  await page.locator('dialog select option').first().waitFor({ state: 'attached' });
  await page.locator('dialog').getByText('5 × 3 · Z 1, 2').waitFor();
  const mini = page.locator('dialog .wb-minimap');
  const numbers = page.locator('dialog .wb-crop input[type=number]');
  const region = () => numbers.evaluateAll((nodes) => nodes.map((n) => n.valueAsNumber));
  assert.deepEqual(await region(), [1, 1, 5, 3]);
  await numbers.nth(2).fill('2');
  await numbers.nth(3).fill('1');
  await mini.click({ position: { x: 2, y: 2 } });
  assert.deepEqual(await region(), [1, 3, 2, 1]);
  await press('ArrowRight');
  await press('ArrowDown');
  assert.deepEqual(await region(), [2, 2, 2, 1]);
  await press('Shift+ArrowRight');
  await press('Shift+ArrowDown');
  assert.deepEqual(await region(), [4, 1, 2, 1]);
  // A delayed response must not load the old rectangle over a changed selection.
  const openRegion = page.locator('dialog button[type=submit]');
  const regionURL = studio.origin + '/api/v1/atelier/dmm/region';
  let resumeRegion;
  const holdRegion = new Promise((resolve) => {
    resumeRegion = resolve;
  });
  await page.route(regionURL, async (route) => {
    await holdRegion;
    await route.fallback();
  }, { times: 1 });
  const awaitingRegion = page.waitForResponse(regionURL);
  try {
    await Promise.all([page.waitForRequest(regionURL), openRegion.click()]);
    await mini.press('ArrowLeft');
    assert.deepEqual(await region(), [3, 1, 2, 1]);
    assert.ok(await openRegion.isEnabled());
  } finally {
    resumeRegion();
  }
  await (await awaitingRegion).finished();
  await page.evaluate(() =>
    new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)))
  );
  assert.deepEqual(await region(), [3, 1, 2, 1]);
  console.log('PASS moving crop discards an earlier region reply without closing the dialog');
  await press('Enter');
  assert.deepEqual(await region(), [1, 1, 5, 3]);
  await page.locator('dialog .wb-crop select').selectOption('2');
  await page.locator('.wb-minimap[title$="Z 2 · 5 × 3"]').waitFor();
  await page.locator('dialog .wb-crop select').selectOption('1');
  await page.locator('.wb-minimap[title$="Z 1 · 5 × 3"]').waitFor();
  console.log('PASS north-up map picker, edge clamping, arrow keys, reset and Z-level switching');
  await page.locator('dialog button[type=submit]').click();
  await page.locator('.wb-title').getByText('test.dmm').waitFor();
  assert.ok(await page.locator('#wb-imported-paths option[value="/obj/effect/unlisted"]').count());
  // Use a real project DMI and a literal type index. Neither the type
  // lookup nor preview edits may change the source, draft or VM protocol.
  writeFileSync(
    resolve(studio.root, 'palette.dmi'),
    await readFile(resolve(client, '../tests/native/equipment.dmi')),
  );
  const sheetRequests = [], vmBodies = [];
  page.on('request', (request) => {
    const u = new URL(request.url());
    if (u.pathname.includes('/atelier/dmi/')) {
      sheetRequests.push({
        file: u.searchParams.get('path'),
        queryToken: u.searchParams.has('token') || u.searchParams.has('dmrun_tok'),
      });
    }
    if (u.pathname.endsWith('/atelier/world')) vmBodies.push(request.postData() ?? '');
  });
  const importIcons = (types) =>
    page.locator('dialog input[type=file]').setInputFiles({
      name: 'icons.json',
      mimeType: 'application/json',
      buffer: Buffer.from(JSON.stringify({ format: 'dmrun-atelier-icons-v1', types })),
    });
  const floorRgb = () =>
    canvas.evaluate(async (el) => {
      // The map title changes synchronously. Viewport.draw() coalesces paints
      // into the next animation frame, so a synchronous read can see the old map.
      await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
      const data = el.getContext('2d').getImageData(0, 0, el.width, el.height).data;
      let n = 0;
      for (
        let i = 0;
        i < data.length;
        i += 4
      ) if (data[i] === 50 && data[i + 1] === 59 && data[i + 2] === 69) n++;
      return n;
    });
  const originalLayer = await page.locator('.wb-display').inputValue();
  const initial = await floorRgb();
  const originalDownload = (await download('另存 DMM')).toString();
  await click('projectIcons');
  await importIcons([['/turf/open/floor', '../bad.dmi', 'floor', 2]]);
  await page.locator('.wb-feedback').getByText(/无法读取索引/).waitFor();
  assert.equal(sheetRequests.length, 0);
  await importIcons([
    ['/turf/open/floor', 'palette.dmi', 'floor', 2],
    ['/obj/crate', 'palette.dmi', 'badge', 2],
    ['/obj/effect/unlisted', 'missing.dmi', 'body', 2],
    ['/obj/locker/storage', 'offscreen.dmi', 'badge', 1],
  ]);
  await page.locator('.wb-icon-status').getByText(/DMI 1\/2.*不可用 1/).waitFor();
  assert.ok(await page.locator('#wb-imported-paths option[value="/obj/locker/storage"]').count());
  assert.ok((await floorRgb()) > initial + 1000, 'project floor sprite was not rendered');
  assert.equal(await frame.getAttribute('data-dirty'), 'false');
  assert.deepEqual(sheetRequests.map((s) => s.file).sort(), ['missing.dmi', 'palette.dmi', 'palette.dmi']);
  assert.ok(sheetRequests.every((s) => !s.queryToken));
  await shot('map-icons', true);
  await click('projectIcons');
  await page.locator('.wb-icon-notes summary').click();
  await page.locator('.wb-icon-notes').getByText('missing.dmi').waitFor();
  await press('Escape');
  await click('catalog');
  const catalog = page.locator('dialog.wb-catalog');
  await catalog.locator('select').selectOption('local');
  assert.equal(await catalog.locator('[data-path="/obj/locker/storage"]').count(), 0);
  await catalog.locator('[data-path="/obj/crate"] canvas[data-preview="dmi"]').waitFor();
  await shot('type-browser');
  const searchField = catalog.locator('input[type=search]');
  await searchField.fill('test');
  await press('Escape');
  assert.equal(await searchField.inputValue(), '');
  await press('Escape');
  await catalog.waitFor({ state: 'hidden' });
  await click('catalog');
  await catalog.locator('select').selectOption('obj');
  await catalog.locator('input[type=search]').fill('OBJ crat');
  await press('Enter');
  assert.equal(await page.locator('.wb-palette input[list]').inputValue(), '/obj/crate');
  await click('catalog');
  await catalog.locator('select').selectOption('recent');
  assert.equal(await catalog.locator('button[data-path]').count(), 1);
  await catalog.locator('[data-path="/obj/crate"]').click();
  await click('erase');
  const modeField = page.locator('.wb-display');
  assert.equal(await modeField.inputValue(), 'allView');
  const fingerprints = new Set();
  for (const view of ['allView', 'terrainView', 'serviceView', 'areaView', 'routeView', 'structureView']) {
    await modeField.selectOption(view);
    await page.mouse.move(1, 1);
    await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
    fingerprints.add(
      await canvas.evaluate((c) => {
        let hash = 0;
        for (const i of c.getContext('2d').getImageData(0, 0, c.width, c.height).data) {
          hash = (hash * 31 + i) | 0;
        }
        return hash;
      }),
    );
    assert.equal(await frame.getAttribute('data-dirty'), 'false');
  }
  assert.ok(fingerprints.size >= 5);
  assert.equal(await frame.getAttribute('data-tool'), 'inspect');
  assert.equal((await download('另存 DMM')).toString(), originalDownload);
  console.log('PASS catalog search, current region, recent brush, icon notes and layer-only rendering');
  await click('play');
  await mode('play');
  await click('stop');
  assert.ok(
    vmBodies.length && vmBodies.every((text) => !text.includes('.dmi') && !text.includes('/obj/locker')),
  );
  assert.equal((await download('另存 DMM')).toString(), originalDownload);
  await click('projectIcons');
  await page.getByRole('button', { name: '重新载入图像' }).click();
  await page.locator('.wb-icon-status').getByText(/DMI 1\/2.*不可用 1/).waitFor();
  await click('projectIcons');
  await page.getByRole('button', { name: '移除索引' }).click();
  await page.locator('.wb-icon-status').waitFor({ state: 'hidden' });
  assert.equal(await modeField.inputValue(), originalLayer);
  assert.equal(await floorRgb(), initial);
  assert.equal(await frame.getAttribute('data-dirty'), 'false');
  console.log(
    'PASS static project DMI, missing/invalid fallback, bounded view, reload, VM and export separation',
  );
  await click('inspect');
  await paint(3, 2, 5, 3);
  await page.getByText('name = "箱子"').waitFor();
  const diagonal = page.locator('.wb-inspector [data-action=rotate]').nth(1);
  await diagonal.click();
  await click('compare');
  const comparison = page.locator('.wb-compare');
  assert.equal(await comparison.locator('canvas').count(), 2);
  assert.match(await comparison.locator('[role=status]').textContent(), /X 3\s+Y 2\s+Z 1.*↗ → ↘/);
  const imageDownload = page.waitForEvent('download');
  await comparison.getByRole('button', { name: /PNG/ }).click();
  const image = await imageDownload;
  assert.equal(image.suggestedFilename(), 'map-comparison.png');
  const png = await readFile(await image.path());
  assert.equal(png.readUInt32BE(), 0x89504e47);
  assert.ok(!png.includes(Buffer.from(studio.token)) && !png.includes(Buffer.from('test.dmm')));
  await press('Escape');
  assert.equal(await frame.getAttribute('data-dirty'), 'true');
  const facing = (await download('另存 DMM')).toString();
  assert.match(facing, /tag = "Q";\s*dir = 6/);
  for (let i = 0; i < 3; i++) await diagonal.click();
  assert.equal((await download('另存 DMM')).toString(), originalDownload);
  await click('compare');
  await page.locator('dialog').getByText(/当前区域与原始布局一致/).waitFor();
  await press('Escape');
  console.log('PASS source comparison, diagonal rotation, PNG snapshot and exact restoration');
  console.log('PASS diagonal object rotates clockwise and four turns restore identical DMM bytes');
  await page.locator('.wb-inspector [data-action=rotate]').first().click();
  await click('stamp');
  await paint(1, 1, 5, 3);
  await click('floor');
  await paint(4, 3, 5, 3);
  const copy = (await download('另存 DMM')).toString();
  assert.match(copy, /\/obj\/effect\/unlisted/);
  assert.match(copy, /dir = 1/);
  assert.match(copy, /name = "箱子"/);
  assert.ok(copy.includes('(1,1,2) = {"\r\naabca\r\n"}'));
  assert.equal(await readFile(studio.samplePath, 'utf8'), sample);
  await shot('imported', true);
  await click('lamp');
  await paint(2, 1, 5, 3);
  const modified = sample + '\r\n// changed outside the editor\r\n';
  writeFileSync(studio.samplePath, modified);
  try {
    await click('export');
    await page.locator('dialog').getByRole('button', { name: /另存 DMM/ }).click();
    await page.locator('.wb-feedback').getByText(/原图已经更新/).waitFor();
    assert.equal(await frame.getAttribute('data-dirty'), 'true');
    await shot('map-conflict');
    await press('Escape');
    assert.equal(await readFile(studio.samplePath, 'utf8'), modified);
  } finally {
    writeFileSync(studio.samplePath, sample);
  }
  await click('undo');
  console.log('PASS DMM from real workspace, unrecognized props, rotation, tile clone, full map download');
  await page.getByRole('button', { name: 'DMM 地图速览' }).click();
  await page.getByRole('button', { name: '在此建造' }).click();
  await page.locator('.wb-title').getByText('test.dmm').waitFor();
  await click('new');
  await page.getByRole('button', { name: '载入示例站' }).click();
  await click('wall');
  await paint(12, 8);
  await page.getByRole('button', { name: 'DMM 地图速览' }).click();
  await page.getByRole('button', { name: '在此建造' }).waitFor();
  assert.equal(await page.locator('html').getAttribute('data-world-dirty'), 'true');
  dialogs.length = 0;
  await page.reload();
  assert.deepEqual(dialogs, ['beforeunload']);
  console.log('PASS map checker, stateful doors, changed source, invalid drafts and tab navigation');
  const localized = new Set();
  for (
    const [lang, width, height] of [
      ['en', 1366, 830],
      ['zh-Hans', 1280, 440],
      ['zh-Hant', 980, 710],
      ['ko', 770, 680],
      ['ja', 844, 390],
      ['es', 480, 760],
      ['ru', 320, 650],
      ['zh-Hans', 390, 844],
      ['zh-Hans', 320, 560],
    ]
  ) {
    await page.setViewportSize({ width, height });
    await page.goto(
      studio.origin + '/?lang=' + lang + '&theme=' + (lang === 'en' ? 'light' : 'dark') + '#atelier',
    );
    await canvas.waitFor();
    await delay(100);
    const measure = async () =>
      page.evaluate(() => ({
        width: document.documentElement.scrollWidth,
        canvas: document.querySelector('.wb-map').clientHeight,
      }));
    const size = await measure();
    assert.ok(size.width <= width + 1 && size.canvas >= 145, lang + ' ' + width + ' ' + JSON.stringify(size));
    if (out) await shot('builder-' + lang + '-' + width, true);
    await click('play');
    await actor(12, 8);
    if (width <= 740) {
      await page.locator('.wb-pad button').first().click();
      await actor(11, 8);
    }
    const live = await measure();
    assert.ok(live.width <= width + 1 && live.canvas >= 135, lang + ' ' + width + ' ' + JSON.stringify(live));
    if (width === 1280) {
      const box = await canvas.boundingBox();
      assert.ok(box.y >= 0 && box.y + box.height <= height + 1);
      await click('expand');
      assert.ok(await act('stop').isVisible() && await act('export').isVisible());
      await click('expand');
    }
    if (width === 390) await shot('play-phone', true);
    await click('stop');
    const playable = await download('ZIP');
    const source = Buffer.from(unzipSync(playable)['station.dme']).toString();
    const hint = source.match(/src << "([^"]*WASD[^"]*)"/)?.[1];
    assert.ok(hint?.includes('use'), lang);
    assert.ok(!/[\\[\x00-\x1f]/.test(hint));
    localized.add(hint);
    if (out) writeFileSync(resolve(out, 'station-' + lang + '.zip'), playable);
  }
  assert.equal(localized.size, 7);
  console.log('PASS localized playable game exports in seven languages');
  // Fast release checks use four devices. The expanded run checks the
  // cross-product because text wrapping can resize the map mid-gesture.
  const sizes = [[360, 740], [390, 844], [768, 1024], [844, 390]];
  const captions = {
    'zh-Hans': ['向左移动', '另存 DMM 副本'],
    'zh-Hant': ['向左移動', '另存 DMM 副本'],
    ja: ['左へ移動', 'DMM のコピー'],
    en: ['Move left', 'Download DMM copy'],
    ko: ['왼쪽으로 이동', 'DMM 사본'],
    ru: ['Влево', 'Копия DMM'],
    es: ['Mover a la izquierda', 'Copia DMM'],
  };
  const expanded = process.argv.includes('--touch-matrix');
  if (expanded) sizes.push([320, 640], [412, 844], [1366, 768]);
  for (const lang of expanded ? Object.keys(captions) : ['zh-Hans']) {
    const url = new URL(worldUrl);
    url.searchParams.set('lang', lang);
    for (const [width, height] of sizes) {
      try {
        await checkTouch(browser, studio, url, width, height, captions[lang]);
      } catch (cause) {
        throw new Error(`Touch check failed for ${lang} ${width}x${height}`, { cause });
      }
    }
  }
  await page.goto(
    pathToFileURL(resolve(client, '../studio/dist/index.html')).href + '?tool=world&lang=zh-Hans#atelier',
  );
  await canvas.waitFor();
  await click('play');
  await actor(12, 8);
  await page.getByText('离线模拟', { exact: true }).waitFor();
  await press('Alt+a');
  await actor(11, 8);
  await click('stop');
  assert.equal((await download('另存 DMM')).toString().includes('/obj/atelier/door'), true);
  // WebViews may lack the Clipboard API. The fallback must select real JSON
  // inside the modal, not text from the inert page behind it.
  const expected = (await download('保存草稿', false)).toString();
  await page.evaluate(() => {
    Object.defineProperty(navigator, 'clipboard', { value: undefined, configurable: true });
    document.addEventListener('copy', (e) => {
      window.copiedWorld = window.getSelection().toString();
      e.preventDefault();
    }, { once: true });
  });
  await click('export');
  const copyDraft = page.getByRole('button', { name: '复制草稿' });
  const confirmDraft = page.getByRole('button', { name: '我已保存副本' });
  await copyDraft.click();
  await confirmDraft.waitFor();
  assert.equal(await page.evaluate(() => window.copiedWorld), expected);
  await press('Escape');
  await page.evaluate(() => {
    document.execCommand = () => false;
  });
  await click('export');
  await copyDraft.click();
  await page.locator('.wb-feedback').waitFor();
  assert.equal(await confirmDraft.isVisible(), false);
  assert.equal(await page.locator('dialog[open] textarea').count(), 0);
  await press('Escape');
  assert.deepEqual(issues, []);
  console.log('PASS 9 viewport and locale combinations, real Studio and file-only offline preview');
} finally {
  await browser.close();
  await studio?.close();
}

// Device emulation is required here. Resizing a mouse-only page misses
// tablet input and can't distinguish a pinch from two brush strokes.
async function checkTouch(browser, studio, url, width, height, [leftName, downloadName]) {
  const lang = url.searchParams.get('lang');
  const page = await browser.newPage({
    locale: 'zh-CN',
    viewport: { width, height },
    isMobile: true,
    hasTouch: true,
    acceptDownloads: true,
  });
  try {
    page.setDefaultTimeout(6500);
    await page.route(
      '**/*',
      (r) => new URL(r.request().url()).origin === studio.origin ? r.continue() : r.abort(),
    );
    const issues = [];
    page.on('pageerror', (e) => issues.push(e.message));
    await page.goto(url.href);
    const frame = page.locator('.wb');
    const canvas = frame.locator('.wb-map');
    const act = (k) => frame.locator('[data-action="' + k + '"]').first();
    const shot = async (step) => {
      const suffix = lang === 'zh-Hans' ? width : lang + '-' + width;
      if (out) await page.screenshot({ path: resolve(out, 'touch-' + suffix + '-' + step + '.png') });
    };
    const clean = async () => {
      assert.equal(await frame.getAttribute('data-dirty'), 'false');
      assert.equal(await act('undo').isDisabled(), true);
    };
    const focused = (k) => act(k).evaluate((el) => el === document.activeElement);
    const center = async () => {
      await canvas.evaluate((el) => el.scrollIntoView({ block: 'center' }));
      const box = await canvas.boundingBox();
      return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
    };
    await canvas.waitFor();
    await frame.locator('.wb-touch').waitFor();
    assert.equal(await page.locator('html').getAttribute('lang'), lang);
    await shot('build');
    await act('expand').tap();
    const palette = await frame.locator('.wb-palette').boundingBox();
    assert.ok(palette.height >= 100, 'focus view squeezed the palette to ' + palette.height);
    await act('wall').tap();
    await act('expand').tap();
    // Wait for ResizeObserver and the renderer's next frame after leaving focus view.
    await page.evaluate(() =>
      new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(() => done())))
    );
    const { x, y } = await center();
    const cdp = await page.context().newCDPSession(page);
    const touch = (type, ...dx) =>
      cdp.send('Input.dispatchTouchEvent', {
        type: 'touch' + type,
        touchPoints: dx.map((n, i) => ({ id: i + 1, x: x + n, y })),
      });
    const zoom = frame.locator('.wb-bottom .mono').last();
    const before = parseInt(await zoom.innerText(), 10);
    const untouched = await canvas.boundingBox();
    await touch('Start', -32);
    // Give the cursor label time to lay out before the second contact.
    // A wrapped status bar used to resize the map and cancel the pinch.
    await page.waitForFunction(
      (el) => /^X\d+ Y\d+ Z\d+$/.test(el.innerText),
      await frame.locator('.wb-bottom .mono').first().elementHandle(),
    );
    assert.deepEqual(await canvas.boundingBox(), untouched);
    await touch('Move', -39);
    await touch('Start', -39, 39);
    await touch('Move', -74, 74);
    await touch('End');
    await page.waitForFunction(({ el, n }) => parseInt(el.innerText, 10) > n * 1.4, {
      el: await zoom.elementHandle(),
      n: before,
    });
    await clean();
    await touch('Start', -30);
    await touch('Cancel');
    await clean();

    // A captured touch over the controls may still project onto the enlarged map.
    // Releasing Fill outside the canvas must not edit even one tile.
    if (width === 390 && height === 844) {
      await canvas.press('4');
      await touch('Start', 0);
      const edge = await canvas.boundingBox();
      const beyond = edge.x + edge.width + 3;
      assert.ok(beyond < width, 'test drag should stay inside the touchscreen');
      await touch('Move', beyond - x);
      await touch('End');
      await page.evaluate(() =>
        new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)))
      );
      await clean();
      await page.touchscreen.tap(x, y);
      assert.equal(await frame.getAttribute('data-dirty'), 'true');
      await act('undo').tap();
      await clean();
      await canvas.press('1');
      console.log('PASS captured fill canceled outside canvas, normal fill and undo ' + lang);
    }

    // A subsequent ordinary touch must still commit and undo as one stroke.
    await page.touchscreen.tap(x, y);
    assert.equal(await frame.getAttribute('data-dirty'), 'true');
    await act('undo').tap();
    await clean();
    await act('play').tap();
    await page.locator('.wb[data-player^="12,8,"]').waitFor();
    const left = frame.getByRole('button', { name: leftName, exact: true });
    const b = await left.boundingBox();
    assert.ok(b && b.y >= 0 && b.y + b.height <= height + 1, 'movement controls should be on screen');
    await left.tap();
    await page.locator('.wb[data-player^="11,8,"]').waitFor();
    const footer = frame.locator('.wb-footer');
    assert.ok(await footer.evaluate((el) => el.scrollWidth <= el.clientWidth + 1));
    const playHint = await footer.innerText();
    assert.ok(playHint.includes('WASD') && playHint.includes('Alt'), `${lang} movement help`);
    await shot('play');
    await act('stop').tap();
    await act('export').tap();
    await page.keyboard.press('Tab');
    assert.ok(await page.locator('dialog[open] :focus').count());
    await page.keyboard.press('Escape');
    await page.locator('dialog[open]').waitFor({ state: 'hidden' });
    assert.ok(await focused('export'));
    await act('export').tap();
    const done = page.waitForEvent('download');
    await page.locator('dialog').getByRole('button', { name: downloadName, exact: true }).tap();
    assert.ok((await readFile(await (await done).path(), 'utf8')).includes('/obj/atelier/door'));
    await page.keyboard.press('Escape');
    assert.ok(await focused('export'));
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1));
    assert.deepEqual(issues, []);
    console.log(`PASS touch draw, zoom, move, focus, export ${lang} ${width}x${height}`);
  } finally {
    await page.close();
  }
}
