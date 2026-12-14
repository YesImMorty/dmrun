// Real browser input -> game WebSocket -> /obj/Click -> DM chat acknowledgement.
import assert from 'node:assert/strict';
import { appendFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { chromium } from 'playwright-core';
import { withWorld } from './local-hello.mjs';
import { fixtures } from './wall-fixture-world.mjs';

function world(cwd, relayed) {
  fixtures(cwd, relayed);
  appendFileSync(resolve(cwd, 'fixture.dme'), `
/world/New()
    ..()
    new /obj/neighbor(locate(3,2,1))
/obj/neighbor
    name = "QA neighbor"
    plane = -4
    layer = 5
    dir = 4
    pixel_x = 22
    icon = 'base.dmi'
    icon_state = "tube"
/obj/Click(location, control, params)
    var/list/p = params2list(params)
    var/ix = p["icon-x"]
    var/iy = p["icon-y"]
    var/msg = "PROBE [name] [x] [y] [ix] [iy]"
    world.log << msg
    usr << msg
`);
}

// World coordinates and expected owners precede any rendering. Local pixels
// use bottom-left origin. The neighbor reaches 4 pixels into the north light.
const probes = [];
for (const [type, y] of [['fixture', 5], ['wall', 2], ['camera', 3], ['airlock', 7]]) {
  for (const [x, dx, dy] of [[2, 0, -1], [4, 0, 1], [6, 1, 0], [9, -1, 0]]) {
    const at = (edge, side) => {
      const inward = dx + dy > 0 ? 31 - edge : edge;
      return dx ? [inward, side] : [side, inward];
    };
    probes.push(
      ['base', x, y, ...at(3, 7), type],
      ['clear', x, y, 16, 16, 'back'],
      ['strip', x, y, ...at(type === 'fixture' ? 1 : 7, 16), type],
    );
    if (type === 'airlock') probes.push(['projection', x + dx, y + dy, ...at(7, 16), 'back']);
  }
}
probes.push(
  ['cover-strip', 4, 2, 20, 24, 'neighbor'], ['cover-clear', 4, 2, 20, 16, 'neighbor'],
  ['beside', 4, 2, 23, 16, 'back'], ['gap', 4, 2, 16, 26, 'back'],
);

async function check(browser, relayed, dpr) {
  await withWorld(false, async origin => {
    const viewport = dpr === 1 ? { width: 1440, height: 900 } : { width: 1140, height: 754 };
    const context = await browser.newContext({ viewport, deviceScaleFactor: dpr, serviceWorkers: 'block' });
    const localWS = origin.replace('http:', 'ws:');
    await context.route('**/*', r => new URL(r.request().url()).origin === origin ? r.continue() : r.abort());
    await context.routeWebSocket(u => u.origin !== localWS, s => s.close());
    const page = await context.newPage();
    page.setDefaultTimeout(10000);
    const events = [], errors = [];
    page.on('pageerror', e => errors.push(e.message));
    page.on('websocket', socket => {
      if (new URL(socket.url()).origin !== localWS) errors.push('unexpected WebSocket');
      socket.on('framesent', ({ payload }) => {
        if (typeof payload !== 'string') return;
        const m = JSON.parse(payload);
        if (m.t === 'click') events.push([m.t, m.id, m.ix, m.iy, m.button]);
      });
      socket.on('framereceived', ({ payload }) => {
        if (typeof payload !== 'string') return;
        const m = JSON.parse(payload);
        if (m.t === 'msg' && m.text.startsWith('PROBE ')) events.push(m.text);
      });
    });
    try {
      // Text packets remain observable without replacing the WebSocket or game input.
      await page.goto(origin + '/?compress=off&quic=0');
      await page.locator('#key').fill('ClickQA');
      await page.locator('#key').press('Enter');
      await page.waitForFunction(() => {
        const game = window.dmrun;
        if (!game?.painted || game.priorPick) return false;
        const icons = game.mouseOps.filter(op => op.icon);
        // 12 fixtures with 3 parts, 4 doors with 6 parts, 1 neighboring object.
        return icons.length >= 61 && icons.every(op => !!game.iconFrame(op, game.frameNow, false));
      });
      const map = await page.evaluate(() => {
        const game = window.dmrun, v = game.view, r = game.canvas.getBoundingClientRect();
        window.trustedClicks = 0;
        game.canvas.addEventListener('click', e => { if (e.isTrusted) window.trustedClicks++; }, true);
        return {
          left: r.left, bottom: r.bottom, sx: r.width / game.canvas.width, sy: r.height / game.canvas.height,
          x0: v.cx - v.rx, y0: v.cy - v.ry, dpr: devicePixelRatio, atoms: v.atoms.map(a => a.slice(0, 5)),
        };
      });
      assert.equal(map.dpr, dpr);
      assert.ok(map.sx > 1 && map.sy > 1, 'each target pixel needs a CSS click coordinate');
      for (const [part, x, y, i, j, name] of probes) {
        const ownerX = name === 'neighbor' ? 3 : x;
        const target = map.atoms.find(a => a[1] === ownerX && a[2] === y && a[4] === 'QA ' + name);
        assert.ok(target, 'missing ' + name);
        const px = Math.round(map.left + (32 * (x - map.x0) + i + .5) * map.sx);
        const py = Math.round(map.bottom - (32 * (y - map.y0) + j + .5) * map.sy);
        const ix = i + 1 + (name === 'neighbor' ? 32 - 22 : 0);
        const before = events.length;
        await page.mouse.click(px, py);
        const end = Date.now() + 2500;
        while (events.length < before + 2 && Date.now() < end) await new Promise(done => setTimeout(done, 10));
        const trace = events.slice(before);
        const sample = { relayed, dpr, part, x, y, i, j, name, id: target[0], trace };
        if (process.env.DMRUN_TRACE_CLICKS === '1') console.log(JSON.stringify(sample));
        assert.deepEqual(trace, [
          ['click', target[0], ix, j + 1, 'left'],
          `PROBE QA ${name} ${ownerX} ${y} ${ix} ${j + 1}`,
        ], JSON.stringify(sample));
      }
      const trusted = await page.evaluate(() => window.trustedClicks);
      assert.equal(trusted, probes.length);
      assert.equal(events.length, 2 * probes.length);
      assert.deepEqual(errors, []);
      console.log(JSON.stringify({ relayed, dpr, scale: map.sx, trusted, verified: probes.length }));
    } finally {
      await context.close();
    }
  }, cwd => world(cwd, relayed), 'fixture.dme');
}

const browser = await chromium.launch({ executablePath: process.env.DMRUN_CHROMIUM || undefined });
try {
  for (const relayed of [false, true]) for (const dpr of [1, 2]) await check(browser, relayed, dpr);
} finally {
  await browser.close();
}
