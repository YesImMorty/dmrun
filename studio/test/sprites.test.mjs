import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { deflateSync } from "node:zlib";
import { buildApiUrl, HttpError } from "../src/api.ts";
import { layOut, readCell, sheetCols } from "../src/sheet.ts";
import { colorsOf } from "../src/sprites/colors.ts";
import { SpriteDoc } from "../src/sprites/doc.ts";
import { dmiText } from "../src/sprites/dmi-text.ts";
import { paint, rgba } from "../src/sprites/paint.ts";
import { readPng, writePng } from "../src/sprites/png.ts";
import {
  bestFrame, copyName, duration, frameAt, insertFrame, isEmpty, moveFrame, nameTaken, removeFrame, withDirs, withFrames,
} from "../src/sprites/states.ts";

const require = createRequire(new URL("../../client/package.json", import.meta.url));
const esbuild = require("esbuild");
const { JSDOM } = require("jsdom");

const SIZE = 2;
const state = (name, dirs, frames, more = {}) => ({
  name, dirs, frames, delays: Array(frames).fill(1), rewind: false, loop_count: 0, movement: false, hotspot: null, first_slot: 0, ...more,
});

// Every frame is filled with a number of its own, so a mixed up frame shows
function docOf(...states) {
  const sheet = layOut({ path: "a.dmi", width: SIZE, height: SIZE, sheet_width: 8, sheet_height: 8, cols: 4, rows: 4, states: [] }, states);
  const pixels = { width: sheet.sheet_width, height: sheet.sheet_height, data: new Uint8ClampedArray(sheet.sheet_width * sheet.sheet_height * 4) };
  for (let y = 0; y < pixels.height; y++) {
    for (let x = 0; x < pixels.width; x++) {
      const slot = Math.floor(y / SIZE) * sheet.cols + Math.floor(x / SIZE);
      pixels.data.set([slot + 1, x % SIZE, y % SIZE, 100 + slot], (y * pixels.width + x) * 4);
    }
  }
  return new SpriteDoc(sheet, pixels);
}
const marks = ({ cells }) => cells.map((cell) => cell[0]);
const filled = (doc, value) => new Uint8ClampedArray(doc.blank.length).fill(value);

test("frames keep their pixels when frames and directions are added, moved and removed", () => {
  const doc = docOf(state("one", 1, 1), state("walk", 4, 3, { delays: [1, 2.5, 4] })), walk = doc.states[1];
  assert.deepEqual(marks(walk), [2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13]);

  const moved = moveFrame(walk, 0, 2);
  assert.deepEqual(marks(moved), [6, 7, 8, 9, 10, 11, 12, 13, 2, 3, 4, 5]);
  assert.deepEqual(moved.delays, [2.5, 4, 1]);
  assert.deepEqual(moveFrame(moved, 2, 0).cells, walk.cells);

  const removed = removeFrame(walk, 1);
  assert.deepEqual([marks(removed), removed.delays, removed.frames], [[2, 3, 4, 5, 10, 11, 12, 13], [1, 4], 2]);

  const added = insertFrame(walk, 1, Array(4).fill(doc.blank), 9);
  assert.deepEqual([marks(added), added.delays, added.frames], [[2, 3, 4, 5, 0, 0, 0, 0, 6, 7, 8, 9, 10, 11, 12, 13], [1, 9, 2.5, 4], 4]);

  assert.deepEqual(marks(withDirs(walk, 1, doc.blank)), [2, 6, 10]);
  assert.deepEqual(marks(withDirs(walk, 8, doc.blank)).slice(0, 10), [2, 3, 4, 5, 0, 0, 0, 0, 6, 7]);
  assert.deepEqual([marks(withFrames(walk, 1, doc.blank)), withFrames(walk, 1, doc.blank).delays], [[2, 3, 4, 5], [1]]);
  assert.deepEqual([marks(withFrames(walk, 4, doc.blank)).slice(12), withFrames(walk, 4, doc.blank).delays], [[0, 0, 0, 0], [1, 2.5, 4, 4]]);
  assert.deepEqual(marks(walk), [2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13], "the state itself stays as it was");
});

