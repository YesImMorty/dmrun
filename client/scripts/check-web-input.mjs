// From client/: npm run build && DMRUN_CHROMIUM=/path/to/chromium node scripts/check-web-input.mjs
// DMRUN_BIN defaults to ../target/dev-fast/dmrun. No existing server, profile or player is used.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { crc32, deflateSync } from 'node:zlib';
import { chromium } from 'playwright-core';

const client = fileURLToPath(new URL('../', import.meta.url));
const binary = resolve(process.env.DMRUN_BIN || resolve(client, '../target/dev-fast/dmrun'));

// Tiny single-state DMIs. A bright rectangle in the bottom middle of an
// otherwise transparent 32px actor makes the true rendered bounds measurable.
function dmi(size, actor = false) {
  const u32 = n => { const bytes = Buffer.alloc(4); bytes.writeUInt32BE(n); return bytes; };
  const chunk = (type, payload) => {
    const bytes = Buffer.concat([Buffer.from(type), payload]);
    return Buffer.concat([u32(payload.length), bytes, u32(crc32(bytes))]);
  };
  const stride = 1 + size * 4, rows = Buffer.alloc(size * stride);
  for (let y = 0; y < size; y++) for (let x = 0; x < size; x++) {
    if (!actor || (x >= 12 && x < 20 && y >= 16)) {
      rows.writeUInt32BE(actor ? 0xff00ffff : 0x204060ff, y * stride + 1 + 4 * x);
    }
  }
  const meta = 'Description\0# BEGIN DMI\nversion = 4.0\n\twidth = ' + size + '\n\theight = ' + size +
    '\nstate = ""\n\tdirs = 1\n\tframes = 1\n# END DMI\n';
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
    chunk('IHDR', Buffer.concat([u32(size), u32(size), Buffer.from([8, 6, 0, 0, 0])])),
    chunk('tEXt', Buffer.from(meta)), chunk('IDAT', deflateSync(rows)), chunk('IEND', Buffer.alloc(0))]);
}

// A game may install Any/Any+UP at login and evaluate held keys itself.
// This exercises winset, the four map parameters, and DM-owned stepping.
// Client-side throttling or direct movement would bypass the world here.
const mappedKeys = String.raw`
/mob/avatar
    var/held_key
    var/slow = FALSE

/mob/avatar/proc/probe_keys()
    winset(src, "live-down", "parent=probe;name=Any;command=\"KeyDown \[\[*\]\] \[\[map.mouse-pos\]\] \[\[map.size\]\]\"")
    winset(src, "live-up", "parent=probe;name=Any+UP;command=\"KeyUp \[\[*\]\] \[\[map.mouse-pos\]\] \[\[map.size\]\]\"")
    spawn(0)
        var/list/dirs = list("W" = NORTH, "S" = SOUTH, "D" = EAST, "A" = WEST)
        while(client)
            var/d = dirs[held_key]
            if(d)
                step(src, d)
                src << "STEP:[held_key] [slow] [world.time] [x] [y]"
            sleep(d && slow ? 2 : 1)

/client/verb/KeyDown(k as text, mx as num, my as num, sx as num, sy as num)
    set hidden = 1
    var/mob/avatar/a = mob
    if(k == "Alt")
        a.slow = TRUE
    else
        a.held_key = k
    src << "ACK:KeyDown [k] [mx] [my] [sx] [sy]"

/client/verb/KeyUp(k as text, mx as num, my as num, sx as num, sy as num)
    set hidden = 1
    var/mob/avatar/a = mob
    if(k == "Alt")
        a.slow = FALSE
    else if(a.held_key == k)
        a.held_key = null
    src << "ACK:KeyUp [k] [mx] [my] [sx] [sy]"
`;

const staticKeys = `
/client/verb/KeyDown(k as text)
    set hidden = 1
    src << "ACK:KeyDown [k]"

/client/verb/KeyUp(k as text)
    set hidden = 1
    src << "ACK:KeyUp [k]"
`;

