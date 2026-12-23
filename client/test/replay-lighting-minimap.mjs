import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { JSDOM } from 'jsdom';
import {
  decodeReplay,
  encodeReplay,
  FLAG_FULL_WORLD,
} from '../dist/replay-format.js';
import {
  EM_MASK_MATRIX,
  EMISSIVE_RELAY_COLOR,
  isHiddenUnderfloorReplayRow,
  ReplayPlayer,
  synthesizeReplayPlaneMasters,
} from '../dist/replay-player.js';
import {
  classifyReplayChunksToGrid,
  decodeBase64Grid,
  encodeGridToBase64,
  formatZLevelLabel,
  hitTestReplayMinimap,
  inferReplayZLevels,
  renderReplayMinimap,
  TERRAIN_BASALT,
  TERRAIN_DOOR,
  TERRAIN_EMPTY,
  TERRAIN_FLOOR,
  TERRAIN_LAVA,
  TERRAIN_PLATING,
  TERRAIN_ROCK,
  TERRAIN_RWALL,
  TERRAIN_STRUCTURE,
  TERRAIN_WALL,
  TERRAIN_WATER,
  TERRAIN_WINDOW,
} from '../dist/replay-minimap.js';
import { replayHUD } from '../dist/replay-ui.js';
import { NativeShell } from '../dist/native-shell.js';

test('synthesizeReplayPlaneMasters wires emissive cutout, two-step ambient cutoff modes, and preserves multi-Z negative planes', () => {
  const atoms = [
    [1, 10, 10, 0, 'floor', {
      i: 'icons/turf/floors.dmi', s: 'plating', p: -6,
      o: [
        { i: 'icons/effects/lighting_object.dmi', p: 10, l: 0.02 },
        { i: 'icons/effects/light_overlays/light_160.dmi', p: 11, b: 2 },
        { i: 'icons/turf/floors/lava_mask.dmi', p: -46, c: [0,0,0,0, 0,0,0,0, 0,0,0,0, 0,0,0,1, 1,0,0,0] },
        { i: 'icons/effects/gravity_pulse.dmi', p: -45 },
        // Multi-Z lower world planes (-113 floor, -112 game, -111 wall) must NOT be hidden!
        { i: 'icons/turf/floors.dmi', s: 'floor', p: -113 },
        { i: 'icons/mob/human.dmi', s: 'human', p: -112 },
        { i: 'icons/turf/walls/wall.dmi', s: 'wall', p: -111 },
        // Multi-Z emissive plane (-46 - 107 = -153) IS emissive!
        { i: 'icons/effects/glow.dmi', p: -153 },
      ],
    }],
  ];

  // 1. Standard mode (default): ambient cutoff 0.28 + *RENDER_PLANE_EMISSIVE inverse mask.
  const std = synthesizeReplayPlaneMasters(atoms, 'standard');
  const plateStd = std.find(s => s[2] === 'replay_lighting_plate');
  assert.ok(plateStd, 'expected replay_lighting_plate');
  assert.equal(plateStd[3].b, 4);
  assert.equal(plateStd[3].a, undefined);
  assert.equal(plateStd[3].filters?.length, 3);
  assert.equal(plateStd[3].filters[0].type, 'color');
  assert.equal(plateStd[3].filters[0].color[16], -0.28);
  assert.equal(plateStd[3].filters[1].type, 'color');
  assert.equal(plateStd[3].filters[1].color[16], 0.28);
  assert.deepEqual(plateStd[3].filters[2], { type: 'alpha', render_source: '*RENDER_PLANE_EMISSIVE', flags: 1 });

  const emMask = std.find(s => s[3].rt === '*RENDER_PLANE_EMISSIVE');
  assert.ok(emMask, 'expected *RENDER_PLANE_EMISSIVE plane master');
  assert.deepEqual(emMask[3].c, [...EM_MASK_MATRIX]);
  const emRelays = std.filter(s => s[2] === 'replay_emissive_relay');
  assert.equal(emRelays.length, 2, 'both -46 and -153 should relay into *RENDER_PLANE_EMISSIVE');
  assert.deepEqual(emRelays[0][3].c, [...EMISSIVE_RELAY_COLOR]);
  assert.equal(emRelays[0][3].p, emMask[3].p);

  // Gravity pulse (-45) stays hidden, while multi-Z world planes (-113, -112, -111) stay visible!
  assert.ok(std.some(s => s[3].p === -45 && s[3].rt === '*replay_hidden_-45'));
  assert.ok(!std.some(s => s[3].p === -113), 'multi-Z floor plane -113 must not be hidden');
  assert.ok(!std.some(s => s[3].p === -112), 'multi-Z game plane -112 must not be hidden');
  assert.ok(!std.some(s => s[3].p === -111), 'multi-Z wall plane -111 must not be hidden');

  // 2. Nightvision mode: ambient cutoff 0.48 + emissive cutout.
  const nv = synthesizeReplayPlaneMasters(atoms, 'nightvision');
  const plateNv = nv.find(s => s[2] === 'replay_lighting_plate');
  assert.equal(plateNv?.[3].filters?.[0].color[16], -0.48);
  assert.equal(plateNv?.[3].filters?.[1].color[16], 0.48);
  assert.deepEqual(plateNv?.[3].filters?.[2], { type: 'alpha', render_source: '*RENDER_PLANE_EMISSIVE', flags: 1 });

  // 3. Fullbright mode: disables lighting darkening (a: 0) while keeping emissives/masks offscreen.
  const fb = synthesizeReplayPlaneMasters(atoms, 'fullbright');
  const plateFb = fb.find(s => s[2] === 'replay_lighting_plate');
  assert.equal(plateFb?.[3].a, 0);
  assert.equal(plateFb?.[3].filters, undefined);
  assert.ok(fb.some(s => s[3].p === -46 && s[3].rt === '*replay_emissive_-46'));
  assert.ok(fb.some(s => s[3].p === -45 && s[3].rt === '*replay_hidden_-45'));

  // Emissive color matrix on non-standard negative plane (e.g. -25) is also recognized as emissive.
  const customEm = synthesizeReplayPlaneMasters([[2, 5, 5, 0, 'rune', {
    o: [
      { i: 'icons/effects/lighting_object.dmi', p: 10 },
      { i: 'icons/effects/rune.dmi', p: -25, c: [0,0,0,0, 0,0,0,0, 0,0,0,0, 0,0,0,1, 1,1,1,0] },
    ],
  }]], 'standard');
  assert.ok(customEm.some(s => s[3].p === -25 && s[3].rt === '*replay_emissive_-25'));
  assert.ok(customEm.some(s => s[3].rt === '*RENDER_PLANE_EMISSIVE'));
});

