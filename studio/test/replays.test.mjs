import assert from "node:assert/strict";
import test from "node:test";
import { api, replayLinks } from "../src/api.ts";
import { demoTransport } from "../src/demo.ts";
import { byteSize, replaySummary, standbyKey } from "../src/replays.ts";
import { addMessages, setLanguage, t } from "../src/i18n.ts";
import { toolsMessages } from "../src/tools-messages.ts";

test("public archive links stay on the game origin and never inherit Studio credentials", () => {
  const game = "http://127.0.0.1:8380/";
  const links = replayLinks(game, {
    round_id: "42 / 雪?", download_url: "//other.invalid/file", watch_url: "javascript:alert(1)",
  });
  assert.equal(links.download, game + "api/replays/42%20%2F%20%E9%9B%AA%3F/file");
  assert.equal(links.watch, game + "?replay=42%20%2F%20%E9%9B%AA%3F");
  assert.deepEqual(replayLinks(game, { download_url: "/archive/file.dmrec", watch_url: "/?replay=42" }),
    { download: game + "archive/file.dmrec", watch: game + "?replay=42" });

  // Subpath-mounted public_url (e.g. https://host/play/) must preserve /play/ on watch & download links.
  const sub = "https://spacestation14cn.com/play";
  assert.deepEqual(replayLinks(sub, { id: "round-99", path: "/api/replays/round-99/file", watch_url: "/?replay=round-99" }), {
    download: "https://spacestation14cn.com/play/api/replays/round-99/file",
    watch: "https://spacestation14cn.com/play/?replay=round-99",
  });
  assert.deepEqual(replayLinks(sub + "/", { id: "round-99" }), {
    download: "https://spacestation14cn.com/play/api/replays/round-99/file",
    watch: "https://spacestation14cn.com/play/?replay=round-99",
  });
});

test("archive metadata handles partial recordings and long rounds", () => {
  assert.equal(replaySummary({ map_name: "Ice", duration_ms: 3905000, size_bytes: 1048576 }),
    "Ice · 65:05 · 1.0 MiB");
  assert.equal(replaySummary({ world_name: "World", size_bytes: 0 }), "World · 0 B");
  assert.equal(replaySummary({ id: "42", header: { map_name: "Delta" }, duration_ms: 31000,
    byte_len: 2048 }), "Delta · 0:31 · 2.0 KiB");
  assert.equal(byteSize(1024), "1.0 KiB");
  assert.equal(standbyKey(), "missing");
  assert.equal(standbyKey({ next_round_standby: { state: "warming" } }), "warming");
  assert.equal(standbyKey({ next_round_standby: false }), "idle");
  assert.deepEqual([0, 1, 2, 3].map(warm_standby_state => standbyKey({ warm_standby_state })),
    ["idle", "warming", "snapshotReady", "liveReady"]);
  addMessages(toolsMessages);
  setLanguage("zh");
  assert.equal(t("verifyReplay"), "验证确定性");
  setLanguage("en");
  assert.equal(t("warmNext"), "Prewarm Next Round");
});

test("offline replay actions are scoped to a single running instance", () => {
  const call = (path, body) => demoTransport(path, { method: body ? "POST" : "GET", body });
  const base = "instances/nova-sector/";
  const other = call("instances", { name: "second" });
  call(base + "prewarm-next-round", {});
  call(base + "replay/start", {});
  assert.equal(call(base + "replay/status").recording, true);
  assert.equal(call("instances/" + other.id + "/replay/status").recording, false);
  assert.equal(standbyKey(call("instances")[0].runtime.telemetry.raw_status), "ready");
  call(base + "replay/stop", {});
  assert.equal(call(base + "replay/status").recording, false);
  assert.equal(call(base + "replays")[0].round_id, call("dev/replays")[0].round_id);
});

test("determinism failures keep stdout, stderr and the workspace-relative path", async (ctx) => {
  const path = "data/replays/round 1.dmreplay";
  ctx.mock.method(globalThis, "fetch", async (url, init) => {
    assert.equal(url, "/api/v1/dev/replays/verify");
    assert.equal(init.method, "POST");
    assert.deepEqual(JSON.parse(init.body), { path });
    return Response.json({ ok: false, passed: false, stdout: "booted", stderr: "tick 31", exit_code: 1 });
  });
  const result = await api.request("dev/replays/verify", { method: "POST", body: { path }, allowFailure: true });
  assert.equal(result.passed, false);
  assert.equal(result.stderr, "tick 31");
  assert.equal(result.stdout, "booted");
});
