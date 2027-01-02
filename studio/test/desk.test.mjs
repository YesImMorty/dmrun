import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import { keyLabel, KEY_PRESETS, parseKeys, strongCommand } from "../src/desk/keys.ts";
import { clampSize, defaultLayout, fitLayout, LIMITS, NARROW_RIGHT_FOLD, parseLayout } from "../src/desk/layout.ts";
import { deskMessages } from "../src/desk/messages.ts";
import { serverMessages } from "../src/desk/server-messages.ts";
import { TabList, tabView, viewTab } from "../src/desk/tabs.ts";
import { dmText, readText } from "../src/world/dm-text.ts";

const require = createRequire(new URL("../../client/package.json", import.meta.url));
const esbuild = require("esbuild");
const { JSDOM } = require("jsdom");

const file = (path) => readFile(new URL(path, import.meta.url), "utf8");
const press = (code, key, mods = {}) =>
  strongCommand({ code, key, ctrlKey: false, metaKey: false, shiftKey: false, altKey: false, ...mods });

test("Studio links, focus and white primary labels keep 4.5:1 contrast in both themes", async () => {
  const css = await file("../src/desk/colors.css");
  const luminance = (hex) => {
    const [r, g, b] = hex.slice(1).match(/../g).map((pair) => {
      const s = parseInt(pair, 16) / 255;
      return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
    });
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  };
  const check = (fg, bg) => {
    const [low, high] = [luminance(fg), luminance(bg)].sort((a, b) => a - b);
    assert.ok((high + 0.05) / (low + 0.05) >= 4.5, fg + " on " + bg);
  };
  for (const theme of ["dark", "light"]) {
    const { window } = new JSDOM(`<html data-style="flat" data-theme="${theme}"><style>${css}</style></html>`);
    const style = window.getComputedStyle(window.document.documentElement);
    const color = (key) => style.getPropertyValue("--" + key).trim();
    const dark = theme === "dark";
    assert.equal(color("focus"), dark ? "#8fb4ff" : "#2459bd");
    assert.equal(color("accent"), dark ? "#2b67d5" : "#2459bd");
    assert.equal(color("accent-h"), dark ? "#2459bd" : "#1d4ca5");
    for (const surface of ["panel", "gap", "rowsel"]) check(color("focus"), color(surface));
    for (const fill of ["accent", "accent-h"]) check("#ffffff", color(fill));
    window.close();
  }
});

