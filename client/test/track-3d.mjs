import { test } from 'node:test';
import assert from 'node:assert/strict';
import { DmrbDecoder } from '../dist/protocol.js';
import { stepGlide, throwGlide, trajectoryGlide } from '../dist/movement-glide.js';
import { MapFrameMotion,relativeTexel } from '../dist/map-frame-motion.js';
import { MovementPrediction, movementMacro, predictionTimeout } from '../dist/prediction.js';
import { ViewRescue,requestTimeout } from '../dist/view-rescue.js';
import { WINDOW,datagramTTL } from '../dist/view-rescue-datagram.js';
import { decodeReplay,encodeReplay,streamReplay } from '../dist/replay-format.js';
import { ReplayPlayer, synthesizeReplayPlaneMasters } from '../dist/replay-player.js';
import { PovRecorder } from '../dist/replay-recorder.js';
import { buildFogGrid } from '../dist/sight-shade.js';

function packet(seq=1) {
  const buf=Buffer.alloc(42);
  buf.write('DMRB');buf[4]=1;buf[5]=1;buf.writeUInt32LE(seq,6);
  for (const i of [22,24,26,28]) buf.writeUInt16LE(i<26?3:32,i);
  const lamp=Buffer.alloc(24);
  [100.5,70,120,3].forEach((v,i)=>lamp.writeFloatLE(v,4*i));
  lamp.set([224,80,48,0],16);
  lamp.writeInt16LE(-90,20);lamp.writeUInt16LE(30,22);
  return Buffer.concat([buf,Buffer.from([0xe2,15,0,0xac,2,3,2,0x10,0,1]),lamp,Buffer.from([33,17])]);
}
test('EXT2 handles signed Q4, sequenced input, solid doors, lights and truncation',()=>{
  const v=new DmrbDecoder().decode(packet());
  assert.equal(v.ackSeq,300);
  assert.deepEqual(v.eyeStepFrac,[-1.0625,-.5625]);
  assert.deepEqual(v.lights,[[100.5,70,120,3,224,80,48,-90,30]]);
  assert.equal(v.sightSolidOpaque,'010');
  assert.equal(buildFogGrid({...v,sightOpaque:'000',sightTurfOpaque:'000'})[17],255);
  assert.throws(()=>new DmrbDecoder().decode(packet().subarray(0,-1)));
  const invalid=packet();invalid[51]=65;
  assert.throws(()=>new DmrbDecoder().decode(invalid),/lights/);
});

test('pixel reserve refills under sustained lateness and retains the collinear axis',()=>{
  const a=stepGlide(undefined,-.25,0,200,50,0,0);
  const b=stepGlide(a,-.25,0,200,50,75,50);
  const c=stepGlide(b,-.25,0,200,50,150,100);
  assert.deepEqual([a.ms,b.ms,c.ms],[80,80,80]);
  assert.ok(stepGlide(c,-.25,0,200,50,165,150).ms<=87.5);
  const ne=stepGlide(undefined,-1,-1,50,50,0,0);
  const east=stepGlide(ne,-1,0,50,50,20,50);
  assert.ok(east.ox < -32 && east.ox>=-64);
  assert.equal(east.oy,0);
  for (let n=2;n<=4;n++) {
    const burst=throwGlide(undefined,-n,0,400,50,0,0,true);
    assert.equal(burst.ox,-32*n);assert.equal(burst.ms,200);
  }
  const first=trajectoryGlide(undefined,1,0,0,50,0,100);
  assert.equal(trajectoryGlide(first,1,0,0,50,12,250).cadenceMs,150);
});

