import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import { keyLabel, KEY_PRESETS, parseKeys, strongCommand } from "../src/desk/keys.ts";
import { clampSize, defaultLayout, fitLayout, LIMITS, parseLayout } from "../src/desk/layout.ts";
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

test("the flat style is off unless it is asked for", async () => {
  const [html, main, css] = await Promise.all([file("../dist/index.html"), file("../src/main.ts"), file("../dist/desk.css")]);
  assert.doesNotMatch(html, /desk\.(?:js|css)|data-style/);
  assert.match(main, /if \(!embedded && \(q\.get\("style"\) \|\| preference\("style"\)\) === "flat"\) await setFlat\(true\)/);
  // The connect dialog must not need another file, an older server may not have it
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

test("the map tab stays, other tabs open once per file and are remembered", () => {
  const list = TabList.parse(null);
  list.show("dmi", "icons/obj/chairs.dmi");
  list.show("operator");
  list.show("dmi", "icons/obj/tables.dmi");
  list.show("dmi", "icons/obj/chairs.dmi");
  assert.equal(list.tabs.length, 4);
  const again = TabList.parse(String(list));
  assert.deepEqual(again.tabs, list.tabs);
  assert.equal(again.active.path, "icons/obj/chairs.dmi");
  again.close(again.tabs[0]);
  assert.equal(again.tabs[0].kind, "map");
  while (again.tabs.length > 1) again.close(again.tabs[1]);
  assert.equal(again.active.kind, "map");
  const old = TabList.parse('{"tabs":[{"kind":"map"},{"kind":"other"},{"kind":"dmi","path":"a.dmi"}],"active":2}');
  assert.deepEqual(old.tabs, [{ kind: "map", map: "" }, { kind: "dmi", path: "a.dmi" }]);
  assert.equal(old.active.path, "a.dmi");
  for (const kind of ["map", "dmi", "gags", "dmm", "overview", "operator", "developer", "access"]) {
    const { view, tool } = tabView(kind);
    assert.equal(viewTab(view, tool), kind);
  }
});

test("every open map has a tab that comes and goes with it", () => {
  const list = TabList.parse(null);
  list.show("dmi", "a.dmi");
  list.show("map");
  list.sync(["", "m2"], "m2");
  assert.deepEqual(list.tabs.map((tab) => tab.map ?? tab.kind), ["", "m2", "dmi"]);
  assert.equal(list.active.map, "m2");
  list.show("dmi", "a.dmi");
  list.sync(["", "m2", "m3"], "m3");
  assert.equal(list.active.kind, "dmi");
  assert.equal(list.show("map").map, "m3");
  const again = TabList.parse(String(list));
  assert.deepEqual(again.tabs, list.tabs);
  assert.equal(again.active.map, "m3");
  list.sync(["m2"], "m2");
  assert.deepEqual(list.tabs.map((tab) => tab.map ?? tab.kind), ["m2", "dmi"]);
  assert.equal(list.active.map, "m2");
  list.close(list.active);
  assert.equal(list.tabs.length, 2);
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
      styleField: () => services.el("div"),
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
      styleField: () => services.el("div"),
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