function fixture(cwd, macros) {
  const mapped = macros === 'mapped';
  const put = (name, data) => writeFileSync(resolve(cwd, name), data);
  for (const n of [32, 64, 96]) put('canvas' + n + '.dmi', dmi(n));
  put('person.dmi', dmi(32, true));
  put('test.dme', (macros ? '#include "test.dmf"\n' : '') + '#include "test.dm"\n');
  if (macros) put('test.dmf', `macro "probe"
  elem
    name = "${mapped ? 'F8' : 'Any'}"
    command = "KeyDown [[*]]"
  elem
    name = "${mapped ? 'F8+UP' : 'Any+UP'}"
    command = "KeyUp [[*]]"
window "mainwindow"
  elem "mainwindow"
    type = MAIN
    is-default = true
    macro = "probe"
window "popupwindow"
  elem "popupwindow"
    type = MAIN
    size = 192x192
`);
  put('test.dm', `/world
    name = "Keyboard probe"
    fps = 10
    maxx = 48
    maxy = 80
    maxz = 1
    view = 4
    mob = /mob/avatar

/turf
    icon = 'canvas32.dmi'

/mob/avatar
    icon = 'person.dmi'
    var/shown = 0

/mob/avatar/Login()
    ..()
    loc = locate(24,24,1)
    src << "PROBE_READY"
    ${mapped ? 'probe_keys()' : ''}
${mapped ? mappedKeys : staticKeys}

/obj/portrait
    screen_loc = "portraitmap:1,1"

/mob/avatar/verb/preview(scale as num)
    var/obj/portrait/p = new
    var/image/person = image('person.dmi')
    if(scale >= 2)
        p.icon = 'canvas96.dmi'
        person.pixel_x = 32
    else if(scale > 1.1)
        p.icon = 'canvas64.dmi'
        person.pixel_x = 16
    else
        p.icon = 'canvas32.dmi'
    var/matrix/m = matrix()
    m.Scale(scale)
    m.Translate(0, (scale - 1) * 16)
    person.transform = m
    p.overlays += person
    client.screen = list(p)
    if(!shown)
        shown = 1
        winclone(src, "popupwindow", "portraitbox")
        winset(src, "portraitmap", "parent=portraitbox;type=map;pos=0,0;size=192x192;is-visible=true")
        winset(src, "portraitbox", "is-visible=true")
    src << "PREVIEW:[scale]"
`);
}

async function until(fn, message, timeout = 8000) {
  const end = performance.now() + timeout;
  while (!(await fn())) {
    assert.ok(performance.now() < end, message);
    await delay(20);
  }
}

