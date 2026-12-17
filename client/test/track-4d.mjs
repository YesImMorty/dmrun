import { test } from 'node:test';
import assert from 'node:assert/strict';
import { JSDOM } from 'jsdom';
import { AcousticHud, acousticSector } from '../dist/acoustic-hud.js';
import { qualityPreset, normalizeQuality, saveQuality, loadQuality } from '../dist/graphics-quality.js';
import { warmRejoinPlan, watchWarmRound, Recovery } from '../dist/shell.js';
import { PovRecorder, isRawTguiIpcPayload, extractReplayChatMessages, extractReplayStatSnapshot } from '../dist/replay-recorder.js';
import {
  ReplayPlayer,
  classifyReplayMobs,
  deriveReplayLocations,
  parseReplayCoordQuery,
} from '../dist/replay-player.js';
import { decodeReplay } from '../dist/replay-format.js';
import { replayHUD } from '../dist/replay-ui.js';
import { SettingsOverlay } from '../dist/settings-overlay.js';

test('x east and z north quantize to eight clockwise sectors', () => {
  const offsets = [[0,3],[3,3],[3,0],[3,-3],[0,-3],[-3,-3],[-3,0],[-3,3]];
  assert.deepEqual(offsets.map(([x,z])=>acousticSector(x,z)),[0,1,2,3,4,5,6,7]);
  assert.equal(acousticSector(0,0),undefined);
  assert.equal(acousticSector(1,10),0);
});

test('HUD merges for 100ms, diffuses behind walls, expires and stops scheduling', t => {
  const {window:w} = new JSDOM('<div id="stage"></div>',{pretendToBeVisual:true});
  t.after(()=>w.close());
  let now = 0, frame;
  w.performance.now = ()=>now;
  w.requestAnimationFrame = fn => { assert.equal(frame,undefined); frame=fn; return 1; };
  const advance = ms => { const next = frame; frame=undefined; next(now=ms); };
  const stage = w.document.getElementById('stage');
  const hud = new AcousticHud(stage);
  const cue = {sector:0,intensity:.6,diffusion:0,category:'sfx',duration_ms:350};
  hud.pulse(cue);
  assert.equal(frame,undefined);
  hud.setMode('minimal');
  hud.pulse(cue);
  const path = stage.querySelector('path');
  const crisp = path.getAttribute('d');
  const opacity = +path.style.opacity;
  advance(99);
  hud.pulse({...cue,diffusion:.85});
  assert.equal(stage.querySelector('path'),path);
  assert.notEqual(path.getAttribute('d'),crisp);
  assert.notEqual(path.getAttribute('stroke-dasharray'),'none');
  advance(200);
  assert.ok(+path.style.opacity < opacity);
  advance(350);
  assert.equal(frame,undefined);
  assert.equal(stage.querySelector('path'),null);
  w.matchMedia = () => ({matches:true});
  hud.setMode('accessibility');
  for (let sector=0;sector<10;sector++) hud.pulse({...cue,sector,duration_ms:9999});
  assert.equal(stage.querySelectorAll('path').length,8);
  advance(450);
  hud.pulse({...cue,sector:1});
  advance(800);
  assert.equal(stage.querySelectorAll('path').length,7);
  assert.equal(stage.querySelector('path').style.opacity,'0.9');
  advance(1250);
  assert.equal(frame,undefined);
});

test('legacy and native beam settings round-trip independently of GI',()=>{
  for (const tier of ['performance','original','high','ultra']) {
    assert.equal(qualityPreset(tier).volumetric,tier==='ultra');
    assert.equal(qualityPreset(tier).dustDensity,.35);
  }
  assert.equal(normalizeQuality({preset:'ultra',volumetric:false}).volumetric,false);
  assert.equal(normalizeQuality({preset:'ultra',volumetricBeams:false}).volumetric,false);
  const q = normalizeQuality({preset:'high',volumetric_beams:true,dust_density:1.3});
  assert.deepEqual([q.volumetric,q.gi2d,q.dustDensity],[true,false,1]);
  let json;
  const storage={getItem:()=>json,setItem:(_,v)=>json=v};
  saveQuality(q,storage);
  assert.deepEqual(loadQuality(storage),q);
});

