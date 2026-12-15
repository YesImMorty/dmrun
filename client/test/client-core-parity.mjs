import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { normalizeQuality, overrideQuality, qualityPreset } from '../dist/graphics-quality.js';
import { MovementPrediction, TileWalkability } from '../dist/prediction.js';
import { raycastOcclusion, spatialAcoustics } from '../dist/acoustics.js';
import { classifySound } from '../dist/sound.js';
import { applyColorMatrices, applyColorMatrixChain, colorMatrix } from '../dist/color.js';
import { buildFogGrid } from '../dist/sight-shade.js';
import { sideMapOffsetRow, sideMapGlideRowDelta, sideMapStepRow, compareDrawOps } from '../dist/layer.js';
import { applyPoses, expandOrder } from '../dist/view-delta.js';

const artifacts = [
  new URL('../../target/wasm32-unknown-unknown/release/dmrun_client_core.wasm', import.meta.url),
  new URL('../../target/codex-1d/wasm32-unknown-unknown/release/dmrun_client_core.wasm', import.meta.url),
];
let wasm;
for (const artifact of artifacts) {
  try {
    wasm = new WebAssembly.Instance(new WebAssembly.Module(readFileSync(artifact))).exports;
    break;
  } catch (e) {
    if (e.code !== 'ENOENT') throw e;
  }
}

function input(value) {
  const bytes = new TextEncoder().encode(JSON.stringify(value));
  const ptr = wasm.dmrun_input(bytes.length);
  assert.ok(ptr);
  new Uint8Array(wasm.memory.buffer, ptr, bytes.length).set(bytes);
}

function output(ptr) {
  assert.ok(ptr);
  return new Uint8Array(wasm.memory.buffer, ptr, wasm.dmrun_output_len());
}

function call(name, data, ...args) {
  if (data !== undefined) input(data);
  const ptr = wasm['dmrun_' + name](...args);
  return JSON.parse(new TextDecoder().decode(output(ptr)));
}

function near(actual, expected) {
  assert.equal(actual.length, expected.length);
  actual.forEach((v, i) => assert.ok(Math.abs(v - expected[i]) <= 2e-6 * Math.max(1, Math.abs(expected[i])),
    'channel ' + i + ': ' + v + ' vs ' + expected[i]));
}

const grid = { cx:10, cy:10, rx:1, ry:1, sightOpaque:'820', sightTurfOpaque:'800',
  sightShade:'101', dense_atoms:[[10,11]], vacuum:'001' };
function view(g) {
  return { ...g, atoms:(g.dense_atoms ?? []).map(([x,y],i) => [i+1,x,y,1,'dense',{density:true}]), screen:[] };
}

const profiles = [
  ['performance','off','off','off',false,false,true,false,0],
  ['original','off','off','off',false,false,false,true,0],
  ['high','sharp-bilinear','subtle','aces',true,false,false,true,0],
  ['ultra','smaa','medium','aces',true,true,false,true,.25],
  ['custom','off','off','off',false,false,false,true,0],
];

test('core golden profiles, legacy aliases and saved vs interactive overrides', () => {
  for (const expected of profiles) {
    const q = qualityPreset(expected[0]);
    assert.deepEqual([q.preset,q.antiAliasing,q.bloom,q.tonemap,q.smoothLighting,q.gi2d,q.reducePlaneFilters,q.hidpiMaptext,q.sharpening], expected);
    assert.equal(q.giIntensity, .7);
    assert.equal(q.scalingMode, 'fit');
    assert.equal(q.fpsLimit, 'vsync');
    assert.equal(q.atmosphere, false);
  }
  assert.equal(normalizeQuality({preset:'crisp_pixel'}).preset, 'original');
  for (const scalingMode of ['integer','fit','stretch','pixel']) {
    const q = normalizeQuality({preset:'balanced',antiAliasing:true,giIntensity:4,scalingMode});
    assert.deepEqual([q.preset,q.antiAliasing,q.giIntensity,q.scalingMode], ['high','smaa',1.5,scalingMode]);
    assert.equal(overrideQuality(q,'giIntensity',-1).giIntensity,0);
    assert.equal(overrideQuality(q,'antiAliasing',false).preset,'custom');
  }
});