const view={t:'view',cx:10,cy:5,cz:1,rx:2,ry:2,eyeId:2,mobId:2,tl:.5,screen:[],atoms:[]};
test('additive macro pixel motion retires ackSeq without mutating the authority glide',()=>{
  const p=new MovementPrediction();
  const start={...view,eyeStep:[0,0],stepSize:8,eyeGlide:8};
  p.timeout=predictionTimeout(900);
  assert.equal(p.timeout,1500);
  assert.equal(predictionTimeout(400),980);
  p.reconcile(start,0);
  assert.equal(movementMacro('.Move-Northeast'),5);
  assert.ok(p.predict(movementMacro('.east'),0));
  assert.deepEqual(p.predictedTile,[10.25,5]);
  const g=Object.freeze(stepGlide(undefined,-.25,0,200,50,90,50));
  p.reconcile({...start,eyeStep:[8,0]},90,1);
  assert.equal(p.pendingCount,0);
  assert.deepEqual(p.sample(90,g),[.25,0]);
  assert.equal(g.authorityTime,50);
  assert.equal(g.phaseMax,40);
  assert.equal(p.sample(300,g),undefined);
});
test('physical texels move the world while the Q4 eye cancels the unrounded camera',()=>{
  const frames=new MapFrameMotion(), glides=new Map();
  assert.ok(frames.sample(view,[0,0],glides,0,[0,0],[4,4]));
  frames.submitted();
  assert.ok(frames.sample(view,[.25,0],glides,4,[0,0],[4,4]));
  const eye={...view,eyeStepFrac:[2.25,0],atoms:[[2,10,5,2,'',{step:[2,0]}]]};
  assert.equal(relativeTexel(eye,2,-1.125,-1.125,0,4),-2);
});
test('RTT leases and binary rescue deduplicate raw and base64 copies before decode',t=>{
  assert.deepEqual([requestTimeout(0),requestTimeout(400),datagramTTL(0),datagramTTL(400),WINDOW],[160,680,150,480,8]);
  const original=globalThis.document;
  globalThis.document={hidden:false};
  t.after(()=>{globalThis.document=original;});
  const socket={readyState:1,send(){},close(){}};
  const v=new ViewRescue(new URL('ws://localhost'),()=>0,()=>{},{openAuxiliary:()=>socket});
  v.capable=v.proactive=true;
  const seen=[];
  v.offer('00000000-0000-4000-a000-000000000001','',m=>seen.push(m.data));
  socket.onmessage({data:'{"t":"rescue_ready"}'});
  socket.onmessage({data:JSON.stringify({t:'rescue_packet',seq:1,packet:{t:'dmrb',dmrb_b64:packet().toString('base64')}})});
  assert.equal(v.primaryBinary(packet(),100),false);
  socket.onmessage({data:Uint8Array.from(packet(2)).buffer});
  assert.equal(v.primaryBinary(packet(2),110),false);
  assert.equal(v.stats.repairedViews,2);
  assert.equal(new DmrbDecoder().decode(seen[0]).ackSeq,300);
});

const header={round_id:42,world_name:'Station',map_name:'Alpha',record_hz:20,tick_lag:.5,max_x:32,max_y:16,max_z:2,icon_size:32,started_unix_ms:1};
const row=[123,17,8,2,'player',{}];
const bodies=[0,1,2].map(i=>({keyframe:i!==1,world_time_start:i*.5,ticks:[{tick:i,wt:i*.5,
  chunks:[{z:1,cx:1,cy:0,rows:i===1?[]:[row]}],mobs:[{id:123,name:'Player',x:17,y:8,z:1}],
  chat:[{text:'hello'},{text:'hidden',vis:'admin'}],markers:[{kind:'death'}]}]}));
test('DMRREC1 digest, segmented keyframe seek, dirty chunk replacement, follow and step', async()=>{
  for (const compressed of [true,false]) {
    const bytes=await encodeReplay(header,1,bodies,compressed);
    const arc=await decodeReplay(bytes);
    assert.equal(arc.keyframe(1),0);assert.equal(arc.keyframe(2),2);
    const messages=[];
    const player=new ReplayPlayer(arc,m=>messages.push(m));
    await player.seek(0);
    assert.deepEqual(messages[0].atoms,[row]);
    assert.equal(player.state.chat.length,1);
    await player.control({action:'follow',mob_id:123});
    assert.equal(messages.at(-1).cx,17);
    await player.control({action:'speed',speed:2});
    await player.control({action:'play'});
    await player.advance(25);
    assert.equal(player.state.tick,1);
    assert.deepEqual(messages.at(-2).atoms,[]);
    await player.control({action:'step',delta:1});
    assert.deepEqual(messages.at(-2).atoms,[row]);
    await player.control({action:'z',z:2});
    assert.deepEqual(messages.at(-1).atoms,[]);
    bytes[50]^=1;
    await assert.rejects(decodeReplay(bytes),/SHA-256/);
  }
});
test('HTTP suffix and index reads load only the requested keyframe body',async()=>{
  const bytes=await encodeReplay(header,1,bodies), reads=[];
  const arc=await streamReplay('/api/replays/test/file',async(_,opts)=>{
    const range=new Headers(opts.headers).get('Range');
    reads.push(range);
    const [lo,hi]=range.slice(6).split('-');
    const a=lo?+lo:bytes.length-52,b=lo?+hi:bytes.length-1;
    return new Response(bytes.slice(a,b+1),{status:206,headers:{'Content-Range':'bytes '+a+'-'+b+'/'+bytes.length}});
  });
  assert.equal(reads[0],'bytes=-52');
  assert.equal(reads[1],'bytes=0-65535');
  assert.equal(reads.length,3);
  await new ReplayPlayer(arc,()=>{}).seek(2);
  assert.equal(reads.length,4);
  await new ReplayPlayer(arc,()=>{}).seek(1);
  assert.equal(reads.length,5);
  const [a,b]=arc.index.segments;
  assert.equal(reads.at(-1),'bytes='+a.offset+'-'+(b.offset+b.byte_len-1));
});
test('POV clip ring evicts old views and preserves recorded effects, including DMRB playback',async()=>{
  const rec=new PovRecorder(4096,200);
  rec.record(view,0);
  rec.record({...view,cx:14},300);
  rec.record({t:'output',control:'',text:'Hi'},315);
  rec.record({t:'sound',file:'bell.ogg'},318);
  rec.record({t:'flick',id:1,kind:'state',value:'wave'},320);
  const arc=await decodeReplay(await rec.save(325));
  assert.equal(arc.flags,2);
  assert.ok(rec.byteLength<=4096);
  const seen=[];
  const p=new ReplayPlayer(arc,m=>seen.push(m));
  await p.seek(0);
  assert.deepEqual(seen.map(m=>m.t),['view','output','sound','flick']);
  assert.equal(seen[0].cx,14);
  const binary=await decodeReplay(await encodeReplay(header,2,[{keyframe:true,world_time_start:0,ticks:[{tick:0,wt:0,pov_dmrb_b64:packet().toString('base64')}]}]));
  await new ReplayPlayer(binary,m=>seen.push(m)).seek(0);
  assert.equal(seen.at(-1).ackSeq,300);
});