test('TianGuan13 /obj/machinery/light icons/obj/lighting_overlay.dmi does not hijack FLOOR_PLANE, GAME_PLANE, or EMISSIVE_PLANE', () => {
  const EMISSIVE_COLOR = [0,0,0,0, 0,0,0,0, 0,0,0,0, 0,0,0,1, 1,1,1,0];
  const atoms = [
    [1, 10, 10, 0, 'floor', {
      i: 'icons/turf/floors.dmi', s: 'floor', p: -6,
      o: [
        { i: 'icons/effects/lighting_object.dmi', p: 10, l: 0.02 },
      ],
    }],
    [2, 10, 10, 1, 'light tube', {
      i: 'icons/obj/lighting.dmi', s: 'tube1', p: -4,
      o: [
        { i: 'icons/obj/lighting_overlay.dmi', s: 'tube', p: -46, c: EMISSIVE_COLOR },
        { i: 'icons/obj/lighting_overlay.dmi', s: 'tube', p: -32767 },
        // FLOAT_PLANE inheriting base world plane -4 must never hijack -4 even for effects/lighting_overlay.dmi
        { i: 'icons/effects/lighting_overlay.dmi', s: 'float', p: -32767 },
      ],
    }],
    [3, 11, 10, 1, 'floor light', {
      i: 'icons/obj/lighting.dmi', s: 'floor1', p: -6,
      o: [
        { i: 'icons/obj/lighting_overlay.dmi', s: 'floor', p: -46, c: EMISSIVE_COLOR },
        { i: 'icons/obj/lighting_overlay.dmi', s: 'floor', p: -32767 },
      ],
    }],
    [4, 12, 10, 1, 'glow decal', {
      i: 'icons/effects/effects.dmi', s: 'spark', p: -5, b: 2,
    }],
  ];

  for (const mode of ['standard', 'nightvision', 'fullbright']) {
    const screen = synthesizeReplayPlaneMasters(atoms, mode);
    const lightingMasters = screen.filter(s =>
      ((s[3].f ?? 0) & 128) !== 0
      && (s[2] === 'replay_lighting_master' || s[2] === 'replay_lighting_plate' || s[3].b === 4),
    );
    assert.deepEqual(
      lightingMasters.map(s => s[3].p),
      [10],
      `mode=${mode}: lightingPlanes must contain ONLY plane 10`,
    );

    // FLOOR_PLANE (-6) and GAME_PLANE (-4) must receive NO PLANE_MASTER entries in any mode.
    for (const worldPlane of [-6, -4]) {
      assert.ok(
        !screen.some(s => s[3].p === worldPlane && ((s[3].f ?? 0) & 128) !== 0),
        `mode=${mode}: world plane ${worldPlane} must never receive a PLANE_MASTER`,
      );
    }

    // Plane -46 is always captured as an offscreen emissive source, never as a lighting plane.
    assert.ok(
      screen.some(s => s[3].p === -46 && s[3].rt === '*replay_emissive_-46'),
      `mode=${mode}: expected offscreen emissive capture master for plane -46`,
    );

    const emMask = screen.find(s => s[3].rt === '*RENDER_PLANE_EMISSIVE');
    const light10 = lightingMasters[0];
    if (mode === 'fullbright') {
      assert.equal(emMask, undefined, 'fullbright mode must skip *RENDER_PLANE_EMISSIVE');
      assert.equal(
        screen.filter(s => s[2] === 'replay_emissive_relay').length,
        0,
        'fullbright mode must skip emissive relays',
      );
      assert.equal(light10[3].a, 0);
      assert.equal(light10[3].filters, undefined);
    } else {
      assert.ok(emMask, `mode=${mode}: expected *RENDER_PLANE_EMISSIVE plane master`);
      assert.equal(emMask[3].p, -47);
      const emRelays = screen.filter(s => s[2] === 'replay_emissive_relay');
      assert.equal(emRelays.length, 1);
      assert.equal(emRelays[0][3].rs, '*replay_emissive_-46');
      assert.equal(emRelays[0][3].p, -47);
      const expectedFloor = mode === 'standard' ? 0.28 : 0.48;
      assert.equal(light10[3].filters?.length, 3);
      assert.equal(light10[3].filters[0].color[16], -expectedFloor);
      assert.equal(light10[3].filters[1].color[16], expectedFloor);
      assert.deepEqual(light10[3].filters[2], { type: 'alpha', render_source: '*RENDER_PLANE_EMISSIVE', flags: 1 });
    }
  }
});

