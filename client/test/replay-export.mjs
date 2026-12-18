import { test } from 'node:test';
import assert from 'node:assert/strict';
import { JSDOM } from 'jsdom';
import {
  decodeReplay,
  encodeReplay,
  FLAG_FULL_WORLD,
} from '../dist/replay-format.js';
import { ReplayPlayer } from '../dist/replay-player.js';
import {
  exportReplayClipDmrec,
  formatClipFilename,
  formatTickTime,
} from '../dist/replay-export.js';
import { replayHUD } from '../dist/replay-ui.js';

function makeHeader() {
  return {
    round_id: 'round-42',
    world_name: 'TestStation',
    map_name: 'CentCom',
    max_x: 32,
    max_y: 32,
    max_z: 2,
    icon_size: 32,
    tick_lag: 0.5,
    record_hz: 2,
    started_unix_ms: 1700000000000,
    ended_unix_ms: 1700000060000,
  };
}

async function makeCompressedArchive() {
  const bodies = [
    {
      keyframe: true,
      world_time_start: 0,
      ticks: [{
        tick: 0,
        wt: 0,
        chunks: [{
          z: 1,
          cx: 0,
          cy: 0,
          base: true,
          rows: [
            [1, 5, 5, 1, 'floor', {}],
            [2, 6, 5, 1, 'mob', {}],
            [3, 7, 5, 1, 'table', {}],
          ],
        }],
        mobs: [{ id: 2, name: 'Alice', player: true, x: 6, y: 5, z: 1 }],
      }],
    },
    {
      keyframe: false,
      world_time_start: 5,
      ticks: [
        {
          tick: 1,
          wt: 5,
          chunks: [
            { z: 1, cx: 0, cy: 0, put: [[2, 7, 5, 1, 'mob', {}]] },
            { z: 2, cx: 0, cy: 0, base: true, rows: [[99, 4, 4, 1, 'space', {}]] },
          ],
          mobs: [{ id: 2, name: 'Alice', player: true, x: 7, y: 5, z: 1 }],
          chat: [{ text: 'Tick 1 hello', x: 7, y: 5, z: 1 }],
        },
        {
          tick: 2,
          wt: 10,
          chunks: [{ z: 1, cx: 0, cy: 0, del: [3], put: [[4, 8, 5, 1, 'toolbox', {}]] }],
        },
      ],
    },
    {
      keyframe: true,
      from_base: true,
      world_time_start: 15,
      ticks: [{
        tick: 3,
        wt: 15,
        chunks: [{ z: 1, cx: 0, cy: 0, del: [3], put: [[2, 8, 6, 1, 'mob', {}], [4, 8, 5, 1, 'toolbox', {}]] }],
        mobs: [{ id: 2, name: 'Alice', player: true, x: 8, y: 6, z: 1 }],
        chat: [{ text: 'Tick 3 keyframe', x: 8, y: 6, z: 1 }],
      }],
    },
    {
      keyframe: false,
      world_time_start: 20,
      ticks: [{
        tick: 4,
        wt: 20,
        chunks: [{ z: 1, cx: 0, cy: 0, put: [[2, 9, 6, 1, 'mob', {}]] }],
        mobs: [{ id: 2, name: 'Alice', player: true, x: 9, y: 6, z: 1 }],
      }],
    },
  ];
  const bytes = await encodeReplay(makeHeader(), FLAG_FULL_WORLD, bodies, true);
  return decodeReplay(bytes);
}