test("undo takes back every kind of edit, goes to its place and redo repeats it", () => {
  const doc = docOf(state("one", 1, 1), state("walk", 4, 3), state("last", 1, 2)), first = doc.states;
  const edits = [
    () => { doc.select({ state: 1, dir: 2, frame: 1 }); doc.begin(); doc.draw(filled(doc, 7)); },
    () => doc.changeState(insertFrame(doc.state, 2, Array(4).fill(doc.blank), 1), { frame: 2 }),
    () => doc.changeState(moveFrame(doc.state, 2, 0), { frame: 0 }),
    () => doc.changeState(removeFrame(doc.state, 0)),
    () => doc.changeState(withDirs(doc.state, 8, doc.blank)),
    () => doc.changeState({ ...doc.state, name: "run", hotspot: [1, 2], loop_count: 3, rewind: true, movement: true, delays: [3, 2, 1] }),
    () => doc.addState({ ...doc.states[0], id: doc.newId(), name: "new" }, 1),
    () => doc.removeState(0),
  ];
  const trail = [];
  for (const edit of edits) {
    edit();
    trail.push({ states: doc.states, at: doc.at });
  }
  assert.equal(doc.dirty, true);
  for (let i = edits.length - 1; i > 0; i--) {
    doc.select({ state: 0 });
    assert.equal(doc.travel(false), true);
    assert.equal(doc.states, trail[i - 1].states, `step ${i}`);
  }
  doc.travel(false);
  assert.equal(doc.states, first);
  assert.deepEqual(doc.at, { state: 1, dir: 2, frame: 1 });
  assert.equal(doc.dirty, false, "everything taken back is the file again");
  assert.equal(doc.travel(false), false);
  for (const { states, at } of trail) {
    doc.travel(true);
    assert.equal(doc.states, states);
    assert.deepEqual(doc.at, at);
  }
});

test("a state may share its name only with one that is for movement", () => {
  const doc = docOf(state("snake", 1, 1), state("snake", 1, 1, { movement: true }), state("snake_copy", 1, 1)), [still, moving] = doc.states;
  assert.equal(nameTaken(doc.states, "snake", false), true);
  assert.equal(nameTaken(doc.states, "snake", false, still.id), false);
  assert.equal(nameTaken(doc.states, "snake", true, moving.id), false);
  assert.equal(nameTaken(doc.states, "snake", false, moving.id), true, "the movement mark cannot be taken off here");
  assert.equal(nameTaken(doc.states, "snake_copy", true), false);
  assert.equal(copyName(doc.states, still), "snake_copy2");
  assert.equal(copyName(doc.states, moving), "snake_copy");
});

test("an edit made while a save is on its way stays unsaved", () => {
  const doc = docOf(state("one", 1, 2)), sent = () => doc.states;
  doc.begin();
  doc.draw(filled(doc, 9));
  const onTheWay = sent();
  doc.select({ frame: 1 });
  doc.begin();
  doc.draw(filled(doc, 5));
  doc.saved = onTheWay;
  assert.equal(doc.dirty, true);
  assert.equal(doc.isCellChanged(doc.state, 0), false);
  assert.equal(doc.isCellChanged(doc.state, 1), true);
  doc.travel(false);
  assert.equal(doc.dirty, false, "back at what was saved");
  doc.travel(false);
  assert.equal(doc.dirty, true, "older than what was saved");
});

test("marks for changes follow states by identity, not by place", () => {
  const doc = docOf(state("a", 1, 1), state("b", 1, 1));
  doc.addState({ ...doc.states[1], id: doc.newId(), name: "c" }, 0);
  assert.deepEqual(doc.states.map((item) => doc.isChanged(item)), [true, false, false]);
});

test("a packed sheet holds the same frames in order, also after it grew", () => {
  const doc = docOf(state("one", 1, 1), state("walk", 4, 3));
  doc.select({ state: 1 });
  doc.changeState(withFrames(doc.state, 6, doc.blank));
  const { sheet, pixels } = doc.pack();
  assert.equal(sheet.cols, 4, "columns of the file stay");
  assert.deepEqual(sheet.states.map(({ first_slot }) => first_slot), [0, 1]);
  assert.ok(sheet.states.every((item) => !("cells" in item) && !("id" in item)));
  for (const [i, item] of doc.states.entries()) {
    for (const [k, cell] of item.cells.entries()) assert.deepEqual(readCell(sheet, pixels, sheet.states[i].first_slot + k).data, cell);
  }
});

