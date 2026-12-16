import { test } from 'node:test';
import assert from 'node:assert/strict';
import { JSDOM } from 'jsdom';
import { AcousticHud, acousticSector } from '../dist/acoustic-hud.js';
import { qualityPreset, normalizeQuality, saveQuality, loadQuality } from '../dist/graphics-quality.js';
import { warmRejoinPlan, watchWarmRound, Recovery } from '../dist/shell.js';
import { PovRecorder, isRawTguiIpcPayload, extractReplayChatMessages, extractReplayStatSnapshot } from '../dist/replay-recorder.js';
import { ReplayPlayer } from '../dist/replay-player.js';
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