async function world(browser, macros) {
  const cwd = mkdtempSync(resolve(tmpdir(), 'dmrun-web-input-'));
  const env = Object.fromEntries(Object.entries(process.env).filter(([k]) => !k.startsWith('DMRUN_')));
  Object.assign(env, { HOME: cwd, DMRUN_CLIENT_DIR: client, DMRUN_BIND: '127.0.0.1' });
  let child, closed, context, diagnostics = '';
  try {
    fixture(cwd, macros);
    const listener = createServer().listen(0, '127.0.0.1');
    await once(listener, 'listening');
    const port = String(listener.address().port);
    const origin = 'http://127.0.0.1:' + port;
    await new Promise(done => listener.close(done));
    child = spawn(binary, ['run', 'test.dme', '--http', port], { cwd, env, stdio: ['ignore', 'ignore', 'pipe'] });
    closed = once(child, 'close');
    child.stderr.setEncoding('utf8').on('data', s => { diagnostics = (diagnostics + s).slice(-4096); });
    const status = path => fetch(origin + path, { signal: AbortSignal.timeout(500), redirect: 'error' })
      .then(r => r.json()).catch(() => null);
    await until(async () => {
      assert.equal(child.exitCode, null, diagnostics);
      return (await status('/readyz'))?.ready === true;
    }, 'temporary world failed to start', 15000);
    assert.equal((await status('/healthz'))?.pid, child.pid);
    context = await browser.newContext({ viewport: { width: 1440, height: 900 }, serviceWorkers: 'block' });
    context.setDefaultTimeout(8000);
    await context.route('**/*', route => new URL(route.request().url()).origin === origin ? route.continue() : route.abort());
    const localWS = 'ws://127.0.0.1:' + port;
    await context.routeWebSocket(url => url.origin !== localWS, socket => socket.close());
    const errors = [], moves = [], commands = [], replies = [], centers = [];
    const page = await context.newPage();
    // Use the monotonic send time in Chromium. Playwright may deliver several
    // packets to the Node event loop at once when the host is busy.
    const network = await context.newCDPSession(page);
    await network.send('Network.enable');
    network.on('Network.webSocketFrameSent', ({ response, timestamp }) => {
      if (response.opcode !== 1) return;
      const m = JSON.parse(response.payloadData);
      if (m.t === 'move') moves.push({ dir: m.dir, at: timestamp * 1000 });
    });
    page.on('pageerror', err => errors.push(err.message));
    page.on('websocket', socket => {
      if (new URL(socket.url()).origin !== localWS) errors.push('unexpected external WebSocket');
      socket.on('framesent', ({ payload }) => {
        if (typeof payload !== 'string') return;
        const m = JSON.parse(payload);
        if (m.t === 'command') commands.push(m.text);
      });
      socket.on('framereceived', ({ payload }) => {
        if (typeof payload !== 'string') return;
        const m = JSON.parse(payload);
        if (m.t === 'msg') replies.push(m.text);
        if ((m.t === 'view' || m.t === 'view_delta') && (m.cx != null || m.cy != null)) {
          const prev = centers.at(-1);
          centers.push({ x: m.cx ?? prev?.x, y: m.cy ?? prev?.y });
        }
      });
    });
    try {
      // Keep the actual wire acknowledgements readable to the socket observer.
      await page.goto(origin + '/?compress=off&quic=0' + (macros ? '' : '&view=delta'));
      await page.locator('#key').fill('InputTest');
      await page.keyboard.press('Enter');
      await page.waitForFunction(() => window.dmrun?.painted && window.dmrun.view?.atoms?.length);
      await page.locator('#view').focus();
      await page.evaluate(() => {
        window.probeKeys = [];
        for (const type of ['keydown', 'keyup', 'blur']) window.addEventListener(type, e => {
          if (e.isTrusted) window.probeKeys.push({ type, code: e.code, target: e.target.id, prevented: e.defaultPrevented });
        });
      });
      if (macros === 'mapped') await page.waitForFunction(() => window.dmrun.macros.has('ANY+UP'));
      assert.equal(await page.evaluate(() => window.dmrun.macros.has('ANY')), !!macros);
      const trace = { page, moves, commands, replies, centers };
      if (macros === 'mapped') {
        await checkMapped(trace);
        await checkPanel(trace);
      }
      else if (macros) {
        await checkMacros(trace);
        await checkPreview(trace);
      } else await checkDirect(trace);
      assert.deepEqual(errors, []);
    } catch (e) {
      const state = await page.evaluate(() => {
        const game = window.dmrun;
        return game && { maps: [...game.subMaps.keys()], verbs: game.verbs, screen: game.view?.screen, pixels: window.probeBounds };
      }).catch(() => null);
      console.error({ macros, errors, commands, replies, centers: centers.slice(-5), moves: moves.slice(-5), diagnostics, state: JSON.stringify(state) });
      throw e;
    }
  } finally {
    try { await context?.close(); } finally {
      if (child && child.exitCode === null) {
        child.kill('SIGTERM');
        const timer = setTimeout(() => child.kill('SIGKILL'), 2000);
        try { await closed; } finally { clearTimeout(timer); }
      }
      rmSync(cwd, { recursive: true, force: true });
    }
  }
}

async function checkChat(page) {
  const chat = page.locator('#cmd');
  await chat.click();
  await chat.fill('compose');
  await page.keyboard.press('Alt+a');
  assert.ok(await chat.evaluate(e => e === document.activeElement));
  assert.ok((await chat.inputValue()).startsWith('compose'));
  assert.equal(await page.locator('#walk-toggle').getAttribute('aria-pressed'), 'false');
  await chat.fill('');
  await checkSettingsSearch(page);
  await page.locator('#view').focus();
}

async function checkSettingsSearch(page) {
  await page.keyboard.press('Control+,');
  const search = page.locator('#dm-settings-search');
  await search.click();
  await page.keyboard.type('wasd ');
  await page.keyboard.press('ArrowLeft');
  assert.equal(await search.inputValue(), 'wasd ');
  await page.keyboard.press('Escape');
  assert.equal(await search.inputValue(), '');
  assert.ok(await search.evaluate(e => e === document.activeElement));
  await page.keyboard.press('Escape');
  assert.equal(await page.locator('#dm-settings-overlay.open').count(), 0);
}