test('replay-minimap classifies all terrain classes, infers legacy & metadata Z-levels, and hit-tests nested areas/players', () => {
  const chunks = new Map([
    ['2/0/0', [
      [1, 1, 1, 0, 'space', { i: 'icons/turf/space.dmi', s: 'space' }],
      [2, 2, 1, 0, 'floor', { i: 'icons/turf/floors.dmi', s: 'floor' }],
      [3, 3, 1, 0, 'plating', { i: 'icons/turf/floors.dmi', s: 'plating' }],
      [4, 4, 1, 0, 'basalt', { i: 'icons/turf/floors.dmi', s: 'basalt' }],
      [5, 5, 1, 0, 'wall', { i: 'icons/turf/walls/wall.dmi', s: 'wall', density: 1 }],
      [6, 6, 1, 0, 'reinforced wall', { i: 'icons/turf/walls/reinforced_wall.dmi', s: 'r_wall', density: 1 }],
      [7, 7, 1, 0, 'asteroid rock', { i: 'icons/turf/mining.dmi', s: 'rock', density: 1 }],
      [8, 8, 1, 0, 'floor', { i: 'icons/turf/floors.dmi', s: 'floor' }],
      [9, 8, 1, 1, 'airlock', { i: 'icons/obj/doors/airlocks/station/public.dmi', density: 1 }],
      [10, 9, 1, 0, 'floor', { i: 'icons/turf/floors.dmi', s: 'floor' }],
      [11, 9, 1, 1, 'window', { i: 'icons/obj/smooth_structures/window.dmi', density: 1 }],
      [12, 10, 1, 0, 'lava', { i: 'icons/turf/floors/lava.dmi', s: 'lava-255' }],
      [13, 11, 1, 0, 'chasm', { i: 'icons/turf/floors/chasm.dmi', s: 'chasm' }],
      [14, 12, 1, 0, 'floor', { i: 'icons/turf/floors.dmi', s: 'floor' }],
      [15, 12, 1, 1, 'console', { i: 'icons/obj/machines/computer.dmi', density: 1 }],
    ]],
    ['3/0/0', [
      [20, 4, 4, 0, 'lava', { i: 'icons/turf/floors/lava.dmi', s: 'lava' }],
      [21, 5, 4, 0, 'basalt', { i: 'icons/turf/floors.dmi', s: 'basalt' }],
      [22, 6, 4, 0, 'rock', { i: 'icons/turf/mining.dmi', s: 'rock', density: 1 }],
    ]],
  ]);

  const res = classifyReplayChunksToGrid(chunks, 2, 16, 16);
  assert.equal(res.recorded, true);
  assert.deepEqual([...res.grid.subarray(0, 12)], [
    TERRAIN_EMPTY,
    TERRAIN_FLOOR,
    TERRAIN_PLATING,
    TERRAIN_BASALT,
    TERRAIN_WALL,
    TERRAIN_RWALL,
    TERRAIN_ROCK,
    TERRAIN_DOOR,
    TERRAIN_WINDOW,
    TERRAIN_LAVA,
    TERRAIN_WATER,
    TERRAIN_STRUCTURE,
  ]);

  // Base64 round-trip preserves exact bytes.
  const b64 = encodeGridToBase64(res.grid);
  assert.deepEqual(decodeBase64Grid(b64, 16 * 16), res.grid);

  // Legacy archive auto-decoding (no header.z_levels).
  const legacyMobs = [
    { id: 1, name: 'Admiral', player: true, area: 'Central Command', x: 8, y: 8, z: 1 },
    { id: 2, name: 'Captain', player: true, area: 'Bridge', x: 10, y: 10, z: 2 },
    { id: 3, name: 'Doctor', player: true, area: 'Medbay', x: 12, y: 12, z: 2 },
    { id: 4, name: 'Miner', player: true, area: "Hierophant's Arena", x: 5, y: 5, z: 3 },
    { id: 5, name: 'Trader', player: true, area: 'Donk Trading Outpost', x: 7, y: 7, z: 4 },
  ];
  const legacyZ = inferReplayZLevels(
    { map_name: 'Kilo Station', max_x: 16, max_y: 16, max_z: 5 },
    legacyMobs,
    legacyMobs,
    chunks,
  );
  assert.equal(formatZLevelLabel(legacyZ[0], 'zh-Hans', 1), 'Z1 · 中央司令部 (1人)');
  assert.equal(legacyZ[1].is_station, true);
  assert.equal(formatZLevelLabel(legacyZ[1], 'zh-Hans', 2), 'Z2 · 空间站 · Kilo Station (2人)');
  assert.equal(formatZLevelLabel(legacyZ[2], 'zh-Hans', 1), 'Z3 · 熔岩星 · Lavaland (1人)');
  assert.equal(legacyZ[2].areas?.[0].is_ruin, true);
  assert.ok(formatZLevelLabel(legacyZ[3], 'zh-Hans', 1).includes('Donk Trading Outpost'));
  assert.equal(legacyZ[4].recorded, false);
  assert.equal(formatZLevelLabel(legacyZ[4], 'zh-Hans', 0), 'Z5 · 未录制');
  assert.equal(formatZLevelLabel(legacyZ[4], 'en', 0), 'Z5 · Unrecorded');

  // Metadata-enriched archive preserves authoritative names/areas.
  const enrichedZ = inferReplayZLevels(
    {
      map_name: 'DeltaStation',
      max_x: 100,
      max_y: 100,
      max_z: 2,
      z_levels: [
        {
          z: 1,
          name: 'DeltaStation',
          is_station: true,
          recorded: true,
          areas: [
            { name: 'Lavaland Wastes', min_x: 10, min_y: 10, max_x: 90, max_y: 90, cx: 50, cy: 50, tiles: 6400 },
            { name: "Hierophant's Arena", min_x: 40, min_y: 40, max_x: 60, max_y: 60, cx: 50, cy: 50, tiles: 400, is_ruin: true },
          ],
        },
        { z: 2, name: 'Mining', recorded: false },
      ],
    },
    [],
    [],
    new Map(),
  );
  assert.equal(enrichedZ[0].name, 'DeltaStation');
  assert.equal(enrichedZ[0].areas?.length, 2);
  assert.equal(enrichedZ[1].recorded, false);

  // Hit-testing: smallest enclosing area wins over outer zone, and player dot hits within 8px.
  const hitCenter = hitTestReplayMinimap(140, 140, 280, 280, {
    z: 1,
    maxX: 100,
    maxY: 100,
    zLevel: enrichedZ[0],
    mobs: [{ id: 77, name: 'Miner Bob', player: true, x: 50, y: 50, z: 1 }],
    markers: [{ tick: 12, kind: 'death', label: 'Miner Bob', x: 50, y: 50, z: 1 }],
  });
  assert.equal(hitCenter.area?.name, "Hierophant's Arena");
  assert.equal(hitCenter.player?.id, 77);
  assert.equal(hitCenter.marker?.kind, 'death');
});

test('ReplayPlayer handles lighting control, lazy minimap loading, and smart Z landing center', async () => {
  const header = {
    round_id: 'r-99',
    world_name: 'TGStation',
    map_name: 'Kilo Station',
    max_x: 64,
    max_y: 64,
    max_z: 3,
    icon_size: 32,
    tick_lag: 0.5,
    record_hz: 2,
    started_unix_ms: 1700000000000,
  };
  const bodies = [
    {
      keyframe: true,
      world_time_start: 0,
      ticks: [{
        tick: 0,
        wt: 0,
        chunks: [
          {
            z: 1, cx: 0, cy: 0, base: true,
            rows: [[1, 5, 5, 0, 'floor', {
              i: 'icons/turf/floors.dmi',
              o: [{ i: 'icons/effects/lighting_object.dmi', p: 10 }],
            }]],
          },
          {
            z: 2, cx: 3, cy: 3, base: true,
            rows: [
              [2, 55, 55, 0, 'floor', { i: 'icons/turf/floors.dmi', s: 'floor' }],
              [3, 56, 55, 0, 'wall', { i: 'icons/turf/walls/wall.dmi', density: 1 }],
            ],
          },
        ],
        mobs: [
          { id: 10, name: 'Alice', player: true, area: 'Bridge', x: 55, y: 55, z: 2 },
        ],
      }],
    },
  ];
  const arc = await decodeReplay(await encodeReplay(header, FLAG_FULL_WORLD, bodies, true));
  const views = [];
  const states = [];
  const player = new ReplayPlayer(arc, m => { if (m.t === 'view') views.push(m); }, s => states.push(structuredClone(s)));
  await player.seek(0);

  // Default lighting mode is standard (0.28 cutoff).
  assert.equal(player.state.lighting_mode, 'standard');
  assert.equal(views.at(-1).screen.find(s => s[3].p === 10)?.[3].filters?.[0].color[16], -0.28);

  // Switching to fullbright immediately re-emits frame with a: 0.
  await player.control({ action: 'lighting', mode: 'fullbright' });
  assert.equal(player.state.lighting_mode, 'fullbright');
  assert.equal(views.at(-1).screen.find(s => s[3].p === 10)?.[3].a, 0);

  // Minimap control decodes Z2 terrain before jumping!
  await player.control({ action: 'minimap', z: 2 });
  assert.equal(player.state.minimap?.z, 2);
  assert.equal(player.state.minimap?.recorded, true);
  const grid2 = decodeBase64Grid(player.state.minimap.grid_b64, 64 * 64);
  assert.equal(grid2[(55 - 1) * 64 + (55 - 1)], TERRAIN_FLOOR);
  assert.equal(grid2[(55 - 1) * 64 + (56 - 1)], TERRAIN_WALL);

  // Switching to Z2 from empty corner (5,5) auto-centers on Alice / station at (55,55)!
  await player.control({ action: 'jump', x: 5, y: 5, z: 1 });
  await player.control({ action: 'z', z: 2 });
  assert.deepEqual([player.state.x, player.state.y, player.state.z], [55, 55, 2]);
});

