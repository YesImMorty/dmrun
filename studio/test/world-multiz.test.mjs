import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

const require = createRequire(new URL('../../client/package.json', import.meta.url));
const { buildSync } = require('esbuild');

const { outputFiles } = buildSync({
  stdin: {
    contents: [
      'export { MapDocument } from "./map-doc";',
      'export { parseDmmText, parseAllDmmZLevels } from "./dmm-client-parse";',
      'export { defaultLayerFilter } from "./layers";',
      'export { AtlasManager } from "./atlas";',
      'export { parseColorMatrix, transformPixels } from "./color-matrix";',
      'export { WebGLMapRenderer } from "./renderer-gl";',
    ].join('\n'),
    resolveDir: fileURLToPath(new URL('../src/world/', import.meta.url)),
    loader: 'ts',
  },
  bundle: true,
  write: false,
  format: 'esm',
  target: 'es2022',
  // Stub tools-host (only needed by atlas/editor UI, not map-doc or renderer-gl core).
  banner: {
    js: 'const document = globalThis.document ?? { currentScript: { services: {} } };',
  },
});

const moduleText = outputFiles[0].text + '\n//# sourceURL=world-multiz.js';
const {
  MapDocument,
  parseDmmText,
  parseAllDmmZLevels,
  defaultLayerFilter,
  WebGLMapRenderer,
  AtlasManager, parseColorMatrix, transformPixels,
} = await import('data:text/javascript;base64,' + Buffer.from(moduleText).toString('base64'));