test('warm jitter spans 40–290ms, a stalled probe returns to cold 3000ms recovery', async t=>{
  const {window:w} = new JSDOM('<div id="stage"></div>');
  t.after(()=>w.close());
  t.mock.timers.enable({apis:['Date','setTimeout']});
  const packet = {t:'reboot',warm:true,previous_boot:7,retry_after_ms:40,jitter_ms:250};
  t.mock.method(Math,'random',()=>1);
  assert.equal(warmRejoinPlan(packet,null).delay,290);
  assert.equal(warmRejoinPlan({t:'reboot'},7),undefined);
  assert.equal(warmRejoinPlan({...packet,warm:false},7),undefined);
  t.mock.method(globalThis,'fetch',()=>new Promise(()=>{}));
  let coldAt, attempts=0;
  const cold = new Recovery('rebooting',7,async()=>{attempts++;return {boot:8};},()=>{},()=>{});
  watchWarmRound(w.document,warmRejoinPlan(packet,null),()=>assert.fail(),()=>{coldAt=Date.now();cold.start();});
  t.mock.timers.tick(3000);
  assert.equal(coldAt,3000);
  t.mock.timers.tick(2999);
  assert.equal(attempts,0);
  t.mock.timers.tick(1);
  assert.equal(attempts,1);
  cold.cancel();
});

test('POV recorder and replay player filter statbrowser TGUI JSON while preserving player chat', async () => {
  assert.equal(isRawTguiIpcPayload('%7b%22type%22%3a%22update_stat%22%2c%22payload%22%3a%7b%7d%7d'), true);
  assert.deepEqual(extractReplayChatMessages('statbrowser:update', '%7b%22type%22%3a%22update_stat%22%7d'), []);
  assert.deepEqual(extractReplayChatMessages('', 'Hello station'), ['Hello station']);
  const rec = new PovRecorder();
  rec.record({ t: 'view', cx: 10, cy: 10, cz: 1, rx: 7, ry: 7, wt: 10, tl: 0.5, atoms: [], screen: [] }, 0);
  rec.record({ t: 'output', control: 'statbrowser:update', text: '%7b%22type%22%3a%22update_stat%22%7d' }, 50);
  rec.record({ t: 'output', control: '', text: 'Real chat line' }, 60);
  const bytes = await rec.save(100);
  const archive = await decodeReplay(bytes);
  const emitted = [];
  const player = new ReplayPlayer(archive, (m) => emitted.push(m));
  await player.seek(player.state.last);
  assert.deepEqual(player.state.chat.map((c) => c.text), ['Real chat line']);
  assert.ok(emitted.some((m) => m.t === 'view'));
});

test('POV recorder and replay player round-trip statbrowser status panels cleanly', async () => {
  const payload = encodeURIComponent(JSON.stringify({
    type: 'update_stat',
    payload: {
      global_data: ['地图: MetaStation', 'Round Time: 05:12', 'Connected: 12'],
    },
  }));
  const parsed = extractReplayStatSnapshot('statbrowser:update', payload);
  assert.ok(parsed);
  assert.equal(parsed.panels[0].lines.length, 3);
  const rec = new PovRecorder();
  rec.record({ t: 'view', cx: 10, cy: 10, cz: 1, rx: 7, ry: 7, wt: 10, tl: 0.5, atoms: [], screen: [] }, 0);
  rec.record({ t: 'output', control: 'statbrowser:update', text: payload }, 50);
  rec.record({ t: 'output', control: '', text: 'Station chat' }, 60);
  const bytes = await rec.save(100);
  const archive = await decodeReplay(bytes);
  const emitted = [];
  const player = new ReplayPlayer(archive, (m) => emitted.push(m));
  await player.seek(player.state.last);
  assert.ok(player.state.statpanels);
  assert.equal(player.state.statpanels.panels[0].lines[0][1], 'MetaStation');
  assert.ok(emitted.some((m) => m.t === 'statpanels'));
  assert.deepEqual(player.state.chat.map((c) => c.text), ['Station chat']);
});