test('replayHUD CSS prevents squished list rows, wires lighting/speed controls, and powers World-Builder Map Navigator', (t) => {
  const dom = new JSDOM('<!doctype html><html lang="zh-Hans"><body><div id="stage"></div></body></html>', {
    pretendToBeVisual: true,
    url: 'http://localhost/',
  });
  const { window } = dom;
  const { document } = window;
  const savedAbort = Object.getOwnPropertyDescriptor(globalThis, 'AbortController');
  Object.defineProperty(globalThis, 'AbortController', { configurable: true, writable: true, value: window.AbortController });
  t.after(() => {
    if (savedAbort) Object.defineProperty(globalThis, 'AbortController', savedAbort);
    else delete globalThis.AbortController;
    dom.window.close();
  });

  const cmds = [];
  const hud = replayHUD(document, c => cmds.push(c), 'zh-Hans');
  const root = document.getElementById('replay-hud');
  const css = root.querySelector('style').textContent;

  // CSS regression checks for squished text fix & clean bar layout.
  assert.match(css, /#replay-hud \.drawer-list\{[^}]*min-height:0/);
  assert.match(css, /#replay-hud \.drawer-list\{[^}]*overscroll-behavior:contain/);
  assert.match(css, /#replay-hud \.picker-item\{[^}]*flex:0 0 auto/);
  assert.match(css, /#replay-hud \.picker-item\{[^}]*overflow:visible/);
  assert.match(css, /#replay-hud \.log-item\{[^}]*flex:0 0 auto/);
  assert.match(css, /#replay-hud \.log-item\{[^}]*overflow:visible/);
  assert.doesNotMatch(css, /#replay-hud output\{[^}]*margin-right:auto/);

  const grid = new Uint8Array(100 * 100);
  grid[(50 - 1) * 100 + (50 - 1)] = TERRAIN_FLOOR;
  const state = {
    tick: 10, first: 1, last: 100, playing: false, speed: 1,
    x: 50, y: 50, z: 2, max_x: 100, max_y: 100, max_z: 3,
    camera: [50, 50, 2], pov: false,
    lighting_mode: 'standard',
    z_levels: [
      { z: 1, name: 'Central Command', recorded: true },
      {
        z: 2, name: 'Kilo Station', is_station: true, recorded: true,
        areas: [{ name: 'Bridge', min_x: 40, min_y: 40, max_x: 60, max_y: 60, cx: 50, cy: 50, tiles: 400 }],
      },
      { z: 3, name: 'Lavaland', recorded: true },
    ],
    minimap: { z: 2, max_x: 100, max_y: 100, rev: 1, recorded: true, grid_b64: encodeGridToBase64(grid) },
    mobs: [{ id: 11, name: 'Alice', player: true, area: 'Bridge', x: 50, y: 50, z: 2 }],
    markers: [],
    chat: [],
  };
  hud.update(state);

  // Speed selector replaces 6 flat speed buttons.
  const speedSel = root.querySelector('select.speed-select');
  assert.ok(speedSel);
  assert.equal(speedSel.options.length, 6);
  speedSel.value = '4';
  speedSel.dispatchEvent(new window.Event('change'));
  assert.deepEqual(cmds.at(-1), { action: 'speed', speed: 4 });

  // 1-click lighting toggle cycles standard -> nightvision -> fullbright -> standard.
  const lightBtn = root.querySelector('button.lighting-btn');
  assert.ok(lightBtn);
  assert.ok(lightBtn.textContent.includes('标准'));
  lightBtn.click();
  assert.deepEqual(cmds.at(-1), { action: 'lighting', mode: 'nightvision' });
  assert.ok(lightBtn.textContent.includes('夜视'));
  lightBtn.click();
  assert.deepEqual(cmds.at(-1), { action: 'lighting', mode: 'fullbright' });
  assert.ok(lightBtn.textContent.includes('全亮'));
  lightBtn.click();
  assert.deepEqual(cmds.at(-1), { action: 'lighting', mode: 'standard' });

  // Decoded Z-level labels in bottom Z selector.
  const zSel = root.querySelector('select.z-select');
  assert.ok([...zSel.options].some(o => o.textContent.includes('中央司令部')));
  assert.ok([...zSel.options].some(o => o.textContent.includes('Kilo Station')));
  assert.ok([...zSel.options].some(o => o.textContent.includes('Lavaland')));

  // Open 2-column World-Builder Map Navigator drawer & switch preview Z.
  const pickerBtn = root.querySelector('.picker-btn');
  pickerBtn.click();
  const minimapZSel = root.querySelector('select.minimap-z-select');
  assert.ok(minimapZSel);
  minimapZSel.value = '3';
  minimapZSel.dispatchEvent(new window.Event('change'));
  assert.deepEqual(cmds.at(-1), { action: 'minimap', z: 3 });

  // Switch back to Z2, click empty tile -> jump, click player dot -> follow.
  minimapZSel.value = '2';
  minimapZSel.dispatchEvent(new window.Event('change'));
  const canvas = root.querySelector('canvas.minimap-canvas');
  canvas.getBoundingClientRect = () => ({ left: 0, top: 0, width: 280, height: 280, right: 280, bottom: 280 });
  // Empty corner tile near top-left (x≈10, y≈90)
  canvas.dispatchEvent(new window.MouseEvent('pointerdown', { button: 0, clientX: 28, clientY: 28, bubbles: true }));
  assert.equal(cmds.at(-1).action, 'jump');
  assert.equal(cmds.at(-1).z, 2);
  // Release drag, then click directly on Alice at (50, 50) -> center (140, 140)
  canvas.dispatchEvent(new window.MouseEvent('pointerup', { button: 0, clientX: 28, clientY: 28, bubbles: true }));
  canvas.dispatchEvent(new window.MouseEvent('pointermove', { clientX: 140, clientY: 140, bubbles: true }));
  assert.ok(root.querySelector('.minimap-caption').textContent.includes('Bridge'));
  canvas.dispatchEvent(new window.MouseEvent('pointerdown', { button: 0, clientX: 140, clientY: 140, bubbles: true }));
  assert.deepEqual(cmds.at(-1), { action: 'follow', mob_id: 11 });

  // renderReplayMinimap gracefully no-ops when 2D context is null (JSDOM).
  assert.doesNotThrow(() => renderReplayMinimap(canvas, {
    z: 2, maxX: 100, maxY: 100, rev: 1, recorded: true, grid, locale: 'zh-Hans', mobs: [], markers: [],
  }));

  hud.dispose();
});

test('NativeShell forwards lighting_mode, z_levels, minimap and routes lighting/minimap controls to Rust', (t) => {
  globalThis.__DMRUN_NATIVE_SHELL_NO_AUTO_BOOT__ = true;
  globalThis.__DMRUN_LAUNCHER_NO_AUTO_BOOT__ = true;
  const testDir = dirname(fileURLToPath(import.meta.url));
  const rawHtml = readFileSync(resolve(testDir, '../src/native-shell.html'), 'utf8');
  const html = rawHtml
    .replace(/<link\b[^>]*rel="stylesheet"[^>]*>/gi, '')
    .replace(/<script\b[^>]*src="[^"]*"[^>]*><\/script>/gi, '');
  const dom = new JSDOM(html, { pretendToBeVisual: true, url: 'http://127.0.0.1:4123/native-shell.html?mode=ingame' });
  const { window } = dom;
  const saved = {};
  for (const k of ['window', 'document', 'HTMLElement', 'HTMLInputElement', 'HTMLSelectElement', 'Event', 'CustomEvent', 'AbortController', 'localStorage']) {
    saved[k] = Object.getOwnPropertyDescriptor(globalThis, k);
    Object.defineProperty(globalThis, k, { configurable: true, writable: true, value: window[k] });
  }
  const sent = [];
  const shell = new NativeShell({ doc: window.document, send: msg => sent.push(msg), autoConnect: false });
  t.after(() => {
    shell.dispose();
    for (const [k, d] of Object.entries(saved)) {
      if (d) Object.defineProperty(globalThis, k, d);
      else delete globalThis[k];
    }
    dom.window.close();
  });

  const grid = new Uint8Array(64 * 64);
  shell.handleHostMessage({
    t: 'replay_state',
    player: {
      tick: 5, first: 1, last: 50, playing: false, speed: 1,
      camera: [32, 32, 2], max_x: 64, max_y: 64, max_z: 3,
      mobs: [{ id: 1, name: 'Alice', player: true, x: 32, y: 32, z: 2 }],
      pov: false,
      lighting_mode: 'nightvision',
      z_levels: [
        { z: 1, name: 'Central Command', recorded: true },
        { z: 2, name: 'Kilo Station', is_station: true, recorded: true },
        { z: 3, name: 'Lavaland', recorded: true },
      ],
      minimap: { z: 2, max_x: 64, max_y: 64, rev: 1, recorded: true, grid_b64: encodeGridToBase64(grid) },
    },
  });

  const hud = window.document.getElementById('replay-hud');
  assert.ok(hud);
  const lightBtn = hud.querySelector('button.lighting-btn');
  assert.equal(lightBtn.dataset.lighting, 'nightvision');

  // Partial tick update from Rust (omitting z_levels & minimap) must preserve prior metadata!
  shell.handleHostMessage({
    t: 'replay_state',
    player: { tick: 6, first: 1, last: 50, playing: true, speed: 1, camera: [33, 32, 2], max_z: 3, mobs: [], pov: false },
  });
  const zSel = hud.querySelector('select.z-select');
  assert.ok([...zSel.options].some(o => o.textContent.includes('Kilo Station')));

  // Clicking lighting button sends { action: 'lighting', mode: 'fullbright' } to Rust.
  lightBtn.click();
  assert.deepEqual(sent.at(-1), {
    t: 'native_action',
    action: 'replay_control',
    payload: { action: 'lighting', mode: 'fullbright' },
  });

  // Opening Map Navigator & changing minimap preview Z sends { action: 'minimap', z: 3 } to Rust.
  hud.querySelector('.picker-btn').click();
  const minimapZSel = hud.querySelector('select.minimap-z-select');
  minimapZSel.value = '3';
  minimapZSel.dispatchEvent(new window.Event('change'));
  assert.deepEqual(sent.at(-1), {
    t: 'native_action',
    action: 'replay_control',
    payload: { action: 'minimap', z: 3 },
  });
});

test('ReplayPlayer filters legacy underfloor pipes, reconciles lagging/deleted player mobs, and supports smooth fractional pan', async () => {
  // 1. Legacy underfloor pipe/cable filtering (a=128 on floor plane <= -5 vs exposed pipes).
  const hiddenCable = [101, 20, 20, 1, 'power cable', { i: 'icons/obj/pipes_n_cables/layer_cable.dmi', s: 'l2', p: -6, a: 128 }];
  const hiddenPipe = [102, 20, 20, 1, 'scrubber pipe', { i: 'icons/obj/pipes_n_cables/!pipes_bitmask.dmi', s: '6_2', p: -6, a: 128 }];
  const exposedPipe = [103, 20, 20, 1, 'exposed pipe', { i: 'icons/obj/pipes_n_cables/!pipes_bitmask.dmi', s: '6_2', p: -6 }];
  const floorTile = [104, 20, 20, 0, 'floor', { i: 'icons/turf/floors.dmi', s: 'floor', p: -6 }];
  assert.equal(isHiddenUnderfloorReplayRow(hiddenCable), true);
  assert.equal(isHiddenUnderfloorReplayRow(hiddenPipe), true);
  assert.equal(isHiddenUnderfloorReplayRow(exposedPipe), false);
  assert.equal(isHiddenUnderfloorReplayRow(floorTile), false);

  // 2. Stale chunk + chunk-boundary deletion reconciliation + smooth fractional pan.
  const heroRow = [500, 15, 20, 2, 'Lyra Q', { i: 'icons/mob/human/human.dmi', s: 'body', p: -4, step: [8, -4] }];
  const lockerMob = [501, 12, 20, 2, 'Hider', { i: 'icons/mob/human/human.dmi', s: 'body', p: -4 }];
  const hdr = {
    round_id: 'r-reconcile', map_name: 'Pubby', max_x: 64, max_y: 64, max_z: 2,
    icon_size: 32, tick_lag: 0.5, record_hz: 2, started_unix_ms: 0, ended_unix_ms: 0,
    asset_base_url: '', asset_hash: '', include_chat: true, include_statpanel: false,
  };
  const bytes = await encodeReplay(hdr, FLAG_FULL_WORLD, [
    {
      keyframe: true,
      world_time_start: 0,
      ticks: [{
        tick: 0, wt: 0,
        chunks: [{ z: 1, cx: 0, cy: 1, rows: [floorTile, hiddenCable, hiddenPipe, exposedPipe, heroRow, lockerMob] }],
        mobs: [
          { id: 500, name: 'Lyra Q', player: true, x: 15, y: 20, z: 1 },
          { id: 501, name: 'Hider', player: true, x: 12, y: 20, z: 1 },
        ],
      }],
    },
    {
      keyframe: false,
      world_time_start: 5,
      ticks: [
        // Tick 1: Lyra Q moved to (18, 20) (chunk 1/1/1) in `mobs`, while chunk 1/0/1 is stale (hero still at 15,20).
        {
          tick: 1, wt: 5,
          mobs: [
            { id: 500, name: 'Lyra Q', player: true, x: 18, y: 20, z: 1 },
            { id: 501, name: 'Hider', player: true, x: 12, y: 20, z: 1 },
          ],
        },
        // Tick 2: Chunk 1/0/1 deletes both hero (crossed into unscanned chunk 1/1/1) and Hider (entered locker on same chunk 1/0/1).
        {
          tick: 2, wt: 10,
          chunks: [{ z: 1, cx: 0, cy: 1, del: [500, 501] }],
          mobs: [
            { id: 500, name: 'Lyra Q', player: true, x: 19, y: 20, z: 1 },
            { id: 501, name: 'Hider', player: true, x: 12, y: 20, z: 1 },
          ],
        },
      ],
    },
  ]);
  const arc = await decodeReplay(bytes);
  const views = [];
  const player = new ReplayPlayer(arc, (m) => { if (m.t === 'view') views.push(m); });
  await player.seek(0);
  await player.control({ action: 'follow', mob_id: 500 });
  const v0 = views.at(-1);
  assert.equal(v0.atoms.some(a => a[0] === 101 || a[0] === 102), false, 'underfloor pipes/cables must be hidden');
  assert.equal(v0.atoms.some(a => a[0] === 103), true, 'exposed pipe must stay visible');

  await player.seek(1);
  const v1 = views.at(-1);
  const lyra1 = v1.atoms.filter(a => a[0] === 500);
  assert.equal(lyra1.length, 1);
  assert.deepEqual([lyra1[0][1], lyra1[0][2]], [18, 20], 'stale chunk hero must reconcile to live mob coords');
  assert.equal(lyra1[0][5].step, undefined, 'reconciled stale hero must strip outdated step offset');

  await player.seek(2);
  const v2 = views.at(-1);
  const lyra2 = v2.atoms.filter(a => a[0] === 500);
  assert.equal(lyra2.length, 1, 'boundary-deleted hero must still be projected into unscanned destination chunk');
  assert.deepEqual([lyra2[0][1], lyra2[0][2]], [19, 20]);
  assert.equal(v2.atoms.some(a => a[0] === 501), false, 'same-chunk deleted mob (inside locker) must NOT be projected');

  // 3. Smooth fractional pan updates sub-tile eyeStep without discrete tile snap.
  await player.control({ action: 'pan', dx: 0.25, dy: -0.25 });
  const vPan = views.at(-1);
  assert.equal(vPan.eyeId, undefined);
  assert.equal(vPan.cx, 19);
  assert.equal(vPan.cy, 20);
  assert.deepEqual(vPan.eyeStep, [8, -8]);
});

test('replayHUD drives continuous smooth WASD panning via rAF without OS key-repeat stutter', (t) => {
  const dom = new JSDOM('<!doctype html><html><body><div id="stage"></div></body></html>', { pretendToBeVisual: true });
  const { window } = dom;
  const { document } = window;
  const prevAbort = Object.getOwnPropertyDescriptor(globalThis, 'AbortController');
  Object.defineProperty(globalThis, 'AbortController', { configurable: true, writable: true, value: window.AbortController });
  const rafQueue = [];
  let nextRaf = 1;
  let fakeNow = 1000;
  window.performance.now = () => fakeNow;
  window.requestAnimationFrame = (cb) => {
    const id = nextRaf++;
    rafQueue.push({ id, cb });
    return id;
  };
  window.cancelAnimationFrame = (id) => {
    const idx = rafQueue.findIndex(item => item.id === id);
    if (idx >= 0) rafQueue.splice(idx, 1);
  };
  const flushRaf = (dtMs) => {
    fakeNow += dtMs;
    const batch = rafQueue.splice(0, rafQueue.length);
    for (const item of batch) item.cb(fakeNow);
  };

  const cmds = [];
  const hud = replayHUD(document, c => cmds.push(c), 'zh-Hans');
  t.after(() => {
    hud.dispose();
    if (prevAbort) Object.defineProperty(globalThis, 'AbortController', prevAbort);
    else delete globalThis.AbortController;
    dom.window.close();
  });
  hud.update({
    tick: 10, first: 0, last: 100, playing: false, speed: 1,
    x: 20, y: 20, z: 1, max_x: 64, max_y: 64, max_z: 2,
    mobs: [], markers: [], chat: [], pov: false,
  });

  // Press D once -> immediate smooth first-frame pan; OS key repeats are ignored.
  document.body.dispatchEvent(new window.KeyboardEvent('keydown', { code: 'KeyD', key: 'd', bubbles: true, cancelable: true }));
  assert.equal(cmds.length, 1);
  assert.equal(cmds[0].action, 'pan');
  assert.ok(cmds[0].dx > 0 && cmds[0].dx < 1, 'initial pan should be smooth fractional step');
  assert.equal(cmds[0].dy, 0);

  document.body.dispatchEvent(new window.KeyboardEvent('keydown', { code: 'KeyD', key: 'd', repeat: true, bubbles: true, cancelable: true }));
  assert.equal(cmds.length, 1, 'OS key repeat must not emit extra discrete jumps');

  // Holding D + W produces smooth diagonal rAF steps, stops cleanly on keyup/blur.
  document.body.dispatchEvent(new window.KeyboardEvent('keydown', { code: 'KeyW', key: 'w', bubbles: true, cancelable: true }));
  flushRaf(16);
  const diag = cmds.at(-1);
  assert.equal(diag.action, 'pan');
  assert.ok(diag.dx > 0 && diag.dy > 0, 'diagonal W+D must pan both axes smoothly');
  assert.ok(Math.abs(diag.dx - diag.dy) < 1e-6);

  // Release keys -> loop halts completely.
  document.body.dispatchEvent(new window.KeyboardEvent('keyup', { code: 'KeyD', key: 'd', bubbles: true }));
  document.body.dispatchEvent(new window.KeyboardEvent('keyup', { code: 'KeyW', key: 'w', bubbles: true }));
  const countAfterRelease = cmds.length;
  flushRaf(16);
  assert.equal(cmds.length, countAfterRelease);

  // Clicking timeline range slider must NOT block subsequent WASD panning.
  const slider = document.querySelector('#replay-hud input[type="range"]');
  slider.dispatchEvent(new window.KeyboardEvent('keydown', { code: 'KeyA', key: 'a', bubbles: true, cancelable: true }));
  assert.equal(cmds.at(-1).action, 'pan');
  assert.ok(cmds.at(-1).dx < 0);
  window.dispatchEvent(new window.Event('blur'));
  const countAfterBlur = cmds.length;
  flushRaf(16);
  assert.equal(cmds.length, countAfterBlur);
});

test('ReplayPlayer lands at primary station center on first frame and minimap opens without blocking on baseChunks', async () => {
  const rows = [];
  let id = 100;
  for (let y = 40; y <= 60; y++) {
    for (let x = 30; x <= 50; x++) {
      rows.push([id++, x, y, 0, 'floor', { i: 'icons/turf/floors.dmi', s: 'floor', p: -20 }]);
    }
  }
  const header = {
    round_id: 'station-center-test',
    map_name: 'MetaStation',
    started_unix_ms: 1700000000000,
    max_x: 128,
    max_y: 128,
    max_z: 3,
    icon_size: 32,
    tick_lag: 0.5,
    record_hz: 2,
    z_levels: [
      { z: 1, name: 'CentCom', traits: ['Centcom'], is_station: false, recorded: true, areas: [] },
      { z: 2, name: 'MetaStation', traits: ['Station'], is_station: true, recorded: true, areas: [] },
      { z: 3, name: 'Space', traits: ['Space'], is_station: false, recorded: false, areas: [] },
    ],
  };
  const bodies = [
    {
      keyframe: true,
      world_time_start: 0,
      ticks: [{
        tick: 0,
        wt: 0,
        chunks: [
          { z: 2, cx: 1, cy: 2, rows: rows.filter(r => r[1] <= 32 && r[2] <= 48) },
          { z: 2, cx: 2, cy: 2, rows: rows.filter(r => r[1] > 32 && r[2] <= 48) },
          { z: 2, cx: 1, cy: 3, rows: rows.filter(r => r[1] <= 32 && r[2] > 48) },
          { z: 2, cx: 2, cy: 3, rows: rows.filter(r => r[1] > 32 && r[2] > 48) },
        ],
        mobs: [],
      }],
    },
  ];
  const bytes = await encodeReplay(header, FLAG_FULL_WORLD, bodies, true);
  const archive = await decodeReplay(bytes);
  let baseChunksCalled = 0;
  archive.baseChunks = async () => {
    baseChunksCalled++;
    return new Map();
  };
  const states = [];
  const player = new ReplayPlayer(archive, () => {}, s => states.push({ z: s.z, x: s.x, y: s.y, minimap: s.minimap }));
  await player.seek(0);

  // First frame must land on Z2 (station), right near the geometric center (40, 50), not Z1 (64, 64).
  assert.equal(player.state.z, 2);
  assert.ok(Math.abs(player.state.x - 40) <= 2, `expected x near 40, got ${player.state.x}`);
  assert.ok(Math.abs(player.state.y - 50) <= 2, `expected y near 50, got ${player.state.y}`);

  // Minimap on already-recorded Z2 returns immediately without calling archive.baseChunks.
  await player.control({ action: 'minimap', z: 2 });
  assert.equal(player.state.minimap?.z, 2);
  assert.equal(player.state.minimap?.recorded, true);
  assert.equal(baseChunksCalled, 0);

  // Minimap on known-unrecorded Z3 also returns immediately without blocking on archive.baseChunks.
  await player.control({ action: 'minimap', z: 3 });
  assert.equal(player.state.minimap?.z, 3);
  assert.equal(player.state.minimap?.recorded, false);
  assert.equal(baseChunksCalled, 0);
});

test('replayHUD dockedPanels renders status and chat in host sidebar, hides cmdbar and duplicate HUD buttons, and styles selects dark', async (t) => {
  const { JSDOM } = await import('jsdom');
  const { replayHUD } = await import('../dist/replay-ui.js');
  const dom = new JSDOM(
    '<!doctype html><html><body><div id="stage"></div><aside id="side"><section id="stat-pane"><div id="verbs"></div></section><section id="chat-pane"><div id="out"></div></section><div id="cmdbar"><input id="cmd"></div></aside></body></html>',
    { pretendToBeVisual: true },
  );
  const { window } = dom;
  const { document } = window;
  const prevAbort = Object.getOwnPropertyDescriptor(globalThis, 'AbortController');
  Object.defineProperty(globalThis, 'AbortController', { configurable: true, writable: true, value: window.AbortController });

  const side = document.getElementById('side');
  const statPane = document.getElementById('stat-pane');
  const chatPane = document.getElementById('chat-pane');
  const cmds = [];
  let sidebarToggled = 0;
  const hud = replayHUD(document, c => cmds.push(c), 'zh-Hans', undefined, {
    statContainer: statPane,
    chatContainer: chatPane,
    toggleSidebar: () => {
      sidebarToggled++;
      side.classList.toggle('collapsed');
    },
    isSidebarCollapsed: () => side.classList.contains('collapsed'),
  });
  t.after(() => {
    if (prevAbort) Object.defineProperty(globalThis, 'AbortController', prevAbort);
    else delete globalThis.AbortController;
    dom.window.close();
  });

  assert.equal(document.body.dataset.replayMode, 'true');
  const styleText = document.querySelector('#replay-hud style')?.textContent ?? '';
  assert.match(styleText, /color-scheme:\s*dark/);
  assert.match(styleText, /appearance:\s*none/);
  assert.match(styleText, /body\[data-replay-mode="true"\] #cmdbar/);

  hud.update({
    tick: 42, first: 0, last: 200, playing: false, speed: 1,
    x: 40, y: 50, z: 2, max_x: 128, max_y: 128, max_z: 2,
    mobs: [{ id: 7, name: 'Alice', player: true, x: 40, y: 50, z: 2 }],
    markers: [],
    chat: [{ tick: 12, text: 'Hello station', x: 40, y: 50, z: 2 }],
    statpanels: { active: 'Status', panels: [{ name: 'Status', lines: [['Round', '#42'], ['Time', '01:00']] }] },
    pov: false,
  });

  // Status & chat render inside host sidebar panes, not floating drawers.
  assert.ok(statPane.querySelector('.replay-dock-stat'), 'status panel must mount in #stat-pane');
  assert.match(statPane.textContent, /Round/);
  assert.match(statPane.textContent, /#42/);
  assert.ok(chatPane.querySelector('.replay-dock-chat'), 'chat panel must mount in #chat-pane');
  assert.match(chatPane.textContent, /Hello station/);

  // Clicking a chat row in the docked sidebar jumps to that tick & coords.
  chatPane.querySelector('.log-item')?.click();
  assert.equal(cmds.at(-1)?.action, 'jump');
  assert.equal(cmds.at(-1)?.tick, 12);

  // Floating HUD hides duplicate 聊天/状态栏 buttons and provides a single 侧边栏 button.
  const visibleHudButtons = [...document.querySelectorAll('#replay-hud .bar > button')].filter(b => !b.hidden).map(b => b.textContent);
  assert.ok(!visibleHudButtons.includes('聊天'), 'duplicate floating chat button must be hidden');
  assert.ok(!visibleHudButtons.includes('状态栏'), 'duplicate floating status button must be hidden');
  const sidebarBtn = [...document.querySelectorAll('#replay-hud .bar > button')].find(b => b.textContent === '侧边栏');
  assert.ok(sidebarBtn, 'merged sidebar toggle button should be present');
  sidebarBtn.click();
  assert.equal(sidebarToggled, 1);

  // Disposing restores clean non-replay state.
  hud.dispose();
  assert.equal(document.body.dataset.replayMode, undefined);
  assert.equal(statPane.querySelector('.replay-dock-stat'), null);
  assert.equal(chatPane.querySelector('.replay-dock-chat'), null);
});

test('replayHUD chat category filter pills classify and filter chat messages and NativeShell preserves delta fields', async (t) => {
  const { classifyReplayChatCategory } = await import('../dist/replay-player.js');
  const { replayHUD } = await import('../dist/replay-ui.js');
  const { JSDOM } = await import('jsdom');

  assert.equal(classifyReplayChatCategory({ tick: 1, text: 'Captain says, "Hi"', cat: 'say' }), 'say');
  assert.equal(classifyReplayChatCategory({ tick: 2, text: '<span class="secradio">[Security] Officer says, "Clear"</span>' }), 'radio');
  assert.equal(classifyReplayChatCategory({ tick: 3, text: 'Clown 击中了 Mime！' }), 'combat');
  assert.equal(classifyReplayChatCategory({ tick: 4, text: 'OOC: gg' }), 'ooc');
  assert.equal(classifyReplayChatCategory({ tick: 5, text: 'Central Command Announcement' }), 'system');

  const dom = new JSDOM(
    '<!doctype html><html><body><div id="stage"></div><aside id="side"><section id="stat-pane"></section><section id="chat-pane"></section></aside></body></html>',
    { pretendToBeVisual: true },
  );
  const { window } = dom;
  const { document } = window;
  const prevAbort = Object.getOwnPropertyDescriptor(globalThis, 'AbortController');
  Object.defineProperty(globalThis, 'AbortController', { configurable: true, writable: true, value: window.AbortController });

  const chatPane = document.getElementById('chat-pane');
  const statPane = document.getElementById('stat-pane');
  const cmds = [];
  const hud = replayHUD(document, c => cmds.push(c), 'zh-Hans', undefined, {
    statContainer: statPane,
    chatContainer: chatPane,
  });
  t.after(() => {
    hud.dispose();
    if (prevAbort) Object.defineProperty(globalThis, 'AbortController', prevAbort);
    else delete globalThis.AbortController;
    dom.window.close();
  });

  const chatList = [
    { tick: 10, text: 'Captain says, "Report in"', cat: 'say' },
    { tick: 11, text: '[安全] 警官说道：收到', cat: 'radio' },
    { tick: 12, text: '<span class="danger">Clown hits Mime!</span>', cat: 'combat' },
    { tick: 13, text: 'OOC: good round', cat: 'ooc' },
    { tick: 14, text: 'Shuttle arriving', cat: 'system' },
  ];
  hud.update({
    tick: 15, first: 0, last: 100, playing: false, speed: 1,
    x: 40, y: 50, z: 2, max_x: 128, max_y: 128, max_z: 2,
    mobs: [], markers: [], chat: chatList, pov: false,
  });

  assert.equal(chatPane.querySelectorAll('.log-item').length, 5);
  const radioBtn = chatPane.querySelector('.chat-filters button[data-chat-filter="radio"]');
  assert.ok(radioBtn, 'radio filter button must exist');
  radioBtn.click();
  const radioItems = [...chatPane.querySelectorAll('.log-item')];
  assert.equal(radioItems.length, 1);
  assert.match(radioItems[0].textContent, /收到/);

  const combatBtn = chatPane.querySelector('.chat-filters button[data-chat-filter="combat"]');
  combatBtn.click();
  const combatItems = [...chatPane.querySelectorAll('.log-item')];
  assert.equal(combatItems.length, 1);
  assert.match(combatItems[0].textContent, /Clown hits Mime/);

  const allBtn = chatPane.querySelector('.chat-filters button[data-chat-filter="all"]');
  allBtn.click();
  assert.equal(chatPane.querySelectorAll('.log-item').length, 5);

  // Closing picker emits minimap_close so native backend pauses minimap generation.
  const pickerBtn = document.querySelector('#replay-hud .picker-btn');
  pickerBtn.click();
  pickerBtn.click();
  assert.deepEqual(cmds.at(-1), { action: 'minimap_close' });
});

test('replayHUD preserves picker username DOM across mob-move ticks, follows on pointerdown with coords, and toggles pause optimistically', async (t) => {
  const { replayHUD } = await import('../dist/replay-ui.js');
  const { JSDOM } = await import('jsdom');
  const dom = new JSDOM('<!doctype html><html><body><div id="stage"></div></body></html>', { pretendToBeVisual: true });
  const { window } = dom;
  const { document } = window;
  const prevAbort = Object.getOwnPropertyDescriptor(globalThis, 'AbortController');
  Object.defineProperty(globalThis, 'AbortController', { configurable: true, writable: true, value: window.AbortController });

  const cmds = [];
  const hud = replayHUD(document, c => cmds.push(c), 'zh-Hans');
  t.after(() => {
    hud.dispose();
    if (prevAbort) Object.defineProperty(globalThis, 'AbortController', prevAbort);
    else delete globalThis.AbortController;
    dom.window.close();
  });

  hud.update({
    tick: 10, first: 0, last: 100, playing: true, speed: 1,
    x: 40, y: 50, z: 2, max_x: 128, max_y: 128, max_z: 2,
    mobs: [{ id: 42, name: 'Captain Alice', player: true, area: 'Bridge', x: 50, y: 60, z: 2 }],
    markers: [], chat: [], pov: false,
  });

  // Optimistic pause toggles button label immediately and sends { action: 'pause' }.
  const playBtn = document.querySelector('#replay-hud button.play-btn');
  assert.equal(playBtn.textContent, '暂停');
  playBtn.dispatchEvent(new window.MouseEvent('pointerdown', { button: 0, bubbles: true, cancelable: true }));
  playBtn.click(); // Trailing click after pointerdown must NOT double-toggle!
  assert.equal(playBtn.textContent, '播放');
  assert.equal(cmds.filter(c => c.action === 'pause').length, 1);
  assert.equal(cmds.filter(c => c.action === 'play').length, 0);

  // Open picker drawer and capture the exact DOM <button> node for Captain Alice.
  document.querySelector('#replay-hud .picker-btn').click();
  const rowBefore = document.querySelector('#replay-hud .picker-item[data-mob-id="42"]');
  assert.ok(rowBefore);
  assert.match(rowBefore.querySelector('.p-coord').textContent, /50,60/);

  // Next tick moves Captain Alice from (50,60) -> (51,62): DOM node MUST be preserved in-place!
  hud.update({
    tick: 11, first: 0, last: 100, playing: true, speed: 1,
    x: 40, y: 50, z: 2, max_x: 128, max_y: 128, max_z: 2,
    mobs: [{ id: 42, name: 'Captain Alice', player: true, area: 'Bridge', x: 51, y: 62, z: 2 }],
    markers: [], chat: [], pov: false,
  });
  const rowAfter = document.querySelector('#replay-hud .picker-item[data-mob-id="42"]');
  assert.strictEqual(rowAfter, rowBefore, 'mob coordinate update must NOT destroy picker button DOM node');
  assert.match(rowAfter.querySelector('.p-coord').textContent, /51,62/);

  // Pointerdown on username immediately follows without double-firing.
  rowAfter.dispatchEvent(new window.MouseEvent('pointerdown', { button: 0, bubbles: true, cancelable: true }));
  rowAfter.click();
  const followCmds = cmds.filter(c => c.action === 'follow');
  assert.equal(followCmds.length, 1);
  assert.deepEqual(followCmds[0], { action: 'follow', mob_id: 42 });
});