test('MapDocument.mergeParsedMaps pads different dimensions and round-trips multi-Z TGM', () => {
  const deck1 = `// Deck 1 (2x2)
"a" = (/turf/open/floor/iron, /area/station/deck1)
"b" = (/obj/machinery/door/airlock{dir = 4; name = "Main Lock"}, /turf/open/floor/plating, /area/station/deck1)

(1,1,1) = {"
ba
ab
"}
`;

  const deck2 = `// Deck 2 (4x3)
"x" = (/turf/open/openspace, /area/station/deck2)
"y" = (/obj/structure/table, /turf/open/floor/iron/dark, /area/station/deck2)

(1,1,1) = {"
yyyy
yxyy
xxyy
"}
`;

  const merged = MapDocument.mergeParsedMaps([
    { name: 'station_z1.dmm', text: deck1 },
    { name: 'station_z2.dmm', text: deck2 },
  ]);

  assert.equal(merged.width, 4);
  assert.equal(merged.height, 3);
  assert.equal(merged.z, 1);
  assert.deepEqual(merged.zLevels, [1, 2]);
  assert.equal(merged.hasZLoaded(1), true);
  assert.equal(merged.hasZLoaded(2), true);
  assert.equal(merged.path, null);
  assert.equal(merged.sha256, null);

  // Z1 preserved tiles (bottom-left (1,1) is 'a', (2,1) is 'b', (1,2) is 'b', (2,2) is 'a')
  assert.equal(merged.getStack(1, 1, 1)?.[0].path, '/turf/open/floor/iron');
  assert.equal(merged.getStack(2, 1, 1)?.[0].path, '/obj/machinery/door/airlock');
  assert.deepEqual(merged.getStack(2, 1, 1)?.[0].vars, [
    { key: 'dir', value: '4' },
    { key: 'name', value: '"Main Lock"' },
  ]);

  // Z1 out-of-bounds tiles padded with /turf/open/space + /area/space
  const padEast = merged.getStack(3, 1, 1);
  assert.deepEqual(padEast?.map((p) => p.path), ['/turf/open/space', '/area/space']);
  const padNorth = merged.getStack(1, 3, 1);
  assert.deepEqual(padNorth?.map((p) => p.path), ['/turf/open/space', '/area/space']);

  // Z2 full 4x3 tiles
  assert.equal(merged.getStack(1, 1, 2)?.[0].path, '/turf/open/openspace');
  assert.equal(merged.getStack(4, 3, 2)?.[0].path, '/obj/structure/table');

  // Multi-Z TGM serialization emits BOTH Z1 and Z2 and round-trips losslessly
  const tgm = merged.serializeTgm();
  assert.match(tgm, /\(1,1,1\) = \{"/);
  assert.match(tgm, /\(1,1,2\) = \{"/);

  const reparsedLayers = parseAllDmmZLevels(tgm, 'merged.dmm');
  assert.equal(reparsedLayers.length, 2);
  assert.deepEqual(reparsedLayers.map((l) => l.z), [1, 2]);
  assert.equal(reparsedLayers[0].width, 4);
  assert.equal(reparsedLayers[0].height, 3);
  assert.equal(reparsedLayers[1].width, 4);
  assert.equal(reparsedLayers[1].height, 3);

  const roundTripped = MapDocument.mergeParsedMaps([{ name: 'merged.dmm', text: tgm }]);
  assert.equal(roundTripped.width, 4);
  assert.equal(roundTripped.height, 3);
  assert.deepEqual(roundTripped.zLevels, [1, 2]);
  assert.deepEqual(roundTripped.getStack(2, 1, 1), merged.getStack(2, 1, 1));
  assert.deepEqual(roundTripped.getStack(4, 3, 1), merged.getStack(4, 3, 1));
  assert.deepEqual(roundTripped.getStack(1, 1, 2), merged.getStack(1, 1, 2));
  assert.deepEqual(roundTripped.getStack(4, 3, 2), merged.getStack(4, 3, 2));
});

test('MapDocument.mergeParsedMaps stacks a 2-Z file with a 1-Z file into 3 Z-levels', () => {
  const twoZ = `
"a" = (/turf/open/floor/iron, /area/station/z1)
"b" = (/turf/open/openspace, /area/station/z2)

(1,1,1) = {"
aa
aa
"}
(1,1,2) = {"
bb
bb
"}
`;
  const oneZ = `
"c" = (/turf/closed/wall, /area/station/z3)

(1,1,1) = {"
ccc
"}
`;

  const merged = MapDocument.mergeParsedMaps([
    { name: 'base_2z.dmm', text: twoZ },
    { name: 'cap_1z.dmm', text: oneZ },
  ]);

  assert.equal(merged.width, 3);
  assert.equal(merged.height, 2);
  assert.deepEqual(merged.zLevels, [1, 2, 3]);
  assert.equal(merged.getStack(1, 1, 1)?.[0].path, '/turf/open/floor/iron');
  assert.equal(merged.getStack(3, 1, 1)?.[0].path, '/turf/open/space');
  assert.equal(merged.getStack(1, 1, 2)?.[0].path, '/turf/open/openspace');
  assert.equal(merged.getStack(3, 1, 2)?.[0].path, '/turf/open/space');
  assert.equal(merged.getStack(3, 1, 3)?.[0].path, '/turf/closed/wall');
  assert.equal(merged.getStack(1, 2, 3)?.[0].path, '/turf/open/space');

  const tgm = merged.serializeTgm();
  assert.match(tgm, /\(1,1,1\) = \{"/);
  assert.match(tgm, /\(1,1,2\) = \{"/);
  assert.match(tgm, /\(1,1,3\) = \{"/);
});

test('MapDocument.fromMergedMap tracks zSources and lazily pads secondary Z-levels without switching active Z', () => {
  const z1Full = parseDmmText(
    '"a" = (/turf/open/floor/iron, /area/station)\n(1,1,1) = {"\naaa\naaa\n"}\n',
    'z1.dmm',
  );
  const z2Small = parseDmmText(
    '"b" = (/turf/open/openspace, /area/station)\n(1,1,1) = {"\nb\n"}\n',
    'z2.dmm',
  );

  const doc = MapDocument.fromMergedMap(
    {
      width: 3,
      height: 2,
      z_levels: [1, 2],
      sources: [
        { z: 1, path: '_maps/z1.dmm', source_z: 1, width: 3, height: 2 },
        { z: 2, path: '_maps/z2.dmm', source_z: 1, width: 1, height: 1 },
      ],
      first_layer: { ...z1Full, z_levels: [1, 2] },
    },
    'Dual Deck',
    ['Lower Deck', 'Upper Deck'],
  );

  assert.equal(doc.isMerged, true);
  assert.equal(doc.displayTitle, 'Dual Deck');
  assert.equal(doc.z, 1);
  assert.equal(doc.hasZLoaded(1), true);
  assert.equal(doc.hasZLoaded(2), false);
  assert.deepEqual(doc.zSources?.get(2), { path: '_maps/z2.dmm', sourceZ: 1 });
  assert.equal(doc.zNames?.get(1), 'Lower Deck');
  assert.equal(doc.zNames?.get(2), 'Upper Deck');

  // Background-load Z2 with switchTo=false; active Z must stay 1
  doc.loadZLevelPadded(z2Small, 2, false);
  assert.equal(doc.z, 1);
  assert.equal(doc.hasZLoaded(2), true);
  assert.equal(doc.width, 3);
  assert.equal(doc.height, 2);
  assert.equal(doc.getStack(1, 1, 2)?.[0].path, '/turf/open/openspace');
  assert.deepEqual(doc.getStack(3, 2, 2)?.map((p) => p.path), ['/turf/open/space', '/area/space']);
});

test('WebGLMapRenderer composites lower Z-levels beneath /turf/open/openspace with depth tinting', () => {
  const z1 = `
"a" = (/turf/open/floor/iron, /area/station)
"w" = (/turf/closed/wall, /area/station)
(1,1,1) = {"
aw
"}
`;
  const z2 = `
"o" = (/turf/open/openspace, /area/station)
"p" = (/turf/open/floor/plating, /area/station)
(1,1,1) = {"
op
"}
`;
  const z3 = `
"o" = (/turf/open/openspace, /area/station)
(1,1,1) = {"
oo
"}
`;

  const doc = MapDocument.mergeParsedMaps([
    { name: 'd1.dmm', text: z1 },
    { name: 'd2.dmm', text: z2 },
    { name: 'd3.dmm', text: z3 },
  ]);

  // Minimal Canvas2D mock recording fillRect calls and fillStyle colors
  const fillCalls = [];
  const ctx2d = {
    imageSmoothingEnabled: false,
    fillStyle: '',
    globalAlpha: 1,
    save() {},
    restore() {},
    fillRect(x, y, w, h) {
      fillCalls.push({ x, y, w, h, fillStyle: this.fillStyle });
    },
    drawImage() {},
    strokeRect() {},
    clearRect() {},
  };
  const canvas = {
    width: 128,
    height: 64,
    clientWidth: 128,
    clientHeight: 64,
    getBoundingClientRect: () => ({ left: 0, top: 0, width: 128, height: 64 }),
    getContext: (kind) => (kind === '2d' ? ctx2d : null),
  };
  // Atlas stub returning null visuals so deterministic solid placeholder tiles are drawn
  const atlas = {
    getIndex: () => undefined,
    resolveVisual: () => null,
    getSprite: () => undefined,
    hasSheetState: () => undefined,
  };

  const renderer = new WebGLMapRenderer(canvas, atlas);
  assert.equal(renderer.backend, 'canvas2d');

  const filter = defaultLayerFilter();
  const camera = { x: 1.5, y: 1, zoom: 32 };

  // 1. On Z3 with multiZPreview = true:
  //    (1,1) is openspace on Z3 & Z2 -> composites Z1 iron floor with Z-2 depth tint
  //    (2,1) is openspace on Z3 & plating on Z2 -> composites Z2 plating with Z-1 depth tint
  doc.switchZ(3);
  fillCalls.length = 0;
  renderer.render(doc, { camera, filter, grid: false, multiZPreview: true });
  const tileFillsOn = fillCalls.filter((c) => Math.abs(c.w - 32) < 0.5 && Math.abs(c.h - 32) < 0.5);
  assert.equal(tileFillsOn.length, 2, 'both openspace tiles should render their lower-Z floor');

  // Compare with multiZPreview = false: both tiles render un-tinted openspace placeholder
  fillCalls.length = 0;
  renderer.render(doc, { camera, filter, grid: false, multiZPreview: false });
  const tileFillsOff = fillCalls.filter((c) => Math.abs(c.w - 32) < 0.5 && Math.abs(c.h - 32) < 0.5);
  assert.equal(tileFillsOff.length, 2);
  assert.equal(tileFillsOff[0].fillStyle, tileFillsOff[1].fillStyle);

  // With multiZPreview = true, Z1-through-double-openspace (Z-2 tint) differs from Z2-through-openspace (Z-1 tint)
  // AND differs from raw untinted openspace!
  assert.notEqual(tileFillsOn[0].fillStyle, tileFillsOff[0].fillStyle);
  assert.notEqual(tileFillsOn[1].fillStyle, tileFillsOff[1].fillStyle);
  assert.notEqual(tileFillsOn[0].fillStyle, tileFillsOn[1].fillStyle);

  assert.equal(doc.hasOpenspaceTurf(1), false, 'Z1 has no openspace');
  assert.equal(doc.hasOpenspaceTurf(2), true, 'Z2 has openspace at (1,1)');
  assert.equal(doc.hasOpenspaceTurf(3), true, 'Z3 has openspace');

  renderer.dispose();
});

test("saved and unedited Z levels remain isolated across edit, save, undo and redo", () => {
  const doc = MapDocument.createBlank(2, 2, 2);
  const old = doc.getStack(1, 1, 1);
  const wall = [{ kind: "turf", path: "/turf/closed/wall", vars: [] }];
  doc.setTileStack(1, 1, wall);
  assert.deepEqual(doc.getOriginalStack(1, 1), old);
  assert.deepEqual(doc.getStack(1, 1, 2), old);
  doc.markSaved();
  doc.undo();
  assert.deepEqual(doc.getStack(1, 1), old);
  assert.deepEqual(doc.getOriginalStack(1, 1), wall);
  assert.equal(doc.totalChangedTiles, 1);
  doc.redo();
  assert.equal(doc.totalChangedTiles, 0);
  assert.throws(() => MapDocument.createBlank(4096, 4096, 2), /browser limit/);
  const sparse = '"a" = (/turf/open/floor)\n(4096,1,1) = {"\na\n"}\n(1,4096,2) = {"\na\n"}';
  assert.throws(() => MapDocument.mergeParsedMaps([{ name: "sparse.dmm", text: sparse }]), /browser limit/);
});

test("DM color matrices preserve source alpha and procedural fallback respects inherited plane", () => {
  const data = new Uint8ClampedArray([200, 40, 10, 128]);
  transformPixels(data, parseColorMatrix("list(0,0,1, 0,1,0, 1,0,0)"));
  assert.deepEqual([...data], [10, 40, 200, 128]);
  transformPixels(data, parseColorMatrix("list(1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,.5, 1,0,0,0)"));
  assert.deepEqual([...data], [255, 40, 200, 64]);
  assert.equal(parseColorMatrix("list(1,2,bad)"), undefined);
  const atlas = new AtlasManager(() => {});
  atlas.setIndex({ types: { "/turf/open/floor": { kind: "turf", plane: -7, alpha: 128, layer: 2.5 } } });
  const tile = { path: "/turf/open/floor/iron", kind: "turf", vars: [] };
  const visual = atlas.resolveVisual(tile);
  assert.equal(visual.plane, -7);
  assert.equal(visual.layer, 2.5);
  assert.equal(visual.color[3], 128 / 255);
  assert.equal(atlas.resolveVisual({ ...tile, vars: [{ key: "plane", value: "0" }] }).plane, 0);
  atlas.dispose();
});

test("hover reuses tile resolution and edits, layer filters and atlas changes invalidate it", () => {
  let calls = 0, invalidate;
  const atlas = {
    getIndex() {},
    watch(fn) { invalidate = fn; return () => { invalidate = undefined; }; },
    resolveVisual() { calls++; },
  };
  const ctx = { save() {}, restore() {}, fillRect() {}, strokeRect() {} };
  const canvas = { clientWidth: 64, clientHeight: 64, getContext: type => type === "2d" ? ctx : null };
  const renderer = new WebGLMapRenderer(canvas, atlas);
  const doc = MapDocument.createBlank(2, 2);
  const opts = { camera: { x: 1.5, y: 1.5, zoom: 32 }, filter: defaultLayerFilter(), grid: false };
  renderer.render(doc, opts);
  assert.equal(calls, 1);
  renderer.render(doc, { ...opts, hover: { x: 1, y: 2, color: "hover" } });
  assert.equal(calls, 1);
  invalidate();
  renderer.render(doc, opts);
  assert.equal(calls, 2);
  opts.filter.visible.turf = false;
  renderer.render(doc, opts);
  opts.filter.visible.turf = true;
  renderer.render(doc, opts);
  assert.equal(calls, 3);
  doc.setTileStack(1, 1, [{ kind: "turf", path: "/turf/open/space", vars: [] }]);
  renderer.render(doc, opts);
  assert.equal(calls, 5);
  renderer.dispose();
  assert.equal(invalidate, undefined);
});

test("atlas evicts by decoded pixels and avoids reloading victims until the viewport changes", () => {
  const atlas = new AtlasManager(() => {});
  const evicted = [];
  atlas.onEvict(src => evicted.push(src));
  const sheet = path => ({
    path, image: { path }, meta: { sheet_width: 8192, sheet_height: 4096 }, sprites: new Map(),
  });
  atlas.beginViewport("a");
  atlas.insertSheetLru(sheet("one.dmi"));
  atlas.insertSheetLru(sheet("two.dmi"));
  assert.equal(atlas.getStats().sheetsLoaded, 1);
  assert.deepEqual(evicted.map(x => x.path), ["one.dmi"]);
  let requests = 0;
  atlas.loadSheet = async () => { requests++; };
  atlas.hasSheetState("one.dmi", "floor");
  assert.equal(requests, 0);
  atlas.beginViewport("b");
  atlas.hasSheetState("one.dmi", "floor");
  assert.equal(requests, 1);
  atlas.dispose();
  assert.deepEqual(evicted.map(x => x.path), ["one.dmi", "two.dmi"]);
});

test("MapDocument.createLiveSnapshot creates an export-only virtual doc with live Z/origin metadata", () => {
  const tiles = [
    [{ kind: "turf", path: "/turf/open/floor/plating", vars: [] }, { kind: "area", path: "/area/ruin/space/buoy", vars: [] }],
    [{ kind: "turf", path: "/turf/open/space", vars: [] }, { kind: "area", path: "/area/space", vars: [] }],
    [{ kind: "turf", path: "/turf/closed/wall", vars: [] }, { kind: "area", path: "/area/ruin/space/buoy", vars: [] }],
    null,
  ];
  const snap = MapDocument.createLiveSnapshot({
    width: 2,
    height: 2,
    liveZ: 5,
    liveOriginX: 40,
    liveOriginY: 120,
    title: "Live-Z5-Lavaland",
    zLabel: "Z5 · Lavaland",
    tiles,
  });
  assert.equal(snap.isLiveSnapshot, true);
  assert.equal(snap.path, null);
  assert.equal(snap.sha256, null);
  assert.equal(snap.liveZ, 5);
  assert.equal(snap.liveOriginX, 40);
  assert.equal(snap.liveOriginY, 120);
  assert.equal(snap.dirty, false);
  assert.equal(snap.getStack(1, 1)[0].path, "/turf/open/floor/plating");
  // Null tile falls back safely to space turf + area
  assert.equal(snap.getStack(2, 2)[0].path, "/turf/open/space");
  // Mutating a tile marks it dirty and serializes cleanly as TGM
  snap.setTileStack(1, 1, [{ kind: "turf", path: "/turf/open/floor/iron", vars: [] }, { kind: "area", path: "/area/ruin/space/buoy", vars: [] }]);
  assert.equal(snap.dirty, true);
  assert.equal(snap.totalChangedTiles, 1);
  const tgm = snap.serializeTgm();
  assert.match(tgm, /\/turf\/open\/floor\/iron/);
  assert.match(tgm, /\/area\/ruin\/space\/buoy/);
});
