// #214. Run after building the Web client. The temporary world uses only
// generated opaque test bars, a transparent surround and a synthetic DMM.
import assert from 'node:assert/strict';
import { cases, fixtureCount, fixtures } from './wall-fixture-world.mjs';
import { chromium } from 'playwright-core';
import { withWorld } from './local-hello.mjs';

async function check(browser, relayed) {
  await withWorld(false, async origin => {
    const context = await browser.newContext({ locale: 'en-US', viewport: { width: 1440, height: 832 }, serviceWorkers: 'block' });
    await context.route('**/*', route => new URL(route.request().url()).origin === origin ? route.continue() : route.abort());
    const page = await context.newPage();
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.goto(origin);
    await page.locator('#key').fill('OfflineFixtureQA');
    await page.locator('#key').press('Enter');
    // Count the expected layers first, so every() cannot pass when a
    // sprite (including the projected floor marker) is missing.
    await page.waitForFunction(({ cases, count }) => {
      const game = window.dmrun;
      if (!game?.painted || game.priorPick) return false;
      const parts = game.view.atoms.filter(a => cases.some(type => a[4] === 'QA ' + type));
      return parts.length === count && parts.every(a => {
        const ops = game.mouseOps.filter(op => op.id === a[0] && op.icon);
        return ops.length === (a[4] === 'QA airlock' ? 6 : 3) && ops.every(op => !!game.iconFrame(op, game.frameNow, false));
      });
    }, { cases, count: fixtureCount });
    // Use the final composited page so a correct hit map cannot conceal
    // a missing or wrongly oriented visible sprite.
    const screenshot = await page.screenshot();
    const results = await page.evaluate(async ({ png, cases, relayed }) => {
      const image = await createImageBitmap(new Blob([Uint8Array.from(atob(png), c => c.charCodeAt(0))]));
      const ctx = new OffscreenCanvas(image.width, image.height).getContext('2d');
      ctx.drawImage(image, 0, 0);
      const rgba = ctx.getImageData(0, 0, image.width, image.height).data;
      const game = window.dmrun;
      const rect = game.canvas.getBoundingClientRect();
      if (!game.masters.has(-46) || game.masters.has(-4) !== relayed || game.masters.has(11) !== relayed) {
        throw new Error('missing or unexpected plane master');
      }
      for (const source of ['*game', '*olight']) {
        const present = game.view.screen?.some(a => a[3].rs === source && (a[3].f & 1056) === 1056);
        if (!!present !== relayed) throw new Error('unexpected screen relay ' + source);
      }
      const parts = game.view.atoms.filter(a => cases.some(type => a[4] === 'QA ' + type));
      return parts.flatMap(atom => {
        const type = atom[4].slice(3);
        const base = game.mouseOps.find(op => op.id === atom[0] && op.plane === -4 && op.sub === 0);
        const [left, bottom] = game.spriteBox(base);
        const dir = atom[5].d;
        const dx = dir === 4 ? 1 : dir === 8 ? -1 : 0;
        const dy = dir === 1 ? 1 : dir === 2 ? -1 : 0;
        const scan = (marker) => {
          const ox = marker ? dx : 0, oy = marker ? dy : 0;
          const below = game.view.atoms.find(a => a[4] === 'QA back' && a[1] === atom[1] + ox && a[2] === atom[2] + oy);
          let fixture = 0, back = 0, wrong = 0, wrongColor = 0;
          const samples = [];
          for (let y = 0; y < 32; y++) for (let x = 0; x < 32; x++) {
            const clientX = rect.left + (x + left + 32 * ox + .5) / game.canvas.width * rect.width;
            const clientY = rect.bottom - (y + bottom + 32 * oy + .5) / game.canvas.height * rect.height;
            const hit = game.hit({ clientX, clientY });
            const side = dx ? y : x;
            const edge = dx ? (dx > 0 ? 31 - x : x) : (dy > 0 ? 31 - y : y);
            const body = !marker && side >= 6 && side < 26 && edge < 4;
            const strip = side >= 8 && side < 24 && (type === 'fixture' ? edge < 3 : edge >= 6 && edge < 9);
            const solid = !marker && (body || strip);
            if (solid && hit?.id === atom[0]) fixture++;
            else if (!solid && hit?.id === below[0]) back++;
            else wrong++;
            const index = 4 * (Math.floor(clientY) * image.width + Math.floor(clientX));
            const color = [rgba[index], rgba[index + 1], rgba[index + 2]];
            const expected = strip ? (marker ? 2 : 1) : body ? 0 : -1;
            if (!color.every((value, i) => i === expected ? value >= 200 : value <= 50)) {
              wrongColor++;
              if (samples.length < 2) samples.push({ x, y, color, expected });
            }
          }
          return { type: marker ? 'marker' : type, dir, fixture, back, wrong, wrongColor, ...(samples.length ? { samples } : {}), overlays: atom[5].o?.length };
        };
        return type === 'airlock' ? [scan(false), scan(true)] : [scan(false)];
      });
    }, { png: screenshot.toString('base64'), cases, relayed });
    console.log(JSON.stringify({ path: relayed ? 'relayed' : 'direct', results }));
    for (const type of [...cases, 'marker']) {
      assert.deepEqual(results.filter(r => r.type === type).map(r => r.dir).sort(), [1, 2, 4, 8], type);
    }
    for (const result of results) {
      const expected = result.type === 'marker' ? 0 : result.type === 'fixture' ? 80 : 128;
      const label = result.type + ' dir=' + result.dir;
      assert.equal(result.overlays, ['airlock', 'marker'].includes(result.type) ? 5 : 2, label);
      assert.equal(result.fixture, expected, label);
      assert.equal(result.back, 1024 - expected, label);
      assert.equal(result.wrong, 0, label);
      assert.equal(result.wrongColor, 0, label);
    }
    assert.deepEqual(errors, []);
    await context.close();
  }, cwd => fixtures(cwd, relayed), 'fixture.dme');
}

const browser = await chromium.launch({ executablePath: process.env.DMRUN_CHROMIUM || undefined });
try {
  // Above-lighting without a mouse-transparent master exercises the marker
  // rule itself. Then render through PASS_MOUSE | KEEP_TOGETHER screen relays.
  await check(browser, false);
  await check(browser, true);
} finally {
  await browser.close();
}
