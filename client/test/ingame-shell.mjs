import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { JSDOM, VirtualConsole } from 'jsdom';
import { InGameShellController, NativeGameHostAdapter, WebGameHostAdapter } from '../dist/ingame-shell.js';
import { bindChatHistory } from '../dist/command-panel.js';
import { MovementPrediction, TileWalkability, wallAt } from '../dist/prediction.js';
import { acousticDepth, classifySound } from '../dist/sound.js';
import { binaryFallback } from '../dist/socket.js';
import { packSpriteVertices } from '../dist/gpu-types.js';
import { loadQuality, qualityPreset } from '../dist/graphics-quality.js';

const view = { cx: 3, cy: 4, cz: 1, rx: 1, ry: 1, mobId: 7, atoms: [], screen: [], sightOpaque: 'fff', sightTurfOpaque: '020' };

test('walkability uses bottom-up turf bits, excludes smoke and self, and blocks diagonal corner clipping', () => {
  assert.ok(wallAt(view, 4, 4));
  assert.equal(wallAt(view, 2, 4), false);
  const grid = new TileWalkability({ ...view, atoms: [
    [7, 3, 4, 1, 'player', {density: true}],
    [8, 3, 5, 1, 'airlock', {l: 3}],
    [9, 2, 4, 1, 'airlock', {l: 3, s: 'open'}],
    [10, 3, 3, 1, 'custom', {density: true}],
  ] });
  assert.equal(grid.isBlocked(3,4), false);
  assert.ok(grid.canStep(3,4,-1,0));
  assert.ok(!grid.canStep(3,4,1,1));
  assert.ok(!grid.canStep(3,4,0,-1));
  assert.ok(!grid.canStep(3,4,0,0));
  assert.ok(new TileWalkability(view).canStep(3,4,1,1));
});

test('prediction replays unacknowledged inputs, eases rejected steps and snaps on teleport and z change', () => {
  const p = new MovementPrediction();
  p.reconcile(view, 0);
  assert.ok(!p.predict(4, 0));
  assert.ok(p.predict(8, 0));
  assert.ok(p.predict(1, 60));
  assert.deepEqual(p.predictedTile, [2,5]);
  assert.ok(p.sample(90)[0] < 0);
  p.reconcile({...view, cx:2}, 100);
  assert.equal(p.pendingCount, 1);
  assert.deepEqual(p.predictedTile, [2,5]);
  p.sample(500);
  assert.equal(p.pendingCount, 0);
  assert.deepEqual(p.predictedTile, [2,4]);
  assert.ok((p.sample(750)?.[1] ?? 0) < 0.01);
  assert.ok((p.sample(1000)?.[1] ?? 0) < 0.001);
  assert.equal(p.sample(1250), undefined);
  p.predict(1, 1300);
  p.reconcile({...view, cx:6}, 1400);
  assert.equal(p.sample(1400), undefined);
  p.predict(8, 1450);
  p.reconcile({...view, cx:6, cz:2}, 1500);
  assert.equal(p.pendingCount, 0);
  assert.equal(p.sample(1500), undefined);
});

test('acoustic DDA counts intervening walls and handles cardinal paths', () => {
  assert.equal(acousticDepth(view, 3, 0), 1);
  assert.equal(acousticDepth(view, -3, 0), 0);
  assert.equal(acousticDepth(view, 0, 1), 0);
  assert.equal(acousticDepth(view, 0, 0), 0);
  assert.equal(classifySound({file:'sound/LOBBY/song.ogg'}), 'music');
  assert.equal(classifySound({file:'music/theme.wav'}), 'music');
});

test('quality schema migrates native presets, boolean AA, GI, scaling and numeric controls', () => {
  const load = src => loadQuality({getItem: () => JSON.stringify(src)});
  assert.deepEqual(load({preset:'crisp_pixel'}), qualityPreset('original'));
  assert.deepEqual(load({preset:'balanced'}), qualityPreset('high'));
  const q = load({preset:'balanced', antiAliasing:true, radianceCascades:true, mapScaling:'stretch', sharpening:5});
  assert.equal(q.preset, 'high');
  assert.equal(q.scalingMode, 'stretch');
  assert.equal(q.antiAliasing, 'smaa');
  assert.equal(q.sharpening, 1);
  assert.equal(q.gi2d, true);
  assert.equal(q.giIntensity, .7);
  assert.equal(load({preset:'ultra', antiAliasing:false}).antiAliasing, 'off');
});