test('core golden walkability, acknowledgments, expiry and teleport radius', () => {
  const v = view(grid), tiles = new TileWalkability(v);
  assert.equal(tiles.canStep(10,10,-1,1),false);
  assert.equal(tiles.canStep(10,10,1,1),true);
  assert.equal(tiles.canStep(10,10,2,0),false);
  assert.equal(tiles.canStep(2147483647,0,1,0),false);
  const p = new MovementPrediction();
  p.reconcile(v,0);
  assert.equal(p.predict(12,1),false);
  assert.equal(p.predict(4,2),true);
  p.reconcile(v,352);
  assert.equal(p.pendingCount,1);
  p.reconcile(v,353);
  assert.deepEqual(p.reconcileOffsetPx,[32,0]);
  p.tickSmoothing(.1);
  near(p.reconcileOffsetPx,[32*(1+1.6)*Math.exp(-1.6),0]);
  p.reconcile({...v,cx:13,cy:11},400);
  assert.deepEqual(p.reconcileOffsetPx,[0,0]);
  for (let i=0;i<65;i++) assert.ok(p.predict(4,410+i));
  assert.equal(p.pendingCount,64);
  assert.deepEqual(p.predictedTile,[78,11]);
});

test('core golden sound paths, corner symmetry, endpoints and vacuum', () => {
  for (const [file,bus] of [['bgm.OXM?x','music'],['foo/lObBy.ogg','music'],['music_box.wav','music'],
    ['sound\\ambient_loop.ogg','ambience'],['fx.ogg?ambient','sfx'],['tone.ogg','sfx']])
    assert.equal(classifySound({file,repeat:1}),bus);
  assert.deepEqual(raycastOcclusion(grid,-1,0),{walls:0,vacuum:false});
  assert.deepEqual(raycastOcclusion(grid,-1,1),{walls:0,vacuum:false});
  assert.equal(raycastOcclusion({...grid,sightTurfOpaque:'880'},-1,1).walls,1);
  assert.equal(raycastOcclusion(grid,1,1).vacuum,true);
  const { cutoff, gain, walls } = spatialAcoustics(grid,-2,0);
  assert.deepEqual([cutoff,walls],[900,1]);
  near([gain],[.42/(1+(2/3)**1.35)]);
  assert.equal(spatialAcoustics(grid,1,1).wet,0);
});

const bias = n => [...colorMatrix('#fff').slice(0,16),n,n,n,0];
const hide = colorMatrix('#fff0'), show = [...hide.slice(0,19),1];
const colors = [
  [[0,.1,.5,1],[bias(-.2),bias(.2)],false,[.2,.2,.5,1]],
  [[1,.9,.5,1],[bias(.2),bias(-.2)],false,[.8,.8,.5,1]],
  [[1,0,0,1],[hide,show],true,[1,0,0,1]],
  [[1,0,0,1],[hide,show],false,[0,0,0,1]],
  [[0,1,0,.001],[bias(0)],false,[0,0,0,0]],
  [[0,1,0,.002],[bias(0)],false,[0,1,0,.002]],
];
const orders = [[[5,[0,2],[1,1]],[5,8,9,9]], [null,[8,9]], [undefined,[7]], [[],[]]];
const invalidOrders = [[[0,0]],[[2,1]],[[0,4294967295]],[-1],[[0,1,2]]];
const tooLarge = {previous:Array(1024).fill(1), runs:Array(1025).fill([0,1024])};