test("a sheet gets wider when it would be too high and refuses what no file can hold", () => {
  const sheet = { width: 32, height: 512, cols: 2, states: [] };
  assert.equal(sheetCols(sheet, 10), 2);
  assert.equal(sheetCols(sheet, 100), 4);
  assert.equal(sheetCols({ ...sheet, width: 16_000 }, 100), 0);
  assert.throws(() => layOut({ ...sheet, width: 16_000 }, [state("a", 1, 100)]), RangeError);
});

test("a stroke paints whole lines, mirrored, and keeps the opacity", () => {
  const cell = { width: 5, height: 2, data: new Uint8ClampedArray(40) };
  paint(cell, { tool: "pencil", mirror: true, color: [1, 2, 3, 128] }, { x: 0, y: 0 }, { x: 1, y: 0 });
  assert.deepEqual([...cell.data].filter((_, i) => i % 4 === 3), [128, 128, 0, 128, 128, 0, 0, 0, 0, 0]);
  paint(cell, { tool: "eraser", mirror: false, color: [1, 2, 3, 128] }, { x: 0, y: 0 }, { x: 0, y: 0 });
  assert.deepEqual([...cell.data.slice(0, 4)], [0, 0, 0, 0]);
  assert.deepEqual(rgba("#0a10ff"), [10, 16, 255, 255]);
});

test("a picture written and read again is the same to the last bit, half transparent pixels too", async () => {
  const cell = { width: 7, height: 5, data: Uint8ClampedArray.from({ length: 140 }, (_, i) => i * 73 % 256) };
  cell.data.set([200, 100, 50, 1, 9, 8, 7, 0], 0);
  const bytes = await writePng(cell, dmiText({ width: 7, height: 5, states: [state('a "b"', 1, 1)] }));
  const back = await readPng(bytes);
  assert.deepEqual([back.width, back.height], [7, 5]);
  assert.deepEqual([...back.data], [...cell.data]);
});

test("palette pictures with fewer bits and transparent entries are read", async () => {
  const chunk = (type, data) => {
    const head = Buffer.alloc(8);
    head.writeUInt32BE(data.length);
    head.write(type, 4, "latin1");
    return Buffer.concat([head, data, Buffer.alloc(4)]);
  };
  const ihdr = Buffer.from([0, 0, 0, 3, 0, 0, 0, 2, 2, 3, 0, 0, 0]);
  const png = Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk("IHDR", ihdr), chunk("PLTE", Buffer.from([1, 2, 3, 4, 5, 6, 7, 8, 9])),
    chunk("tRNS", Buffer.from([0, 128])), chunk("IDAT", deflateSync(Buffer.from([0, 0b00011000, 0, 0b10010000]))), chunk("IEND", Buffer.alloc(0)),
  ]);
  const { data } = await readPng(new Uint8Array(png));
  assert.deepEqual([...data], [1, 2, 3, 0, 4, 5, 6, 128, 7, 8, 9, 255, 7, 8, 9, 255, 4, 5, 6, 128, 1, 2, 3, 0]);
});

test("the clock follows uneven delays and the way back", () => {
  const doc = docOf(state("a", 1, 3, { delays: [5, 1, 2], rewind: true })), [item] = doc.states;
  assert.equal(duration(item), 900);
  assert.deepEqual([0, 499, 500, 600, 800, 899, 900].map((ms) => frameAt(item, ms).frame), [0, 0, 1, 2, 1, 1, 0]);
  assert.equal(frameAt(item, 499).left, 1);
});

test("a still picture skips an empty first frame", () => {
  const doc = docOf(state("a", 1, 3)), [item] = doc.states;
  assert.equal(bestFrame({ ...item, cells: [doc.blank, item.cells[1], item.cells[2]] }), 1);
  assert.equal(isEmpty(doc.blank), true);
  assert.equal(isEmpty(item.cells[0]), false);
});

test("the palette counts the colors of all frames and leaves out invisible pixels", () => {
  const doc = docOf(state("a", 1, 2)), red = filled(doc, 0);
  for (let i = 0; i < red.length; i += 4) red.set([255, 0, 0, i ? 255 : 0], i);
  const { colors, total } = colorsOf({ ...doc.state, cells: [red, doc.blank] }, 60);
  assert.deepEqual([colors, total], [["#ff0000"], 1]);
  assert.equal(colorsOf(doc.state, 3).colors.length, 3);
});

