// Replay decoder output through the production browser's WebSocket handler.
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { once } from 'node:events';
import { readFile, writeFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { createServer } from 'node:net';
import { join } from 'node:path';
import { setTimeout as pause } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';

const { chromium } = createRequire(new URL('../../../client/package.json', import.meta.url))('playwright-core');
const chunks = [];
for await (const chunk of process.stdin) chunks.push(chunk);
const messages = JSON.parse(Buffer.concat(chunks));
const points = [[5, 18], [12, 11], [15, 20], [18, 15], [18, 10], [27, 20]];
const stages = ['bare', 'equipped', 'reordered', 'removed', 'reequipped', 'tint', 'matrix'];
const stockImage = {bare: 'removed', reequipped: 'equipped'};

async function stockSamples(page, name) {
  const file = new URL('stock-' + (stockImage[name] ?? name) + '.png', import.meta.url);
  const encoded = (await readFile(file)).toString('base64');
  return page.evaluate(async ({encoded, points}) => {
    const image = await createImageBitmap(await (await fetch('data:image/png;base64,' + encoded)).blob());
    const ctx = new OffscreenCanvas(image.width, image.height).getContext('2d');
    ctx.drawImage(image, 0, 0);
    image.close();
    // Native screenshot: first pixel of the wearer's head (texture 9,4).
    // The second wearer, two tiles away, sets the measured display scale.
    return [247, 339].map(headX => points.flatMap(([dx, dy]) =>
      Array.from(ctx.getImageData(Math.round(headX + (dx - 9) * 1.4375),
        Math.round(344 + (dy - 4) * 1.4375), 1, 1).data.slice(0, 3))));
  }, {encoded, points});
}

const root = process.argv[2]; // Rust owns the temporary installed-resource session.
const binary = process.env.DMRUN_BIN
  || fileURLToPath(new URL('../../../server/target/release/dmrun', import.meta.url));
const executablePath = process.env.CHROMIUM || execFileSync('which', ['chromium'], {encoding:'utf8'}).trim();
let browser, http, closed;
try {
  assert.equal(messages.length, stages.length);
  // The HTTP listener serves resources only; the map comes entirely from stdin.
  await writeFile(join(root, 'http.dme'), '/world\n    name = "Outfit replay"\n');
  const socket = createServer().listen(0, '127.0.0.1');
  await once(socket, 'listening');
  const port = socket.address().port;
  await new Promise(resolve => socket.close(resolve));
  const url = 'http://127.0.0.1:' + port;
  http = spawn(binary, ['run', 'http.dme', '--http', String(port)], {cwd: root, stdio: 'ignore'});
  closed = new Promise(resolve => http.once('close', resolve));
  const start = Date.now();
  await once(http, 'spawn');
  while (!(await fetch(url + '/status').then(r => r.ok, () => false))) {
    assert(http.exitCode === null && Date.now() - start < 5000, 'HTTP fixture startup');
    await pause(50);
  }
  browser = await chromium.launch({executablePath, headless: true, timeout: 10000,
    args: ['--no-sandbox', '--disable-dev-shm-usage']});
  const page = await browser.newPage();
  page.setDefaultTimeout(7000);
  let wire;
  await page.routeWebSocket(/.*/, route => { wire = route; });
  await page.goto(url + '/?autologin=Fixture&renderer=canvas');
  await page.waitForFunction(() => window.dmrun?.ws.readyState === WebSocket.OPEN);
  for (const [i, name] of stages.entries()) {
    const expected = await stockSamples(page, name);
    wire.send(JSON.stringify(messages[i]));
    let samples, difference;
    const end = Date.now() + 5000;
    do {
      await pause(50);
      samples = await page.evaluate(points => {
        const game = window.dmrun;
        if (!game.view) return [];
        const {cx, cy, rx, ry, atoms} = game.view;
        return ['Wearer', 'Model'].map(name => {
          const [, x, y] = atoms.find(row => row[4] === name);
          return points.flatMap(([dx, dy]) => Array.from(game.ctx.getImageData(
            32 * (rx + x - cx) + dx, 32 * (ry + cy - y) + dy, 1, 1).data.slice(0, 3)));
        });
      }, points);
      difference = samples.length ? Math.max(...samples.flatMap((row, j) =>
        row.map((v, k) => Math.abs(v - expected[j][k])))) : Infinity;
    } while (difference > 2 && Date.now() < end);
    const hex = rows => rows.map(row => Buffer.from(row).toString('hex').match(/.{6}/g).join(' '));
    console.log(name, ...hex(samples), 'max-channel-error', difference);
    assert(difference <= 2, name + ' expected ' + hex(expected).join(' / '));
    if (name === 'matrix' && process.env.OUTFIT_CANVAS_PNG) {
      const url = await page.evaluate(() => window.dmrun.canvas.toDataURL('image/png'));
      await writeFile(process.env.OUTFIT_CANVAS_PNG, Buffer.from(url.split(',')[1], 'base64'));
    }
  }
} finally {
  await browser?.close();
  http?.kill();
  if (closed) await closed;
}