// Focus a real nested browsing context while keys are physically held.
async function blur(page) {
  await page.evaluate(() => {
    const iframe = document.createElement('iframe');
    iframe.id = 'probeFocus';
    iframe.srcdoc = '<button>Another window</button>';
    iframe.style.cssText = 'position:fixed;inset:0;z-index:2147483647';
    document.body.append(iframe);
  });
  await page.frameLocator('#probeFocus').locator('button').click();
  assert.ok(await page.evaluate(() => window.probeKeys.some(e => e.type === 'blur')));
  assert.equal(await page.locator('#walk-toggle').getAttribute('aria-pressed'), 'false');
  await page.keyboard.up('w');
  await page.keyboard.up('Alt');
  await page.evaluate(() => document.getElementById('probeFocus').remove());
  await page.locator('#view').focus();
}

async function checkMacros({ page, moves, commands, replies }) {
  const keyboard = page.keyboard, hold = page.locator('#walk-toggle');
  const expected = ['KeyDown Alt'];
  await keyboard.down('Alt');
  assert.equal(await hold.getAttribute('aria-pressed'), 'true');
  for (const key of 'wasd') {
    await keyboard.down(key);
    await keyboard.down(key); // Chromium auto-repeat must not send duplicate downs.
    await keyboard.up(key);
    expected.push('KeyDown ' + key.toUpperCase(), 'KeyUp ' + key.toUpperCase());
  }
  await keyboard.up('Alt');
  expected.push('KeyUp Alt');
  await hold.click();
  assert.equal(await hold.getAttribute('aria-pressed'), 'true');
  await keyboard.press('Alt+a');
  assert.equal(await hold.getAttribute('aria-pressed'), 'true');
  await hold.click();
  expected.push('KeyDown Alt', 'KeyDown A', 'KeyUp A', 'KeyUp Alt');
  await checkChat(page);
  await keyboard.down('Alt');
  await keyboard.down('w');
  await blur(page);
  await until(() => replies.filter(s => s.startsWith('ACK:')).length >= expected.length + 4, 'DM macro acknowledgements');
  assert.deepEqual(commands.slice(0, expected.length), expected);
  assert.deepEqual(commands.slice(expected.length, expected.length + 2), ['KeyDown Alt', 'KeyDown W']);
  assert.deepEqual(commands.slice(expected.length + 2).sort(), ['KeyUp Alt', 'KeyUp W']);
  assert.deepEqual(replies.filter(s => s.startsWith('ACK:')), commands.map(s => 'ACK:' + s));
  assert.equal(moves.length, 0);
  const keys = await page.evaluate(() => window.probeKeys);
  for (const code of ['AltLeft', 'KeyW', 'KeyA', 'KeyS', 'KeyD']) {
    assert.ok(keys.some(e => e.type === 'keydown' && e.code === code && e.target === 'view' && e.prevented), code);
  }
  assert.ok(keys.some(e => e.type === 'keydown' && e.code === 'KeyA' && e.target === 'cmd'));
  console.log(JSON.stringify({ macros: commands, dmAcknowledged: commands.length, directMoves: moves.length, trustedEvents: keys.length }));
}

async function checkMapped({ page, moves, commands, replies }) {
  const keys = page.keyboard, expected = [], route = [];
  const send = async (key, pressed) => {
    const command = (pressed ? 'KeyDown ' : 'KeyUp ') + (key === 'Alt' ? key : key.toUpperCase());
    if (pressed) await keys.down(key);
    else await keys.up(key);
    expected.push(command);
    await until(() => replies.filter(s => s.startsWith('ACK:')).length >= expected.length, command);
  };
  // Keep Alt held across the direction changes. Each key should be forwarded
  // once. The synthetic DM controller, not a client timer, drives this path.
  await send('Alt', true);
  let x = 24, y = 24;
  for (const [key, dx, dy] of [['a', -1, 0], ['s', 0, -1], ['d', 1, 0], ['w', 0, 1]]) {
    const before = replies.length;
    const reports = () => replies.slice(before).filter(s => s.startsWith('STEP:'));
    await send(key, true);
    await until(() => reports().length >= 4, 'no DM steps for Alt+' + key);
    await send(key, false);
    let lastTick;
    for (const result of reports()) {
      const [name, slow, tick, px, py] = result.split(' ');
      assert.equal(name, 'STEP:' + key.toUpperCase());
      assert.equal(slow, '1');
      if (lastTick !== undefined) assert.ok(Number(tick) - lastTick >= 2, result);
      lastTick = Number(tick);
      x += dx; y += dy;
      assert.deepEqual([Number(px), Number(py)], [x, y]);
    }
    route.push({ key, x, y, steps: reports().length });
    await page.waitForFunction(([x,y]) => window.dmrun.view.cx === x && window.dmrun.view.cy === y, [x,y]);
  }
  await send('Alt', false);
  assert.equal(moves.length, 0, 'a DM-owned key must not generate an extra direct move');
  assert.equal(commands.length, expected.length);
  assert.deepEqual(replies.filter(s => s.startsWith('ACK:')), commands.map(s => 'ACK:' + s));
  for (const [i, line] of commands.entries()) {
    const parts = line.split(' ');
    assert.equal(parts.slice(0, 2).join(' '), expected[i]);
    assert.equal(parts.length, 6);
    assert.ok(parts.slice(2).every(v => Number.isFinite(Number(v))));
    assert.ok(Number(parts[4]) > 0 && Number(parts[5]) > 0);
  }
  console.log(JSON.stringify({ liveMacros: commands.length, directMoves: moves.length, route }));
}