test('replayHUD supports Chinese localization, status panel drawer, collapse/hide (button & H), and drag reset', (t) => {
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
  const hud = replayHUD(document, (c) => cmds.push(c), 'zh-Hans');
  const root = document.getElementById('replay-hud');
  assert.ok(root);
  hud.update({
    tick: 12, first: 1, last: 188, playing: false, speed: 1, z: 1, max_z: 3,
    pov: false, mobs: [{ id: 7, name: '船长' }], markers: [], chat: [{ tick: 12, text: '你好' }],
    statpanels: { active: '状态', panels: [{ name: '状态', lines: [['地图', 'MetaStation']] }] },
  });
  const text = root.textContent || '';
  assert.ok(text.includes('播放') && text.includes('状态栏') && text.includes('隐藏'));
  // Drawer defaults to closed so it does not obstruct the map.
  const statDrawer = root.querySelector('.stat-panel');
  assert.equal(statDrawer.hidden, true);
  const statBtn = [...root.querySelectorAll('button')].find((b) => b.textContent === '状态栏');
  statBtn.click();
  assert.equal(statDrawer.hidden, false);
  assert.ok(statDrawer.textContent.includes('MetaStation'));
  // Collapse via H key and expand via mini button.
  document.dispatchEvent(new window.KeyboardEvent('keydown', { code: 'KeyH', bubbles: true }));
  assert.equal(root.classList.contains('collapsed'), true);
  assert.equal(statDrawer.hidden, true);
  const showBtn = [...root.querySelectorAll('button')].find((b) => b.textContent.includes('控制条'));
  showBtn.click();
  assert.equal(root.classList.contains('collapsed'), false);
  // Dragging updates left/top and double-clicking the grip resets position.
  const grip = root.querySelector('.grip');
  assert.ok(grip);
  root.dispatchEvent(new window.MouseEvent('pointerdown', { button: 0, clientX: 100, clientY: 500, bubbles: true }));
  root.dispatchEvent(new window.MouseEvent('pointermove', { clientX: 220, clientY: 120, bubbles: true }));
  root.dispatchEvent(new window.MouseEvent('pointerup', { bubbles: true }));
  assert.notEqual(root.style.left, '');
  assert.notEqual(root.style.top, '');
  grip.dispatchEvent(new window.MouseEvent('dblclick', { bubbles: true }));
  assert.equal(root.style.left, '');
  assert.equal(root.style.top, '');
  hud.dispose();
});

test('SettingsOverlay localizes all graphics and POV options in zh-Hans without hardcoded English', (t) => {
  const dom = new JSDOM('<!doctype html><html lang="zh-Hans"><body><div id="mount"></div></body></html>', { url: 'http://localhost/' });
  t.after(() => dom.window.close());
  const { window } = dom;
  const { document } = window;
  const savedGlobals = {};
  for (const k of ['window', 'document', 'HTMLElement', 'HTMLInputElement', 'HTMLSelectElement', 'Event', 'localStorage']) {
    savedGlobals[k] = Object.getOwnPropertyDescriptor(globalThis, k);
    Object.defineProperty(globalThis, k, { configurable: true, writable: true, value: window[k] });
  }
  t.after(() => {
    for (const [k, desc] of Object.entries(savedGlobals)) {
      if (desc) Object.defineProperty(globalThis, k, desc);
      else delete globalThis[k];
    }
  });
  const overlay = new SettingsOverlay({
    doc: document,
    mount: document.getElementById('mount'),
    isNative: true,
    locale: 'zh-Hans',
    callbacks: { onUpdateSettings: () => {}, onSetTelemetryStream: () => {} },
  });
  overlay.open('display');
  const txt = document.body.textContent || '';
  assert.ok(txt.includes('HDR 泛光') && txt.includes('电影色调映射') && txt.includes('锐利双线性') && txt.includes('xBR-Lite 像素平滑'));
  assert.ok(!txt.includes('Sharp bilinear') && !txt.includes('Tonemap') && !txt.includes('Volumetric beams'));
  overlay.dispose();
});