test("a long history is limited by the size of a frame", () => {
  const doc = docOf(state("a", 1, 1));
  doc.allowLongHistory();
  for (let i = 0; i < 260; i++) doc.changeState({ ...doc.state, loop_count: i + 1 });
  let steps = 0;
  while (doc.travel(false)) steps++;
  assert.equal(steps, 200);
});

test("every text of the sprite page exists in seven languages", async () => {
  const { spriteMessages } = await import("../src/sprites/messages.ts");
  const texts = new Map(spriteMessages.split("\n").map((line) => [line.split("|")[0], line.split("|").slice(1)]));
  for (const [key, list] of texts) {
    assert.equal(list.length, 7, key);
    const holes = (text) => [...text.matchAll(/\{\w+\}/g)].map(String).sort().join();
    for (const text of list) assert.ok(text && holes(text) === holes(list[1]), key + ": " + text);
  }
  const dir = new URL("../src/sprites/", import.meta.url);
  const code = (await Promise.all(["look", "page", "state-list", "state-dock", "strip"].map((name) => readFile(new URL(name + ".ts", dir), "utf8")))).join("");
  for (const [, key] of code.matchAll(/"(spr_\w+)"/g)) if (key !== "spr_") assert.ok(texts.has(key), key);
});

test("malformed PNG IHDR, unknown color type, invalid depth or truncated chunks throw Damaged PNG", async () => {
  const sig = Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]);
  const chunk = (type, data) => {
    const head = Buffer.alloc(8);
    head.writeUInt32BE(data.length);
    head.write(type, 4, "latin1");
    return Buffer.concat([head, data, Buffer.alloc(4)]);
  };
  const idat = chunk("IDAT", deflateSync(Buffer.from([0, 0, 0, 0, 0])));
  const iend = chunk("IEND", Buffer.alloc(0));

  // Truncated IHDR (< 13 bytes)
  const shortIhdr = Buffer.concat([sig, chunk("IHDR", Buffer.from([0, 0, 0, 1, 0, 0, 0, 1])), idat, iend]);
  await assert.rejects(readPng(new Uint8Array(shortIhdr)), /Damaged PNG/);

  // Unknown color type (kind = 5)
  const badColor = Buffer.concat([sig, chunk("IHDR", Buffer.from([0, 0, 0, 1, 0, 0, 0, 1, 8, 5, 0, 0, 0])), idat, iend]);
  await assert.rejects(readPng(new Uint8Array(badColor)), /Damaged PNG/);

  // Invalid bit depth for RGBA (kind = 6, depth = 4)
  const badDepth = Buffer.concat([sig, chunk("IHDR", Buffer.from([0, 0, 0, 1, 0, 0, 0, 1, 4, 6, 0, 0, 0])), idat, iend]);
  await assert.rejects(readPng(new Uint8Array(badDepth)), /Damaged PNG/);

  // Zero width
  const zeroWidth = Buffer.concat([sig, chunk("IHDR", Buffer.from([0, 0, 0, 0, 0, 0, 0, 1, 8, 6, 0, 0, 0])), idat, iend]);
  await assert.rejects(readPng(new Uint8Array(zeroWidth)), /Damaged PNG/);

  // Truncated chunk declaring more bytes than remain
  const bogusLen = Buffer.alloc(16);
  bogusLen.writeUInt32BE(999, 0);
  bogusLen.write("IHDR", 4, "latin1");
  await assert.rejects(readPng(new Uint8Array(Buffer.concat([sig, bogusLen]))), /Damaged PNG/);
});

