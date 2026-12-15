// Run with node tests/wasm-smoke.mjs <path to dmrun_client_core.wasm>.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { deflateRawSync, inflateRawSync } from 'node:zlib';

const module = new WebAssembly.Module(readFileSync(process.argv[2]));
assert.deepEqual(WebAssembly.Module.imports(module), []);
const w = new WebAssembly.Instance(module).exports;

function input(value) {
  rawInput(new TextEncoder().encode(JSON.stringify(value)));
}

function rawInput(data, reserve = w.dmrun_input) {
  const at = reserve(data.length);
  assert.ok(at);
  new Uint8Array(w.memory.buffer, at, data.length).set(data);
}

function bytes(at) {
  assert.ok(at);
  return new Uint8Array(w.memory.buffer, at, w.dmrun_output_len());
}

function json(at) {
  return JSON.parse(new TextDecoder().decode(bytes(at)));
}

input({ preset: 'balanced', antiAliasing: true, giIntensity: 4 });
const settings = json(w.dmrun_normalize_graphics_quality());
assert.equal(settings.preset, 'high');
assert.equal(settings.anti_aliasing, 'smaa');
assert.equal(settings.gi_intensity, 1.5);
assert.ok(Math.abs(w.dmrun_linear_to_srgb(w.dmrun_srgb_to_linear(0.5)) - 0.5) < 1e-6);

const white = [1,1,1], black = [0,0,0];
input([white, white, white, 0, 0]);
assert.deepEqual(json(w.dmrun_extract_physical_emission()), black);
input([black, 1, white, 1, 1, 0]);
const [radiance, transmission] = json(w.dmrun_radiative_transfer_step());
assert.ok(Math.abs(radiance[0] + transmission - 1) < 1e-6);
input([black, white, 1, 1.5, 1]);
assert.deepEqual(json(w.dmrun_composite_radiance_pixel()), black);
input([0.5, 0.85, 1]);
assert.deepEqual(json(w.dmrun_soft_shoulder_tonemap()), [0.5, 0.85, 0.925]);
input([[100,50,0], 1, 1, 0, 20]);
assert.deepEqual(json(w.dmrun_volumetric_scatter()), black);
input([[100,50,0], 1, 1, 1, 20]);
assert.deepEqual(json(w.dmrun_volumetric_scatter()), [0.35,0.35,0]);
input([[1,0.5,0], 1, 1, 0.5, 0.24]);
assert.deepEqual(json(w.dmrun_volumetric_scatter()), [0.12,0.06,0]);

input([800, 0, 800, 600, { enabled: true }]);
const lens = json(w.dmrun_interaction_lens_layout());
assert.deepEqual([lens.lens_x, lens.lens_y, lens.lens_size], [616, 24, 160]);
assert.ok(Math.abs(lens.src_size * 3 - lens.lens_size) < 1e-5);
assert.ok(Math.abs(lens.cursor_u - 1) < 1e-6 && lens.cursor_v === 0);
input([0, 0, 64, 64, { enabled: true }]);
assert.equal(json(w.dmrun_interaction_lens_layout()), null);
input([400, 300, 800, 600, { enabled: false }]);
assert.equal(json(w.dmrun_interaction_lens_layout()), null);

const grid = { cx: 10, cy: 10, rx: 1, ry: 1, sightOpaque: '820', sightTurfOpaque: '800',
  sightShade: '101', dense_atoms: [[10, 11]], vacuum: '001' };
input(grid);
const fog = bytes(w.dmrun_build_fog_grid());
assert.equal(fog.length, 36);
assert.deepEqual([...fog.slice(20, 24)], [255, 0, 0, 255]);
assert.deepEqual([...fog.slice(32)], [0, 0, 255, 255]);
input({ grid });
assert.equal(w.dmrun_set_acoustic_grid(), 1);
assert.equal(w.dmrun_raycast_occlusion(10, 10, 8, 10), 1);
assert.equal(w.dmrun_raycast_occlusion(10, 10, 11, 11) >>> 31, 1);
const cue = w.dmrun_spatial_acoustics(10, 10, 8, 10, 1);
const [hz, gain, wet, l, r, hits] = new Float32Array(w.memory.buffer, cue, 6);
assert.equal(hz, 900);
assert.equal(hits, 1);
assert.ok(gain < 0.42 && wet > 0 && l > r);
const memorySize = w.memory.buffer.byteLength;
for (let i = 0; i < 10000; i++) {
  assert.equal(w.dmrun_spatial_acoustics(10, 10, i % 20, 8, 1), cue);
}
assert.equal(w.memory.buffer.byteLength, memorySize);

