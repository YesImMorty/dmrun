import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import { clampShare, defaultLayout, fitLayout, parseLayout, splitGame } from "../src/desk/layout.ts";
import { liveMessages } from "../src/desk/live-messages.ts";
import { liveQuestion } from "../src/world/live-ask.ts";
import { relationOf, samePath } from "../src/world/live-home.ts";
import { levelsOf, toLiveTile, toMapZ } from "../src/world/live-space.ts";

const require = createRequire(new URL("../../client/package.json", import.meta.url));
const esbuild = require("esbuild");
const { JSDOM } = require("jsdom");

const FILE = "maps/station.dmm";
const wall = [{ path: "/turf/closed/wall", vars: [] }, { path: "/area/space", vars: [] }];
const glass = [{ path: "/turf/closed/glass", vars: [] }, { path: "/area/space", vars: [] }];

test("a tile of the map is found in the game and back", () => {
  const space = { maxX: 100, maxY: 80, maxZ: 5, stationZ: [2, 3] }, map = { isLiveSnapshot: false, liveOriginX: 1, liveOriginY: 1 };
  assert.deepEqual(toLiveTile(space, map, 4, 7, 2), { x: 4, y: 7, z: 3 });
  assert.deepEqual(toLiveTile(space, map, 400, 0, 9), { x: 100, y: 1, z: 3 });
  assert.equal(toMapZ(space, map, 3, 1), 2);
  const pulled = { isLiveSnapshot: true, liveZ: 5, liveOriginX: 21, liveOriginY: 31 };
  assert.deepEqual(toLiveTile(space, pulled, 1, 2, 1), { x: 21, y: 32, z: 5 });
  assert.deepEqual(toLiveTile({ maxX: 0, maxY: 0, maxZ: 0, stationZ: [] }, map, 300, 300, 2), { x: 300, y: 300, z: 2 });
  const names = levelsOf(space, [], (z) => `Station ${z}`);
  assert.deepEqual(names.map(({ name }) => name), ["Z1", "Station 2", "Station 3", "Z4", "Z5"]);
});

test("a map belongs to the game only when the server names it", () => {
  assert.ok(samePath(FILE, "./maps\\Station.dmm"));
  assert.ok(samePath("/srv/game/" + FILE, FILE));
  assert.ok(!samePath("other/station.dmm", FILE));
  assert.ok(!samePath("station.dmm", FILE));
  assert.equal(relationOf([FILE], { path: FILE }, false), "same");
  assert.equal(relationOf([FILE], { path: "maps/other.dmm" }, false), "other");
  assert.equal(relationOf([FILE], { path: null }, false), "other");
  assert.equal(relationOf([], { path: FILE }, false), "unknown");
  assert.equal(relationOf([FILE], { isLiveSnapshot: true }, true), "same");
  assert.equal(relationOf([FILE], { isLiveSnapshot: true }, false), "unknown");
});

test("questions name what would be lost and stay away when nothing is", () => {
  const facts = { managed: false, paused: false, lost: false, name: "Main", players: 0, unpushed: 0, checkpoints: 0, object: "" };
  const lines = (question, more) => liveQuestion(question, { ...facts, ...more })?.body.map(([key]) => key);
  assert.equal(lines({ do: "end" }), undefined);
  assert.equal(lines({ do: "end" }, { managed: true, paused: true }), undefined);
  assert.deepEqual(lines({ do: "end" }, { unpushed: 2 }), ["endUnpushed", "endKeeps"]);
  assert.deepEqual(lines({ do: "end" }, { paused: true }), ["endResumes", "endKeeps"]);
  assert.deepEqual(lines({ do: "end" }, { paused: true, lost: true }), ["endFrozen", "endKeeps"]);
  assert.deepEqual(lines({ do: "end" }, { managed: true, players: 1, checkpoints: 1, unpushed: 1 }), ["endUnpushed", "endCheckpoints", "endPlayers"]);
  assert.deepEqual(lines({ do: "replace" }, { managed: true }), ["endStops"]);
  assert.deepEqual(lines({ do: "replace" }), ["endKeeps"]);
  for (const question of [{ do: "pause" }, { do: "step", ticks: 10 }, { do: "rewind", name: "a" }, { do: "delete", id: "7" }]) {
    assert.ok(liveQuestion(question, facts)?.danger, question.do);
  }
  assert.equal(liveQuestion({ do: "push", map: "a", game: "b", tiles: 1 }, facts).title[0], "askPushOther");
  assert.equal(liveQuestion({ do: "push", map: "a", game: "", tiles: 1 }, facts).title[0], "askPushUnknown");
});

