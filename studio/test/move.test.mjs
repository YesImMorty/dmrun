import test from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";

const require = createRequire(new URL("../../client/package.json", import.meta.url));
const { outputFiles } = require("esbuild").buildSync({
  stdin: {
    contents: 'export * from "./map-doc"; export * from "./move"; export * from "./layers";',
    resolveDir: fileURLToPath(new URL("../src/world/", import.meta.url)), loader: "ts",
  },
  bundle: true, write: false, format: "esm", target: "es2022",
});
const { MapDocument, makePrefab, moveObject, nudgeObject, clampShift, moveArea, defaultLayerFilter } = await import(
  "data:text/javascript;base64," + Buffer.from(outputFiles[0].text).toString("base64")
);

const chair = makePrefab("/obj/structure/chair"), table = makePrefab("/obj/structure/table"), wall = makePrefab("/turf/closed/wall");
const mouse = { ...makePrefab("/mob/living/mouse"), kind: "mob" };
const floor = makePrefab("/turf/open/floor"), hall = makePrefab("/area/hall");
function map() {
  const doc = MapDocument.fromFullMap({
    path: "a.dmm", sha256: "a".repeat(64), tgm: true, width: 5, height: 4, z: 1, z_levels: [1],
    dictionary: { a: [floor, hall] }, keys: new Array(20).fill("a"),
  });
  return doc;
}
const start = (doc, ...tiles) => {
  for (const [x, y, ...items] of tiles) doc.setTileStack(x, y, items.some((item) => item.kind === "turf") ? [...items, hall] : [...items, floor, hall]);
  doc.markSaved("b".repeat(64));
  doc.undoStack = [];
  return all(doc);
};
const names = (doc, x, y) => doc.getStack(x, y).map((item) => item.path.split("/").at(-1));
const all = (doc) => JSON.stringify(Array.from({ length: 20 }, (_, i) => doc.getStack((i % 5) + 1, Math.floor(i / 5) + 1)));
const undoAll = (doc) => {
  let steps = 0;
  while (doc.undo()) steps++;
  return steps;
};

test("an object goes on top of the tile it is dragged to, in one undo step", () => {
  const doc = map(), before = start(doc, [1, 1, chair, table], [3, 1, mouse]);
  doc.beginBatch("move");
  assert.deepEqual(moveObject(doc, { x: 1, y: 1, z: 1, index: 0 }, { x: 3, y: 1 }), { x: 3, y: 1, z: 1, index: 1 });
  doc.commitBatch();
  assert.deepEqual([names(doc, 1, 1), names(doc, 3, 1)], [["table", "floor", "hall"], ["mouse", "chair", "floor", "hall"]]);
  assert.equal(undoAll(doc), 1);
  assert.equal(all(doc), before);
  assert.equal(doc.dirty, false);
  doc.redo();
  assert.deepEqual(names(doc, 3, 1), ["mouse", "chair", "floor", "hall"]);
});

test("tiles on the way stay as they were, and a drag back leaves no undo step", () => {
  const doc = map(), before = start(doc, [1, 1, chair], [2, 1, table]);
  for (const x of [2, 3, 4, 1]) {
    doc.abortBatch();
    doc.beginBatch("move");
    moveObject(doc, { x: 1, y: 1, z: 1, index: 0 }, { x, y: 1 });
    if (x !== 2) assert.deepEqual(names(doc, 2, 1), ["table", "floor", "hall"]);
  }
  doc.commitBatch();
  assert.equal(all(doc), before);
  assert.equal(doc.canUndo, false);
});

test("a dragged wall takes the place of the floor and leaves empty space, areas stay", () => {
  const doc = map();
  start(doc, [1, 1, chair, wall]);
  assert.equal(moveObject(doc, { x: 1, y: 1, z: 1, index: 2 }, { x: 2, y: 1 }), undefined);
  moveObject(doc, { x: 1, y: 1, z: 1, index: 1 }, { x: 2, y: 1 });
  assert.deepEqual([names(doc, 1, 1), names(doc, 2, 1)], [["chair", "space", "hall"], ["wall", "hall"]]);
  assert.equal(moveObject(doc, { x: 1, y: 1, z: 1, index: 0 }, { x: 9, y: 1 }), undefined);
});

test("the pixel offset counts from what the type has, and going back removes the variable", () => {
  const index = { types: { "/obj/structure/chair": { kind: "obj", pixel_x: 4 } } };
  const doc = map(), at = { x: 1, y: 1, z: 1, index: 0 };
  start(doc, [1, 1, chair]);
  nudgeObject(doc, at, { x: 3, y: -2 }, index);
  assert.deepEqual(doc.getStack(1, 1)[0].vars, [{ key: "pixel_x", value: "7" }, { key: "pixel_y", value: "-2" }]);
  nudgeObject(doc, at, { x: -3, y: 2 }, index);
  assert.deepEqual(doc.getStack(1, 1)[0].vars, []);
  start(doc, [1, 1, makePrefab("/obj/structure/chair", [{ key: "pixel_x", value: "WIDTH / 2" }])]);
  nudgeObject(doc, at, { x: 3, y: 1 }, index);
  assert.deepEqual(doc.getStack(1, 1)[0].vars, [{ key: "pixel_x", value: "WIDTH / 2" }, { key: "pixel_y", value: "1" }]);
});

test("a dragged area takes its objects along, onto itself too, in one undo step", () => {
  const doc = map(), before = start(doc, [1, 1, chair, wall], [2, 1, table], [3, 1, mouse]);
  doc.beginBatch("move_area");
  assert.equal(moveArea(doc, { x: 1, y: 1, width: 2, height: 1 }, { x: 1, y: 0 }, 1, defaultLayerFilter()), true);
  doc.commitBatch();
  assert.deepEqual([1, 2, 3].map((x) => names(doc, x, 1)), [["space", "space"], ["chair", "wall", "hall"], ["table", "floor", "hall"]]);
  assert.equal(undoAll(doc), 1);
  assert.equal(all(doc), before);
});

test("hidden and locked layers stay on both ends of a dragged area", () => {
  const doc = map(), filter = defaultLayerFilter();
  start(doc, [1, 1, chair, mouse, wall], [3, 2, mouse, table]);
  Object.assign(filter.visible, { mobs: false, turf: false });
  filter.locked.area = true;
  moveArea(doc, { x: 1, y: 1, width: 1, height: 1 }, { x: 2, y: 1 }, 1, filter);
  assert.deepEqual([names(doc, 1, 1), names(doc, 3, 2)], [["mouse", "wall", "hall"], ["mouse", "chair", "floor", "hall"]]);
});

test("a dragged area stops at the edge of the map", () => {
  const doc = map(), area = { x: 2, y: 2, width: 2, height: 2 };
  assert.deepEqual(clampShift(doc, area, { x: 9, y: 9 }), { x: 2, y: 1 });
  assert.deepEqual(clampShift(doc, area, { x: -9, y: -9 }), { x: -1, y: -1 });
});

test("replacing a type counts it first and is one undo step", () => {
  const doc = map(), before = start(doc, [1, 1, chair, chair], [3, 2, chair, table]);
  assert.equal(doc.countPath(chair.path), 3);
  assert.equal(doc.replacePath(chair.path, mouse), 3);
  assert.deepEqual([names(doc, 1, 1), names(doc, 3, 2)], [["mouse", "mouse", "floor", "hall"], ["mouse", "table", "floor", "hall"]]);
  assert.equal(doc.countPath(chair.path), 0);
  assert.equal(undoAll(doc), 1);
  assert.equal(all(doc), before);
});
