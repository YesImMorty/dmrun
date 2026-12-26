import test from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";

const require = createRequire(new URL("../../client/package.json", import.meta.url));
const { outputFiles } = require("esbuild").buildSync({
  stdin: {
    contents: 'export * from "./map-doc"; export * from "./drafts"; export * from "./sessions";',
    resolveDir: fileURLToPath(new URL("../src/world/", import.meta.url)), loader: "ts",
  },
  bundle: true, write: false, format: "esm", target: "es2022",
});
const { MapDocument, makePrefab, draftLevels, DraftStore, DRAFT_KEY, OPEN_MAPS_KEY, OpenMaps, sessionName } = await import(
  "data:text/javascript;base64," + Buffer.from(outputFiles[0].text).toString("base64")
);

const chair = makePrefab("/obj/structure/chair"), table = makePrefab("/obj/structure/table");
const file = (path, sha256 = "a".repeat(64), z = 1, z_levels = [1]) => ({
  path, sha256, tgm: true, width: 4, height: 3, z, z_levels,
  dictionary: { a: [makePrefab("/turf/open/floor"), makePrefab("/area/hall")] }, keys: new Array(12).fill("a"),
});
const open = (path, ...rest) => MapDocument.fromFullMap(file(path, ...rest));
const paths = (doc, x, y, z) => doc.getStack(x, y, z).map((item) => item.path);
const place = (doc, x, y, item, z) => doc.setTileStack(x, y, [item, ...doc.getStack(x, y, z)], z);

function storage(limit = Infinity) {
  const data = new Map();
  return {
    data,
    get length() { return data.size; },
    key: (i) => [...data.keys()][i] ?? null,
    getItem: (key) => data.get(key) ?? null,
    removeItem: (key) => void data.delete(key),
    setItem(key, value) {
      let size = value.length;
      for (const [other, text] of data) if (other !== key) size += text.length;
      if (size > limit) throw new DOMException("full", "QuotaExceededError");
      data.set(key, value);
    },
  };
}
function twoMaps(box = storage()) {
  const maps = new OpenMaps(new DraftStore(box));
  const a = maps.active = maps.add(open("maps/a.dmm")), b = maps.active = maps.add(open("maps/b.dmm"));
  return { maps, a, b, box };
}
const edit = (session, x, y, item) => {
  place(session.doc, x, y, item);
  session.touched = true;
};

test("open maps keep separate edits and separate undo histories", () => {
  const { a, b } = twoMaps();
  edit(a, 1, 1, chair);
  edit(b, 1, 1, table);
  edit(b, 2, 1, table);
  assert.ok(a.doc.undo());
  assert.equal(a.doc.dirty, false);
  assert.equal(a.doc.canUndo, false);
  assert.equal(b.doc.totalChangedTiles, 2);
  assert.ok(b.doc.undo());
  assert.deepEqual(paths(b.doc, 1, 1), ["/obj/structure/table", "/turf/open/floor", "/area/hall"]);
  assert.ok(a.doc.redo());
  assert.deepEqual(paths(a.doc, 1, 1)[0], "/obj/structure/chair");
  assert.deepEqual(paths(b.doc, 2, 1), ["/turf/open/floor", "/area/hall"]);
});

test("every map has its own draft and the first one keeps the old key", () => {
  const { maps, a, b, box } = twoMaps();
  edit(a, 1, 1, chair);
  edit(b, 2, 2, table);
  maps.keep(a);
  maps.keep(b);
  assert.deepEqual([...box.data.keys()], [DRAFT_KEY, `${DRAFT_KEY}.${b.id}`]);
  assert.equal(maps.drafts.read(a.id).path, "maps/a.dmm");
  assert.equal(maps.drafts.read(b.id).edits[0].stack[0].path, "/obj/structure/table");
  a.doc.undo();
  a.touched = true;
  maps.keep(a);
  assert.deepEqual([...box.data.keys()], [`${DRAFT_KEY}.${b.id}`]);
  maps.close(b);
  assert.equal(box.data.size, 0);
});