test('sparse full-world samples run on VM ticks, expire stale chunks and accept a same-tick round end', async()=>{
  const arc=await decodeReplay(await encodeReplay({...header,record_hz:5},1,[bodies[0],
    {keyframe:true,world_time_start:2,ticks:[{tick:4,wt:2,chunks:[]}]},
    {keyframe:false,world_time_start:2,ticks:[{tick:4,wt:2,chat:[{text:'end'}]}]}]));
  const seen=[];
  const player=new ReplayPlayer(arc,m=>seen.push(m));
  await player.seek(0);
  await player.control({action:'play'});
  await player.advance(150);
  assert.equal(player.state.tick,3);
  assert.equal(seen.filter(m=>m.t==='view').length,1);
  await player.advance(50);
  assert.deepEqual(seen.at(-2).atoms,[]);
  assert.equal(seen.at(-1).text,'end');
  assert.equal(player.state.playing,false);
});

test('POV export collects referenced assets once and seeks across independent snapshots',async()=>{
  const rec=new PovRecorder();
  rec.record({...view,atoms:[[1,10,5,1,'icon',{i:'lamp.dmi',o:[{i:'spark.dmi'}]}]]},0);
  rec.record({t:'sound',file:'bell.ogg'},100);
  rec.record({...view,cx:12},6000);
  let collected=0;
  const arc=await decodeReplay(await rec.save(6010,(icons,sounds)=>{
    collected++;
    assert.deepEqual([...icons],['lamp.dmi','spark.dmi']);
    assert.deepEqual([...sounds],['bell.ogg']);
    return {icons:[],audio:[['bell.ogg','YQ==']]};
  }));
  assert.equal(collected,1);
  assert.deepEqual((await arc.segment(0)).assets.audio,[['bell.ogg','YQ==']]);
  assert.equal(arc.keyframe(120),1);
  assert.equal((await arc.segment(1)).assets,undefined);
  const player=new ReplayPlayer(arc,m=>assert.equal(m.cx,12));
  await player.seek(120);
});

test('KeyDown macros learn the server pixel stride and retain it across tile boundaries',()=>{
  const p=new MovementPrediction();
  p.reconcile({...view,eyeStepFrac:[-8,0]},0,3);
  p.reconcile({...view,eyeStepFrac:[0,0]},50,3);
  assert.ok(p.predict(movementMacro('.keydown D'),55,4,50,p.allocateSeq(),true));
  assert.deepEqual(p.predictedTile,[10.25,5]);
  p.reconcile({...view,eyeStepFrac:[8,0]},110,3);
  assert.equal(p.pendingCount,0);
  assert.deepEqual(p.predictedTile,[10.25,5]);
});

test('LAN clip hashes match Web Crypto for single and double padding blocks',async()=>{
  const crypto=Object.getOwnPropertyDescriptor(globalThis,'crypto');
  const clips=[];
  for(let n=0;n<64;n++) clips.push(await encodeReplay({...header,map_name:'a'.repeat(n)},1,bodies,false));
  try {
    Object.defineProperty(globalThis,'crypto',{configurable:true,value:undefined});
    for (const clip of clips) await decodeReplay(clip);
  } finally {
    if (crypto) Object.defineProperty(globalThis,'crypto',crypto);
    else delete globalThis.crypto;
  }
});