// A normal post-join TGUI owns focus and sends the letter keys through
// BYOND.command. Model that behavior in a real sandboxed iframe, including
// the deliberate omission of modifier-only keys in tgui-core.
async function checkPanel({ page, moves, commands, replies }) {
  const offset = commands.length, id = 'tgui-window-qa';
  const received = () => replies.filter(s => s.startsWith('ACK:')).slice(offset);
  const expected = [];
  async function panel() {
    await page.evaluate(id => {
      const g = window.dmrun;
      g.browse('window=' + id + ';size=320x200;is-visible=true;focus=true',
        `<body style="min-height:150px"><input id="edit"><p>Panel</p><script>
          for (const type of ['keydown','keyup']) {
            document.addEventListener(type, e => {
              if (e.defaultPrevented || e.target.tagName === 'INPUT' || !/^Key[WASD]$/.test(e.code) || e.repeat) return;
              BYOND.command((type === 'keydown' ? 'KeyDown ' : 'KeyUp ') + e.code.slice(-1) + ' 0 0 0 0');
            });
          }
        </script></body>`);
      g.windows.get(id).frame.id = 'walk-panel';
    }, id);
    const frame = page.frameLocator('#walk-panel');
    await frame.locator('p').click();
    await page.waitForFunction(() => document.activeElement?.id === 'walk-panel');
    return frame;
  }
  async function expectReplies(...keys) {
    expected.push(...keys);
    await until(() => received().length >= expected.length, 'missing TGUI key ACK for ' + keys.join(', '));
    assert.deepEqual(received().map(s => s.slice(4).split(' ').slice(0,2).join(' ')), expected);
  }
  const alt = page.locator('#walk-toggle'), keyboard = page.keyboard;
  const panel1 = await panel();
  await panel1.locator('input').fill('test');
  await keyboard.press('Alt+a');
  await keyboard.press('Alt+s');
  await panel1.locator('p').click();
  await page.evaluate(id => {
    const g = window.dmrun, frame = g.windows.get(id).frame;
    const generation = g.frameOutput.get(frame).gen;
    const send = data => window.dispatchEvent(new MessageEvent('message', { source: frame.contentWindow, data }));
    send({ dmrunWalk: true });
    send({ dmrunWalk: true, generation: generation - 1 });
    send({ dmrunWalk: 1, generation });
  }, id);
  assert.equal(await alt.getAttribute('aria-pressed'), 'false');
  await keyboard.down('Alt');
  await expectReplies('KeyDown Alt');
  for (const key of 'asdw') {
    const n = replies.length;
    await keyboard.down(key);
    await keyboard.down(key);
    await until(() => replies.slice(n).some(s => s.startsWith('STEP:' + key.toUpperCase() + ' 1 ')), key);
    await keyboard.up(key);
    await expectReplies('KeyDown ' + key.toUpperCase(), 'KeyUp ' + key.toUpperCase());
    assert.ok(!replies.slice(n).some(s => s.startsWith('STEP:' + key.toUpperCase() + ' 0 ')));
  }
  await keyboard.up('Alt');
  await expectReplies('KeyUp Alt');
  // Simulate the IME's Process/229 label after entering this frame with
  // Alt held. The panel owns A, the bridge adds only the missing modifier.
  await panel1.locator('p').evaluate(() => {
    const init = { bubbles: true, cancelable: true, altKey: true, code: 'KeyA', key: 'Process', keyCode: 229 };
    document.body.dispatchEvent(new KeyboardEvent('keydown', init));
    document.body.dispatchEvent(new KeyboardEvent('keyup', init));
    document.body.dispatchEvent(new KeyboardEvent('keyup', { bubbles: true, key: 'Alt', code: 'AltLeft' }));
  });
  await expectReplies('KeyDown Alt', 'KeyDown A', 'KeyUp A', 'KeyUp Alt');
  // Releasing only the modifier must leave a held direction alone.
  await keyboard.down('Alt');
  await keyboard.down('w');
  await expectReplies('KeyDown Alt', 'KeyDown W');
  await keyboard.up('Alt');
  await expectReplies('KeyUp Alt');
  await keyboard.up('w');
  await expectReplies('KeyUp W');
  for (const stop of ['edit','replace','hide','close']) {
    await keyboard.down('Alt');
    await keyboard.down('w');
    await expectReplies('KeyDown Alt', 'KeyDown W');
    if (stop === 'edit') await panel1.locator('input').focus();
    if (stop === 'replace') await panel();
    if (stop === 'hide') await page.evaluate(id => window.dmrun.show(window.dmrun.windows.get(id), false), id);
    if (stop === 'close') await page.evaluate(id => window.dmrun.closeWindow(id), id);
    // The input won't forward keyup, and a destroyed document cannot do
    // so. Both releases must arrive before the physical keys come up.
    await expectReplies('KeyUp W', 'KeyUp Alt');
    await keyboard.up('w');
    await keyboard.up('Alt');
    if (stop === 'edit') await panel1.locator('p').click();
    if (stop === 'hide') await panel();
  }
  // Chromium may hit the iframe element itself during replacement. A
  // transparent border reproduces this without racing the compositor.
  const next = await panel();
  await page.locator('#view').focus();
  const host = page.locator('#walk-panel');
  await host.evaluate(f => {
    f.style.border = '6px solid transparent';
    f.addEventListener('click', () => f.dataset.edgeHit = 'yes', { once: true });
  });
  await host.screenshot(); // Flush compositing before testing the outer hit.
  const box = await host.boundingBox();
  await page.mouse.click(box.x + 2, box.y + 2);
  assert.equal(await host.getAttribute('data-edge-hit'), 'yes');
  assert.equal(await page.evaluate(() => document.activeElement?.id), 'walk-panel');
  assert.equal(await next.locator('body').evaluate(() => document.hasFocus()), true);
  await keyboard.press('Alt+a');
  await expectReplies('KeyDown Alt', 'KeyDown A', 'KeyUp A', 'KeyUp Alt');
  await page.evaluate(id => window.dmrun.closeWindow(id), id);
  await page.locator('#view').focus();
  await keyboard.press('w');
  await expectReplies('KeyDown W','KeyUp W');
  assert.equal(await alt.getAttribute('aria-pressed'), 'false');
  assert.deepEqual(commands.slice(offset).map(s => 'ACK:' + s), received());
  assert.equal(moves.length, 0);
  console.log(JSON.stringify({ focusedTgui: expected.length, released: ['edit','replace','hide','close'] }));
}

