// Run after building the web launcher. No game server or account is used.
import { chromium } from 'playwright-core';
import { execFileSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import assert from 'node:assert/strict';
import { encodeReplay } from '../dist/replay-format.js';

const header={round_id:1,world_name:'Demo',map_name:'Station',max_x:32,max_y:32,max_z:2,
  icon_size:32,tick_lag:.5,record_hz:20,started_unix_ms:1};
const ticks=Array.from({length:8},(_,tick)=>({tick,wt:tick/2,
  mobs:[{id:21,x:16+tick,y:16,z:1,name:'Crew'}],
  chunks:tick?[]:[{z:1,cx:0,cy:0,rows:[[1,16,16,0,'tile',{}]]}],
  chat:[{text:'tick '+tick}],markers:tick===4?[{kind:'death'}]:[]}));
const file=Buffer.from(await encodeReplay(header,1,[{keyframe:true,world_time_start:0,ticks}]));
const browser=await chromium.launch({
  executablePath:process.env.CHROME_PATH || execFileSync('which',['chromium'],{encoding:'utf8'}).trim(),
  args:['--enable-unsafe-swiftshader','--use-angle=swiftshader'],
});
try {
  const page=await browser.newPage();
  page.setDefaultTimeout(6000);
  const errors=[],sockets=[];
  page.on('pageerror',e=>errors.push(e.message));
  page.on('websocket',s=>sockets.push(s.url()));
  await page.route('**/*',route=>{
    const url=new URL(route.request().url());
    if (url.origin!=='http://localhost') return route.abort();
    if (url.pathname==='/api/replays') return route.fulfill({json:[{id:'round',header,duration_ms:400}]});
    if (url.pathname==='/api/replays/round/index') return route.fulfill({json:{index:{mobs:[{}],markers:[{}]}}});
    if (url.pathname==='/api/replays/round/file') return route.fulfill({body:file});
    const path='dist/launcher-web'+url.pathname;
    return existsSync(path)?route.fulfill({path}):route.fulfill({status:404});
  });
  await page.goto('http://localhost/index.html');
  const png=await page.evaluate(()=>{
    const canvas=document.createElement('canvas');
    canvas.width=canvas.height=32;
    const ctx=canvas.getContext('2d');
    ctx.fillStyle='#f87';
    ctx.fillRect(0,0,32,32);
    return canvas.toDataURL();
  });
  const assets={audio:[],icons:[['test.dmi',{w:32,h:32,cols:1,states:{'':{o:0,d:1,f:1,delays:[]}}},png]]};
  const pov_view={t:'view',wt:0,cx:16,cy:16,cz:1,rx:8,ry:7,atoms:[[1,16,16,0,'test',{i:'test.dmi'}]],screen:[],pipeline:true};
  const clip=Buffer.from(await encodeReplay(header,2,[{keyframe:true,world_time_start:0,assets,ticks:[{tick:0,wt:0,pov_view}]}]));
  await page.locator('[data-launcher-tab=replays]').click();
  await page.locator('#dm-replay-list button').focus();
  await page.locator('#dm-replay-list').getByText('Demo · Station').waitFor();
  await page.locator('#dm-replay-list').getByText(/1 mob.*1 marker/).waitFor();
  for (const local of [true,false]) {
    if (local) await page.locator('input[accept=".dmrec"]').setInputFiles({name:'local.dmrec',mimeType:'application/octet-stream',buffer:file});
    else await page.locator('#dm-replay-list button').click();
    const frame=page.frameLocator('iframe[title="Round replay"]');
    const hud=frame.locator('#replay-hud');
    await hud.waitFor();
    await hud.getByLabel('Follow mob').selectOption('21');
    assert.equal(await frame.locator('#view').evaluate(()=>window.dmrun.view.eyeId),21);
    await hud.getByLabel('Z level').selectOption('2');
    assert.equal(await frame.locator('#view').evaluate(()=>window.dmrun.view.cz),2);
    await hud.getByLabel('Z level').selectOption('1');
    await hud.getByRole('button',{name:'death · 4'}).click();
    await hud.getByText('Tick 4 / 7').waitFor();
    await hud.getByRole('button',{name:'+1',exact:true}).click();
    await hud.getByText('Tick 5 / 7').waitFor();
    await hud.getByRole('button',{name:'Close ×'}).click();
    await page.locator('iframe[title="Round replay"]').waitFor({state:'detached'});
  }
  await page.locator('input[accept=".dmrec"]').setInputFiles({name:'pov.dmrec',mimeType:'application/octet-stream',buffer:clip});
  const pov=page.frameLocator('iframe[title="Round replay"]');
  await pov.locator('#replay-hud').waitFor();
  await pov.locator('#stage').waitFor({state:'visible'});
  await pov.locator('#view[data-renderer]').waitFor({state:'attached'});
  assert.equal(await pov.locator('#view').evaluate(()=>window.dmrun.ops.some(op=>op.icon==='test.dmi')),true);
  assert.equal(await pov.getByLabel('Follow mob').isVisible(),false);
  await pov.getByRole('button',{name:'Close ×'}).click();
  await page.locator('iframe[title="Round replay"]').waitFor({state:'detached'});
  assert.deepEqual(errors,[]);
  assert.deepEqual(sockets,[]);
  console.log('PASS embedded POV sprite, local and server replay, marker seek, tick step, return to launcher, no game sockets');
} finally {await browser.close();}