test("a map without new edits never touches a stored draft", () => {
  const box = storage();
  box.data.set(DRAFT_KEY, JSON.stringify(oldDraft()));
  const maps = new OpenMaps(new DraftStore(box));
  const starter = maps.active = maps.add(MapDocument.createStarterStation(), true);
  assert.notEqual(starter.id, "");
  maps.keep(starter);
  assert.ok(box.data.has(DRAFT_KEY));
});

test("after a reload all open maps come back, with their unsaved mark", () => {
  const { maps, a, b, box } = twoMaps();
  edit(a, 1, 1, chair);
  maps.keep(a);
  b.camera = { x: 3, y: 2, zoom: 48 };
  maps.remember();
  const later = new OpenMaps(new DraftStore(box)), shown = later.recover();
  assert.deepEqual(later.list.map(sessionName), ["a.dmm", "b.dmm"]);
  assert.equal(shown.id, b.id);
  assert.deepEqual(shown.camera, b.camera);
  assert.deepEqual(later.unsaved.map((session) => session.id), [a.id]);
  assert.equal(later.recover(), shown);
  assert.equal(later.list.length, 2);
});

test("a draft that an older Studio wrote is found and restored", () => {
  const box = storage();
  box.data.set(DRAFT_KEY, JSON.stringify(oldDraft()));
  const maps = new OpenMaps(new DraftStore(box)), found = maps.recover();
  assert.equal(found.id, "");
  assert.equal(sessionName(found), "a.dmm");
  assert.ok(maps.dirty(found));
  const doc = open("maps/a.dmm");
  assert.equal(doc.applyDraftSnapshot(maps.drafts.read("")), 2);
  assert.deepEqual(paths(doc, 3, 2), ["/obj/structure/chair", "/turf/open/floor", "/area/hall"]);
  assert.deepEqual(paths(doc, 4, 2), paths(doc, 3, 2));
});

test("damaged storage opens nothing and breaks nothing", () => {
  for (const raw of ["", "{", "null", "[]", '{"maps":7}', '{"active":"","maps":[null,{"id":4},{"id":"x","z":1}]}']) {
    const box = storage();
    box.data.set(OPEN_MAPS_KEY, raw);
    box.data.set(DRAFT_KEY, raw);
    assert.equal(new OpenMaps(new DraftStore(box)).recover(), undefined, raw);
  }
  assert.equal(new OpenMaps(new DraftStore(undefined)).recover(), undefined);
});

test("a draft that does not fit is reported and the last good one stays", () => {
  const { maps, a, box } = twoMaps(storage(700));
  edit(a, 1, 1, chair);
  maps.keep(a);
  assert.equal(a.draftFailed, false);
  const good = box.data.get(DRAFT_KEY);
  for (let x = 1; x <= 4; x++) edit(a, x, 2, makePrefab("/obj/item/" + "long".repeat(20) + x));
  maps.keep(a);
  assert.equal(a.draftFailed, true);
  assert.equal(box.data.get(DRAFT_KEY), good);
});

test("only an untouched starter map gives way to an opened one", () => {
  const maps = new OpenMaps(new DraftStore(storage()));
  const starter = maps.active = maps.add(MapDocument.createStarterStation(), true);
  assert.ok(maps.replaceable(starter));
  edit(starter, 1, 1, chair);
  assert.equal(maps.replaceable(starter), false);
  starter.doc.undo();
  assert.equal(maps.replaceable(starter), false);
});

test("a map without a file comes back from its draft as it was", () => {
  const merged = MapDocument.fromMergedMap({
    width: 4, height: 3, z_levels: [1, 2], first_layer: file("maps/low.dmm"),
    sources: [{ z: 1, path: "maps/low.dmm", source_z: 1 }, { z: 2, path: "maps/high.dmm", source_z: 1 }],
  }, "Station", ["Low", "High"]);
  place(merged, 2, 2, chair);
  const back = MapDocument.fromDraft(JSON.parse(JSON.stringify(merged.toDraftSnapshot())));
  assert.equal(back.displayTitle, "Station");
  assert.equal(back.zNames.get(2), "High");
  assert.deepEqual(back.zSources.get(2), { path: "maps/high.dmm", sourceZ: 1 });
  assert.equal(back.hasZLoaded(2), false);
  assert.equal(back.serializeTgm(), merged.serializeTgm());
});

