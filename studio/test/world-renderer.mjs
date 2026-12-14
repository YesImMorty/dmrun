// Isolated, offline visual fixture. No shell, map files, network or game host.
import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import { createRequire } from "node:module";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";

const require = createRequire(new URL("../../client/package.json", import.meta.url));
const { buildSync } = require("esbuild");
const { chromium } = require("playwright-core");
const assets = buildSync({
  stdin: {
    contents: 'export * from "./renderer.ts"; export * from "./scene.ts";',
    resolveDir: fileURLToPath(new URL("../src/world/", import.meta.url)),
    loader: "ts",
  },
  bundle: true, write: false, format: "iife", globalName: "world",
});
const output = process.env.DMRUN_SCREENSHOTS;
if (output) await mkdir(output, { recursive: true });

function setup() {
  const { WorldRenderer, paintIcon, grounds, props } = window.world;
  const canvas = document.querySelector("#map");
  const width = 23, height = 15;
  const cells = Array.from({ length: width * height }, () => ({ ground: "space", props: [] }));
  const cell = (x, y) => cells[(y - 1) * width + x - 1];
  const tile = (x, y, ground) => { cell(x, y).ground = ground; };
  const item = (x, y, kind, dir = 2, state = {}) => cell(x, y).props.push({ kind, dir, ...state });
  const room = (left, bottom, right, top, floor = "floor") => {
    for (let x = left; x <= right; x++) for (let y = bottom; y <= top; y++) {
      tile(x, y, x === left || x === right || y === bottom || y === top ? "wall" : floor);
    }
  };
  room(2, 4, 9, 12);
  room(8, 2, 16, 14);
  room(15, 4, 22, 12);
  for (const x of [3, 4, 6, 7, 17, 18, 20, 21]) tile(x, 12, "window");
  for (const x of [10, 11, 13, 14]) tile(x, 14, "window");
  for (const x of [4, 5, 6, 18, 19, 20]) tile(x, 4, "window");
  for (const x of [2, 22]) for (const y of [6, 7, 9, 10]) tile(x, y, "window");
  for (let x = 3; x <= 21; x++) tile(x, 8, "grate");
  for (let y = 3; y <= 13; y++) tile(12, y, "plate");
  for (const x of [8, 15, 16]) {
    tile(x, 8, "plate");
    if (x !== 15) item(x, 8, "door", 4, { open: x === 8 });
  }
  for (const x of [3, 7, 9, 14, 17, 21]) {
    item(x, x === 9 || x === 14 ? 13 : 11, "lamp");
  }
  for (const x of [3, 7, 17, 21]) item(x, 5, "plant");
  for (const x of [4, 5, 6, 18, 19, 20]) item(x, 11, "console");
  for (const x of [4, 6, 18, 20]) item(x, 10, "chair", 1);
  for (let x = 4; x <= 6; x++) for (let y = 5; y <= 6; y++) tile(x, y, "water");
  for (const [x, y] of [[18, 5], [19, 5], [19, 6], [20, 6], [10, 4], [11, 4]]) item(x, y, "crate");
  for (const x of [10, 11, 13, 14]) item(x, 12, "console");
  for (const x of [10, 14]) item(x, 11, "chair", 1);
  for (const x of [10, 11, 13, 14]) item(x, 6, "table");
  item(10, 7, "chair", 2);
  item(14, 7, "chair", 2);
  item(13, 4, "spawn");
  for (const x of [9, 15]) item(x, 3, "lamp");
  tile(12, 2, "plate");
  item(12, 2, "door");
  const model = {
    width, height, cells, camera: { x: 12, y: 8, size: 48 }, player: { x: 12, y: 8, dir: 2 },
    reducedMotion: false, lightTheme: false, grid: false,
  };
  let count = 0;
  const request = window.requestAnimationFrame.bind(window);
  window.requestAnimationFrame = fn => { count++; return request(fn); };
  const renderer = new WorldRenderer(canvas);
  renderer.draw(model);
  Object.assign(window, { model, renderer, cell, count: () => count });
  for (const kind of [...grounds, ...props]) {
    const icon = document.createElement("canvas");
    icon.style.cssText = "width:40px;height:40px";
    document.querySelector("#icons").append(icon);
    paintIcon(icon, kind);
  }
}