test('from_base keyframes, has_base index flags, and put/del row patches seek accurately', async () => {
  const archive = await makeCompressedArchive();
  assert.equal(archive.index.segments[0].has_base, true);
  assert.equal(archive.index.segments[1].has_base, true);
  assert.equal(archive.index.segments[2].has_base, undefined);

  const views = [];
  const player = new ReplayPlayer(archive, (m) => { if (m.t === 'view') views.push(m); });
  player.state.x = 6;
  player.state.y = 5;
  await player.control({ action: 'jump', x: 6, y: 5, z: 1, tick: 3 });
  const at3 = views.at(-1);
  assert.ok(at3);
  const idsAt3 = at3.atoms.map(a => a[0]).sort((a, b) => a - b);
  assert.deepEqual(idsAt3, [1, 2, 4]);
  const aliceAt3 = at3.atoms.find(a => a[0] === 2);
  assert.deepEqual([aliceAt3[1], aliceAt3[2]], [8, 6]);

  // Verify Z=2 chunk introduced in segment 1 survived the from_base keyframe at segment 2.
  await player.control({ action: 'jump', x: 4, y: 4, z: 2 });
  const at3z2 = views.at(-1);
  assert.deepEqual(at3z2.atoms.map(a => a[0]), [99]);

  // Seek backward to tick 1: table #3 must still exist, toolbox #4 must not.
  await player.control({ action: 'jump', x: 6, y: 5, z: 1, tick: 1 });
  const at1 = views.at(-1);
  assert.deepEqual(at1.atoms.map(a => a[0]).sort((a, b) => a - b), [1, 2, 3]);
});

test('exportReplayClipDmrec trims sub-range with valid SHA-256 and matching reconstructed state', async () => {
  const archive = await makeCompressedArchive();
  const progress = [];
  const clipBytes = await exportReplayClipDmrec(archive, {
    startTick: 2,
    endTick: 4,
    onProgress: (p) => progress.push(p),
  });
  assert.ok(progress.length > 0);
  assert.equal(progress.at(-1).phase, 'finalizing');

  // Must decode cleanly with full SHA-256 verification.
  const clip = await decodeReplay(clipBytes);
  assert.equal(clip.index.segments[0].start_tick, 2);
  assert.equal(clip.index.segments.at(-1).end_tick, 4);
  assert.equal(clip.index.segments[0].keyframe, true);
  assert.equal(clip.index.segments[0].has_base, true);

  const views = [];
  const player = new ReplayPlayer(clip, (m) => { if (m.t === 'view') views.push(m); });
  await player.control({ action: 'jump', x: 7, y: 5, z: 1, tick: 2 });
  const at2 = views.at(-1);
  // At tick 2: floor #1, mob #2 at (7,5), toolbox #4 at (8,5), table #3 deleted.
  assert.deepEqual(at2.atoms.map(a => a[0]).sort((a, b) => a - b), [1, 2, 4]);

  // Z=2 base chunk from tick 1 must be carried into tick 2's initial keyframe.
  await player.control({ action: 'jump', x: 4, y: 4, z: 2 });
  assert.deepEqual(views.at(-1).atoms.map(a => a[0]), [99]);

  // Advance to tick 4: mob #2 moved to (9,6) and tick 3 chat preserved.
  await player.control({ action: 'jump', x: 7, y: 5, z: 1, tick: 4 });
  const at4 = views.at(-1);
  const aliceAt4 = at4.atoms.find(a => a[0] === 2);
  assert.deepEqual([aliceAt4[1], aliceAt4[2]], [9, 6]);
  assert.ok(player.state.chat.some(c => c.text.includes('Tick 3 keyframe')));

  // Aborted export rejects cleanly with AbortError.
  const ac = new AbortController();
  ac.abort();
  await assert.rejects(
    () => exportReplayClipDmrec(archive, { startTick: 1, endTick: 3, signal: ac.signal }),
    (err) => err?.name === 'AbortError',
  );
});