async function checkDirect({ page, commands, moves, centers }) {
  const keyboard = page.keyboard;
  // Let startup shaders finish before sampling held movement.
  await page.locator('#view').screenshot();
  await until(() => centers.at(-1)?.x === 24 && centers.at(-1)?.y === 24, 'initial server eye');
  const y = () => page.evaluate(() => window.dmrun.view.cy);
  const positions = [await y()];
  // Skip the immediate first press and the phase correction on the next step.
  const medianPeriod = steps => {
    const times = steps.slice(2).map((s, i) => s.at - steps[i + 1].at).sort((a, b) => a - b);
    return Math.round(times[Math.floor(times.length / 2)]);
  };
  const sample = async walking => {
    const first = moves.length;
    if (walking) await keyboard.down('Alt');
    await keyboard.down('w');
    await until(() => moves.length >= first + 13, 'direct move repeats');
    if (walking) await blur(page);
    else await keyboard.up('w');
    const steps = moves.slice(first);
    assert.ok(steps.every(s => s.dir === 1));
    await until(async () => await y() >= positions.at(-1) + 3, 'authoritative eye moved north');
    positions.push(await y());
    return medianPeriod(steps);
  };
  const normalMs = await sample(false), walkMs = await sample(true);
  const count = moves.length;
  await checkChat(page);
  await delay(400);
  assert.equal(moves.length, count, 'no movement after blur or in chat');
  const stopped = await y();
  await delay(250);
  assert.equal(await y(), stopped, 'authoritative eye stopped on blur');
  const hold = page.locator('#walk-toggle');
  await hold.click();
  await keyboard.press('a');
  await hold.click();
  await until(async () => page.evaluate(() => window.dmrun.view.cx < 24), 'on-screen hold moves west');
  assert.equal(moves[count].dir, 8);
  assert.equal(await hold.getAttribute('aria-pressed'), 'false');
  assert.deepEqual(commands, []);
  assert.ok(normalMs >= 65 && normalMs <= 145 && walkMs >= normalMs * 1.5 && walkMs <= normalMs * 2.6,
    JSON.stringify({ normalMs, walkMs }));
  await page.locator('#view').focus();
  await keyboard.down('Alt');
  const route = [];
  for (const [key, dir, axis, sign] of [['a', 8, 'x', -1], ['s', 2, 'y', -1], ['d', 4, 'x', 1], ['w', 1, 'y', 1]]) {
    const start = moves.length, prior = centers.at(-1);
    await keyboard.down(key);
    await until(() => moves.length >= start + 7, 'missing repeats for Alt+' + key);
    await keyboard.up(key);
    await until(() => (centers.at(-1)[axis] - prior[axis]) * sign >= 5, 'server eye did not follow Alt+' + key);
    const steps = moves.slice(start), period = medianPeriod(steps);
    assert.ok(steps.every(move => move.dir === dir), key);
    assert.ok(period >= normalMs * 1.5 && period <= normalMs * 2.6, JSON.stringify({ key, normalMs, period }));
    route.push({ key, dir, period, ...centers.at(-1) });
  }
  await keyboard.up('Alt');
  assert.equal(await hold.getAttribute('aria-pressed'), 'false');
  assert.deepEqual(commands, []);
  console.log(JSON.stringify({ normalMs, walkMs, northMoves: count, positions, stopped, west: moves[count].dir, route }));
}