test('SettingsOverlay supports floating play-through mode, outside click unfocus, and autoSaveReplayOnExit', (t) => {
  const dom = new JSDOM('<!doctype html><html lang="zh-Hans"><body><div id="view" tabindex="0"></div><div id="mount"></div></body></html>', { url: 'http://localhost/' });
  t.after(() => dom.window.close());
  const { window } = dom;
  const { document } = window;
  const savedGlobals = {};
  for (const k of ['window', 'document', 'HTMLElement', 'HTMLInputElement', 'HTMLSelectElement', 'Event', 'CustomEvent', 'localStorage']) {
    savedGlobals[k] = Object.getOwnPropertyDescriptor(globalThis, k);
    Object.defineProperty(globalThis, k, { configurable: true, writable: true, value: window[k] });
  }
  t.after(() => {
    for (const [k, desc] of Object.entries(savedGlobals)) {
      if (desc) Object.defineProperty(globalThis, k, desc);
      else delete globalThis[k];
    }
  });
  const patches = [];
  const overlay = new SettingsOverlay({
    doc: document,
    mount: document.getElementById('mount'),
    isNative: true,
    allowFloating: true,
    locale: 'zh-Hans',
    callbacks: {
      onUpdateSettings: (p) => patches.push(p),
      onSetTelemetryStream: () => {},
      onSaveSsoProviders: () => {},
      onSaveDirectoryMirrors: () => {},
    },
  });
  overlay.open('gameplay');
  assert.equal(overlay.root.classList.contains('dm-settings-floating'), true);
  assert.equal(overlay.root.classList.contains('dm-settings-focused'), true);
  // Clicking outside drawer clears focused class so gameplay keys work immediately while Settings stays open.
  document.getElementById('view').dispatchEvent(new window.Event('pointerdown', { bubbles: true }));
  assert.equal(overlay.root.classList.contains('dm-settings-focused'), false);
  assert.equal(overlay.isOpen, true);
  // Toggling auto-save full replay on exit emits patch.
  const autoSaveCb = document.getElementById('dm-opt-pov-autosave');
  assert.ok(autoSaveCb);
  autoSaveCb.checked = true;
  autoSaveCb.dispatchEvent(new window.Event('change', { bubbles: true }));
  assert.deepEqual(patches.at(-1), { autoSaveReplayOnExit: true });
  // Toggling dock mode removes floating class.
  const floatToggle = document.getElementById('dm-settings-float-toggle');
  assert.ok(floatToggle);
  floatToggle.click();
  assert.equal(overlay.root.classList.contains('dm-settings-floating'), false);
  overlay.dispose();
});

test('replayBrowser opens file picker on empty path, opens replay dir, and confirms local replay deletion', async (t) => {
  const { replayBrowser, showArchiveList } = await import('../dist/replay-browser.js');
  const dom = new JSDOM('<!doctype html><html lang="zh-Hans"><body><div id="root"></div></body></html>', { url: 'http://localhost/' });
  t.after(() => dom.window.close());
  const { document } = dom.window;
  const opened = [];
  let openedDir = 0;
  const deleted = [];
  const adapter = {
    mode: 'native',
    async listReplays() { return [{ path: '/home/u/.local/share/dmrun/replays/session-1.dmrec', name: 'session-1.dmrec' }]; },
    openReplay(src) { opened.push(src); },
    openReplayDir() { openedDir++; },
    deleteReplay(p) { deleted.push(p); },
  };
  replayBrowser(document.getElementById('root'), adapter, 'zh-Hans');
  await new Promise((r) => setTimeout(r, 10));
  const buttons = [...document.querySelectorAll('button')];
  const openBtn = buttons.find((b) => b.textContent === '打开路径或链接');
  const dirBtn = buttons.find((b) => b.textContent === '打开录像目录');
  assert.ok(openBtn && dirBtn);
  openBtn.click();
  assert.deepEqual(opened, ['']);
  dirBtn.click();
  assert.equal(openedDir, 1);
  // Two-click delete confirmation on local replay row
  const delBtn = document.querySelector('.dm-replay-del');
  assert.ok(delBtn);
  delBtn.click();
  assert.equal(deleted.length, 0);
  assert.equal(delBtn.classList.contains('confirming'), true);
  delBtn.click();
  assert.deepEqual(deleted, ['/home/u/.local/share/dmrun/replays/session-1.dmrec']);
});