const browser = await chromium.launch({ executablePath: process.env.DMRUN_CHROMIUM || undefined });
try {
  for (const dpr of [1, 1.25, 2]) {
    const page = await browser.newPage({ viewport: { width: 1200, height: 840 }, deviceScaleFactor: dpr });
    await page.route("**/*", route => route.abort());
    await page.setContent('<style>body{margin:0;background:#0b1c2c}#map{display:block;width:1200px;height:768px}#icons{height:72px;display:flex;gap:22px;align-items:center;justify-content:center}</style><canvas id=map></canvas><section id=icons></section>');
    await page.addScriptTag({ content: assets.outputFiles[0].text });
    await page.evaluate(setup);
    assert.deepEqual(await page.evaluate(() => {
      const icons = [...document.querySelectorAll("#icons canvas")];
      return [map.width, map.height, icons[0].width, new Set(icons.map(c => c.toDataURL())).size, count()];
    }), [1200 * dpr, 768 * dpr, 40 * dpr, 16, 0]);
    if (output && dpr === 1) {
      await page.screenshot({ path: resolve(output, "station.png") });
      await page.evaluate(() => {
        renderer.draw({ ...model, camera: { x: 11.625, y: 8.35, size: 82 }, grid: true,
          cursor: { x: 6, y: 9 }, selected: { x: 12, y: 8 },
          ghost: { kind: "crate", dir: 2, points: [{ x: 6, y: 9 }, { x: 7, y: 9 }] } });
      });
      await page.screenshot({ path: resolve(output, "paint.png") });
    }
    const result = await page.evaluate(async () => {
      const ctx = map.getContext("2d");
      const read = (x = 12, y = 8) => {
        const size = 48 * devicePixelRatio;
        const { data } = ctx.getImageData(map.width / 2 + (x - 12.5) * size, map.height / 2 + (7.5 - y) * size, size, size);
        return data.reduce((n, c) => Math.imul(n ^ c, 16777619) >>> 0, 0);
      };
      const play = { ...model, reducedMotion: true };
      renderer.draw(play);
      const first = read(), closed = read(16), lit = read(9, 13);
      cell(16, 8).props[0].open = true;
      cell(9, 13).props[0].lit = false;
      renderer.draw(play);
      const changed = closed !== read(16) && lit !== read(9, 13);
      renderer.draw({ ...play, ghost: { kind: "erase", dir: 2, points: [{ x: 12, y: 8 }] } });
      const preview = read() !== first;
      const facings = [1, 2, 4, 8].map(dir => {
        renderer.draw({ ...play, player: { x: 12, y: 8, dir } });
        return read();
      });
      renderer.draw({ ...play, player: { x: 11, y: 8, dir: 4 } });
      const still = count() === 0;
      renderer.draw(model);
      const scheduled = count();
      await new Promise(done => setTimeout(done, 320));
      const completed = count();
      await new Promise(done => setTimeout(done, 100));
      const idle = count() === completed;
      let reads = 0;
      const sparse = new Proxy([], { get: () => { reads++; return { ground: "space", props: [] }; } });
      renderer.draw({ ...model, width: 5000, height: 5000, cells: sparse, camera: { x: 2500.1, y: 2500.25, size: 40 } });
      renderer.draw({ ...model, player: { x: 13, y: 8, dir: 4 } });
      renderer.dispose();
      const before = count();
      await new Promise(done => setTimeout(done, 50));
      return { changed, preview, directions: new Set(facings).size, still, scheduled, idle, culled: reads < 1800, disposed: count() === before };
    });
    assert.deepEqual(result, { changed: true, preview: true, directions: 4, still: true, scheduled: 1, idle: true, culled: true, disposed: true });
    await page.close();
    console.log("WorldRenderer DPR", dpr, "passed");
  }
} finally { await browser.close(); }
