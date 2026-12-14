// Lose only the disposable Studio process. The real child world must keep
// existing players and record logout even after its log pipes disappear.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { once } from 'node:events';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:net';
import { networkInterfaces, tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { setTimeout as sleep } from 'node:timers/promises';

assert.deepEqual(Object.keys(networkInterfaces()), ['lo'], 'use an isolated Linux network namespace');
const host='127.0.0.1';
const port=async () => {
  const s=createServer().listen(0,host);
  await once(s,'listening');
  const n=s.address().port;
  await new Promise(done=>s.close(done));
  return n;
};
const root=mkdtempSync(join(tmpdir(),'studio-orphan-'));
const bin=resolve(process.argv[2]), web=await port(), game=await port();
assert.notEqual(web,game);
const apiBase='http://'+host+':'+web+'/api/v1/instances';
const world='http://'+host+':'+game;
const token=randomUUID();
const start=(control='control',listen=web)=>spawn(bin,['studio','--workspace',root,'--data',join(root,control),'--bind',host,'--port',String(listen)],{
  cwd:root, detached:true, stdio:'ignore', env:{...process.env,DMRUN_STUDIO_TOKEN:token},
});
const api=async (path='',body,base=apiBase,method=body?'POST':'GET')=>{
  const response=await fetch(base+path,{
    method, headers:{Authorization:'Bearer '+token,'Content-Type':'application/json'},
    body:body?JSON.stringify(body):undefined, signal:AbortSignal.timeout(6000),
  });
  const value=await response.json();
  if(!response.ok) throw new Error(value.error ?? String(response.status));
  return value;
};
const ready=async()=>fetch(world+'/readyz',{signal:AbortSignal.timeout(1500)}).then(r=>r.json(),()=>({}));
async function waitFor(test,label) {
  const end=Date.now()+12000;
  while(Date.now()<end) {
    if(await test()) return;
    await sleep(100);
  }
  throw new Error('Timed out waiting for '+label);
}
const controlReady=()=>waitFor(()=>api().then(()=>true,()=>false),'Studio');
const joinGame=async()=>{
  const socket=new WebSocket('ws://'+host+':'+game+'/?key=OrphanFixture&view=delta');
  await once(socket,'open',{signal:AbortSignal.timeout(5000)});
  await waitFor(async()=> (await ready()).players===1,'login');
  return socket;
};
const repo=join(root,'workspace'), marker=join(repo,'boots');
// Exercise the actual Linux role runner's workspace reservation in
// another process. Keep fixture stdout dedicated to the lock handshake.
async function roleLock(expected, check) {
  const runner=fileURLToPath(new URL('../ops/role-release.py',import.meta.url));
  const probe=spawn('python3',['-B','-c',`
from pathlib import Path
import runpy,sys
ops=runpy.run_path(sys.argv[1])
work=Path(sys.argv[2]).resolve()
try:
    with ops["workspace"](work, work.parent/"roles"):
        print("locked",flush=True)
        sys.stdin.read()
except ops["Blocked"] as e:
    if "busy" not in str(e): raise
    print("busy",flush=True)
`,runner,repo], {stdio:['pipe','pipe','inherit']});
  const closed=once(probe,'close');
  try {
    const message=await Promise.race([
      once(probe.stdout,'data',{signal:AbortSignal.timeout(5000)}).then(([b])=>String(b).trim()),
      closed.then(()=>{ throw Error('role probe exited before handshake'); }),
    ]);
    assert.equal(message,expected);
    if (check) await check();
  } finally {
    probe.stdin.end();
    assert.equal((await closed)[0],0);
  }
}
const first=start();
let second, independent, socket, firstWorldExited=false;
try {
  mkdirSync(repo,{mode:0o700});
  writeFileSync(join(repo,'fixture.dme'),[
    '/world','    maxx = 4','    maxy = 4','    maxz = 1',
    '/world/New()','    text2file("boot", "boots")','    world.log << "ORPHAN_FIXTURE_READY"',
    '/mob/Login()','    ..()','    loc = locate(2,2,1)',
    '/client/Topic(href, href_list)','    if(href_list["end_fixture"])','        shutdown()','',
  ].join('\n'));
  await controlReady();
  await api('',{id:'test',name:'Orphan fixture',dme_path:'fixture.dme',worktree_dir:repo,http_port:game,bind_addr:host,
    auto_restart:true,admin_token:randomUUID()});
  await roleLock('locked',async()=>{
    await assert.rejects(api('/test/start',{}),/workspace busy/);
    await assert.rejects(api('/test/prewarm',{}),/workspace busy/);
    await assert.rejects(api('/test/git/rollback',{commit:'abcdef'}),/workspace busy/);
    assert.equal(existsSync(marker),false);
  });
  await api('/test/start',{});
  await waitFor(async()=> (await ready()).ready,'world');
  await waitFor(async()=> JSON.stringify(await api('/test/logs?tail=100')).includes('ORPHAN_FIXTURE_READY'),'log relay');
  socket=await joinGame();
  // This controller knows neither the original lease path nor its
  // listener. It must not launch, prewarm, or replace the same checkout.
  const otherPort=await port();
  independent=start('independent',otherPort);
  const other=(path,body,method)=>api(path,body,'http://'+host+':'+otherPort+'/api/v1/instances',method);
  await waitFor(()=>other('').then(()=>true,()=>false),'independent controller');
  await other('',{id:'other',name:'Independent',dme_path:'fixture.dme',worktree_dir:repo,
    repo_url:repo,http_port:await port(),bind_addr:host});
  await assert.rejects(other('/other/start',{}),/workspace busy/);
  await assert.rejects(other('/other/git/sync',{}),/workspace busy/);
  const stopped=once(first,'exit');
  first.kill('SIGKILL');
  await stopped;
  await roleLock('busy');
  for (const action of ['start','restart','prewarm','git/sync']) {
    await assert.rejects(other('/other/'+action,{}),/workspace busy/);
  }
  const nested=join(repo,'never-created');
  await other('/other',{worktree_dir:nested},'PATCH');
  await assert.rejects(other('/other/git/sync',{}),/workspace busy/);
  assert.equal(existsSync(nested),false);
  await other('/other',{worktree_dir:repo},'PATCH');
  console.log('PASS separate Studio data and listener cannot mutate a managed workspace or its orphan');
  second=start();
  await controlReady();
  const {runtime}=(await api('/test')).instance;
  assert.equal(runtime.state,'orphaned');
  assert.equal(runtime.deployment.blocked,'world_lease_held');
  for (const action of ['start','restart','stop','git/sync','deploy']) {
    await assert.rejects(api('/test/'+action,{}),/holds this lock/);
  }
  await assert.rejects(api('',{id:'other',name:'Duplicate checkout',worktree_dir:repo,http_port:await port()}),
    /checkout overlaps instance/);
  assert.equal((await ready()).players,1);
  socket.close();
  await waitFor(async()=> (await ready()).players===0, 'logout with closed log pipes');
  socket=await joinGame();
  assert.equal(readFileSync(marker,'utf8').trim(),'boot');
  console.log('PASS controller loss, duplicate startup and Git blocked, logout and reconnect preserved');
  socket.send(JSON.stringify({t:'topic',href:'?end_fixture=1'}));
  await waitFor(async()=> !(await ready()).ready,'fixture release');
  await sleep(300);
  await api('/test/start',{});
  firstWorldExited=true;
  await waitFor(async()=> (await ready()).ready,'manual recovery');
  await waitFor(async()=> (await api('/test')).instance.runtime.deployment.phase==='active','recovery probe');
  assert.deepEqual(readFileSync(marker,'utf8').trim().split(/\r?\n/), ['boot','boot']);
  await api('/test/stop',{});
  const replacement=await other('/other/start',{});
  assert.ok(replacement.pid);
  await waitFor(()=>readFileSync(marker,'utf8').trim().split(/\r?\n/).length===3,'released workspace');
  await other('/other/stop',{});
  await roleLock('locked');
  console.log('PASS role and Studio exclude each other through orphan recovery and release the shared directory');
  console.log('PASS manual recovery after the original world exits and releases its lock');
} finally {
  socket?.close();
  for (const child of [first,second,independent]) {
    if (!child?.pid || (child===first && firstWorldExited)) continue;
    // Only the private test process groups created above, never a stored PID.
    try {process.kill(-child.pid,'SIGTERM');} catch {}
  }
  await sleep(400);
  rmSync(root,{recursive:true,force:true});
}