test("a draft names every level it has edits on", () => {
  const doc = open("maps/a.dmm", undefined, 1, [1, 2, 3]);
  doc.loadZLevel(file("maps/a.dmm", undefined, 3, [1, 2, 3]), { switchTo: false, targetZ: 3 });
  place(doc, 1, 1, chair, 1);
  place(doc, 1, 1, chair, 3);
  assert.deepEqual([...draftLevels(doc.toDraftSnapshot())], [1, 3]);
});

test("edits made while a save is on its way stay unsaved", () => {
  const doc = open("maps/a.dmm");
  place(doc, 1, 1, chair);
  place(doc, 2, 1, chair);
  const sent = doc.tilesNow();
  place(doc, 3, 1, table);
  doc.undo();
  doc.undo();
  place(doc, 4, 3, table);
  doc.markSaved("b".repeat(64), sent);
  assert.equal(doc.sha256, "b".repeat(64));
  assert.deepEqual(doc.buildDiffEdits(false).map(({ x, y }) => [x, y]), [[2, 1], [4, 3]]);
  const calm = open("maps/a.dmm");
  place(calm, 1, 1, chair);
  calm.markSaved("b".repeat(64), calm.tilesNow());
  assert.equal(calm.dirty, false);
  calm.undo();
  assert.equal(calm.totalChangedTiles, 1);
  calm.redo();
  assert.equal(calm.dirty, false);
});

test("markSaved preserves unsaved edits on a Z-level loaded mid-save", () => {
  const doc = open("maps/a.dmm", undefined, 1, [1, 2]);
  place(doc, 1, 1, chair, 1);
  const sent = doc.tilesNow();
  assert.equal(sent.has(2), false);
  doc.loadZLevel(file("maps/a.dmm", undefined, 2, [1, 2]), { switchTo: false, targetZ: 2 });
  place(doc, 2, 2, table, 2);
  doc.markSaved("b".repeat(64), sent);
  assert.equal(doc.sha256, "b".repeat(64));
  assert.equal(doc.dirty, true);
  assert.equal(doc.totalChangedTiles, 1);
  assert.deepEqual(doc.buildDiffEdits(false).map(({ x, y, z }) => [x, y, z]), [[2, 2, 2]]);
  doc.undo();
  assert.equal(doc.dirty, false);
  doc.redo();
  assert.equal(doc.dirty, true);
});

test("OpenMaps.keep ignores a closed session whose ID was reused", () => {
  const box = storage();
  const maps = new OpenMaps(new DraftStore(box));
  const first = maps.active = maps.add(open("maps/a.dmm"));
  edit(first, 1, 1, chair);
  const sent = first.doc.tilesNow();
  maps.close(first);
  const reused = maps.active = maps.add(open("maps/b.dmm"));
  assert.equal(reused.id, first.id);
  edit(reused, 2, 2, table);
  maps.keep(reused);
  assert.equal(maps.drafts.read(reused.id)?.path, "maps/b.dmm");

  // An in-flight save finishing on the closed session must neither drop nor overwrite the new tab's draft
  first.doc.markSaved("b".repeat(64), sent);
  first.touched = true;
  maps.keep(first);
  assert.equal(maps.drafts.read(reused.id)?.path, "maps/b.dmm");
  assert.equal(maps.drafts.read(reused.id)?.edits[0].stack[0].path, "/obj/structure/table");

  edit(first, 1, 2, chair);
  maps.keep(first);
  assert.equal(maps.drafts.read(reused.id)?.path, "maps/b.dmm");
  assert.equal(maps.drafts.read(reused.id)?.edits[0].stack[0].path, "/obj/structure/table");
});

function oldDraft() {
  return {
    format: "dmrun-world-doc-v2", path: "maps/a.dmm", sha256: "a".repeat(64), width: 4, height: 3, z: 1, z_levels: [1],
    edits: [{ x: 3, y: 2, z: 1, stack: [chair, makePrefab("/turf/open/floor"), makePrefab("/area/hall")], repeat: [[4, 2, 1]] }],
    updated_at: 1,
  };
}
