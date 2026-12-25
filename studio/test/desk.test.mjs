import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { keyLabel, KEY_PRESETS, parseKeys, strongCommand } from "../src/desk/keys.ts";
import { clampSize, defaultLayout, fitLayout, LIMITS, parseLayout } from "../src/desk/layout.ts";
import { deskMessages } from "../src/desk/messages.ts";
import { TabList, tabView, viewTab } from "../src/desk/tabs.ts";
import { dmText, readText } from "../src/world/dm-text.ts";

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
  const rows = deskMessages.trim().split("\n").map((line) => line.split("|"));
  assert.equal(new Set(rows.map(([key]) => key)).size, rows.length);
  for (const row of rows) {
    assert.equal(row.length, 8, row[0]);
    assert.ok(row.every((cell) => cell.trim()), row[0]);
    const holes = row.slice(1).map((cell) => (cell.match(/\{\w+\}/g) ?? []).sort().join());
    assert.equal(new Set(holes).size, 1, row[0]);
  }
});