test("the game view goes under the map in a narrow window and docks give way first", () => {
  assert.deepEqual(splitGame(1000, 700, .5), { stacked: false, size: 500 });
  assert.deepEqual(splitGame(500, 700, .5), { stacked: true, size: 350 });
  assert.equal(splitGame(700, 700, .8).size, 400);
  assert.equal(splitGame(700, 700, .2).size, 290);
  assert.equal(clampShare("wide"), .5);
  const layout = parseLayout('{"gameView":false,"gameShare":7,"rightTab":"live"}');
  assert.deepEqual([layout.gameView, layout.gameShare, layout.rightTab], [false, .8, "live"]);
  const wide = { ...defaultLayout(), left: 400, right: 500 }, alone = fitLayout(wide, 1400, 800), beside = fitLayout(wide, 1400, 800, 300);
  assert.equal(alone.left + alone.right, 900);
  assert.equal(beside.left + beside.right, 1400 - 420 - 300);
});

test("live mode has every text in all languages and no text is missing", async () => {
  const rows = liveMessages.trim().split("\n").map((line) => line.split("|")), keys = new Set(rows.map(([key]) => key));
  assert.equal(keys.size, rows.length);
  for (const row of rows) {
    assert.equal(row.length, 8, row[0]);
    assert.ok(row.every((cell) => cell.trim()), row[0]);
    assert.equal(new Set(row.slice(1).map((cell) => (cell.match(/\{\w+\}/g) ?? []).sort().join())).size, 1, row[0]);
  }
  const names = ["desk-live", "desk-live-game", "desk-live-panel", "live-session", "live-frame", "live-pull", "live-ask", "live-pull-preview"];
  const sources = await Promise.all(names.map((name) => readFile(new URL(`../src/world/${name}.ts`, import.meta.url), "utf8")));
  const used = sources.flatMap((text) => [
    ...[...text.matchAll(/"(lv_\w+)"/g)].map(([, key]) => key),
    ...[...text.matchAll(/(?:view|live)\.text\("(\w+)"/g)].map(([, key]) => "lv_" + key),
    ...[...text.matchAll(/\["((?:end|ask)\w+)"/g)].map(([, key]) => "lv_" + key),
  ]).filter((key) => key !== "lv_");
  assert.ok(used.length > 90);
  for (const key of used) assert.ok(keys.has(key), key);
});

test("what the game does not have yet survives a save, an undo and an edit during a push", async () => {
  await withLive(({ MapDocument, LivePending, pushParts }) => {
    const doc = MapDocument.createBlank(8, 8), pending = new LivePending(doc);
    doc.setTileStack(2, 3, wall);
    doc.setTileStack(4, 3, wall);
    pending.update();
    assert.equal(pending.count, 2);
    const sent = pending.edits();
    doc.setTileStack(2, 3, glass);
    pending.pushed(sent);
    assert.deepEqual(pending.edits().map(({ x, y }) => [x, y]), [[2, 3]]);
    pending.pushed(pending.edits());
    assert.equal(pending.count, 0);
    doc.markSaved("sha");
    pending.update();
    assert.equal(pending.count, 0);
    doc.undo();
    doc.undo();
    pending.update();
    assert.deepEqual(pending.edits().map(({ x, y }) => [x, y]).sort(), [[2, 3], [4, 3]]);

    pending.pushed(pending.edits());
    const again = new LivePending(doc, JSON.parse(JSON.stringify(pending.note())));
    assert.equal(again.count, 0);
    pending.save("before");
    doc.setTileStack(5, 5, wall);
    pending.update();
    pending.pushed(pending.edits());
    assert.equal(pending.count, 0);
    pending.rewind("before");
    assert.deepEqual(pending.edits().map(({ x, y }) => [x, y]), [[5, 5]]);
    pending.pulled({ x: 5, y: 5, z: 1, width: 1, height: 1 });
    assert.equal(pending.count, 0);

    const edits = Array.from({ length: 10 }, (_, i) => ({ x: i + 1, y: 1, z: 1, stack: wall }));
    assert.deepEqual(pushParts(edits, 4).map((part) => part.length), [4, 4, 2]);
    assert.ok(pushParts(edits, 4096, 250).length > 3);
    assert.deepEqual(pushParts(edits, 4, 1).flat(), edits);
    assert.deepEqual(pushParts([]), []);
  });
});

test("a push goes to the map of the game, another map asks every time and an unknown one once", async () => {
  await withLive(async (kit) => {
    const mine = kit.map(FILE), other = kit.map("maps/other.dmm"), live = kit.open(mine);
    await kit.attach({ ...ready, current_map: { name: "station", map_files: [FILE] } });
    mine.setTileStack(2, 2, wall);
    live.documentChanged();
    await live.push();
    assert.deepEqual(kit.asked, []);
    assert.equal(kit.sent("patch").length, 1);
    assert.deepEqual(kit.sent("patch")[0].edits.map(({ x, y, z }) => [x, y, z]), [[2, 2, 1]]);
    assert.equal(live.missingTiles, 0);

    kit.show(other);
    other.setTileStack(3, 3, wall);
    live.documentChanged();
    assert.equal(live.marks(), undefined);
    kit.answer = false;
    await live.push();
    assert.equal(kit.sent("patch").length, 1);
    kit.answer = true;
    await live.push();
    assert.equal(kit.sent("patch").length, 2);
    other.setTileStack(3, 4, wall);
    live.documentChanged();
    await live.push();
    assert.equal(kit.asked.length, 3);

    kit.show(mine);
    assert.equal(live.live.sessionId, "one");
    assert.equal(kit.sent("stop").length, 0);

    kit.server.status = { ...ready, current_map: {} };
    await live.live.fetchStatus(true);
    for (const y of [5, 6]) {
      mine.setTileStack(1, y, wall);
      live.documentChanged();
      await live.push();
    }
    assert.equal(kit.asked.length, 4);
    assert.equal(kit.sent("patch").length, 5);
  });
});

test("a server that others play on is not paused, left or replaced without a question", async () => {
  await withLive(async (kit) => {
    const doc = kit.map(FILE), live = kit.open(doc);
    await kit.attach({ ...ready, current_map: { map_files: [FILE] } });
    kit.answer = false;
    await live.live.togglePause();
    await live.live.step(10);
    await live.live.rewind("a");
    await live.live.deleteObject(7);
    doc.setTileStack(2, 2, wall);
    live.documentChanged();
    await live.live.stop();
    await live.live.attachInstance("two");
    assert.equal(kit.asked.length, 6);
    assert.deepEqual(kit.requests.filter(([method]) => method === "POST").map(([, path]) => path), ["start"]);
    assert.ok(live.live.ready);
  });
});

test("closing the editor keeps the session and what the game already has", async () => {
  await withLive(async (kit) => {
    const doc = kit.map(FILE), live = kit.open(doc);
    await kit.attach({ ...ready, current_map: { map_files: [FILE] } });
    doc.setTileStack(2, 2, wall);
    live.documentChanged();
    await live.push();
    kit.close();
    assert.equal(kit.sent("stop").length, 0);
    assert.equal(kit.takeLeftOpen(), true);
    assert.equal(kit.takeLeftOpen(), false);
    assert.doesNotMatch(JSON.stringify({ ...sessionStorage, ...localStorage }), /secret|"one"/);
    const again = kit.open(doc);
    await kit.settle();
    assert.equal(again.live.sessionId, "one");
    assert.equal(again.missingTiles, 0);
  });
});

test("the state is not made up before the server told it", async () => {
  await withLive(async (kit) => {
    const live = kit.open(kit.map(FILE));
    kit.server.start = { active: true, session_id: "one", mode: "attached", status: "ready" };
    kit.server.status = new Promise(() => {});
    void live.live.attachAddress("http://127.0.0.1:1", "secret");
    await kit.settle();
    assert.equal(live.stateText, "lv_attaching");
    assert.equal(live.tone, "warn");
    assert.equal(document.body.textContent.includes("secret"), false);
  });
});

test("switching maps or save-merged at identical coordinates refreshes live panel and re-inspects tile", async () => {
  await withLive(async (kit) => {
    const mine = kit.map(FILE, 128, 128), other = kit.map("maps/other.dmm", 128, 128), merged = kit.map(null, 128, 128);
    kit.selectedTile = { x: 128, y: 128 };
    let tileCalls = 0;
    kit.server.vvTile = () => {
      tileCalls++;
      return { atoms: [{ id: 42, name: "Chair", path: "/obj/structure/chair", kind: "obj" }] };
    };
    kit.server.vvObj = () => ({ id: "42", path: "/obj/structure/chair", kind: "obj", vars: [] });
    const live = kit.open(mine);
    await kit.attach({ ...ready, current_map: { name: "station", map_files: [FILE] } });
    assert.equal(tileCalls, 1);
    assert.equal(live.live.atoms.length, 1);
    assert.doesNotMatch(live.panel.root.textContent, /lv_otherMap/);

    // Switch to another map with the exact same (128, 128, 1) coordinates
    kit.show(other);
    live.live.selectTile({ x: 128, y: 128 });
    live.documentChanged();
    await kit.settle();
    assert.equal(tileCalls, 1);
    assert.equal(live.live.atoms.length, 0);
    assert.match(live.panel.root.textContent, /lv_otherMap/);

    // Switch back to the server's map at the exact same (128, 128, 1) coordinates
    kit.show(mine);
    live.live.selectTile({ x: 128, y: 128 });
    live.documentChanged();
    await kit.settle();
    assert.equal(tileCalls, 2);
    assert.equal(live.live.atoms.length, 1);
    assert.doesNotMatch(live.panel.root.textContent, /lv_otherMap/);

    // Same document changing path via save-merged at identical (128, 128, 1) coordinates
    kit.show(merged);
    live.live.selectTile({ x: 128, y: 128 });
    live.documentChanged();
    await kit.settle();
    assert.equal(live.live.atoms.length, 0);
    assert.match(live.panel.root.textContent, /lv_otherMap/);
    merged.path = FILE;
    live.documentChanged();
    await kit.settle();
    assert.equal(tileCalls, 3);
    assert.equal(live.live.atoms.length, 1);
    assert.doesNotMatch(live.panel.root.textContent, /lv_otherMap/);
  });
});

test("forgetLive clears live-edits storage and resets liveLeftOpen before or after editor close", async () => {
  await withLive(async (kit) => {
    const doc = kit.map(FILE), live = kit.open(doc);
    await kit.attach({ ...ready, current_map: { map_files: [FILE] } });
    doc.setTileStack(2, 2, wall);
    live.documentChanged();
    await live.push();
    // Simulate sign-out order: forgetLive() runs BEFORE editor abort
    kit.forgetLive();
    kit.close();
    assert.equal(kit.takeLeftOpen(), false);
    assert.equal(sessionStorage.getItem("dmrun-studio-live-edits"), null);

    // Also verify forgetLive() after editor already closed resets liveLeftOpen and storage
    const live2 = kit.open(doc);
    await kit.settle();
    doc.setTileStack(3, 3, wall);
    live2.documentChanged();
    await live2.push();
    kit.close();
    assert.ok(sessionStorage.getItem("dmrun-studio-live-edits"));
    kit.forgetLive();
    assert.equal(kit.takeLeftOpen(), false);
    assert.equal(sessionStorage.getItem("dmrun-studio-live-edits"), null);
  });
});

const ready = { active: true, session_id: "one", mode: "attached", status: "running", paused: false, tick: 9, http_url: "http://127.0.0.1:1/" };

async function withLive(run) {
  const dom = new JSDOM("<!doctype html><body></body>", { url: "http://127.0.0.1:2/", pretendToBeVisual: true }), { window } = dom;
  window.HTMLCanvasElement.prototype.getContext = () => null;
  const names = ["window", "document", "HTMLElement", "Node", "CustomEvent", "Event", "AbortController", "AbortSignal", "location", "sessionStorage", "localStorage", "requestAnimationFrame"];
  const before = new Map(names.map((name) => [name, Object.getOwnPropertyDescriptor(globalThis, name)]));
  const values = { ...Object.fromEntries(names.map((name) => [name, window[name]])), window, document: window.document };
  for (const name of names) Object.defineProperty(globalThis, name, { value: values[name], configurable: true, writable: true });
  let close = () => {};
  try {
    const kit = liveKit(window, await load(window, (path, options) => answer(kit, path, options), () => kit));
    close = () => kit.close();
    await run(kit);
  } finally {
    close();
    window.close();
    for (const [name, was] of before) was ? Object.defineProperty(globalThis, name, was) : delete globalThis[name];
  }
}

async function answer(kit, path, { method = "GET", body } = {}) {
  const name = path.replace("atelier/live/", "");
  kit.requests.push([method, name, body]);
  if (name === "status") return kit.server.status;
  if (name === "start") return kit.server.start ?? kit.server.status;
  if (name === "clients") return { clients: [{ ckey: "someone", key: "Someone" }] };
  if (name === "vv/tile" && kit.server.vvTile) return kit.server.vvTile();
  if (name === "vv/obj" && kit.server.vvObj) return kit.server.vvObj();
  return {};
}

function liveKit(window, modules) {
  let controller, shown, maps = [];
  const kit = {
    ...modules, requests: [], asked: [], answer: true, selectedTile: null, server: { status: { active: false, status: "idle" } },
    sent: (name) => kit.requests.filter(([method, path]) => method === "POST" && path === name).map(([, , body]) => body),
    settle: () => new Promise((done) => setTimeout(done, 20)),
    map(path, w = 8, h = 8) {
      const doc = modules.MapDocument.createBlank(w, h);
      doc.path = path;
      maps.push(doc);
      return doc;
    },
    show(doc) {
      shown = doc;
    },
    open(doc) {
      shown = doc;
      controller = new window.AbortController();
      const { signal } = controller, nothing = () => {};
      const session = new modules.LiveSession({
        getDoc: () => shown, getIndex: nothing, getActiveBrush: () => ({ path: "/obj", vars: [] }), getSelectedTile: () => kit.selectedTile, getSelectionRect: () => null,
        getViewportCaptureBounds: () => ({ x: 1, y: 1, z: 1, width: 1, height: 1 }), onDocMutated: nothing, onStateChanged: nothing, onRequestVvFocus: nothing,
      }, signal);
      const layout = { ...defaultLayout(), gameView: false };
      kit.live = new modules.DeskLive({
        live: session, signal, tr: (key) => key, atlas: { resolveVisual: () => undefined, getSprite: () => undefined, getTypeThumbnail: () => undefined, watch: () => () => {} },
        inspector: { defaultsFor: async () => () => ({}) },
        isOpen: (one) => maps.includes(one), maps: () => [],
        parts: { goLive: document.createElement("button") },
        state: () => ({ doc: shown, camera: { x: 1, y: 1 }, brush: { path: "/obj", vars: [] }, selection: null, tile: kit.selectedTile }),
        act: { redraw: nothing, goLive: nothing, setBrush: nothing }, desk: { layout, saveLayout: (part) => Object.assign(layout, part), fit: nothing, changed: nothing },
      }, nothing);
      return kit.live;
    },
    async attach(status) {
      await kit.settle();
      kit.server.status = status;
      await kit.live.live.attachAddress("http://127.0.0.1:1", "secret");
      await kit.live.live.fetchStatus(true);
      await kit.settle();
    },
    close: () => controller?.abort(),
  };
  return kit;
}

async function load(window, request, kit) {
  const el = (tag, cls = "", ...children) => {
    const node = document.createElement(tag);
    if (cls) node.className = cls;
    node.append(...children.flat().filter((child) => child != null && child !== false));
    return node;
  };
  const input = (value = "", type = "text") => Object.assign(document.createElement("input"), { value, type });
  const modal = (title, ...parts) => {
    const box = el("dialog", "", ...parts);
    Object.assign(box, { open: true, close: () => box.remove(), showModal() {} });
    kit().asked.push(title);
    queueMicrotask(() => box.querySelector(kit().answer ? "[data-confirm-ok]" : "[data-confirm-cancel]").click());
    return box;
  };
  const script = document.createElement("script");
  script.services = {
    el, input, modal, api: { request, demo: undefined }, t: (key) => key, toast() {}, addMessages() {}, withBridgeToken: (url) => url,
    btn: (label, onclick) => Object.assign(el("button", "", label), { onclick }),
    field: (key, control) => el("label", "", key, control), form: (key, fields) => el("form", "", ...fields),
    select: (options) => el("select", "", ...options.map(([value, text]) => Object.assign(el("option", "", text), { value }))),
  };
  Object.defineProperty(window.document, "currentScript", { value: script, configurable: true });
  const { outputFiles } = esbuild.buildSync({
    stdin: {
      contents: `
        export { DeskLive, forgetLive, takeLeftOpen } from "./desk-live";
        export { LivePending, pushParts } from "./live-pending";
        export { LiveSession } from "./live-session";
        export { MapDocument } from "./map-doc";
      `,
      resolveDir: fileURLToPath(new URL("../src/world/", import.meta.url)), loader: "ts",
    },
    bundle: true, write: false, format: "esm", target: "es2022",
  });
  const source = `${outputFiles[0].text}\n// ${Math.random()}`;
  return import("data:text/javascript;base64," + Buffer.from(source).toString("base64"));
}