test('full-world replay synthesizes multiply lighting and hidden emissive plane masters when screen is absent', async()=>{
  const litTile=[101,17,8,0,'floor',{
    i:'icons/turf/floors.dmi',s:'plating',p:-6,
    o:[
      {i:'icons/effects/lighting_object.dmi',p:10,l:0.02,c:[0.5,0.5,1,0,0.5,0.5,1,0,0.5,0.5,1,0,0.5,0.5,1,0,0,0,0,1]},
      {i:'icons/turf/floors/lava_mask.dmi',s:'lava-255',p:-46,c:'#000000'},
    ],
  }];
  const masters=synthesizeReplayPlaneMasters([litTile]);
  const lightMaster=masters.find(m=>m[3].p===10);
  const maskMaster=masters.find(m=>m[3].p===-46);
  assert.ok(lightMaster, 'expected synthetic lighting plane master for plane 10');
  assert.equal(lightMaster[3].f, 128);
  assert.equal(lightMaster[3].b, 4);
  assert.ok(maskMaster, 'expected synthetic offscreen mask master for plane -46');
  assert.equal(maskMaster[3].f, 128);
  assert.ok(maskMaster[3].rt?.startsWith('*'));

  const litBodies=[{keyframe:true,world_time_start:0,ticks:[{tick:0,wt:0,chunks:[{z:1,cx:1,cy:0,rows:[litTile]}]}]}];
  const arc=await decodeReplay(await encodeReplay(header,1,litBodies,false));
  const views=[];
  const player=new ReplayPlayer(arc,m=>{ if (m.t==='view') views.push(m); });
  await player.seek(0);
  assert.equal(views.length,1);
  assert.equal(views[0].pipeline,true);
  assert.ok(views[0].screen.some(s=>s[3].p===10 && s[3].b===4 && ((s[3].f ?? 0) & 128)));
  assert.ok(views[0].screen.some(s=>s[3].p===-46 && s[3].rt?.startsWith('*')));
  assert.ok(views[0].screen.every(s=>typeof s[0]==='number' && s[0]>=0x7FFF0000));
});

test('full-world replay pairs O_LIGHTING_VISUAL_PLANE with LIGHTING_PLANE into multiply composite plate using positive u64 IDs', async()=>{
  const z4Tile=[201,17,8,0,'floor',{
    i:'icons/turf/floors.dmi',s:'plating',p:-6,
    o:[
      {i:'icons/effects/lighting_object.dmi',p:10,l:0.02},
      {i:'icons/effects/light_overlays/light_160.dmi',p:11,b:2,c:'#f56275',a:180},
      {i:'icons/turf/floors/lava_mask.dmi',p:-46,c:'#000000'},
      {i:'icons/turf/floors/lava_mask.dmi',p:-153,c:'#000000'},
      {i:'icons/obj/doors/airlocks/station/overlays.dmi',s:'unres_1',p:25},
    ],
  }];
  const screen=synthesizeReplayPlaneMasters([z4Tile]);
  assert.ok(screen.every(s=>Number.isInteger(s[0]) && s[0]>=0x7FFF0000), 'all synthetic IDs must be positive u64s');
  const lpMaster=screen.find(s=>s[3].p===10 && ((s[3].f ?? 0) & 128));
  const opMaster=screen.find(s=>s[3].p===11 && ((s[3].f ?? 0) & 128));
  const plateMaster=screen.find(s=>s[3].b===4 && ((s[3].f ?? 0) & 128));
  assert.equal(lpMaster?.[3].rt, '*replay_light_10');
  assert.equal(opMaster?.[3].rt, '*replay_olight_11');
  assert.ok(plateMaster && plateMaster[3].p > 11 && plateMaster[3].p < 25, 'plate must sit between plane 11 and above-lighting plane 25');
  const platePlane=plateMaster[3].p;
  const lightRelay=screen.find(s=>s[3].rs==='*replay_light_10');
  const olightRelay=screen.find(s=>s[3].rs==='*replay_olight_11');
  assert.deepEqual([lightRelay?.[1], lightRelay?.[3].p, lightRelay?.[3].b, lightRelay?.[3].l], ['1,1', platePlane, 1, 1]);
  assert.deepEqual([olightRelay?.[1], olightRelay?.[3].p, olightRelay?.[3].b, olightRelay?.[3].l], ['1,1', platePlane, 2, 2]);
  assert.ok(screen.some(s=>s[3].p===-46 && s[3].rt==='*replay_emissive_-46'));
  assert.ok(screen.some(s=>s[3].p===-153 && s[3].rt==='*replay_emissive_-153'));
  assert.ok(screen.some(s=>s[3].rt==='*RENDER_PLANE_EMISSIVE' && Array.isArray(s[3].c)));
  assert.ok(plateMaster[3].filters?.some(f=>f.type==='alpha' && f.render_source==='*RENDER_PLANE_EMISSIVE' && f.flags===1));
  assert.ok(!screen.some(s=>s[3].p===25), 'above-lighting plane 25 must not be altered');

  // Unpaired overlay lighting stays hidden offscreen.
  const solo=synthesizeReplayPlaneMasters([[202,17,8,0,'lamp',{i:'icons/effects/light_overlays/light_64.dmi',p:11,b:2}]]);
  assert.equal(solo.length, 1);
  assert.equal(solo[0][3].rt, '*replay_hidden_olight_11');

  // Multi-Z additive lp+1 pairs automatically, while non-additive normal plane 11 is untouched.
  const multiZ=synthesizeReplayPlaneMasters([[203,17,8,0,'t',{o:[
    {i:'icons/effects/lighting_object.dmi',p:-90},
    {i:'icons/effects/custom_glow.dmi',p:-89,b:2},
  ]}]]);
  assert.ok(multiZ.some(s=>s[3].p===-90 && s[3].rt==='*replay_light_-90'));
  assert.ok(multiZ.some(s=>s[3].p===-89 && s[3].rt==='*replay_olight_-89'));
  assert.ok(multiZ.some(s=>s[3].p===-88 && s[3].b===4));

  const normalP11=synthesizeReplayPlaneMasters([[204,17,8,0,'t',{o:[
    {i:'icons/effects/lighting_object.dmi',p:10},
    {i:'icons/obj/poster.dmi',p:11,b:0},
  ]}]]);
  assert.ok(normalP11.some(s=>s[3].p===10 && s[3].b===4 && !s[3].rt));
  assert.ok(!normalP11.some(s=>s[3].p===11));
});

