// Offline smoke checks for both DMM backends and the live console.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";

const require = createRequire(new URL("../../client/package.json", import.meta.url));
const { buildSync } = require("esbuild");
const { chromium } = require("playwright-core");
const bundle = buildSync({
  stdin: {
    contents: `
      export { WebGLMapRenderer } from "./world/renderer-gl";
      export { defaultLayerFilter } from "./world/layers";
      export { consoleView } from "./views/console";
      export { api } from "./api";
      export { setLanguage } from "./i18n";
    `,
    resolveDir: fileURLToPath(new URL("../src/", import.meta.url)),
    loader: "ts",
  },
  bundle: true, write: false, format: "iife", globalName: "studio",
});

function render(forceCanvas) {
  const { WebGLMapRenderer, defaultLayerFilter } = window.studio;
  const canvas = document.createElement("canvas");
  canvas.style.cssText = "display:block;width:100px;height:100px";
  document.body.append(canvas);
  if (forceCanvas) canvas.getContext("2d");
  const source = document.createElement("canvas");
  source.width = source.height = 32;
  const ctx = source.getContext("2d");
  ctx.fillStyle = "rgba(200,40,10,0.5)";
  ctx.fillRect(0, 0, 32, 32);
  const sprite = { source, sx: 0, sy: 0, sw: 32, sh: 32, width: 32, height: 32 };
  const atlas = {
    getIndex() {},
    getSprite: () => sprite,
    resolveVisual: () => ({
      icon: "", color: [1, 0.5, 1, 1], plane: 0, layer: 2, pixelX: 0, pixelY: 0,
      matrix: [0,0,1,0, 0,1,0,0, 1,0,0,0, 0,0,0,1, 0,0,0,0],
    }),
  };
  const renderer = new WebGLMapRenderer(canvas, atlas);
  const stack = [{ path: "/turf/open/floor", kind: "turf", vars: [] }];
  renderer.render({ width: 1, height: 1, z: 1, revision: 1, getStack: () => stack },
    { camera: { x: 1, y: 1, zoom: 32.5 }, grid: false, filter: defaultLayerFilter() });
  const x = Math.floor(canvas.width / 2);
  const gl = canvas.getContext("webgl2");
  const pixel = new Uint8Array(4);
  if (gl) gl.readPixels(x, x, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, pixel);
  else pixel.set(canvas.getContext("2d").getImageData(x, x, 1, 1).data);
  const result = { pixel: [...pixel], backend: renderer.backend, width: canvas.width, error: gl?.getError() ?? 0 };
  renderer.dispose();
  canvas.remove();
  return result;
}

async function logs() {
  const { api, consoleView, setLanguage } = window.studio;
  setLanguage("en");
  api.request = async () => [];
  let stream, closed = 0;
  window.EventSource = class extends EventTarget {
    constructor() { super(); stream = this; }
    close() { closed++; }
  };
  const controller = new AbortController();
  await consoleView({ id: "alpha", runtime: {} }, "instances/alpha", document.body, controller.signal);
  const output = document.querySelector(".log-output");
  const pause = [...document.querySelectorAll("button")].find(b => b.textContent === "Pause scrolling");
  const flush = () => new Promise(resolve => requestAnimationFrame(resolve));
  const send = seq => stream.dispatchEvent(new MessageEvent("log", { data: JSON.stringify({ seq, line: "row " + seq }) }));
  for (let i = 0; i < 2000; i++) send(i);
  await flush();
  const first = output.children[1];
  send(1999);
  send(2000);
  await flush();
  const retained = first === output.children[0];
  pause.click();
  send(2001);
  await flush();
  const paused = output.lastChild.textContent.endsWith("row 2000");
  pause.click();
  await flush();
  const resumed = output.lastChild.textContent.endsWith("row 2001");
  send(2002);
  controller.abort();
  send(2003);
  await flush();
  return { retained, paused, resumed, closed, count: output.childElementCount,
    stopped: output.lastChild.textContent.endsWith("row 2001") };
}

const browser = await chromium.launch({ executablePath: process.env.DMRUN_CHROMIUM || undefined });
try {
  for (const dpr of [1, 1.25, 2]) {
    const page = await browser.newPage({ deviceScaleFactor: dpr });
    await page.route("**/*", route => route.abort());
    await page.addScriptTag({ content: bundle.outputFiles[0].text });
    for (const forceCanvas of [true, false]) {
      const result = await page.evaluate(render, forceCanvas);
      assert.equal(result.backend, forceCanvas ? "canvas2d" : "webgl2");
      assert.equal(result.error, 0);
      assert.equal(result.width, 100 * dpr);
      // Half-alpha [10,20,200] over background [8,16,28].
      assert.ok([9,18,114,255].every((v, i) => Math.abs(v - result.pixel[i]) <= 2), JSON.stringify(result));
    }
    if (dpr === 1) {
      assert.deepEqual(await page.evaluate(logs), {
        retained: true, paused: true, resumed: true, closed: 1, count: 500, stopped: true,
      });
      console.log("Live console passed");
    }
    await page.close();
    console.log("Canvas2D + WebGL2 DMM preview DPR", dpr, "passed");
  }
} finally {
  await browser.close();
}