test("Studio is unified on the flat desk shell with no legacy style switcher", async () => {
  const [html, main, css] = await Promise.all([file("../dist/index.html"), file("../src/main.ts"), file("../dist/desk.css")]);
  assert.match(html, /data-style="flat"/);
  assert.match(html, /href="\.\/desk\.css(\?v=[0-9a-f]+)?"/);
  assert.match(main, /desk = \(await loadDesk\(\)\)\.open\(app\)/);
  assert.doesNotMatch(main, /styleSelect|styleField|setFlat|styleDefault/);
  assert.equal(main.match(/loadDesk\(\)/g).length, 1);
  const plain = css.replace(/\/\*[\s\S]*?\*\//g, "").replace(/@container[^{]*\{/g, "").replace(/"[^"]*"/g, '""');
  const selectors = [...plain.matchAll(/([^{}]+)\{[^{}]*\}/g)].map((match) => match[1].trim()).filter(Boolean);
  assert.ok(selectors.length > 200);
  for (const selector of selectors) {
    assert.ok(selector.startsWith(":root[data-style=flat]") || selector.startsWith(":is(:root[data-style=flat]"), selector);
  }
});

test("a saved layout comes back and damaged values fall back to the default", () => {
  const layout = { ...defaultLayout(), left: 300, bottom: 180, rightOpen: false, list: "search", leftTab: "files", sections: { placement: false } };
  assert.deepEqual(parseLayout(JSON.stringify(layout)), layout);
  for (const raw of [null, undefined, "", "null", "7", "{", "[]"]) assert.deepEqual(parseLayout(raw), defaultLayout(), String(raw));
  const odd = parseLayout('{"left":9999,"right":"wide","bottom":-4,"leftOpen":1,"list":"other","leftTab":"other","sections":{"a":"yes","b":true}}');
  assert.equal(odd.left, LIMITS.left[1]);
  assert.equal(odd.right, defaultLayout().right);
  assert.equal(odd.bottom, LIMITS.bottom[0]);
  assert.equal(odd.leftOpen, true);
  assert.equal(odd.list, null);
  assert.equal(odd.leftTab, "types");
  assert.deepEqual(odd.sections, { b: true });

  // Narrow viewports (< 768px) fold the right inspector dock by default unless explicitly saved open.
  assert.equal(defaultLayout(NARROW_RIGHT_FOLD - 1).rightOpen, false);
  assert.equal(defaultLayout(NARROW_RIGHT_FOLD).rightOpen, true);
  assert.equal(parseLayout(null, 640).rightOpen, false);
  assert.equal(parseLayout("", 768).rightOpen, true);
  assert.equal(parseLayout('{"rightOpen":true}', 640).rightOpen, true);
  assert.equal(parseLayout('{"rightOpen":false}', 1440).rightOpen, false);
});

test("docks shrink in a small window and keep their saved size", () => {
  const layout = { ...defaultLayout(), left: 400, right: 500, bottom: 500 };
  assert.deepEqual(fitLayout(layout, 2560, 1440), { left: 400, right: 500, bottom: 500, overview: layout.overview });
  const small = fitLayout(layout, 1000, 600);
  assert.ok(small.left >= LIMITS.left[0] && small.right >= LIMITS.right[0]);
  assert.ok(small.left + small.right <= 1000 - 420);
  assert.equal(small.bottom, 400);
  assert.equal(layout.left, 400);
  assert.equal(clampSize("left", Number.NaN), defaultLayout().left);
});

test("the overview tab stays, other tabs open once per file and are remembered", () => {
  const list = new TabList();
  list.show("dmi", "icons/obj/chairs.dmi");
  list.show("operator");
  list.show("dmi", "icons/obj/tables.dmi");
  list.show("dmi", "icons/obj/chairs.dmi");
  assert.equal(list.tabs.length, 4);
  const again = TabList.parse(String(list));
  assert.deepEqual(again.tabs, list.tabs);
  assert.equal(again.active.path, "icons/obj/chairs.dmi");
  again.close(again.tabs[0]);
  assert.equal(again.tabs[0].kind, "overview");
  while (again.tabs.length > 1) again.close(again.tabs[1]);
  assert.equal(again.active.kind, "overview");
  const old = TabList.parse('{"tabs":[{"kind":"map"},{"kind":"other"},{"kind":"dmi","path":"a.dmi"}],"active":2}');
  assert.deepEqual(old.tabs, [{ kind: "overview" }, { kind: "dmi", path: "a.dmi" }]);
  assert.equal(old.active.path, "a.dmi");
  for (const kind of ["map", "dmi", "gags", "dmm", "overview", "operator", "developer", "access"]) {
    const { view, tool } = tabView(kind);
    assert.equal(viewTab(view, tool), kind);
  }
});

test("the first visit starts on the overview only, later ones on the last tab", () => {
  for (const raw of [null, "", "{broken"]) {
    const list = TabList.parse(raw);
    assert.deepEqual(list.tabs, [{ kind: "overview" }]);
    assert.equal(list.active, list.tabs[0]);
  }
  const list = TabList.parse(null);
  list.show("map");
  assert.equal(TabList.parse(String(list)).active.kind, "map");
});

test("every open map has a closable tab that comes and goes with it", () => {
  const list = new TabList();
  list.show("dmi", "a.dmi");
  list.show("map");
  list.sync(["", "m2"], "m2");
  assert.deepEqual(list.tabs.map((tab) => tab.map ?? tab.kind), ["overview", "dmi", "", "m2"]);
  assert.equal(list.active.map, "m2");
  list.show("dmi", "a.dmi");
  list.sync(["", "m2", "m3"], "m3");
  assert.equal(list.active.kind, "dmi");
  assert.equal(list.show("map").map, "m3");
  const again = TabList.parse(String(list));
  assert.deepEqual(again.tabs, list.tabs);
  assert.equal(again.active.map, "m3");
  list.sync(["m2"], "m2");
  assert.deepEqual(list.tabs.map((tab) => tab.map ?? tab.kind), ["overview", "dmi", "m2"]);
  assert.equal(list.active.map, "m2");
  list.close(list.active);
  assert.deepEqual(list.tabs.map((tab) => tab.map ?? tab.kind), ["overview", "dmi"]);
  assert.equal(list.active.kind, "dmi");
});

test("the StrongDMM keys do what they do there", () => {
  assert.deepEqual(KEY_PRESETS.map(parseKeys), KEY_PRESETS);
  assert.equal(parseKeys(null), "studio");
  assert.deepEqual(press("Digit1", "1"), { do: "tool", tool: "brush" });
  assert.deepEqual(press("Digit2", "2"), { do: "tool", tool: "rect" });
  assert.deepEqual(press("Digit3", "3"), { do: "tool", tool: "select" });
  assert.deepEqual(press("Digit4", "4"), { do: "tool", tool: "move" });
  assert.deepEqual(press("Digit5", "5"), { do: "nothing" });
  assert.deepEqual(press("Digit3", "#", { shiftKey: true }), { do: "slot", index: 2 });
  assert.deepEqual(press("KeyS", "ы"), { do: "hold", held: "pick" });
  assert.deepEqual(press("KeyD", "d", { altKey: true }), { do: "hold", held: "delete" });
  assert.deepEqual(press("KeyR", "r"), { do: "hold", held: "replace" });
  assert.deepEqual(press("Digit4", "4", { ctrlKey: true }), { do: "layers", index: 3 });
  assert.deepEqual(press("ArrowDown", "ArrowDown", { ctrlKey: true }), { do: "level", step: -1 });
  assert.deepEqual(press("F3", "F3", { shiftKey: true }), { do: "hit", step: -1 });
  assert.deepEqual(press("KeyD", "d", { ctrlKey: true }), { do: "deselect" });
  assert.deepEqual(press("F5", "F5"), { do: "reset" });
  assert.equal(press("F5", "F5", { ctrlKey: true }), undefined);
  assert.equal(press("KeyS", "s", { ctrlKey: true }), undefined);
  assert.equal(press("KeyL", "l"), undefined);
  assert.equal(keyLabel("studio", "brush"), "B");
  assert.equal(keyLabel("strongdmm", "brush"), "1");
  assert.equal(keyLabel("strongdmm", "erase"), "E");
});

test("text variables survive a round trip through the field", () => {
  for (const raw of ['"plain"', '"a \\"quoted\\" word"', '"\\improper chair"', '"ends with \\\\"', '""']) {
    assert.equal(dmText(readText(raw)), raw);
  }
  assert.equal(readText('"a \\"b\\""'), 'a "b"');
  assert.equal(dmText('say "hi"'), '"say \\"hi\\""');
  assert.equal(dmText("open \\"), '"open \\\\"');
  for (const raw of ["null", "12", "list(\"a\")", "'icons/a.dmi'", '"a" + "b"']) assert.equal(readText(raw), undefined, raw);
});

test("every string of the flat style is there in all languages", () => {
  const rows = [deskMessages, serverMessages].flatMap((text) => text.trim().split("\n")).map((line) => line.split("|"));
  assert.equal(new Set(rows.map(([key]) => key)).size, rows.length);
  for (const row of rows) {
    assert.equal(row.length, 8, row[0]);
    assert.ok(row.every((cell) => cell.trim()), row[0]);
    const holes = row.slice(1).map((cell) => (cell.match(/\{\w+\}/g) ?? []).sort().join());
    assert.equal(new Set(holes).size, 1, row[0]);
  }
});

function withDom(fn) {
  const dom = new JSDOM("<!doctype html><html><body><aside class='demo-banner'></aside><main class='main'></main></body></html>", {
    url: "https://studio.test/",
  });
  dom.window.HTMLElement.prototype.scrollIntoView = () => {};
  dom.window.HTMLCanvasElement.prototype.getContext = () => null;
  const keys = [
    "window", "document", "HTMLElement", "Node", "CustomEvent", "AbortController", "AbortSignal",
    "location", "innerWidth", "innerHeight", "CSS", "sessionStorage", "localStorage",
  ];
  const prev = new Map();
  for (const k of keys) prev.set(k, Object.getOwnPropertyDescriptor(globalThis, k));
  const install = (k, value) => Object.defineProperty(globalThis, k, { value, configurable: true, writable: true });
  install("window", dom.window);
  install("document", dom.window.document);
  install("HTMLElement", dom.window.HTMLElement);
  install("Node", dom.window.Node);
  install("CustomEvent", dom.window.CustomEvent);
  install("AbortController", dom.window.AbortController);
  install("AbortSignal", dom.window.AbortSignal);
  install("location", dom.window.location);
  install("innerWidth", 1440);
  install("innerHeight", 900);
  install("CSS", { escape: (s) => String(s) });
  install("sessionStorage", dom.window.sessionStorage);
  install("localStorage", dom.window.localStorage);

  const el = (tag, cls = "", ...children) => {
    const node = dom.window.document.createElement(tag);
    if (cls) node.className = cls;
    for (const c of children) if (c != null && c !== false) node.append(c);
    return node;
  };
  const select = (opts, val) => {
    const s = el("select");
    for (const entry of opts) {
      const [v, text] = Array.isArray(entry) ? entry : [entry, entry];
      const o = el("option", "", text);
      o.value = v;
      s.append(o);
    }
    s.value = val;
    return s;
  };
  const input = (val = "", type = "text") => {
    const i = el("input");
    i.type = type;
    i.value = val;
    return i;
  };
  const api = { session: 1, demo: undefined, request: async () => ({}) };
  const services = {
    api,
    el,
    select,
    input,
    field: (k, c) => el("label", "", k, c),
    run: (work) => { void Promise.resolve().then(work); },
    t: (k) => k,
    addMessages: () => {},
    toast: () => {},
    withBridgeToken: (u) => u,
    consoleView: () => {},
    poll: () => {},
  };
  const script = dom.window.document.createElement("script");
  script.services = services;
  Object.defineProperty(dom.window.document, "currentScript", { value: script, configurable: true });

  return Promise.resolve()
    .then(() => fn({ dom, services, api }))
    .finally(() => {
      dom.window.close();
      for (const [k, desc] of prev) {
        if (desc) Object.defineProperty(globalThis, k, desc);
        else delete globalThis[k];
      }
    });
}

function bundleModule(contents, resolveDir) {
  const { outputFiles } = esbuild.buildSync({
    stdin: { contents, resolveDir: fileURLToPath(new URL(resolveDir, import.meta.url)), loader: "ts" },
    bundle: true, write: false, format: "esm", target: "es2022",
    loader: { ".css": "empty" },
    define: { __DESK_CSS_VER__: '"test"' },
  });
  return "data:text/javascript;base64," + Buffer.from(outputFiles[0].text).toString("base64");
}

test("console drawer aborts on lock/sign-out/session switch and recovers from locked boot", async () => {
  await withDom(async ({ dom, services, api }) => {
    const calls = [];
    services.consoleView = (instance, path, body, signal) => {
      calls.push({ id: instance.id, path, signal, body });
      body.textContent = `secret-log-${instance.id}`;
    };
    const mod = await import(bundleModule('export { desk } from "./desk";', "../src/desk/") + "#console-lifecycle");
    const prefs = new Map([["desk_layout", JSON.stringify({ ...defaultLayout(), list: "console" })]]);
    let state = { view: "overview", tool: undefined, status: "connecting", info: {}, instances: [], selected: "", themeMode: "dark" };
    const shell = mod.desk.open({
      banner: dom.window.document.querySelector(".demo-banner"),
      main: dom.window.document.querySelector(".main"),
      state: () => state,
      canView: () => true,
      open: () => {},
      unlock: () => {},
      preference: (k, v) => (v === undefined ? prefs.get(k) ?? null : (prefs.set(k, v), v)),
      chooseLanguage: () => {},
      chooseTheme: () => {},
    });
    const lists = dom.window.document.querySelector(".dk-lists");
    const flush = () => new Promise((r) => setTimeout(r, 0));

    // 1. Booting connecting -> locked must NOT mount a dead consoleLife stuck on "No servers"
    shell.sync();
    state = { ...state, status: "locked" };
    shell.sync();
    await flush();
    assert.equal(calls.length, 0);
    assert.equal(lists.hidden, true);
    assert.equal(lists.textContent, "");

    // 2. Unlocking to online mounts and connects the console drawer
    api.session++;
    state = { ...state, status: "online", instances: [{ id: "s1", name: "Alpha" }], selected: "s1" };
    shell.sync();
    await flush();
    assert.equal(calls.length, 1);
    assert.equal(calls[0].id, "s1");
    assert.equal(calls[0].signal.aborted, false);
    assert.equal(lists.hidden, false);
    assert.match(lists.textContent, /secret-log-s1/);

    // 3. Locking (e.g. 401) aborts the active stream and clears console DOM content
    state = { ...state, status: "locked" };
    shell.sync();
    assert.equal(calls[0].signal.aborted, true);
    assert.equal(lists.hidden, true);
    assert.equal(lists.textContent, "");

    // 4. Re-unlocking mounts cleanly again
    api.session++;
    state = { ...state, status: "online" };
    shell.sync();
    await flush();
    assert.equal(calls.length, 2);
    assert.equal(calls[1].signal.aborted, false);

    // 5. Session switch while staying online aborts old stream and reconnects for the new session
    api.session++;
    state = { ...state, status: "online", instances: [{ id: "s2", name: "Beta" }], selected: "s2" };
    shell.sync();
    await flush();
    assert.equal(calls[1].signal.aborted, true);
    assert.equal(calls.length, 3);
    assert.equal(calls[2].id, "s2");
    assert.equal(calls[2].signal.aborted, false);

    // 6. Sign-out (session++ and connecting -> locked) aborts stream and clears DOM
    api.session++;
    state = { ...state, status: "connecting", instances: [] };
    shell.sync();
    assert.equal(calls[2].signal.aborted, true);
    assert.equal(lists.hidden, true);
    assert.equal(lists.textContent, "");

    shell.close();
  });
});

test("locked screen clears stale server list and tabs, and sign-out/token-switch clears edits, sync cache, and beforeunload", async () => {
  await withDom(async ({ dom, services, api }) => {
    dom.window.document.documentElement.lang = "en";
    const serverInst = {
      id: "s1", name: "SecretStation", repo_url: "https://example.org/a.git", worktree_dir: null, branch: "master",
      auto_pull_interval_mins: 0, auto_deploy_mode: "round_end", webhook_secret: "", http_port: 8400, bind_addr: "127.0.0.1",
      dme_path: "a.dme", defines: [], extra_args: [], extra_env: {}, server_tags: [], replay_enabled: true,
      replay_max_disk_mib: 4096, replay_max_rounds: 50, hot_reload_watch: true, build_command: [], test_merges: [],
      runtime: { state: "running", telemetry: { online: true, ready: true, players: 2, sampled_at_ms: Date.now() }, last_pull_at_ms: 1 },
    };
    const action = (text, fn, cls = "") => {
      const b = services.el("button", cls, text);
      b.type = "button";
      b.onclick = () => { void fn(); };
      return b;
    };
    services.action = action;
    services.area = (v = "") => { const t = services.el("textarea"); t.value = v; return t; };
    services.copy = () => {};
    services.numeric = (v = "", min, max) => {
      const i = services.input(String(v), "number");
      if (min !== undefined) i.min = String(min);
      if (max !== undefined) i.max = String(max);
      return i;
    };
    services.muted = (t) => services.el("span", "muted", t);
    services.btn = (k, fn, cls = "") => action(k, fn, cls);
    services.row = (...c) => services.el("div", "row", ...c);
    services.stack = (...c) => services.el("div", "stack", ...c);
    services.badge = (t, cls = "") => services.el("span", "badge " + cls, t);
    services.mono = (t) => services.el("code", "mono", t);
    services.panel = (k, ...c) => services.el("section", "panel", services.el("h3", "", k), ...c);
    services.toggle = (k, on, fn) => {
      const box = services.input("", "checkbox");
      box.checked = Boolean(on);
      box.onchange = () => fn(box.checked);
      return services.el("label", "", box, k);
    };
    services.disclosure = (k, _open, ...c) => services.el("details", "", services.el("summary", "", k), ...c);
    services.form = (_k, c) => services.el("form", "", ...c);
    services.grid = (...c) => services.el("div", "grid", ...c);
    services.modal = () => services.el("dialog");
    services.segment = () => services.el("div");
    services.buildApiUrl = (p) => "/api/v1/" + p;
    services.buildAtelierImageUrl = (p) => p;
    services.imports = () => services.el("div");
    services.HttpError = class HttpError extends Error {};
    services.scoped = (parent) => {
      const ac = new dom.window.AbortController();
      parent?.addEventListener("abort", () => ac.abort(), { once: true });
      return ac;
    };
    services.withBrowse = (_ctx, f) => f;
    services.saveInstance = async () => {};
    services.tags = () => services.el("div");
    services.serverCommands = () => ({ command: async () => ({ commit: "12345678", previous_commit: "00000000", message: "synced-secret" }), ask: () => {} });
    services.gameLink = () => { const a = services.el("a"); a.href = "http://127.0.0.1:8400/"; return a; };
    services.removeServer = () => {};
    services.configEditor = () => ({ body: services.el("div"), load: async () => {} });
    services.configNames = () => [];
    services.listConfigs = async () => [];

    const mod = await import(bundleModule('export { desk } from "./desk"; export { settingsDock } from "./server-dock"; export { ServerEdits } from "./server-settings";', "../src/desk/") + "#lock-and-signout");
    api.token = "tokA";
    api.session = 1;
    const prefs = new Map();
    let state = { view: "operator", tool: undefined, status: "online", info: {}, instances: [serverInst], selected: "s1", themeMode: "dark" };
    const shell = mod.desk.open({
      banner: dom.window.document.querySelector(".demo-banner"),
      main: dom.window.document.querySelector(".main"),
      state: () => state,
      canView: () => true,
      open: (view, _tool, id) => { state = { ...state, view, selected: id ?? state.selected }; },
      unlock: () => {},
      preference: (k, v) => (v === undefined ? prefs.get(k) ?? null : (prefs.set(k, v), v)),
      chooseLanguage: () => {},
      chooseTheme: () => {},
      create: () => {},
    });

    // Mount server page for s1 so edits + lastSync are populated under tokA
    shell.sync();
    const page = shell.page();
    const pageRoot = services.el("div");
    const pageLife = new dom.window.AbortController();
    page.view({
      root: pageRoot, signal: pageLife.signal, instances: [serverInst], info: {}, selected: "s1", embedded: false,
      can: () => true, navigate: () => {}, refresh: async () => {}, sampleFleet: async () => [serverInst], create: () => {}, ...page.ctx,
    });
    // Server tab is visible and + menu lists SecretStation
    assert.match(dom.window.document.querySelector(".dk-tabs").textContent, /SecretStation/);
    dom.window.document.querySelector('button[aria-label="dk_newTab"]').click();
    assert.match(dom.window.document.querySelector(".dk-menu").textContent, /SecretStation/);

    // Trigger a sync (populates lastSync) and an unsaved edit on branch
    const syncBtn = pageRoot.querySelector('button[aria-label="sync"]');
    syncBtn.click();
    await new Promise((r) => setTimeout(r, 0));
    assert.match(pageRoot.querySelector(".dk-srv-sync").textContent, /synced-secret/);
    const branchInput = pageRoot.querySelector('input[aria-label="srv_f_branch"]');
    branchInput.value = "dev-branch";
    branchInput.oninput();

    // Active session with unsaved edits blocks beforeunload
    const fireBeforeUnload = () => {
      const ev = new dom.window.Event("beforeunload", { cancelable: true });
      dom.window.dispatchEvent(ev);
      return ev.defaultPrevented;
    };
    assert.equal(fireBeforeUnload(), true);

    // 1. Locking closes menus, clears stale server list and hides server tabs (even if state.instances is stale)
    state = { ...state, status: "locked" };
    shell.sync();
    assert.equal(dom.window.document.querySelector(".dk-menu"), null);
    assert.doesNotMatch(dom.window.document.querySelector(".dk-tabs").textContent, /SecretStation/);
    dom.window.document.querySelector('button[aria-label="dk_newTab"]').click();
    assert.doesNotMatch(dom.window.document.querySelector(".dk-menu").textContent, /SecretStation/);
    // While locked, beforeunload does not block
    assert.equal(fireBeforeUnload(), false);

    // 2. Switching token immediately stops beforeunload from firing for stale tokA edits
    state = { ...state, status: "online" };
    api.token = "tokB";
    assert.equal(fireBeforeUnload(), false);

    // 3. Sign-out / token switch clears edits and lastSync so returning to tokA has clean state
    shell.forget();
    api.session++;
    shell.sync();
    api.token = "tokA";
    api.session++;
    state = { ...state, status: "online", instances: [serverInst], selected: "s1" };
    shell.sync();
    assert.equal(fireBeforeUnload(), false);
    const page2 = shell.page();
    const pageRoot2 = services.el("div");
    page2.view({
      root: pageRoot2, signal: pageLife.signal, instances: [serverInst], info: {}, selected: "s1", embedded: false,
      can: () => true, navigate: () => {}, refresh: async () => {}, sampleFleet: async () => [serverInst], create: () => {}, ...page2.ctx,
    });
    assert.equal(pageRoot2.querySelector(".dk-srv-sync").textContent, "");
    assert.equal(pageRoot2.querySelector('input[aria-label="srv_f_branch"]').value, "master");

    // 4. "Edit its map live" button requires use_atelier + operate_instance + edit_vv
    const liveHiddenFor = (perms) => {
      const root = services.el("div");
      const p = shell.page();
      p.view({
        root, signal: pageLife.signal, instances: [serverInst], info: {}, selected: "s1", embedded: false,
        can: (perm) => perms.includes(perm), navigate: () => {}, refresh: async () => {}, sampleFleet: async () => [serverInst], create: () => {}, ...p.ctx,
      });
      const btn = [...root.querySelectorAll(".dk-srv-acts button")].find((b) => b.textContent.includes("lv_editLive"));
      assert.ok(btn);
      return btn.hidden;
    };
    assert.equal(liveHiddenFor(["view_fleet", "use_atelier", "inspect_vv", "read_configs"]), true, "Developer must not see Edit its map live");
    assert.equal(liveHiddenFor(["view_fleet", "operate_instance", "edit_vv"]), true, "Operator without use_atelier must not see Edit its map live");
    assert.equal(liveHiddenFor(["view_fleet", "use_atelier", "operate_instance"]), true, "Missing edit_vv must hide Edit its map live");
    assert.equal(liveHiddenFor(["view_fleet", "use_atelier", "operate_instance", "edit_vv"]), false, "Role with all three permissions sees Edit its map live");

    pageLife.abort();
    shell.close();
  });
});

function withControls(services) {
  services.btn = services.action = (label, fn, cls = "") => {
    const b = services.el("button", cls, label);
    b.type = "button";
    b.onclick = () => fn();
    return b;
  };
  services.area = (v = "") => { const n = services.el("textarea"); n.value = v; return n; };
  services.muted = (text) => services.el("small", "muted", text);
  services.row = (...c) => services.el("div", "row", ...c);
  services.stack = (...c) => services.el("div", "stack", ...c);
  services.panel = (k, ...c) => services.el("section", "panel", services.el("h3", "", k), ...c);
  services.segment = (items, current, change) => services.el("div", "segments", ...items.map((key) =>
    services.btn(key, () => change(key), key === current ? "selected" : "")));
}

test("config files: binary files stay closed, a forbidden link says so instead of showing empty files", async () => {
  await withDom(async ({ dom, services, api }) => {
    withControls(services);
    const mod = await import(bundleModule('export * from "./config-files";', "../src/views/") + "#config-files");
    const life = new dom.window.AbortController(), sent = [];
    let tree = { files: [{ path: "config/config.txt", exists: false }, { path: "dmrun.json", exists: true }], folders: [], undeclared_link: "/srv/shared/config" };
    api.request = async (path, options = {}) => {
      sent.push([options.method ?? "GET", path, options.body]);
      if (path.endsWith("/configs")) return tree;
      if (path.endsWith("/configs/file")) return { raw: "", entries: [], format: options.query.path.endsWith(".ogg") ? "binary" : "json" };
      return options.wrap ? { external_storage: { data: "/srv/data" } } : {};
    };
    assert.deepEqual(mod.configNames(tree), ["dmrun.json"]);
    const may = (...list) => ({ can: (p) => list.includes(p) });
    assert.equal(mod.linkNotice(may("edit_configs"), "instances/a", tree, life.signal).textContent, "cfg_linkOther");
    assert.equal(mod.linkNotice(may("manage_instances"), "instances/a", { ...tree, undeclared_link: undefined }, life.signal), undefined);
    const notice = mod.linkNotice(may("manage_instances"), "instances/a", tree, life.signal, () => {});
    await notice.querySelector("button").onclick();
    assert.deepEqual(sent.at(-1), ["PATCH", "instances/a", { external_storage: { data: "/srv/data", config: "/srv/shared/config" } }]);

    tree = { files: [{ path: "config/a/song.ogg", exists: true, writable: true }], folders: ["config/a", "config/b"] };
    assert.equal(mod.isEmpty(tree, "config/a"), false);
    assert.equal(mod.isEmpty(tree, "config/b"), true);
    assert.equal(mod.MAX_CONFIG_UPLOAD_BYTES, 16 * 1024 * 1024);
    assert.equal(mod.removable({ path: "config/x.bak-old", exists: true, writable: false }), false);
    assert.equal(mod.removable({ path: "config/dbconfig.txt", exists: true, writable: true }, false), false);
    assert.equal(mod.removable({ path: "config/dbconfig.txt", exists: true, writable: true }, true), true);
    assert.equal(mod.removable({ path: "config/config.txt", exists: true, writable: true }, false), true);
    const editor = mod.configEditor(may("edit_configs"), "instances/a", tree.files, life.signal);
    await editor.load("config/a/song.ogg");
    assert.equal(editor.body.textContent, "cfg_binary");
    assert.equal(editor.body.querySelector("button"), null);
    life.abort();
  });
});

test("Access page asks only for what the role may see and forgets a secret with the next choice", async () => {
  await withDom(async ({ dom, services, api }) => {
    const { el } = services, asked = [];
    dom.window.document.documentElement.lang = "en";
    const token = (id) => ({ id, label: id, role: "viewer", token_prefix: "dmst_", allowed_instances: [], created_at_ms: 1, created_by: "root", revoked: false, use_count: 0, status: "active" });
    services.action = (text, fn, cls = "") => {
      const b = el("button", cls, text);
      b.type = "button";
      b.onclick = () => fn();
      return b;
    };
    services.numeric = (v) => services.input(String(v), "number");
    api.desk = { layout: defaultLayout(), saveLayout() {} };
    api.request = async (path, { method = "GET" } = {}) => {
      asked.push(method + " " + path);
      if (method === "POST") return { token: "dmst_secret", record: token("new") };
      return path === "access/audit" ? { entries: [] } : { tokens: [token("old"), token("new")] };
    };
    const { accessPage } = await import(bundleModule('export * from "./access-page";', "../src/desk/") + "#access");
    const open = async (...can) => {
      const root = el("div"), life = new dom.window.AbortController();
      dom.window.document.body.replaceChildren(root);
      accessPage({ root, signal: life.signal, info: {}, instances: [], can: (p) => can.includes(p) });
      await new Promise((r) => setTimeout(r, 0));
      return root;
    };
    let page = await open("view_audit");
    assert.deepEqual(asked, ["GET access/audit"]);
    assert.equal(page.querySelector("form"), null);
    asked.length = 0;
    page = await open("manage_access");
    assert.deepEqual(asked, ["GET access/tokens"]);
    page.querySelector("form input").value = "new";
    await page.querySelector("form .primary").onclick();
    assert.equal(page.querySelector(".dk-acc-secret input").value, "dmst_secret");
    page.querySelector("button.dk-acc-token").click();
    assert.equal(page.querySelector(".dk-acc-secret"), null);
    page.querySelectorAll("button.dk-acc-token")[1].click();
    assert.equal(page.querySelector(".dk-acc-secret"), null);
    api.desk = undefined;
  });
});

test("Access page refuses invalid custom expiry and whitespace-only names, and wraps copy() errors via run()", async () => {
  await withDom(async ({ dom, services, api }) => {
    const { el } = services;
    const posts = [], runErrors = [];
    dom.window.document.documentElement.lang = "en";
    const token = (id, label = id) => ({
      id, label, role: "operator", token_prefix: "dmst_", allowed_instances: [],
      created_at_ms: 1, created_by: "root", revoked: false, use_count: 0, status: "active",
    });
    services.action = (text, fn, cls = "") => {
      const b = el("button", cls, text);
      b.type = "button";
      b.onclick = () => fn();
      return b;
    };
    services.numeric = (v = "", min, max) => {
      const i = services.input(String(v), "number");
      if (min !== undefined) i.min = String(min);
      if (max !== undefined) i.max = String(max);
      return i;
    };
    services.run = (work) => {
      void Promise.resolve().then(work).catch((err) => runErrors.push(err instanceof Error ? err.message : String(err)));
    };
    services.copy = async () => { throw new Error("clipboard denied"); };
    services.badge = (text, cls = "") => el("span", "badge " + cls, text);
    services.scoped = (parent) => {
      const ac = new dom.window.AbortController();
      parent?.addEventListener("abort", () => ac.abort(), { once: true });
      return ac;
    };
    services.btn = (k, fn, cls = "") => services.action(k, fn, cls);
    services.row = (...c) => el("div", "row", ...c);
    services.stack = (...c) => el("div", "stack", ...c);
    services.mono = (v) => el("span", "mono", String(v));
    services.muted = (v) => el("small", "muted", v);
    services.panel = (k, ...c) => el("section", "panel", k, ...c);
    services.imports = () => el("div");
    services.buildApiUrl = (p) => "/api/v1/" + p;
    services.HttpError = class HttpError extends Error {};

    api.desk = { layout: defaultLayout(), saveLayout() {} };
    api.request = async (path, { method = "GET", body } = {}) => {
      if (method === "POST" && path === "access/tokens") {
        posts.push(body);
        return { token: "dmst_secret", record: token("tok" + posts.length, body.label) };
      }
      if (path === "dev/toolchain") return {};
      if (path.endsWith("/replays")) return { replays: [] };
      return { tokens: posts.map((p, i) => token("tok" + (i + 1), p.label)) };
    };

    const { accessPage } = await import(bundleModule('export * from "./access-page";', "../src/desk/") + "#access-validation");
    const { developerPage } = await import(bundleModule('export * from "./developer-page";', "../src/desk/") + "#dev-copy-wrap");

    const root = el("div"), life = new dom.window.AbortController();
    dom.window.document.body.replaceChildren(root);
    accessPage({ root, signal: life.signal, info: {}, instances: [], can: (p) => p === "manage_access" });
    await new Promise((r) => setTimeout(r, 0));

    const form = root.querySelector("form");
    const [nameInput, ownInput] = form.querySelectorAll("input");
    const [, hoursSelect] = form.querySelectorAll("select");
    const submitBtn = form.querySelector(".primary");

    // Initial state: custom hours hidden and not required
    assert.equal(ownInput.required, false);
    assert.equal(ownInput.closest("label").hidden, true);

    // 1. Whitespace-only token label must be rejected (never POST)
    nameInput.value = "   ";
    await submitBtn.onclick();
    assert.equal(posts.length, 0, "whitespace-only label must not POST");

    // 2. Selecting "own" toggles required=true; empty, 0, negative, or NaN values refuse to POST (never send expires_in_hours: null)
    nameInput.value = "  CI Bot  ";
    nameInput.oninput();
    hoursSelect.value = "own";
    hoursSelect.onchange();
    assert.equal(ownInput.required, true);
    assert.equal(ownInput.closest("label").hidden, false);

    for (const bad of ["", "   ", "0", "-10", "abc"]) {
      ownInput.value = bad;
      ownInput.oninput();
      await submitBtn.onclick();
      assert.equal(posts.length, 0, `custom expiry ${JSON.stringify(bad)} must refuse to POST`);
    }

    // 3. Valid custom expiry + padded label trims label and sends positive integer expires_in_hours
    ownInput.value = "48";
    ownInput.oninput();
    await submitBtn.onclick();
    assert.equal(posts.length, 1);
    assert.deepEqual(posts[0], { label: "CI Bot", role: "operator", allowed_instances: [], expires_in_hours: 48 });

    // 4. Secret copy button routes rejections through run() (no unhandled rejection)
    const secretCopy = root.querySelector('.dk-acc-secret button[aria-label="copy"]');
    assert.ok(secretCopy);
    secretCopy.click();
    await new Promise((r) => setTimeout(r, 0));
    assert.deepEqual(runErrors, ["clipboard denied"]);

    // 5. Explicit "0" ("Never") clears own.required and legitimately sends expires_in_hours: null
    root.querySelector("button.dk-btn.primary").click();
    const form2 = root.querySelector("form");
    const [name2, own2] = form2.querySelectorAll("input");
    const [, hours2] = form2.querySelectorAll("select");
    hours2.value = "own";
    hours2.onchange();
    own2.value = "";
    assert.equal(own2.required, true);
    hours2.value = "0";
    hours2.onchange();
    assert.equal(own2.required, false);
    name2.value = "Permanent Bot";
    await form2.querySelector(".primary").onclick();
    assert.equal(posts.length, 2);
    assert.equal(posts[1].expires_in_hours, null);

    // 6. Developer page omits obsolete local toolchain & VS Code settings bar
    const devRoot = el("div"), devLife = new dom.window.AbortController();
    dom.window.document.body.replaceChildren(devRoot);
    developerPage({
      root: devRoot, signal: devLife.signal, info: {}, instances: [], selected: "",
      can: () => true, navigate: () => {}, sampleFleet: async () => [],
    });
    assert.equal(devRoot.querySelector(".dk-dev-bar"), null);
    assert.equal([...devRoot.querySelectorAll("button")].some((b) => b.textContent.includes("pg_vscode")), false);

    life.abort();
    devLife.abort();
    api.desk = undefined;
  });
});

test("configEditor locks all inputs read-only when edit_configs permission is missing", async () => {
  await withDom(async ({ dom, services }) => {
    withControls(services);
    const mod = await import(bundleModule('export { configEditor } from "./config-files"; export { api } from "../tools-host";', "../src/views/") + "#readonly-config");
    const files = [{ path: "config/config.txt", exists: true }, { path: "config/game.json", exists: true }];
    const origReq = mod.api.request;
    mod.api.request = async (_path, opts) => {
      if (opts?.query?.path === "config/game.json") return { raw: '{\n  "title": "Station"\n}\n', entries: [], format: "json" };
      return { raw: "SERVERNAME Alpha\n", entries: [], format: "ss13_txt" };
    };
    try {
      const drafts = new Map();
      const life = new dom.window.AbortController();
      const devCtx = { can: (p) => p === "read_configs" };
      const ed = mod.configEditor(devCtx, "instances/a", files, life.signal, drafts);
      await ed.load("config/config.txt");
      const txtInputs = [...ed.body.querySelectorAll("input:not([type=search])")];
      assert.equal(txtInputs.length, 1);
      assert.equal(txtInputs[0].readOnly, true);
      txtInputs[0].value = "Tampered";
      txtInputs[0].oninput?.();
      assert.equal(drafts.size, 0);
      assert.equal(ed.body.querySelector("button.primary"), null);

      // Switch to raw mode and verify textarea is readOnly and ignores input
      const rawBtn = ed.body.querySelector(".segments button:not(.selected)");
      rawBtn.click();
      const rawArea = ed.body.querySelector("textarea");
      assert.ok(rawArea);
      assert.equal(rawArea.readOnly, true);
      rawArea.value = "TAMPERED";
      rawArea.oninput?.();
      assert.equal(drafts.size, 0);

      // JSON format inputs are also readOnly
      await ed.load("config/game.json");
      const jsonInputs = [...ed.body.querySelectorAll("input:not([type=search])")];
      assert.equal(jsonInputs.length, 1);
      assert.equal(jsonInputs[0].readOnly, true);
      jsonInputs[0].value = "Tampered";
      jsonInputs[0].oninput?.();
      assert.equal(drafts.size, 0);

      // Editable role (with edit_configs) keeps inputs editable and updates drafts
      const opDrafts = new Map();
      const opCtx = { can: (p) => p === "read_configs" || p === "edit_configs" };
      const opEd = mod.configEditor(opCtx, "instances/a", files, life.signal, opDrafts);
      await opEd.load("config/config.txt");
      const opInput = opEd.body.querySelector("input:not([type=search])");
      assert.equal(opInput.readOnly, false);
      opInput.value = "Beta";
      opInput.oninput();
      assert.equal(opDrafts.get("config/config.txt"), "SERVERNAME Beta\n");
      assert.ok(opEd.body.querySelector("button.primary"));
      life.abort();
    } finally {
      mod.api.request = origReq;
    }
  });
});

test("locked layer objects cannot be mutated via context menu or DeskInspector row actions", async () => {
  await withDom(async ({ dom }) => {
    const mod = await import(
      bundleModule(
        'export * from "./map-doc"; export * from "./layers"; export * from "./desk-menu"; export * from "./desk-inspector";',
        "../src/world/",
      ) + "#locked-actions",
    );
    const floor = mod.makePrefab("/turf/open/floor"), hall = mod.makePrefab("/area/hall");
    const chair = mod.makePrefab("/obj/structure/chair", [{ key: "dir", value: "4" }]);
    const table = mod.makePrefab("/obj/structure/table");
    const doc = mod.MapDocument.fromFullMap({
      path: "a.dmm", sha256: "a".repeat(64), tgm: true, width: 3, height: 3, z: 1, z_levels: [1],
      dictionary: { a: [floor, hall] }, keys: new Array(9).fill("a"),
    });
    doc.setTileStack(1, 1, [chair, table, floor, hall]);
    doc.markSaved("b".repeat(64));
    const filter = mod.defaultLayerFilter();
    filter.locked.objects = true;

    let mutated = 0;
    const atlas = {
      resolveVisual: () => undefined,
      getSprite: () => undefined,
      getTypeThumbnail: () => undefined,
      getSheetStates: () => undefined,
      watch: () => () => {},
    };
    const ed = {
      desk: { keys: "studio", openSprite: () => {} },
      signal: new AbortController().signal,
      atlas,
      tr: (k) => k,
      state: () => ({
        doc, filter, brush: table, stamp: null, clipboard: null, index: undefined,
      }),
      inspector: {
        select: () => {},
        defaultsFor: async () => () => ({ dir: "4" }),
      },
      act: {
        mutated: () => { mutated++; },
        setBrush: () => {},
        copyTile: () => {},
        pasteAt: () => {},
        findAll: () => {},
        showInTypes: () => {},
        saveTile: () => {},
        stampTile: () => {},
      },
    };

    const items = mod.objectMenu(ed, 1, 1, 0);
    const byLabel = new Map(items.filter((i) => i.label).map((i) => [i.label, i]));
    for (const key of ["dk_duplicate", "dk_delete", "dk_moveUp", "dk_moveDown", "dk_rotate", "dk_clean", "dk_replaceAll"]) {
      const item = byLabel.get(key);
      assert.ok(item, key);
      assert.equal(item.off, true, `${key} should be disabled when layer is locked`);
      item.run?.();
    }
    // Also cleanTile via tileMenu must skip locked objects
    const tileItems = mod.tileMenu(ed, 1, 1);
    tileItems.find((i) => i.label === "dk_cleanTile")?.run?.();
    await new Promise((r) => setTimeout(r, 0));

    assert.equal(mutated, 0);
    assert.deepEqual(doc.getStack(1, 1).map((p) => p.path), ["/obj/structure/chair", "/obj/structure/table", "/turf/open/floor", "/area/hall"]);
    assert.deepEqual(doc.getStack(1, 1)[0].vars, [{ key: "dir", value: "4" }]);

    // Verify DeskInspector stack row disables duplicate/delete/drag when locked
    const inspectorLife = new dom.window.AbortController();
    const inspector = new mod.DeskInspector(atlas, {
      getDoc: () => doc,
      getIndex: () => undefined,
      getFilter: () => filter,
      getActiveBrush: () => table,
      onPickPrefab: () => {},
      onCopyTileStamp: () => {},
      onMutated: () => { mutated++; },
      sections: () => ({ tile: true }),
      onSection: () => {},
      isStarred: () => false,
      onStar: () => {},
      onOpenIcon: () => {},
      objectMenu: () => [],
      tileMenu: () => [],
    }, inspectorLife.signal);
    dom.window.document.body.append(inspector.root);
    inspector.setTile({ x: 1, y: 1 });
    inspector.select(0);
    const activeRow = inspector.root.querySelector(".dk-li.on");
    assert.ok(activeRow);
    const dupBtn = activeRow.querySelector('button[aria-label="dk_duplicate"]');
    const delBtn = activeRow.querySelector('button[aria-label="dk_delete"]');
    assert.equal(dupBtn.disabled, true);
    assert.equal(delBtn.disabled, true);
    assert.equal(activeRow.draggable, false);
    dupBtn.click();
    delBtn.click();
    assert.equal(mutated, 0);
    assert.equal(doc.getStack(1, 1).length, 4);

    // Unlocking re-enables row actions and allows mutation
    filter.locked.objects = false;
    inspector.select(0);
    const unlockedRow = inspector.root.querySelector(".dk-li.on");
    const unlockedDup = unlockedRow.querySelector('button[aria-label="dk_duplicate"]');
    const unlockedDel = unlockedRow.querySelector('button[aria-label="dk_delete"]');
    assert.equal(unlockedDup.disabled, false);
    assert.equal(unlockedDel.disabled, false);
    assert.equal(unlockedRow.draggable, true);
    unlockedDup.click();
    assert.equal(mutated, 1);
    assert.equal(doc.getStack(1, 1).length, 5);
    inspectorLife.abort();
    await new Promise((r) => setTimeout(r, 0));
  });
});

test("sign-out, token switch, and demo/live mode switch clear SpriteFiles, beforeunload, and dirty tab retention", async () => {
  await withDom(async ({ dom, services, api }) => {
    dom.window.document.documentElement.lang = "en";
    services.buildApiUrl = (p) => "/api/v1/" + p;
    services.HttpError = class HttpError extends Error {};
    const mod = await import(
      bundleModule(
        'export { desk } from "./desk"; export { SpriteFiles } from "../sprites/files"; export { SpriteDoc } from "../sprites/doc"; export { layOut } from "../sheet";',
        "../src/desk/",
      ) + "#sprite-session-isolation",
    );
    const makeDirtyFile = (path) => {
      const sheet = mod.layOut(
        { path, width: 2, height: 2, sheet_width: 2, sheet_height: 2, cols: 1, rows: 1, states: [] },
        [{ name: "idle", dirs: 1, frames: 1, delays: [1], rewind: false, loop_count: 0, movement: false, hotspot: null, first_slot: 0 }],
      );
      const doc = new mod.SpriteDoc(sheet, { width: 2, height: 2, data: new Uint8ClampedArray(16) });
      doc.begin();
      doc.draw(new Uint8ClampedArray(16).fill(200));
      return { path, doc, stamp: "st1", view: { zoom: 0, x: 0, y: 0, query: "" } };
    };
    const fireBeforeUnload = () => {
      const ev = new dom.window.Event("beforeunload", { cancelable: true });
      dom.window.dispatchEvent(ev);
      return ev.defaultPrevented;
    };

    const sprites = api.sprites = new mod.SpriteFiles();
    api.token = "tokA";
    api.session = 1;
    let prefs = new Map();
    let state = { view: "atelier", tool: "dmi", status: "online", info: {}, instances: [], selected: "", themeMode: "dark" };
    const openShell = () => mod.desk.open({
      banner: dom.window.document.querySelector(".demo-banner"),
      main: dom.window.document.querySelector(".main"),
      state: () => state,
      canView: () => true,
      open: (view, tool, id) => { state = { ...state, view, tool: tool ?? state.tool, selected: id ?? state.selected }; },
      unlock: () => {},
      preference: (k, v) => (v === undefined ? prefs.get(k) ?? null : (prefs.set(k, v), v)),
      chooseLanguage: () => {},
      chooseTheme: () => {},
      create: () => {},
    });

    let shell = openShell();
    api.desk.openSprite("icons/secret.dmi");
    sprites.keep(makeDirtyFile("icons/secret.dmi"));
    shell.sync();
    assert.equal(sprites.anyUnsaved, true);
    assert.equal(fireBeforeUnload(), true);
    assert.ok(dom.window.document.querySelector(".dk-tabs .dk-dot"), "dirty dot shown for active session");

    // 1. Token switch immediately disables beforeunload and syncSession() clears SpriteFiles
    api.token = "tokB";
    assert.equal(fireBeforeUnload(), false);
    assert.equal(sprites.anyUnsaved, false);
    api.session = 2;
    shell.sync();
    assert.equal(dom.window.document.querySelector(".dk-tabs .dk-dot"), null);
    api.token = "tokA";
    api.session = 1;
    assert.equal(sprites.get("icons/secret.dmi"), undefined, "syncSession cleared cached SpriteFiles");

    // 2. Sign-out via forget() clears SpriteFiles, beforeunload, and dirty tab retention on reopen
    api.token = "tokA";
    api.session = 3;
    shell.sync();
    sprites.keep(makeDirtyFile("icons/secret2.dmi"));
    api.desk.openSprite("icons/secret2.dmi");
    shell.sync();
    assert.equal(fireBeforeUnload(), true);

    shell.forget();
    api.token = "";
    api.session = 4;
    shell.sync();
    assert.equal(sprites.anyUnsaved, false);
    assert.deepEqual(sprites.unsaved, []);
    assert.equal(sprites.get("icons/secret2.dmi"), undefined);
    assert.equal(fireBeforeUnload(), false);
    assert.equal(dom.window.document.querySelector(".dk-tabs .dk-dot"), null);

    // Reopening desk with clean prefs must not retain dirty tabs from previous session
    shell.close();
    prefs = new Map();
    shell = openShell();
    shell.sync();
    assert.doesNotMatch(dom.window.document.querySelector(".dk-tabs").textContent, /secret2\.dmi/);

    // 3. Editing a sprite in demo mode must not trigger live beforeunload or resurface dirty tabs
    api.demo = () => ({});
    api.session = 5;
    state = { ...state, status: "demo" };
    shell.sync();
    sprites.keep(makeDirtyFile("icons/demo.dmi"));
    assert.equal(fireBeforeUnload(), true);

    api.demo = undefined;
    state = { ...state, status: "online" };
    assert.equal(sprites.anyUnsaved, false);
    assert.equal(fireBeforeUnload(), false);

    shell.close();
    prefs = new Map();
    shell = openShell();
    shell.sync();
    assert.doesNotMatch(dom.window.document.querySelector(".dk-tabs").textContent, /demo\.dmi/);
    shell.close();
  });
});

test("creating a new sprite file from an open sprite tab keeps the active tab and reuses an empty dmi tab", async () => {
  await withDom(async ({ dom, services, api }) => {
    dom.window.document.documentElement.lang = "en";
    const ctx2d = {
      imageSmoothingEnabled: false,
      clearRect() {}, putImageData() {}, drawImage() {}, fillRect() {},
      save() {}, restore() {}, scale() {}, translate() {}, setTransform() {},
      getImageData: (_x, _y, w, h) => ({ width: w, height: h, data: new Uint8ClampedArray(w * h * 4) }),
    };
    dom.window.HTMLCanvasElement.prototype.getContext = () => ctx2d;
    const prevRaf = Object.getOwnPropertyDescriptor(globalThis, "requestAnimationFrame");
    const prevImgData = Object.getOwnPropertyDescriptor(globalThis, "ImageData");
    const prevElement = Object.getOwnPropertyDescriptor(globalThis, "Element");
    const prevMatchMedia = Object.getOwnPropertyDescriptor(globalThis, "matchMedia");
    const prevRO = Object.getOwnPropertyDescriptor(globalThis, "ResizeObserver");
    const prevIO = Object.getOwnPropertyDescriptor(globalThis, "IntersectionObserver");
    const prevInputEl = Object.getOwnPropertyDescriptor(globalThis, "HTMLInputElement");
    Object.defineProperty(globalThis, "requestAnimationFrame", { value: () => 0, configurable: true, writable: true });
    Object.defineProperty(globalThis, "ImageData", { value: class ImageData { constructor(d, w, h) { this.data = d; this.width = w; this.height = h; } }, configurable: true, writable: true });
    Object.defineProperty(globalThis, "Element", { value: dom.window.Element, configurable: true, writable: true });
    Object.defineProperty(globalThis, "matchMedia", { value: () => ({ matches: false, addEventListener() {}, removeEventListener() {} }), configurable: true, writable: true });
    Object.defineProperty(globalThis, "ResizeObserver", { value: class ResizeObserver { observe() {} disconnect() {} }, configurable: true, writable: true });
    Object.defineProperty(globalThis, "IntersectionObserver", { value: class IntersectionObserver { observe() {} unobserve() {} disconnect() {} }, configurable: true, writable: true });
    Object.defineProperty(globalThis, "HTMLInputElement", { value: dom.window.HTMLInputElement, configurable: true, writable: true });

    const created = [];
    api.request = async (route, opts) => {
      if (route === "atelier/dmi/tree") return [];
      if (route === "atelier/dmi/create") { created.push(opts.body.path); return {}; }
      return {};
    };
    services.buildApiUrl = (p) => "/api/v1/" + p;
    services.HttpError = class HttpError extends Error {};
    services.scoped = (parent) => {
      const ac = new dom.window.AbortController();
      parent?.addEventListener("abort", () => ac.abort(), { once: true });
      return ac;
    };
    services.numeric = (v = "", min, max) => {
      const i = services.input(String(v), "number");
      if (min !== undefined) i.min = String(min);
      if (max !== undefined) i.max = String(max);
      Object.defineProperty(i, "valueAsNumber", { get: () => Number(i.value), configurable: true });
      return i;
    };
    services.grid = (...c) => services.el("div", "grid", ...c);
    let lastDialog;
    services.modal = (_k, ...children) => {
      const d = services.el("dialog", "dialog", ...children);
      d.open = true;
      d.close = () => { d.open = false; d.remove(); };
      dom.window.document.body.append(d);
      lastDialog = d;
      return d;
    };
    services.form = (_k, controls, submit) => {
      const f = services.el("form", "", ...controls);
      const b = services.el("button", "primary", "create");
      b.type = "submit";
      f.append(b);
      f._submit = submit;
      return f;
    };

    try {
      const mod = await import(
        bundleModule(
          'export { desk } from "./desk"; export { SpriteFiles } from "../sprites/files"; export { SpriteDoc } from "../sprites/doc"; export { layOut } from "../sheet"; import "../sprites/page";',
          "../src/desk/",
        ) + "#new-sprite-tab-preserve",
      );
      const mountSprite = dom.window.document.currentScript.mount;
      const sprites = api.sprites = new mod.SpriteFiles();
      const sheet = mod.layOut(
        { path: "icons/existing.dmi", width: 2, height: 2, sheet_width: 2, sheet_height: 2, cols: 1, rows: 1, states: [] },
        [{ name: "idle", dirs: 1, frames: 1, delays: [1], rewind: false, loop_count: 0, movement: false, hotspot: null, first_slot: 0 }],
      );
      const doc = new mod.SpriteDoc(sheet, { width: 2, height: 2, data: new Uint8ClampedArray(16) });
      doc.begin();
      doc.draw(new Uint8ClampedArray(16).fill(150));
      sprites.keep({ path: "icons/existing.dmi", doc, stamp: "s1", view: { zoom: 0, x: 0, y: 0, query: "" } });

      const prefs = new Map();
      let state = { view: "atelier", tool: "dmi", status: "online", info: {}, instances: [], selected: "", themeMode: "dark" };
      let pageLife = new dom.window.AbortController();
      let shell;
      const mountCurrent = () => {
        pageLife.abort();
        pageLife = new dom.window.AbortController();
        const page = shell.page();
        const root = services.el("div");
        dom.window.document.querySelector(".main").replaceChildren(root);
        mountSprite({
          root, signal: pageLife.signal, instances: [], info: {}, selected: "", can: () => true,
          navigate: () => {}, refresh: async () => {}, sampleFleet: async () => [], create: () => {}, ...page.ctx,
        }, sprites);
      };
      shell = mod.desk.open({
        banner: dom.window.document.querySelector(".demo-banner"),
        main: dom.window.document.querySelector(".main"),
        state: () => state,
        canView: () => true,
        open: (view, tool, id) => {
          state = { ...state, view, tool: tool ?? state.tool, selected: id ?? state.selected };
          shell.sync();
          if (view === "atelier" && state.tool === "dmi") mountCurrent();
        },
        unlock: () => {},
        preference: (k, v) => (v === undefined ? prefs.get(k) ?? null : (prefs.set(k, v), v)),
        chooseLanguage: () => {},
        chooseTheme: () => {},
        styleField: () => services.el("div"),
        create: () => {},
      });

      // Open existing unsaved sprite tab and wait for editor mount
      api.desk.openSprite("icons/existing.dmi");
      await new Promise((r) => setTimeout(r, 0));
      shell.sync();
      const tabNames = () => [...dom.window.document.querySelectorAll(".dk-tab .dk-tab-name")].map((b) => ({
        title: b.title, selected: b.getAttribute("aria-selected"), dot: !!b.parentElement.querySelector(".dk-dot"),
      }));
      assert.deepEqual(tabNames().filter((t) => t.title.endsWith(".dmi")), [
        { title: "icons/existing.dmi", selected: "true", dot: true },
      ]);

      // Create a new sprite from the open sprite tab's files dock "+" button
      const newBtn = dom.window.document.querySelector('button[aria-label="dk_newSprite"]');
      assert.ok(newBtn);
      newBtn.click();
      assert.ok(lastDialog);
      lastDialog.querySelector("input").value = "icons/created.dmi";
      await lastDialog.querySelector("form")._submit();
      await new Promise((r) => setTimeout(r, 0));

      assert.deepEqual(created, ["icons/created.dmi"]);
      assert.deepEqual(tabNames().filter((t) => t.title.endsWith(".dmi")), [
        { title: "icons/existing.dmi", selected: "false", dot: true },
        { title: "icons/created.dmi", selected: "true", dot: false },
      ], "creating from an open sprite tab must preserve existing tab and its unsaved dot");

      // Creating from an empty dmi tab (via + menu -> dk_newSprite) must reuse that empty tab
      dom.window.document.querySelector('button[aria-label="dk_newTab"]').click();
      const menuNewSprite = [...dom.window.document.querySelectorAll(".dk-menu button")].find((b) => b.textContent.includes("dk_newSprite"));
      assert.ok(menuNewSprite);
      menuNewSprite.click();
      assert.ok(lastDialog);
      lastDialog.querySelector("input").value = "icons/from-empty.dmi";
      await lastDialog.querySelector("form")._submit();
      await new Promise((r) => setTimeout(r, 0));

      const allDmiTabs = tabNames().filter((t) => t.title.endsWith(".dmi") || t.title === "dk_sprites");
      assert.deepEqual(allDmiTabs, [
        { title: "icons/existing.dmi", selected: "false", dot: true },
        { title: "icons/created.dmi", selected: "false", dot: false },
        { title: "icons/from-empty.dmi", selected: "true", dot: false },
      ], "creating from an empty dmi tab must reuse the empty tab without leaving an orphan");

      const overviewDot = () => tabNames().find((t) => t.title === "dk_overviewPage")?.dot;
      assert.equal(overviewDot(), false, "overview tab starts without update dot");
      state = { ...state, info: { ...state.info, self_update: { staged_binary_pending: true } } };
      shell.sync();
      assert.equal(overviewDot(), true, "overview tab shows update dot when Studio binary is staged");
      state = { ...state, info: { ...state.info, self_update: { staged_binary_pending: false }, platform_update: { configured: true, update_available: true } } };
      shell.sync();
      assert.equal(overviewDot(), true, "overview tab shows update dot when platform update is available");
      state = { ...state, info: { ...state.info, platform_update: { configured: true, update_available: false } } };
      shell.sync();
      assert.equal(overviewDot(), false, "overview tab clears update dot once up to date");

      pageLife.abort();
      shell.close();
    } finally {
      if (prevRaf) Object.defineProperty(globalThis, "requestAnimationFrame", prevRaf);
      else delete globalThis.requestAnimationFrame;
      if (prevImgData) Object.defineProperty(globalThis, "ImageData", prevImgData);
      else delete globalThis.ImageData;
      if (prevElement) Object.defineProperty(globalThis, "Element", prevElement);
      else delete globalThis.Element;
      if (prevMatchMedia) Object.defineProperty(globalThis, "matchMedia", prevMatchMedia);
      else delete globalThis.matchMedia;
      if (prevRO) Object.defineProperty(globalThis, "ResizeObserver", prevRO);
      else delete globalThis.ResizeObserver;
      if (prevIO) Object.defineProperty(globalThis, "IntersectionObserver", prevIO);
      else delete globalThis.IntersectionObserver;
      if (prevInputEl) Object.defineProperty(globalThis, "HTMLInputElement", prevInputEl);
      else delete globalThis.HTMLInputElement;
    }
  });
});

test("settingsDock renders BYOND Hub controls, write-only password UX, clear payload, and live badge", async () => {
  await withDom(async ({ dom, services }) => {
    const savedPayloads = [];
    services.withBrowse = (_ctx, f) => f;
    services.saveInstance = async (_path, body) => { savedPayloads.push(body); };
    services.tags = () => services.el("div");
    services.area = (v = "") => { const a = services.el("textarea"); a.value = v; return a; };
    services.numeric = (v = "", min, max) => {
      const i = services.input(String(v), "number");
      if (min != null) i.min = String(min);
      if (max != null) i.max = String(max);
      return i;
    };
    services.action = (text, fn, cls = "") => {
      const b = services.el("button", cls, text);
      b.type = "button";
      b.onclick = fn;
      return b;
    };
    services.copy = () => {};

    const mod = await import(bundleModule('export { settingsDock } from "./server-dock"; export { ServerEdits } from "./server-settings";', "../src/desk/") + "#byond-hub-dock");
    const inst = {
      id: "hub1", name: "HubOne", repo_url: "https://example.org/a.git", branch: "master", dme_path: "a.dme",
      auto_pull_interval_mins: 0, auto_deploy_mode: "manual", webhook_secret: "sec", http_port: 8380,
      bind_addr: "127.0.0.1", byond_native_port: 8382, byond_topic_port: 8382,
      byond_hub: "Exadv1.SpaceStation13", byond_hub_visibility: "visible",
      byond_hub_password_configured: true, byond_hub_address: "play.example:8382",
      lenient: true, fast_init: true, no_cache: false, hot_reload: true, hot_reload_watch: true,
      defines: [], auth_mode: "legacy", server_name: "", server_desc: "", server_region: "", server_tags: [],
      public_url: "", hub_url: "", hub_public_key: "", admin_token: "", auto_start: false, auto_restart: false,
      extra_args: [], extra_env: {}, test_merges: [], resolved_worktree_dir: "/srv/hub1", webhook_path: "/wh",
      runtime: {
        state: "running", git_dirty: false, pending_deploy: false, crash_count: 0,
        telemetry: {
          online: true, ready: true, phase: "ready", players: 5, tick: 100, tick_lag_ms: 50,
          uptime_secs: 60, boot: 1, sampled_at_ms: Date.now(),
          byond_hub: {
            enabled: true, hub: "Exadv1.SpaceStation13", visibility: "visible",
            address: "play.example:8382", registered: true, password_configured: true,
            last_heartbeat_age_secs: 8, last_error: null, status_text: "Lobby", players: 5,
          },
        },
      },
    };
    const life = new dom.window.AbortController();
    const edits = new mod.ServerEdits();
    const layout = { right: 320, rightOpen: true, sections: { "server:byond_hub": true } };
    const desk = { layout, saveLayout: (p) => Object.assign(layout, p), edits: () => edits, changed: () => {}, editLive: () => {}, sampled: () => {} };
    const ctx = {
      root: dom.window.document.body, signal: life.signal, instances: [inst], info: {}, selected: "hub1", embedded: false,
      can: () => true, navigate: () => {}, refresh: async () => {}, sampleFleet: async () => [inst], create: () => {},
    };
    const dock = mod.settingsDock({ ctx, instance: inst, path: "instances/hub1", desk, edits, sync: async () => ({}) });
    edits.changed = () => dock.redraw();
    dom.window.document.body.append(...dock.nodes);

    // Compact dock badge shows registered state and hub path.
    const badge = dom.window.document.querySelector(".dk-srv-hub-bar");
    assert.equal(badge.hidden, false);
    assert.match(badge.textContent, /srv_byondHub_registered/);
    assert.match(badge.textContent, /Exadv1\.SpaceStation13/);

    // Write-only password input shows configured placeholder and clear checkbox is visible.
    const pwInput = dom.window.document.querySelector('input[aria-label="srv_f_byond_hub_password"]');
    assert.equal(pwInput.type, "password");
    assert.equal(pwInput.value, "");
    assert.equal(pwInput.placeholder, "srv_byondHub_pwConfigured");
    const clearRow = [...dom.window.document.querySelectorAll(".dk-fl")].find((r) => r.textContent.includes("srv_f_clear_byond_hub_password"));
    assert.ok(clearRow && !clearRow.hidden);

    // Editing hub path and saving omits password (preserving stored secret).
    const hubInput = dom.window.document.querySelector('input[aria-label="srv_f_byond_hub"]');
    hubInput.value = "Exadv1.NewStation";
    hubInput.oninput();
    const saveBtn = dom.window.document.querySelector("button.primary");
    saveBtn.click();
    await new Promise((r) => setTimeout(r, 10));
    assert.deepEqual(savedPayloads.at(-1), { byond_hub: "Exadv1.NewStation" });

    // Toggling clear password disables password input and sends { clear_byond_hub_password: true }.
    const clearBox = clearRow.querySelector('input[type="checkbox"]');
    clearBox.checked = true;
    clearBox.onchange();
    assert.equal(pwInput.disabled, true);
    saveBtn.click();
    await new Promise((r) => setTimeout(r, 10));
    assert.deepEqual(savedPayloads.at(-1), { clear_byond_hub_password: true });

    // Updating instance to password_configured=false hides clear checkbox and switches placeholder.
    const unsetInst = {
      ...inst,
      byond_hub_password_configured: false,
      runtime: {
        ...inst.runtime,
        telemetry: {
          ...inst.runtime.telemetry,
          byond_hub: { ...inst.runtime.telemetry.byond_hub, registered: false, last_error: "Hub declined" },
        },
      },
    };
    dock.update(unsetInst, { fresh: unsetInst.runtime.telemetry, running: true, review: false, switching: false, prepared: false, allowed: {} });
    assert.equal(pwInput.placeholder, "srv_byondHub_pwUnset");
    assert.equal(clearRow.hidden, true);
    assert.match(badge.textContent, /srv_byondHub_error/);
    life.abort();
  });
});

test("SS14 settings section renders fields, placeholders, header badge, and saves edits", async () => {
  await withDom(async ({ dom, services }) => {
    const savedPayloads = [];
    services.withBrowse = (_ctx, f) => f;
    services.saveInstance = async (_path, body) => { savedPayloads.push(body); };
    services.tags = (values, change) => {
      const box = services.el("div");
      const inp = services.input(values.join(", "));
      inp.oninput = () => change(inp.value.split(",").map((s) => s.trim()).filter(Boolean));
      box.append(inp);
      return box;
    };
    services.area = (v = "") => { const a = services.el("textarea"); a.value = v; return a; };
    services.numeric = (v = "", min, max) => {
      const i = services.input(String(v), "number");
      if (min != null) i.min = String(min);
      if (max != null) i.max = String(max);
      return i;
    };
    services.action = (text, fn, cls = "") => {
      const b = services.el("button", cls, text);
      b.type = "button";
      b.onclick = fn;
      return b;
    };
    services.copy = () => {};

    const mod = await import(bundleModule('export { settingsDock } from "./server-dock"; export { ServerEdits } from "./server-settings";', "../src/desk/") + "#ss14-dock");
    const inst = {
      id: "ss14one", name: "SS14One", repo_url: "https://example.org/a.git", branch: "master", dme_path: "a.dme",
      auto_pull_interval_mins: 0, auto_deploy_mode: "manual", webhook_secret: "sec", http_port: 8380,
      bind_addr: "127.0.0.1", byond_native_port: 8382, byond_topic_port: 8382,
      ss14_port: 12121, ss14_client_pack: "Content.Client.zip", ss14_auth: "optional",
      ss14_public_address: "ss14://play.example.org:12121",
      ss14_hub_urls: ["https://hub.spacestation14.com/"],
      ss14_tags: ["lang:zh", "rp:med"], ss14_desc: "Station on SS14",
      lenient: true, fast_init: true, no_cache: false, hot_reload: true, hot_reload_watch: true,
      defines: [], auth_mode: "legacy", server_name: "", server_desc: "", server_region: "", server_tags: [],
      public_url: "", hub_url: "", hub_public_key: "", admin_token: "", auto_start: false, auto_restart: false,
      extra_args: [], extra_env: {}, test_merges: [], resolved_worktree_dir: "/srv/ss14one", webhook_path: "/wh",
      runtime: { state: "running", git_dirty: false, pending_deploy: false, crash_count: 0 },
    };
    const life = new dom.window.AbortController();
    const edits = new mod.ServerEdits();
    const layout = { right: 320, rightOpen: true, sections: { "server:ss14": true } };
    const desk = { layout, saveLayout: (p) => Object.assign(layout, p), edits: () => edits, changed: () => {}, editLive: () => {}, sampled: () => {} };
    const ctx = {
      root: dom.window.document.body, signal: life.signal, instances: [inst], info: {}, selected: "ss14one", embedded: false,
      can: () => true, navigate: () => {}, refresh: async () => {}, sampleFleet: async () => [inst], create: () => {},
    };
    const dock = mod.settingsDock({ ctx, instance: inst, path: "instances/ss14one", desk, edits, sync: async () => ({}) });
    edits.changed = () => dock.redraw();
    dom.window.document.body.append(...dock.nodes);

    const ss14Sec = [...dom.window.document.querySelectorAll("section.dk-sec")].find((s) => s.textContent.includes("srv_sec_ss14"));
    assert.ok(ss14Sec, "expected ss14 section");
    assert.match(ss14Sec.querySelector(".dk-count").textContent, /:12121 · Hub/);

    const packInput = dom.window.document.querySelector('input[aria-label="srv_f_ss14_client_pack"]');
    const addrInput = dom.window.document.querySelector('input[aria-label="srv_f_ss14_public_address"]');
    const hubsArea = dom.window.document.querySelector('textarea[aria-label="srv_f_ss14_hub_urls"]');
    assert.equal(packInput.placeholder, "Content.Client.zip");
    assert.equal(addrInput.placeholder, "ss14://play.example.org:1212");
    assert.equal(hubsArea.placeholder, "https://hub.spacestation14.com/");

    hubsArea.value = "https://hub.spacestation14.com/\nhttps://custom.hub/";
    hubsArea.oninput();
    const saveBtn = dom.window.document.querySelector("button.primary");
    saveBtn.click();
    await new Promise((r) => setTimeout(r, 10));
    assert.deepEqual(savedPayloads.at(-1), {
      ss14_hub_urls: ["https://hub.spacestation14.com/", "https://custom.hub/"],
    });
    life.abort();
  });
});

test("Community section renders server_codebase, live conflict warning with cleanup, and live-sync vs restart toasts", async () => {
  await withDom(async ({ dom, services }) => {
    const savedPayloads = [];
    const toasts = [];
    let nextSaveResponse = {
      ok: true,
      branding_sync: { attempted: true, applied: true },
      restart_required: false,
    };
    services.withBrowse = (_ctx, f) => f;
    services.saveInstance = async (_path, body) => {
      savedPayloads.push(body);
      return nextSaveResponse;
    };
    services.toast = (msg) => { toasts.push(msg); };
    services.tags = (values, change) => {
      const box = services.el("div");
      const inp = services.input(values.join(", "));
      inp.oninput = () => change(inp.value.split(",").map((s) => s.trim()).filter(Boolean));
      box.append(inp);
      return box;
    };
    services.area = (v = "") => { const a = services.el("textarea"); a.value = v; return a; };
    services.numeric = (v = "", min, max) => {
      const i = services.input(String(v), "number");
      if (min != null) i.min = String(min);
      if (max != null) i.max = String(max);
      return i;
    };
    services.action = (text, fn, cls = "") => {
      const b = services.el("button", cls, text);
      b.type = "button";
      b.onclick = fn;
      return b;
    };
    services.copy = () => {};

    const mod = await import(bundleModule('export { settingsDock } from "./server-dock"; export { ServerEdits } from "./server-settings";', "../src/desk/") + "#community-dock");
    const inst = {
      id: "brand1", name: "BrandOne", repo_url: "https://example.org/a.git", branch: "master", dme_path: "a.dme",
      auto_pull_interval_mins: 0, auto_deploy_mode: "manual", webhook_secret: "sec", http_port: 8380,
      bind_addr: "127.0.0.1", lenient: true, fast_init: true, no_cache: false, hot_reload: true, hot_reload_watch: true,
      defines: [], auth_mode: "legacy", server_name: "Alpha Station", server_desc: "", server_codebase: "",
      server_region: "CN", server_tags: ["MRP"], public_url: "", hub_url: "", hub_public_key: "", admin_token: "",
      auto_start: false, auto_restart: false,
      extra_args: ["--behind-proxy", "--server-name", "Stale CLI"],
      extra_env: {
        DMRUN_SERVER_NAME: "Stale Env",
        DMRUN_SERVER_CODEBASE: "TianGuan13",
        DMRUN_SERVER_LANGUAGE: "zh-CN",
      },
      test_merges: [], resolved_worktree_dir: "/srv/brand1", webhook_path: "/wh",
      runtime: { state: "running", git_dirty: false, pending_deploy: false, crash_count: 0 },
    };
    const life = new dom.window.AbortController();
    const edits = new mod.ServerEdits();
    const layout = { right: 320, rightOpen: true, sections: { "server:community": true } };
    const desk = { layout, saveLayout: (p) => Object.assign(layout, p), edits: () => edits, changed: () => {}, editLive: () => {}, sampled: () => {} };
    const ctx = {
      root: dom.window.document.body, signal: life.signal, instances: [inst], info: {}, selected: "brand1", embedded: false,
      can: () => true, navigate: () => {}, refresh: async () => {}, sampleFleet: async () => [inst], create: () => {},
    };
    const dock = mod.settingsDock({ ctx, instance: inst, path: "instances/brand1", desk, edits, sync: async () => ({}) });
    edits.changed = () => dock.redraw();
    dom.window.document.body.append(...dock.nodes);

    // 1. server_codebase field renders with expected placeholder.
    const cbInput = dom.window.document.querySelector('input[aria-label="srv_f_server_codebase"]');
    assert.ok(cbInput);
    assert.equal(cbInput.placeholder, "TianGuan13 / tgstation / NovaSector");

    // 2. Conflict warning callout is visible with cleanup button for owner.
    const warnBox = dom.window.document.querySelector(".dk-srv-warn");
    assert.ok(warnBox && !warnBox.hidden);
    assert.match(warnBox.textContent, /srv_communityConflictCli/);
    assert.match(warnBox.textContent, /srv_communityConflictEnvActive/);
    assert.match(warnBox.textContent, /srv_communityConflictEnvShadowed/);
    const cleanBtn = warnBox.querySelector('[data-clean-community-conflicts="true"]');
    assert.ok(cleanBtn);

    // 3. Clicking Clean up conflicts removes conflicts, promotes DMRUN_SERVER_CODEBASE, and queues unsaved edits.
    cleanBtn.click();
    assert.equal(warnBox.hidden, true);
    assert.equal(cbInput.value, "TianGuan13");
    assert.equal(edits.form.get("server_codebase"), "TianGuan13");
    assert.equal(edits.form.get("extra_args"), "--behind-proxy");
    assert.deepEqual(edits.form.get("extra_env"), [["DMRUN_SERVER_LANGUAGE", "zh-CN"]]);

    // 4. Saving with live branding sync toasts srv_savedLive.
    const saveBtn = dom.window.document.querySelector("button.primary");
    saveBtn.click();
    await new Promise((r) => setTimeout(r, 10));
    assert.deepEqual(savedPayloads.at(-1), {
      extra_args: ["--behind-proxy"],
      extra_env: { DMRUN_SERVER_LANGUAGE: "zh-CN" },
      server_codebase: "TianGuan13",
    });
    assert.equal(toasts.at(-1), "srv_savedLive");

    // 5. Saving a restart-required change toasts srv_savedRestart.
    nextSaveResponse = {
      ok: true,
      branding_sync: { attempted: false, applied: false },
      restart_required: true,
    };
    const regionInput = dom.window.document.querySelector('input[aria-label="srv_f_server_region"]');
    regionInput.value = "JP";
    regionInput.oninput();
    saveBtn.click();
    await new Promise((r) => setTimeout(r, 10));
    assert.equal(toasts.at(-1), "srv_savedRestart");

    // 6. Operator without manage_instances sees warning but NO cleanup button.
    const opRoot = services.el("div");
    dom.window.document.body.append(opRoot);
    const opEdits = new mod.ServerEdits();
    const opDock = mod.settingsDock({
      ctx: { ...ctx, can: (p) => p === "manage_git" || p === "operate_instance" },
      instance: inst,
      path: "instances/brand1",
      desk,
      edits: opEdits,
      sync: async () => ({}),
    });
    opRoot.append(...opDock.nodes);
    const opWarn = opRoot.querySelector(".dk-srv-warn");
    assert.ok(opWarn && !opWarn.hidden);
    assert.equal(opWarn.querySelector('[data-clean-community-conflicts="true"]'), null);
    life.abort();
  });
});