test('core golden straight alpha, intermediate clamps, fog channels and SIDE_MAP ties', () => {
  for (const [rgba,matrices,preserve,expected] of colors) {
    near(applyColorMatrixChain([...rgba],matrices,preserve),expected);
    const bytes = Uint8ClampedArray.from(rgba, n => n*255);
    applyColorMatrices(bytes,matrices,preserve);
    bytes.forEach((v,i) => assert.ok(Math.abs(v - expected[i]*255) <= 1));
  }
  assert.deepEqual([...buildFogGrid(grid).slice(20,24)],[255,0,0,255]);
  assert.equal(sideMapOffsetRow(3,-16),3);
  assert.equal(sideMapStepRow(3,16),4);
  assert.equal(sideMapStepRow(2147483647,16),2147483647);
  assert.equal(sideMapGlideRowDelta(-.5),0);
  const op = {plane:1,layer:2,sub:0,sideY:16,screen:false,seq:1};
  assert.ok(compareDrawOps(op,{...op,seq:2}) < 0);
});

test('core golden previous-frame RLE, legacy orders and bounded expansion', () => {
  for (const [runs,expected] of orders) assert.deepEqual(expandOrder([8,9],runs,[7]),expected);
  for (const runs of invalidOrders) assert.throws(() => expandOrder([8,9],runs));
  assert.throws(() => expandOrder(tooLarge.previous,tooLarge.runs),/exceeds limit/);
});

const cross = (name, fn) => test('WASM parity: ' + name, {skip: !wasm && 'codex-1d artifact absent'}, fn);
cross('shared graphics settings', () => {
  for (const raw of [
    ...profiles.map(([preset]) => ({preset})), ...['Balanced','CrispPixel','crisp_pixel','modern','classic','low'].map(preset => ({preset})),
    {preset:'balanced',antiAliasing:true,giIntensity:4,scalingMode:'pixel',resolutionScale:'125%'},
    {preset:'ultra',anti_aliasing:false,gi_intensity:-1,map_scaling:'integer',resolution_scale:.25,sharpening:2},
    {preset:'custom',anti_aliasing:'xbr_lite',mapScaling:'stretch',radiance_cascades:true,vsync:false,max_fps:120},
    {preset:'Custom',resolution_scale:1.375,vsync:false,maxFps:75},
    {preset:'Original',smooth_lighting:true,hidpi_maptext:false,reduce_plane_filters:true,atmosphere:true},
  ]) {
    const q = normalizeQuality(raw), r = call('normalize_graphics_quality',raw);
    const shared = {preset:q.preset,scaling_mode:q.scalingMode,resolution_scale:parseFloat(q.resolutionScale)/100 || 1,
      anti_aliasing:q.antiAliasing.replace('-','_'),bloom:q.bloom,tonemap:q.tonemap,sharpening:q.sharpening,
      smooth_lighting:q.smoothLighting,radiance_cascades:q.gi2d,gi_intensity:q.giIntensity,
      reduce_plane_filters:q.reducePlaneFilters,hidpi_maptext:q.hidpiMaptext,atmosphere:q.atmosphere,
      vsync:q.fpsLimit === 'vsync',max_fps:Number(q.fpsLimit) || 0};
    for (const [key,value] of Object.entries(shared)) assert.equal(value,r[key],JSON.stringify(raw)+' '+key);
  }
});