test("SpriteFiles isolates demo/live modes & sessions and readBytes guards stale-session 401 and uses header auth", async () => {
  const dom = new JSDOM("<!doctype html><html><body></body></html>", { url: "https://studio.test/" });
  const prevDoc = Object.getOwnPropertyDescriptor(globalThis, "document");
  const prevFetch = Object.getOwnPropertyDescriptor(globalThis, "fetch");
  const api = {
    session: 1,
    token: "secret-token-A",
    bridgeToken: "bridge-tok-1",
    demo: undefined,
    onUnauthorized: () => {},
    request: async () => ({
      path: "icons/test.dmi", width: 2, height: 2, sheet_width: 2, sheet_height: 2, cols: 1, rows: 1,
      states: [state("idle", 1, 1)],
    }),
  };
  const script = dom.window.document.createElement("script");
  script.services = { api, buildApiUrl, HttpError, t: (k) => k, toast: () => {}, el: (tag) => dom.window.document.createElement(tag) };
  Object.defineProperty(dom.window.document, "currentScript", { value: script, configurable: true });
  Object.defineProperty(globalThis, "document", { value: dom.window.document, configurable: true, writable: true });

  const { outputFiles } = esbuild.buildSync({
    stdin: { contents: 'export { SpriteFiles, loadSprite } from "./files";', resolveDir: fileURLToPath(new URL("../src/sprites/", import.meta.url)), loader: "ts" },
    bundle: true, write: false, format: "esm", target: "es2022",
  });
  const mod = await import("data:text/javascript;base64," + Buffer.from(outputFiles[0].text).toString("base64") + "#sprite-files-auth");

  try {
    // 1. Demo edits must not flag anyUnsaved / unsaved / get in live mode (even if token === "demo")
    const files = new mod.SpriteFiles();
    const doc = docOf(state("one", 1, 1));
    doc.begin();
    doc.draw(filled(doc, 9));
    api.demo = () => ({});
    files.keep({ path: "icons/demo.dmi", doc, stamp: "s1", view: { zoom: 0, x: 0, y: 0, query: "" } });
    assert.equal(files.anyUnsaved, true);
    assert.deepEqual(files.unsaved, ["icons/demo.dmi"]);
    assert.equal(files.isUnsaved("icons/demo.dmi"), true);

    api.demo = undefined;
    assert.equal(files.anyUnsaved, false);
    assert.deepEqual(files.unsaved, []);
    assert.equal(files.isUnsaved("icons/demo.dmi"), false);
    assert.equal(files.get("icons/demo.dmi"), undefined);

    api.token = "demo";
    assert.equal(files.anyUnsaved, false);
    assert.equal(files.get("icons/demo.dmi"), undefined);

    // 2. readBytes passes Bearer + X-DMRun-Token headers (never URL query token) and ignores late 401 from stale session
    api.token = "secret-token-A";
    api.bridgeToken = "bridge-tok-1";
    const validPng = await writePng({ width: 2, height: 2, data: new Uint8ClampedArray(16) });
    const seen = [];
    globalThis.fetch = async (url, init) => {
      seen.push({ url: String(url), headers: init?.headers });
      return { ok: true, status: 200, arrayBuffer: async () => validPng.buffer.slice(validPng.byteOffset, validPng.byteOffset + validPng.byteLength) };
    };
    await mod.loadSprite("icons/test.dmi", new AbortController().signal);
    assert.equal(seen.length, 1);
    assert.equal(seen[0].url, "/api/v1/atelier/dmi/image?path=icons%2Ftest.dmi");
    assert.doesNotMatch(seen[0].url, /token=|dmrun_tok=|secret-token-A|bridge-tok-1/);
    assert.equal(seen[0].headers.Authorization, "Bearer secret-token-A");
    assert.equal(seen[0].headers["X-DMRun-Token"], "bridge-tok-1");

    let unauthorizedCalls = 0;
    api.onUnauthorized = () => { unauthorizedCalls++; };
    let resolveFetch;
    globalThis.fetch = () => new Promise((resolve) => { resolveFetch = resolve; });
    api.session = 5;
    const staleLoad = mod.loadSprite("icons/test.dmi", new AbortController().signal);
    api.session = 6;
    resolveFetch({ ok: false, status: 401, json: async () => ({ error: "unauthorized" }) });
    await assert.rejects(staleLoad, (err) => err?.name === "AbortError");
    assert.equal(unauthorizedCalls, 0, "stale session 401 must not lock the new session");

    // Current-session 401 still triggers onUnauthorized
    globalThis.fetch = async () => ({ ok: false, status: 401, json: async () => ({ error: "unauthorized" }) });
    await assert.rejects(mod.loadSprite("icons/test.dmi", new AbortController().signal), (err) => err?.status === 401);
    assert.equal(unauthorizedCalls, 1);
  } finally {
    dom.window.close();
    if (prevDoc) Object.defineProperty(globalThis, "document", prevDoc);
    else delete globalThis.document;
    if (prevFetch) Object.defineProperty(globalThis, "fetch", prevFetch);
    else delete globalThis.fetch;
  }
});