test('replayHUD export drawer honors initialOpen, [ / ] shortcuts, and invokes export hooks', async (t) => {
  assert.equal(formatTickTime(130, 10, 2), '01:00');
  assert.equal(formatClipFilename('round 42/beta', 10, 50, 'mp4'), 'dmrun-replay-round-42-beta-10-50.mp4');

  const { window: w } = new JSDOM('<div id="stage"></div>', { pretendToBeVisual: true, url: 'http://localhost/' });
  const savedAbort = Object.getOwnPropertyDescriptor(globalThis, 'AbortController');
  Object.defineProperty(globalThis, 'AbortController', { configurable: true, writable: true, value: w.AbortController });
  t.after(() => {
    if (savedAbort) Object.defineProperty(globalThis, 'AbortController', savedAbort);
    else delete globalThis.AbortController;
    w.close();
  });

  const calls = [];
  let openedDir = 0;
  const hud = replayHUD(w.document, () => {}, 'zh-Hans', {
    rate: 2,
    roundId: 'r1',
    formats: [
      { id: 'av1-mp4', label: 'MP4 (AV1)', ext: 'mp4' },
      { id: 'av1-webm', label: 'WebM (AV1)', ext: 'webm' },
      { id: 'hevc-mp4', label: 'MP4 (H.265/HEVC)', ext: 'mp4' },
    ],
    initialOpen: true,
    openDir: () => { openedDir++; },
    exportVideo: async (opts) => {
      calls.push({ kind: 'video', ...opts });
      return { filename: 'clip.webm', size: 12345 };
    },
    exportDmrec: async (opts) => {
      calls.push({ kind: 'dmrec', ...opts });
      return { filename: 'clip.dmrec', size: 4567 };
    },
  });
  t.after(() => hud.dispose());

  const makeState = (tick) => ({
    tick,
    first: 0,
    last: 100,
    playing: false,
    speed: 1,
    x: 10,
    y: 10,
    z: 1,
    max_x: 32,
    max_y: 32,
    max_z: 1,
    mobs: [],
    pov: false,
    markers: [],
    chat: [],
  });

  hud.update(makeState(20));
  const exportPanel = w.document.querySelector('#replay-hud .export-panel');
  assert.ok(exportPanel && !exportPanel.hidden, 'export drawer opens automatically when initialOpen is true');

  // Switch format selector to WebM (AV1).
  const fmtSelect = w.document.querySelector('#replay-hud .export-grid select');
  assert.ok(fmtSelect);
  fmtSelect.value = 'av1-webm';
  fmtSelect.dispatchEvent(new w.Event('change'));

  // Press '[' at tick 20 and ']' at tick 60 to select range [20, 60].
  w.document.dispatchEvent(new w.KeyboardEvent('keydown', { code: 'BracketLeft', bubbles: true }));
  hud.update(makeState(60));
  w.document.dispatchEvent(new w.KeyboardEvent('keydown', { code: 'BracketRight', bubbles: true }));

  const clipTrack = w.document.querySelector('#replay-hud .clip-track');
  assert.ok(clipTrack && !clipTrack.hidden);
  const clipFill = w.document.querySelector('#replay-hud .clip-fill');
  assert.equal(clipFill.style.left, '20%');
  assert.equal(clipFill.style.width, '40%');

  // Click primary Export Video button and wait a microtask turn.
  const videoBtn = w.document.querySelector('#replay-hud .export-actions button.primary');
  assert.ok(videoBtn);
  assert.ok(videoBtn.textContent.includes('WebM (AV1)'));
  videoBtn.click();
  await new Promise(r => setTimeout(r, 10));
  assert.equal(calls.length, 1);
  assert.equal(calls[0].kind, 'video');
  assert.equal(calls[0].formatId, 'av1-webm');
  assert.equal(calls[0].startTick, 20);
  assert.equal(calls[0].endTick, 60);
  assert.equal(calls[0].watermark, true);

  // Click Export Clip .dmrec button.
  const actionBtns = w.document.querySelectorAll('#replay-hud .export-actions button');
  actionBtns[1].click();
  await new Promise(r => setTimeout(r, 10));
  assert.equal(calls.length, 2);
  assert.equal(calls[1].kind, 'dmrec');
  assert.equal(calls[1].startTick, 20);
  assert.equal(calls[1].endTick, 60);

  // Click Open Replay Folder button.
  actionBtns[3].click();
  assert.equal(openedDir, 1);
});
