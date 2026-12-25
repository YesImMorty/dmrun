import { studioPath } from "../src/paths.ts";
import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { gzipSync } from "node:zlib";
import { browserLanguage, DICT, matchLanguage, normalizeLanguage, setLanguage, t } from "../src/i18n.ts";
import { api, buildApiUrl, buildAtelierImageUrl, buildSseUrl, HttpError, withBridgeToken } from "../src/api.ts";
import {
  bresenhamLine,
  computeLineDiff,
  dirOrderForCount,
  dmiAnimationSequence,
  dmiSlotIndex,
  dmiSlotRect,
  dmmPixelToTile,
  dmmTileToPercent,
  floodFillRGBA,
  UndoStack,
} from "../src/pixel-core.ts";
import { readCell, repack, writeCell } from "../src/sheet.ts";

test("Chinese and English have identical non-empty keys and interpolation parameters", () => {
  assert.deepEqual(Object.keys(DICT.zh).sort(), Object.keys(DICT.en).sort());
  for (const [key, zh] of Object.entries(DICT.zh)) {
    assert.ok(zh.trim() && DICT.en[key].trim(), key);
    assert.deepEqual(zh.match(/\{\w+\}/g)?.sort(), DICT.en[key].match(/\{\w+\}/g)?.sort(), key);
  }
  setLanguage("en");
  assert.equal(t("backup", { path: "config.txt.bak" }), "Backup written to config.txt.bak");
  setLanguage("zh");
  assert.equal(t("overview"), "生态总览");
});
test("browser language picks the first supported locale and leaves unknown ones to the caller", () => {
  assert.equal(browserLanguage({ languages: ["de-DE", "ru-RU", "en-US"], language: "de-DE" }), "ru");
  assert.equal(browserLanguage({ languages: [], language: "en-GB" }), "en");
  assert.equal(browserLanguage({ languages: ["zh-TW"] }), "zh-Hant");
  assert.equal(browserLanguage({ languages: ["de", "fr"], language: "de" }), undefined);
  assert.equal(browserLanguage({}), undefined);
  for (const tag of ["est", "kok-IN", "jav", "zha", "kri", "rup"]) {
    assert.equal(browserLanguage({ languages: [tag, "en-US"] }), "en", tag);
    assert.equal(matchLanguage(tag), undefined, tag);
    assert.equal(normalizeLanguage(tag, "en"), "en", tag);
  }
  assert.equal(matchLanguage(/** @type {any} */ (42)), undefined);
  assert.equal(matchLanguage(/** @type {any} */ ({})), undefined);
  assert.equal(matchLanguage(null), undefined);
});
test("Russian keeps the interpolation parameters of English", () => {
  for (const [key, en] of Object.entries(DICT.en)) {
    assert.deepEqual(DICT.ru[key].match(/\{\w+\}/g)?.sort(), en.match(/\{\w+\}/g)?.sort(), key);
  }
});
test("four-connected fill observes boundaries, alpha and same-color no-op", () => {
  const pixels = new Uint8ClampedArray(3 * 3 * 4);
  for (const p of [1, 3, 5, 7]) pixels[p * 4 + 3] = 255;
  const red = [255, 0, 0, 255];
  assert.equal(floodFillRGBA(pixels, 3, 3, 1, 1, red), 1);
  assert.equal(floodFillRGBA(pixels, 3, 3, 1, 1, red), 0);
  assert.equal(floodFillRGBA(pixels, 3, 3, -1, 0, red), 0);
  assert.equal(pixels[0], 0);
  const open = new Uint8ClampedArray(4 * 7 * 4);
  assert.equal(floodFillRGBA(open, 4, 7, 0, 6, red), 28);
  assert.deepEqual([...open.slice(-4)], red);
});
test("Bresenham includes both endpoints and visits contiguous cells in every octant", () => {
  for (const [x, y] of [[8, 3], [-8, 3], [3, 8], [-3, -8], [3, -8], [0, 7], [8, 0], [0, 0]]) {
    const points = bresenhamLine(0, 0, x, y);
    assert.deepEqual(points[0], [0, 0]);
    assert.deepEqual(points.at(-1), [x, y]);
    assert.equal(points.length, 1 + Math.max(Math.abs(x), Math.abs(y)));
    points.slice(1).forEach(([a, b], i) =>
      assert.equal(Math.max(Math.abs(a - points[i][0]), Math.abs(b - points[i][1])), 1)
    );
  }
});
test("undo and redo exchange snapshots, cap at 30, and invalidate an abandoned branch", () => {
  const history = new UndoStack();
  assert.equal(history.undo(0), undefined);
  let value = 0;
  for (; value < 40; value++) history.push(value);
  for (let i = 0; i < 30; i++) value = history.undo(value);
  assert.equal(value, 10);
  assert.equal(history.undo(value), undefined);
  for (let i = 0; i < 30; i++) value = history.redo(value);
  assert.equal(value, 40);
  assert.equal(history.redo(value), undefined);
  value = history.undo(value);
  history.push(value);
  assert.equal(history.redo(99), undefined);
});
test("DMI direction, slot geometry and decisecond animation scheduling", () => {
  assert.deepEqual(dirOrderForCount(1), [2]);
  assert.deepEqual(dirOrderForCount(4), [2, 1, 4, 8]);
  assert.deepEqual(dirOrderForCount(8), [2, 1, 4, 8, 6, 10, 5, 9]);
  assert.equal(dmiSlotIndex(5, 4, 3, 2), 16);
  assert.deepEqual(dmiSlotRect(16, 5, 32, 16), { x: 32, y: 48, width: 32, height: 16 });
  const delays = [2, .5, 3];
  assert.deepEqual(dmiAnimationSequence(3, delays, false), [{ frame: 0, ms: 200 }, {
    frame: 1,
    ms: 50,
  }, { frame: 2, ms: 300 }]);
  assert.deepEqual(dmiAnimationSequence(3, delays, true).map((v) => v.frame), [0, 1, 2, 1]);
  assert.deepEqual(dmiAnimationSequence(1, [], true), [{ frame: 0, ms: 100 }]);
});
test("sheet repacking preserves unrelated frames, directions, state metadata and alpha", () => {
  const state = (name, dirs, frames, first_slot) => ({
    name,
    dirs,
    frames,
    first_slot,
    rewind: true,
    delays: [1, 2, 3],
    movement: true,
    loop_count: 3,
    hotspot: [2, 1],
  });
  const sheet = {
    path: "test.dmi",
    width: 2,
    height: 1,
    cols: 5,
    rows: 3,
    sheet_width: 10,
    sheet_height: 3,
    states: [state("walk", 4, 3, 0), state("idle", 1, 1, 12)],
  };
  const pixels = { width: 10, height: 3, data: new Uint8ClampedArray(120) };
  for (let i = 0; i < 13; i++) {
    writeCell(sheet, pixels, i, {
      width: 2,
      height: 1,
      data: Uint8ClampedArray.from([i, 2, 3, 120, i, 4, 5, 0]),
    });
  }
  const states = structuredClone(sheet.states);
  states[0].frames = 2;
  states[0].dirs = 8;
  const next = repack(sheet, pixels, states, { state: 0, frame: 1 });
  assert.equal(next.sheet.states[1].first_slot, 16);
  for (const [slot, original] of [[0, 0], [3, 3], [8, 8], [11, 11], [16, 12]]) {
    assert.deepEqual(readCell(next.sheet, next.pixels, slot), readCell(sheet, pixels, original));
  }
  assert.ok(readCell(next.sheet, next.pixels, 4).data.every((v) => v === 0));
  assert.deepEqual(next.sheet.states[1].hotspot, [2, 1]);
});
test("DMM coordinates invert Y, clamp exact edges and round-trip through pin centers", () => {
  assert.deepEqual(dmmPixelToTile(0, 0, 21, 8), { x: 1, y: 8 });
  assert.deepEqual(dmmPixelToTile(1, 1, 21, 8), { x: 21, y: 1 });
  for (let x = 1; x <= 21; x++) {
    for (let y = 1; y <= 8; y++) {
      const p = dmmTileToPercent(x, y, 21, 8);
      assert.deepEqual(dmmPixelToTile(p.left / 100, p.top / 100, 21, 8), { x, y });
    }
  }
});
test("line diff preserves context, insertions, removals, blank lines and EOF changes", () => {
  const lines = computeLineDiff("a\nb\nc", "a\nx\nc\n");
  assert.deepEqual(lines.map((l) => l.kind), ["same", "remove", "add", "same", "add"]);
  for (
    const [before, after] of [["", ""], ["abc", ""], ["", "abc"], ["a\n\na", "b\na\n"], [
      "a\nb\nc",
      "b\nc",
    ]]
  ) {
    const diff = computeLineDiff(before, after);
    assert.equal(diff.filter((l) => l.kind !== "add").map((l) => l.text).join("\n"), before);
    assert.equal(diff.filter((l) => l.kind !== "remove").map((l) => l.text).join("\n"), after);
  }
});
test("URL builders encode path segments, query parameters and SSE/image tokens exactly once", () => {
  assert.equal(buildApiUrl("instances"), "/api/v1/instances");
  assert.equal(
    buildApiUrl("/api/v1/atelier/dmi/tree?q=old", { q: "图标 & +", limit: 0 }),
    "/api/v1/atelier/dmi/tree?q=%E5%9B%BE%E6%A0%87+%26+%2B&limit=0",
  );
  assert.equal(
    buildSseUrl("nova/test", "a&b="),
    "/api/v1/instances/nova%2Ftest/logs/stream?token=a%26b%3D",
  );
  assert.equal(
    buildAtelierImageUrl("A #/x.dmi", "a+b"),
    "/api/v1/atelier/dmi/image?path=A+%23%2Fx.dmi&token=a%2Bb",
  );
  assert.doesNotMatch(buildAtelierImageUrl("file.dmi"), /token=/);
});
test("transport uses Bearer authentication, unwraps records and reports a 401 before parsing", async (t) => {
  let unauthorized = 0;
  t.after(() => {
    api.token = "";
    api.onUnauthorized = () => {};
  });
  api.token = "test-token";
  api.onUnauthorized = () => unauthorized++;
  const mock = t.mock.method(globalThis, "fetch", async (url, init) => {
    assert.equal(url, "/api/v1/instances/demo");
    assert.equal(init.headers.Authorization, "Bearer test-token");
    assert.deepEqual(JSON.parse(init.body), { name: "test" });
    return Response.json({ ok: true, data: { instance: { name: "test" } } });
  });
  assert.deepEqual(
    await api.request("instances/demo", {
      method: "PUT",
      body: { name: "test" },
      wrap: "instance",
    }),
    { name: "test" },
  );
  mock.mock.mockImplementation(async () => new Response("Unauthorized", { status: 401 }));
  await assert.rejects(api.request("instances"), (e) => e instanceof HttpError && e.status === 401);
  assert.equal(unauthorized, 1);
  mock.mock.mockImplementation(async () =>
    Response.json(
      { ok: false, error: "preview_unavailable", detail: "atelier-preview exited (code 5): access denied" },
      { status: 503 },
    )
  );
  await assert.rejects(
    api.request("atelier/world", { method: "POST", body: { op: "load" } }),
    (e) =>
      e instanceof HttpError
      && e.status === 503
      && e.detail === "atelier-preview exited (code 5): access denied"
      && e.message.includes("preview_unavailable")
      && e.message.includes("access denied"),
  );
});
test("embedded UI bridge token propagates via X-DMRun-Token header and dmrun_tok query without colliding with Bearer", async (t) => {
  t.after(() => {
    api.token = "";
    api.bridgeToken = "";
  });
  api.token = "studio-upstream-tok";
  api.bridgeToken = "bridge-tok-42";
  assert.equal(
    buildSseUrl("alpha", "studio-upstream-tok"),
    "/api/v1/instances/alpha/logs/stream?token=studio-upstream-tok&dmrun_tok=bridge-tok-42",
  );
  assert.equal(
    buildAtelierImageUrl("icons/mob.dmi"),
    "/api/v1/atelier/dmi/image?path=icons%2Fmob.dmi&dmrun_tok=bridge-tok-42",
  );
  assert.equal(
    withBridgeToken("./assets/persona-atelier.svg"),
    "./assets/persona-atelier.svg?dmrun_tok=bridge-tok-42",
  );
  t.mock.method(globalThis, "fetch", async (_url, init) => {
    assert.equal(init.headers.Authorization, "Bearer studio-upstream-tok");
    assert.equal(init.headers["X-DMRun-Token"], "bridge-tok-42");
    assert.equal(init.credentials, "same-origin");
    return Response.json({ ok: true, data: { mode: "embed" } });
  });
  assert.deepEqual(await api.request("studio/info"), { mode: "embed" });
});
test("distribution is self-contained, preserves artwork, and meets the 124 KiB application budget", async () => {
  const read = (path) => readFile(new URL("../" + path, import.meta.url));
  const [html, js, css] = await Promise.all(
    ["index.html", "app.js", "app.css"].map((p) => read("dist/" + p)),
  );
  assert.match(html.toString(), /src="\.\/app\.js(\?v=[0-9a-f]+)?"/);
  assert.match(html.toString(), /href="\.\/app\.css(\?v=[0-9a-f]+)?"/);
  assert.match(css.toString(), /url\(\.\/assets\/hero-orbital-blueprint\.png\)/);
  assert.ok(js.length && css.length);
  assert.ok(js.length + css.length <= 124 * 1024);
  const tools = (await read("dist/tools.js")).toString();
  for (const selector of [".pixel-board", ".gags-stage", ".map-pins"]) {
    assert.ok(!css.includes(selector) && tools.includes(selector), `load ${selector} with workbench`);
  }
  assert.ok(gzipSync(js).length + gzipSync(css).length < 46 * 1024);
  for (
    const f of [
      "dmrun-studio-mark.svg",
      "hero-orbital-blueprint.png",
      "persona-operator.svg",
      "persona-developer.svg",
      "persona-atelier.svg",
    ]
  ) {
    const bytes = await read("dist/assets/" + f);
    assert.ok(bytes.length);
    assert.deepEqual(bytes, await read("assets/" + f));
  }
});