w.dmrun_acoustic_hud_reset();
const push = w.dmrun_acoustic_hud_push;
const sample = ms => json(w.dmrun_acoustic_hud_sample(ms));
assert.equal(push(1, 1, 1, 0, 0, 0, 2, 0), 0);
assert.equal(push(1, 1, 0.02, 0, 0, 1, 2, 0), 0);
assert.deepEqual(sample(0), []);
assert.equal(push(1, 1, 1, 1, 1, 1, 2, 0), 1);
assert.equal(push(1, 1, 0.1, 0, 0, 1, 0, 100), 1);
assert.deepEqual(sample(100), [
  { sector: 1, intensity: 255, diffusion: 95, category: 'alarm', alpha: 1 },
]);
assert.equal(sample(550)[0].alpha, 0.5);
assert.deepEqual(sample(1000), []);
const beforeFlood = w.memory.buffer.byteLength;
for (let i = 0; i < 1000; i++) {
  const angle = i * Math.PI / 4;
  assert.equal(push(Math.sin(angle), Math.cos(angle), 1, 0, 0, 1, 0, 1000 + i), 1);
}
assert.equal(w.memory.buffer.byteLength, beforeFlood);
assert.deepEqual(sample(1999).map(arc => arc.sector), [0,1,2,3,4,5,6,7]);
w.dmrun_acoustic_hud_reset();
assert.deepEqual(sample(1999), []);

w.dmrun_prediction_reset();
input({ x: 10, y: 10, now_ms: 0, grid });
assert.deepEqual(json(w.dmrun_prediction_reconcile()).predicted, [10, 10]);
assert.equal(json(w.dmrun_prediction_step(8, 1, 8, 50)).input, null);
assert.equal(json(w.dmrun_prediction_step(1, 2, 8, 50)).input, null);
const step = json(w.dmrun_prediction_step(4, 3, 8, 50));
assert.equal(step.glide.ox, -32);
assert.deepEqual(step.predicted, [11, 10]);
input({ x: 10, y: 10, ack_seq: step.input.seq, now_ms: 10 });
assert.deepEqual(json(w.dmrun_prediction_reconcile()).offset_px, [32, 0]);
assert.ok(json(w.dmrun_prediction_tick(0.1)).offset_px[0] < 32);

const bias = x => [1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1, x,0,0,0];
input({ rgba: [0,0,0,1], matrices: [bias(-0.2), bias(0.2)] });
assert.deepEqual(json(w.dmrun_apply_color_matrix_chain()), [0.2,0,0,1]);
for (const [runs, expected] of [[[5,[0,2]], [5,8,9]], [null, [8,9]], [undefined, [7]]]) {
  input({ previous: [8,9], runs, legacy: [7] });
  assert.deepEqual(json(w.dmrun_expand_order_rle()), expected);
}
input({ previous: [], runs: [[0,4294967295]] });
assert.equal(w.dmrun_expand_order_rle(), 0);
assert.equal(w.dmrun_output_len(), 0);
input([{ x: 1, y: 2, pixel_x: 4, step: [1,0], dir: 2 }, [9,2,2,1,2,5,0]]);
assert.deepEqual(json(w.dmrun_apply_pose_delta()), {
  x: 2, y: 2, pixel_x: 4, pixel_y: 2, step: [1,2], dir: 5, glide: null,
});
input([white, 0, 0.25]);
assert.deepEqual(json(w.dmrun_carve_raytraced_shadow()), [0.25,0.25,0.25]);
assert.equal(w.dmrun_apply_emissive_protected_ao(0.2, 1), 1);
input([white, [2,0,1], 9]);
assert.deepEqual(json(w.dmrun_temporal_multibounce_emit()), [0.45,0,0.45]);
assert.equal(w.dmrun_cone_shadow_penumbra(1, 0.5, 4), 0.5);

input([null,-1,0,0,50,10,1000]);
const glide = json(w.dmrun_trajectory_glide_with_authority());
input([glide,-1,0,0,50,85,1050]);
assert.equal(json(w.dmrun_trajectory_glide_with_authority()).cadence_ms, 50);

w.dmrun_prediction_reset();
input({ x_px: 320, y_px: 320, now_ms: 0, grid, rtt_ms: 350, config: {step_size: 8} });
assert.deepEqual(json(w.dmrun_prediction_reconcile_pixel()).predicted_px, [320,320]);
assert.equal(json(w.dmrun_prediction_pixel_step(5, 1)).input, null);
const pixel = json(w.dmrun_prediction_pixel_step(4, 2));
assert.deepEqual(pixel.predicted_px, [328,320]);
input({ x_px: 320, y_px: 320, now_ms: 860 });
assert.equal(json(w.dmrun_prediction_reconcile_pixel()).stats.pending_inputs, 1);
input({ x_px: 320, y_px: 320, now_ms: 900, ack_seq: pixel.input.seq });
assert.deepEqual(json(w.dmrun_prediction_reconcile_pixel()).visual_px, [328,320]);
const corrected = json(w.dmrun_prediction_pixel_tick(0.05));
assert.ok(corrected.offset_px[0] > 0 && corrected.offset_px[0] < 8);