async function checkPreview({ page, replies }) {
  const bounds = [];
  for (const [scale, size] of [[1, 32], [1.1, 32], [1.11, 64], [1.5, 64], [2, 96], [1, 32]]) {
    const before = replies.length;
    const chat = page.locator('#cmd');
    await chat.fill('preview ' + scale);
    await chat.press('Enter');
    await until(() => replies.slice(before).some(s => s.startsWith('PREVIEW:')), 'DM Preview verb');
    const result = await page.waitForFunction(({ size, scale }) => {
      const canvas = window.dmrun.subMaps.get('portraitmap')?.canvas;
      if (!canvas || !canvas.offsetWidth || !canvas.offsetHeight) return;
      const { width, height } = canvas;
      const data = canvas.getContext('2d').getImageData(0, 0, width, height).data;
      let left = width, right = -1, bottom = -1, top = height;
      for (let i = 0; i < data.length; i += 4) {
        if (data[i] < 230 || data[i + 1] > 25 || data[i + 2] < 230) continue;
        const x = (i / 4) % width, y = Math.floor(i / 4 / width);
        left = Math.min(left, x); right = Math.max(right, x);
        top = Math.min(top, y); bottom = Math.max(bottom, y);
      }
      const zoom = width / size;
      window.probeBounds = { size, scale, width, height, left, right, top, bottom };
      if (Math.abs(right - left + 1 - 8 * scale * zoom) <= 1 && Math.abs(bottom - top + 1 - 16 * scale * zoom) <= 1)
        return window.probeBounds;
    }, { size, scale });
    const b = await result.jsonValue();
    assert.equal(b.width, 192);
    assert.equal(b.height, 192);
    assert.ok(Math.abs((b.left + b.right + 1) / 2 - 96) <= 1);
    assert.equal(b.bottom, 191);
    bounds.push(b);
  }
  console.log(JSON.stringify({ previewPixels: bounds }));
}

const browser = await chromium.launch({ executablePath: process.env.DMRUN_CHROMIUM || undefined });
try {
  await world(browser, true);
  await world(browser, false);
  await world(browser, 'mapped');
} finally { await browser.close(); }