test('replay picker classifies players/mobs/locations, parses coords, and chat drawer filters and jumps to location', (t) => {
  // Pure helper checks: coords + old-archive heuristic + area centroids.
  assert.deepEqual(parseReplayCoordQuery('182,124', 4, 255, 255, 8), { x: 182, y: 124, z: 4 });
  assert.deepEqual(parseReplayCoordQuery('182 124 3', 1, 255, 255, 8), { x: 182, y: 124, z: 3 });
  assert.deepEqual(parseReplayCoordQuery('(999, 10, z2)', 1, 255, 255, 8), { x: 255, y: 10, z: 2 });
  assert.equal(parseReplayCoordQuery('Bridge', 1), null);

  const legacyClassified = classifyReplayMobs([
    { id: 1, name: 'John Doe', x: 50, y: 60, z: 1 },
    { id: 2, name: '船长', x: 55, y: 65, z: 1 },
    { id: 3, name: 'lightgeist', x: 10, y: 10, z: 1 },
    { id: 4, name: 'lightgeist', x: 12, y: 12, z: 1 },
    { id: 5, name: 'lightgeist', x: 14, y: 14, z: 1 },
    { id: 6, name: '\uE001Medibot', x: 20, y: 20, z: 1 },
    { id: 7, name: 'mouse', x: 22, y: 22, z: 1 },
  ]);
  assert.deepEqual(legacyClassified.players.map(m => m.id).sort((a, b) => a - b), [1, 2]);
  assert.deepEqual(legacyClassified.npcs.map(m => m.id).sort((a, b) => a - b), [3, 4, 5, 6, 7]);

  const locs = deriveReplayLocations(
    [
      { id: 1, name: 'Alice', area: 'Bridge', x: 100, y: 120, z: 2 },
      { id: 2, name: 'Bob', area: 'Bridge', x: 110, y: 130, z: 2 },
    ],
    [{ tick: 42, kind: 'explosion', label: 'Reactor', x: 80, y: 90, z: 4 }],
    1,
  );
  assert.equal(locs.length, 2);
  assert.deepEqual(locs[0], { kind: 'marker', name: 'Reactor', markerKind: 'explosion', tick: 42, x: 80, y: 90, z: 4, mob_id: undefined });
  assert.deepEqual(locs[1], { kind: 'area', name: 'Bridge', x: 105, y: 125, z: 2, count: 2 });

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
  const hud = replayHUD(document, (c) => cmds.push(c), 'zh-Hans');
  const root = document.getElementById('replay-hud');
  const baseState = {
    tick: 50, first: 1, last: 200, playing: false, speed: 1, x: 100, y: 120, z: 2, max_x: 255, max_y: 255, max_z: 6,
    camera: [100, 120, 2], pov: false,
    mobs: [
      { id: 11, name: 'Alice', key: 'alice_ckey', player: true, area: '舰桥', x: 100, y: 120, z: 2 },
      { id: 12, name: 'lightgeist', area: '走廊', x: 40, y: 50, z: 2 },
    ],
    markers: [{ tick: 42, kind: 'death', label: 'Bob', x: 88, y: 77, z: 4 }],
    chat: [
      { tick: 30, text: '<b>Alice</b> says, "Come to bridge"', x: 100, y: 120, z: 2 },
      { tick: 45, text: 'Alice whispers something without coords' },
    ],
  };
  hud.update(baseState);

  // Coords readout appears in HUD bar.
  assert.ok(root.querySelector('.coords').textContent.includes('100,120'));

  // Open picker drawer, search by coordinate, press Enter -> jump!
  const pickerBtn = root.querySelector('.picker-btn');
  pickerBtn.click();
  const picker = root.querySelector('.picker');
  assert.equal(picker.hidden, false);
  const pickerSearch = picker.querySelector('.picker-search');
  pickerSearch.value = '182,124,4';
  pickerSearch.dispatchEvent(new window.Event('input', { bubbles: true }));
  pickerSearch.dispatchEvent(new window.KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
  assert.deepEqual(cmds.at(-1), { action: 'jump', x: 182, y: 124, z: 4 });
  assert.equal(picker.hidden, true);

  // Reopen picker, filter to players, follow Alice, verify free-cam reset button appears.
  pickerBtn.click();
  pickerSearch.value = 'alice_ckey';
  pickerSearch.dispatchEvent(new window.Event('input', { bubbles: true }));
  const aliceBtn = picker.querySelector('button[data-mob-id="11"]');
  assert.ok(aliceBtn);
  aliceBtn.click();
  assert.deepEqual(cmds.at(-1), { action: 'follow', mob_id: 11 });

  hud.update({ ...baseState, follow: 11 });
  assert.ok(pickerBtn.textContent.includes('Alice'));
  pickerBtn.click();
  const freeBtn = picker.querySelector('.picker-free');
  assert.ok(freeBtn);
  freeBtn.click();
  assert.deepEqual(cmds.at(-1), { action: 'follow', mob_id: undefined });

  // Open picker, click Locations tab and jump to marker location (with tick).
  pickerBtn.click();
  pickerSearch.value = '';
  pickerSearch.dispatchEvent(new window.Event('input', { bubbles: true }));
  picker.querySelector('button[data-picker-tab="locations"]').click();
  const markerRow = picker.querySelector('button[data-loc-kind="marker"]');
  assert.ok(markerRow);
  markerRow.click();
  assert.deepEqual(cmds.at(-1), { action: 'jump', x: 88, y: 77, z: 4, tick: 42 });

  // KeyH collapse hides open picker too.
  pickerBtn.click();
  assert.equal(picker.hidden, false);
  document.dispatchEvent(new window.KeyboardEvent('keydown', { code: 'KeyH', bubbles: true }));
  assert.equal(root.classList.contains('collapsed'), true);
  assert.equal(picker.hidden, true);
  document.dispatchEvent(new window.KeyboardEvent('keydown', { code: 'KeyH', bubbles: true }));
  assert.equal(root.classList.contains('collapsed'), false);

  // Open chat drawer, verify coord pill, filter chat, and click both explicit-coord and mob-name-matched lines.
  const chatBtn = [...root.querySelectorAll('button')].find(b => b.textContent === '聊天');
  chatBtn.click();
  const logDrawer = root.querySelector('.drawer.log');
  assert.equal(logDrawer.hidden, false);
  const coordPill = logDrawer.querySelector('.coord-pill');
  assert.ok(coordPill && coordPill.textContent.includes('100,120'));
  const chatItems = [...logDrawer.querySelectorAll('.log-item')];
  assert.equal(chatItems.length, 2);
  chatItems[0].click();
  assert.deepEqual(cmds.at(-1), { action: 'jump', tick: 30, x: 100, y: 120, z: 2 });
  chatItems[1].click();
  assert.deepEqual(cmds.at(-1), { action: 'jump', tick: 45, x: 100, y: 120, z: 2 });

  const chatSearch = logDrawer.querySelector('.chat-search');
  chatSearch.value = 'whispers';
  chatSearch.dispatchEvent(new window.Event('input', { bubbles: true }));
  assert.equal(logDrawer.querySelectorAll('.log-item').length, 1);

  hud.dispose();
});
