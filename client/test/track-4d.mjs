import { test } from 'node:test';
import assert from 'node:assert/strict';
import { JSDOM } from 'jsdom';
import { AcousticHud, acousticSector } from '../dist/acoustic-hud.js';
import { InteractionLens, lensPosition } from '../dist/interaction-lens.js';
import { qualityPreset, normalizeQuality, saveQuality, loadQuality } from '../dist/graphics-quality.js';
import { warmRejoinPlan, watchWarmRound, Recovery } from '../dist/shell.js';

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

test('lens remains in viewport without covering cursor, including narrow displays', () => {
  for (const [width,height] of [[1280,720],[320,600],[600,260]]) {
    for (const x of [0,5,width/2,width-1,width]) for (const y of [0,5,height/2,height-1,height]) {
      const {left,top} = lensPosition(x,y,width,height);
      assert.ok(left>=0 && top>=0 && left+160<=width && top+160<=height);
      assert.ok(x<left || x>left+160 || y<top || y>top+160);
    }
  }
  assert.equal(lensPosition(80,80,160,160),undefined);
});

test('web lens samples 3x nearest-neighbor from presentation with CSS/backing conversion',t=>{
  const {window:w} = new JSDOM('<canvas width="800" height="600"></canvas>');
  t.after(()=>w.close());
  const source = w.document.querySelector('canvas');
  source.getBoundingClientRect=()=>({left:50,top:40,width:400,height:300});
  let args;
  const ctx = {drawImage(...a){args=a;},fillRect(){},clearRect(){}};
  w.HTMLCanvasElement.prototype.getContext=()=>ctx;
  const lens = new InteractionLens(w.document);
  lens.move(250,190);
  lens.setActive(true);
  lens.draw(source);
  assert.equal(ctx.imageSmoothingEnabled,false);
  assert.equal(args[0],source);
  assert.equal(args[1]+args[3]/2,400);
  assert.equal(args[2]+args[4]/2,300);
  assert.equal(args[3],320/3);
  assert.deepEqual(args.slice(5),[0,0,160,160]);
  assert.equal(w.document.querySelector('#interaction-lens').style.pointerEvents,'none');
  lens.dispose();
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