for (const [Adapter, template] of [[WebGameHostAdapter,'../index.html'],[NativeGameHostAdapter,'../src/native-shell.html']]) {
  test(Adapter.name + ' reuses stat controls and routes inspector requests and replies', t => {
    const dom = new JSDOM(readFileSync(new URL(template, import.meta.url), 'utf8'), { virtualConsole:new VirtualConsole() });
    t.after(() => dom.window.close());
    const doc = dom.window.document, messages = [];
    const host = new Adapter(doc, msg => messages.push(msg));
    const controller = new InGameShellController(host);
    const render = value => controller.renderStatPanels([{name:'Status', lines:[['Time',value,42]]}], 'Status');
    render('1');
    const tab = doc.querySelector('#stat-tabs button'), row = doc.querySelector('#stat-body > *');
    assert.ok(tab && row);
    render('2');
    assert.equal(doc.querySelector('#stat-tabs button'), tab);
    assert.equal(doc.querySelector('#stat-body > *'), row);
    assert.match(row.textContent, /2/);
    host.inspector = {recordInspectReply: reply => messages.push(reply)};
    host.sendInspect(42);
    host.onInspectReply({t:'inspect_reply', id:42});
    assert.deepEqual(messages, [{t:'inspect',id:42},{t:'inspect_reply',id:42}]);
  });
}

test('chat bounds history and coalesces scroll writes without overriding manual scroll', async t => {
  const {window} = new JSDOM('<div id="out"></div><button id="jump-latest"></button>');
  t.after(() => window.close());
  if (window.document.readyState === 'loading') await new Promise(resolve => window.addEventListener('load', resolve));
  const out = window.document.getElementById('out'), frames = [];
  let writes = 0, top = 0;
  window.requestAnimationFrame = fn => frames.push(fn);
  Object.defineProperties(out, {
    clientHeight: { value: 100 }, scrollHeight: {get: () => out.childElementCount * 20},
    scrollTop: {get: () => top, set: value => { top = value; writes++; }},
  });
  const append = bindChatHistory(out);
  for (let i = 0; i < 1510; i++) {
    const row = window.document.createElement('div');
    row.textContent = i;
    append(row);
  }
  assert.equal(out.childElementCount, 1500);
  assert.equal(out.firstChild.textContent, '10');
  assert.equal(frames.length, 1);
  assert.equal(writes, 0);
  frames.shift()();
  assert.equal(writes, 1);
  assert.equal(top, out.scrollHeight);
  top = 0;
  out.dispatchEvent(new window.Event('scroll'));
  append(window.document.createElement('div'));
  frames.shift()();
  assert.equal(top, 0);
  assert.equal(writes, 1);
});

test('DMRB failure state is per endpoint and independent of query tokens', t => {
  const {window} = new JSDOM('',{url:'https://example.test'});
  const saved = Object.getOwnPropertyDescriptor(globalThis,'sessionStorage');
  Object.defineProperty(globalThis,'sessionStorage',{configurable:true,value:window.sessionStorage});
  t.after(() => { window.close(); if (saved) Object.defineProperty(globalThis,'sessionStorage',saved); else delete globalThis.sessionStorage; });
  assert.equal(binaryFallback(new URL('wss://example.test/game/?token=secret'), true), true);
  assert.equal(binaryFallback(new URL('wss://example.test/game/?token=fresh')), true);
  assert.equal(binaryFallback(new URL('wss://example.test:1234/game/')), false);
  assert.ok(!window.sessionStorage.key(0).includes('secret'));
});

test('WebGPU sprite record is 80 bytes including homogeneous corners, UV and separate matrix and clip indices', () => {
  const bytes = new Float32Array(20);
  const count = packSpriteVertices(bytes, 0, {x:0,y:0,width:32,height:32,alpha:1}, 1, 1/16,1/16,7,1,1,false,5,8);
  assert.equal(count * 4, 80);
  assert.deepEqual([...bytes.slice(12)], [0,0,1,1,1,29,5,8]);
});