test("offline operator actions retain independent instance settings, PRs, revisions and config files", async () => {
  const { demoTransport: call } = await import("../src/demo.ts");
  const { id } = call("instances", {
    method: "POST",
    body: { name: "Test station", http_port: 8471 },
  });
  const op = (route, method = "GET", body, query) =>
    call("instances/" + id + route, { method, body, query });
  op("/start", "POST");
  op("/deploy-round-end", "POST");
  op("/test-merges", "POST", { pr_number: 82, enabled: true, title: "Lighting" });
  const sync = op("/git/sync", "POST");
  assert.ok(sync.previous_commit && sync.commit !== sync.previous_commit);
  assert.equal(op("/git/rollback", "POST").commit, sync.previous_commit);
  const instance = call("instances", {}).find((i) => i.id === id);
  assert.equal(instance.runtime.state, "running");
  assert.equal(instance.runtime.pending_deploy, true);
  assert.equal(instance.test_merges[0].last_status, "merged");
  const path = "config/config.txt", raw = "SERVERNAME Fixture\n";
  const saved = op("/configs/file", "PUT", { path, raw });
  assert.ok(saved.backup_path.endsWith(".bak"));
  assert.equal(op("/configs/file", "GET", undefined, { path }).raw, raw);
  assert.notEqual(call("instances/nova-sector/configs/file", { query: { path } }).raw, raw);
  op("/stop", "POST");
  const old = op("").runtime.git_commit;
  op("/deploy","POST",{mode:"manual"});
  assert.equal(op("").runtime.state,"stopped");
  assert.equal(op("").runtime.deployment.phase,"prepared_offline");
  op("/cancel-deploy","POST");
  assert.equal(op("").runtime.deployment.phase,"cancelled");
  assert.equal(op("").runtime.git_commit,old);
  op("/deploy","POST",{mode:"manual"});
  const candidate=op("").runtime.deployment.candidate_commit;
  assert.ok(candidate);
  op("/start","POST");
  assert.equal(op("").runtime.git_commit,candidate);
  assert.equal(op("").runtime.previous_commit,old);
  assert.equal(op("").runtime.deployment.phase,"active");
  assert.equal(op("").runtime.state,"running");
  op("", "DELETE");
  assert.ok(!call("instances", {}).some((i) => i.id === id));
});

test("Studio handles drive, UNC, verbatim and project paths without changing Git URLs", () => {
  assert.equal(studioPath(String.raw` C:\Game Files\第一站\maps//deck.dmm `), "C:/Game Files/第一站/maps/deck.dmm");
  assert.equal(studioPath(String.raw`\\?\D:\code\game.dme`), "D:/code/game.dme");
  assert.equal(studioPath(String.raw`\\?\UNC\host\share\maps`), "//host/share/maps");
  assert.equal(studioPath(String.raw`\\host\share\file.dm`), "//host/share/file.dm");
  assert.equal(studioPath("/home/me//server"), "/home/me/server");
  assert.equal(studioPath("https://example.org/a//b.git"), "https://example.org/a//b.git");
  assert.equal(buildAtelierImageUrl(String.raw`icons\wall.dmi`), "/api/v1/atelier/dmi/image?path=icons%2Fwall.dmi");
});