cross('prediction replay, stale grids, correction decay and sequence retirement', () => {
  wasm.dmrun_prediction_reset();
  const p = new MovementPrediction();
  function compare(s) {
    assert.deepEqual(p.predictedTile,s.predicted);
    assert.equal(p.pendingCount,s.stats.pending_inputs);
    near(p.reconcileOffsetPx,s.offset_px);
    if (s.glide) near([p.stepGlide.ox,p.stepGlide.oy,p.stepGlide.ms],[s.glide.ox,s.glide.oy,s.glide.duration_ms]);
    else assert.equal(p.stepGlide,undefined);
  }
  function reconcile(g,now_ms,ack_seq,z=1) {
    p.reconcile({...view(g),cz:z},now_ms,ack_seq);
    compare(call('prediction_reconcile',{grid:g,x:g.cx,y:g.cy,z,ack_seq,now_ms}));
  }
  function step(dir,t,size=8) {
    const s = call('prediction_step',undefined,dir,t,size,50);
    assert.equal(p.predict(dir,t,size,50),!!s.input);
    if (s.input) assert.equal(p.lastInputSeq,s.input.seq);
    compare(s);
  }
  reconcile(grid,0);
  for (const dir of [8,1,9,12,4]) step(dir,1);
  reconcile(grid,10,1);
  p.tickSmoothing(.1);
  compare(call('prediction_tick',undefined,.1));
  reconcile({...grid,cx:22},20,0);
  step(4,21);
  step(4,71);
  reconcile({...grid,cx:11},90,2);
  reconcile({...grid,cx:11,sightTurfOpaque:'020'},100,2);
  reconcile(grid,120,3,2);
  step(4,130);
  reconcile(grid,480,undefined,2);
  reconcile(grid,481,undefined,2);
  step(4,500,32);
  step(4,510,32);
  step(1,520);
  step(2,530);
  step(4,540,-1);
  for (let i=0;i<65;i++) step(4,600+i*40);
  reconcile({...grid,cx:22,cy:22},3500,5,2);
});

cross('DDA, vacuum, distance, lowpass, reverb and stereo gains', () => {
  for (const g of [grid,{...grid,sightTurfOpaque:'880'}, {cx:0,cy:0,rx:4,ry:4,sightOpaque:'5a'.repeat(10)+'1'}]) {
    for (const strength of [0,.5,1]) {
      input({grid:g,settings:{occlusion_strength:strength}});
      assert.equal(wasm.dmrun_set_acoustic_grid(),1);
      for (let dx=-6;dx<=6;dx++) for (let dy=-6;dy<=6;dy++) {
        const args = [g.cx,g.cy,g.cx+dx,g.cy+dy];
        const {walls,vacuum} = raycastOcclusion(g,dx,dy);
        assert.equal(wasm.dmrun_raycast_occlusion(...args)>>>0, walls + (vacuum ? 2**31 : 0));
        const s = spatialAcoustics(g,dx,dy,1.5,strength);
        const ptr = wasm.dmrun_spatial_acoustics(...args,1.5);
        near([s.cutoff,s.gain,s.wet,s.left,s.right,s.walls],new Float32Array(wasm.memory.buffer,ptr,6));
      }
    }
  }
});

cross('matrix chains and bottom-up fog', () => {
  for (const [rgba,matrices,preserve_transparent] of colors)
    near(applyColorMatrixChain([...rgba],matrices,preserve_transparent),
      call('apply_color_matrix_chain',{rgba,matrices,preserve_transparent}));
  input(grid);
  assert.deepEqual(buildFogGrid(grid),output(wasm.dmrun_build_fog_grid()));
});

cross('order expansion, rejection and pose replacement', () => {
  for (const [runs] of orders) assert.deepEqual(expandOrder([8,9],runs,[7]),
    call('expand_order_rle',{previous:[8,9],runs,legacy:[7]}));
  for (const data of [...invalidOrders.map(runs => ({previous:[8,9],runs})),tooLarge]) {
    input(data);
    assert.equal(wasm.dmrun_expand_order_rle(),0);
    assert.equal(wasm.dmrun_output_len(),0);
  }
  const delta = [9,2,2,1,2,5,0];
  const [row] = applyPoses([[9,1,2,1,'',{x:4,step:[1,0],d:2},4,42]],[delta]);
  assert.deepEqual({x:row[1],y:row[2],pixel_x:row[5].x,pixel_y:row[5].y,step:row[5].step,dir:row[5].d,glide:row[6]||null},
    call('apply_pose_delta',[{x:1,y:2,pixel_x:4,step:[1,0],dir:2,glide:4},delta]));
});