function replayHeader(flags) {
  const meta = Buffer.from(JSON.stringify({
    round_id: 42, world_name: 'Test', map_name: 'Station', max_x: 32, max_y: 32, max_z: 2,
    icon_size: 32, tick_lag: 0.5, record_hz: 20, started_unix_ms: 100, ended_unix_ms: 200,
  }));
  const prefix = Buffer.alloc(20);
  prefix.write('DMRREC1');
  prefix.writeUInt32LE(1, 8);
  prefix.writeUInt32LE(flags, 12);
  prefix.writeUInt32LE(meta.length, 16);
  rawInput(Buffer.concat([prefix, meta]));
  const [h, mode, start] = json(w.dmrun_replay_parse_header());
  assert.equal(h.map_name, 'Station');
  assert.equal(mode, flags);
  assert.equal(start, meta.length + 20);
  return start;
}

rawInput(Buffer.alloc(12));
assert.equal(w.dmrun_replay_parse_header(), 0);
assert.equal(w.dmrun_output_len(), 0);
const offset = replayHeader(5);
const tail = Buffer.alloc(52);
tail.writeBigUInt64LE(5000000000n);
tail.writeUInt32LE(180,8);
tail.write('DMRIDX1',12);
tail.fill(7,20);
rawInput(tail);
assert.deepEqual(json(w.dmrun_replay_parse_footer_locator()), [5000000000,180,Array(32).fill(7)]);

const body = {keyframe:true, world_time_start:0, ticks:[
  {tick:0, wt:0, chunks:[{z:1,cx:0,cy:0,rows:[[1,10,10,0,'floor',{}]]}],
    mobs:[{id:3,name:'A',x:10,y:10,z:1}], markers:[{kind:'start',label:'start',vis:'public'},
      {kind:'private',label:'secret',vis:'admin'}]},
  {tick:1, wt:0.5, chat:[{text:'hello',vis:'public'}]},
]};
const payload = Buffer.from(JSON.stringify(body));
const deflated = deflateRawSync(payload);
const segment = Buffer.alloc(24);
[7,1,0,1,payload.length,deflated.length].forEach((n,i) => segment.writeUInt32LE(n,4*i));
rawInput(Buffer.concat([segment,deflated]));
const info = json(w.dmrun_replay_parse_segment());
assert.equal(info.uncompressed_len, payload.length);
assert.equal(info.flags, 1);
const index = {segments:[{id:7,start_tick:0,end_tick:1,start_wt:0,end_wt:0.5,
  offset,byte_len:24+deflated.length,keyframe:true}],markers:[],mobs:[],total_ticks:2,duration_ms:100};
input(index);
assert.deepEqual(json(w.dmrun_replay_parse_seek_index()), index);
assert.equal(w.dmrun_replay_segment_for_tick(1), 0);
assert.equal(w.dmrun_replay_seek_tick(1), 0);
rawInput(inflateRawSync(deflated), w.dmrun_replay_input);
assert.equal(w.dmrun_replay_load_segment(0), 1);
assert.equal(json(w.dmrun_replay_seek_tick(0)).current_tick, 0);
const cam = {cam_x:0,cam_y:0,cam_z:2,rx:1,ry:1,follow_mob_id:3};
input(cam);
const view = json(w.dmrun_replay_slice_viewport());
assert.deepEqual([view.cx,view.cy,view.cz], [10,10,1]);
assert.equal(view.atoms[0][0], 1);
assert.equal(view.markers.length, 1);
input({...cam, include_admin:true});
assert.equal(json(w.dmrun_replay_slice_viewport()).markers.length, 2);
assert.equal(json(w.dmrun_replay_clock(1, 0)).speed, 0.25);
assert.deepEqual(json(w.dmrun_replay_advance_ms(200)), [1]);
input(cam);
assert.equal(json(w.dmrun_replay_slice_viewport()).chat[0].text, 'hello');
assert.equal(json(w.dmrun_replay_step_delta(-1)).current_tick, 0);
w.dmrun_replay_unload_segment(0);
assert.equal(w.dmrun_replay_seek_tick(0), 0);
w.dmrun_replay_reset();
assert.equal(w.dmrun_replay_segment_for_tick(0), -1);

replayHeader(2);
input(index);
json(w.dmrun_replay_parse_seek_index());
input({...body,ticks:[{tick:0,wt:0,pov_view:{cx:5,cy:6,cz:1,atoms:[[7,5,6]]}},body.ticks[1]]});
assert.equal(w.dmrun_replay_load_segment(0), 1);
json(w.dmrun_replay_seek_tick(0));
input(cam);
assert.equal(json(w.dmrun_replay_slice_viewport()).atoms[0][0], 7);
w.dmrun_replay_reset();
assert.equal(w.dmrun_input(-1), 0);
console.log('WASM smoke tests passed', Object.keys(w).filter(k => k.startsWith('dmrun_')).length, 'functions');