test('ReplayPlayer supports jump, seek with coords, camera state and chat coordinates', async()=>{
  const jumpBodies=[
    {keyframe:true,world_time_start:0,ticks:[{
      tick:0,wt:0,
      chunks:[{z:1,cx:0,cy:0,rows:[[1,5,6,0,'floor',{}]]}],
      mobs:[{id:10,name:'Alice',key:'alice99',player:true,area:'Bridge',x:5,y:6,z:1}],
      chat:[{text:'Alice says, "Meet at Bridge"',x:5,y:6,z:1}],
      markers:[{kind:'death',label:'Bob',x:12,y:14,z:2,mob_id:20}],
    }]},
    {keyframe:false,world_time_start:0.5,ticks:[{
      tick:1,wt:0.5,
      chunks:[{z:2,cx:0,cy:0,rows:[[2,12,14,1,'body',{}]]}],
      mobs:[{id:10,name:'Alice',key:'alice99',player:true,area:'Engineering',x:12,y:14,z:2}],
      chat:[{text:'Engineering alarm',x:12,y:14,z:2}],
    }]},
  ];
  const arc=await decodeReplay(await encodeReplay(header,1,jumpBodies,false));
  const views=[];
  const player=new ReplayPlayer(arc,m=>{ if (m.t==='view') views.push(m); });
  await player.seek(1);
  assert.equal(player.state.chat.length, 2);
  assert.deepEqual([player.state.chat[0].x, player.state.chat[0].y, player.state.chat[0].z], [5, 6, 1]);
  assert.deepEqual([player.state.markers[0].x, player.state.markers[0].y, player.state.markers[0].z], [12, 14, 2]);
  await player.control({action:'follow',mob_id:10});
  assert.deepEqual([player.state.x, player.state.y, player.state.z], [12, 14, 2]);
  await player.control({action:'jump',x:5,y:6,z:1,tick:0});
  assert.equal(player.state.follow, undefined);
  assert.equal(player.state.tick, 0);
  assert.deepEqual([player.state.x, player.state.y, player.state.z], [5, 6, 1]);
  assert.deepEqual(player.state.camera, [5, 6, 1]);
  assert.equal(views.at(-1).cx, 5);
  assert.equal(views.at(-1).cz, 1);
  await player.control({action:'seek',tick:1,x:12,y:14,z:2});
  assert.equal(player.state.tick, 1);
  assert.deepEqual([player.state.x, player.state.y, player.state.z], [12, 14, 2]);
});
