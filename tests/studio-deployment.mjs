import { spawn, execFileSync } from 'node:child_process';
import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, writeFileSync, readFileSync, existsSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { once } from 'node:events';
import { createServer } from 'node:net';
import { setTimeout as sleep } from 'node:timers/promises';
import { randomUUID } from 'node:crypto';

async function port() {
  const listen = createServer().listen(0, '127.0.0.1');
  await once(listen, 'listening');
  const number = listen.address().port;
  await new Promise(resolve => listen.close(resolve));
  return number;
}
async function waitFor(f, label, limit = 20000) {
  const end = Date.now() + limit;
  while (Date.now() < end) {
    if (await f()) return;
    await sleep(120);
  }
  await lastLogs().catch(() => {});
  throw Error('Timed out waiting for ' + label);
}
const directory = mkdtempSync(join(tmpdir(), 'studio-e2e-'));
const binary = resolve(process.argv[2]);
const host = '127.0.0.1', consolePort = await port(), gamePort = await port();
assert.notEqual(consolePort, gamePort);
const token = randomUUID();
const child = spawn(binary, ['studio', '--bind', host, '--port', String(consolePort),
  '--workspace',directory,'--data',join(directory, 'operator')], {
  cwd: directory, env: {...process.env, DMRUN_STUDIO_TOKEN:token}, stdio:'ignore', detached:true,
});
const stopped = once(child, 'close');
const base = 'http://' + host + ':' + consolePort + '/api/v1/instances';
const game = host + ':' + gamePort;
async function api(path = '', body) {
  const response = await fetch(base + path, {
    method: body === undefined ? 'GET' : 'POST',
    headers:{Authorization:'Bearer ' + token, 'Content-Type':'application/json'},
    body: body === undefined ? undefined : JSON.stringify(body),
    signal:AbortSignal.timeout(10000),
  });
  const data = await response.json();
  assert.ok(response.ok, 'Studio ' + path + ' HTTP ' + response.status + ' ' + (data.error ?? ''));
  return data;
}
async function runtime() { return (await api('/idle')).instance.runtime; }
const getReady = () => fetch('http://' + game + '/readyz',{signal:AbortSignal.timeout(2000)}).then(r => r.json()).catch(()=>({}));
const source = join(directory, 'seed');
const live = join(directory, 'operator', 'instances', 'idle', 'repo');
const marker = join(live, 'started');
function git(cwd, ...args) {
  return execFileSync('git', ['-c','commit.gpgsign=false','-c','user.name=Test',
    '-c','user.email=test@example.invalid', ...args], { cwd, encoding:'utf8', stdio:['ignore','pipe','pipe'] }).trim();
}
function version(name, extra = '', withSignal = true) {
  const signal = withSignal ? '/var/fixture_ready = 1\n' : '';
  writeFileSync(join(source, 'audit.dme'), signal + '/world\n    maxx = 9\n    maxy = 9\n    maxz = 1\n/mob/Login()\n    ..()\n    loc = locate(5,5,1)\n/world/New()\n    text2file("boot ' + name + '", "started")\n' + extra);
  git(source, 'add', 'audit.dme');
  git(source, 'commit', '-m', name);
  return git(source, 'rev-parse', 'HEAD');
}
const revision = () => git(live, 'rev-parse', 'HEAD');
const deployments = () => runtime().then(r => r.deployment);
// Surface the candidate decision on timeouts without printing raw DM output.
async function recentDecisions() {
  const {lines} = await api('/idle/logs?tail=100');
  const notes = lines.filter(line => line.stream === 'studio');
  return {
    verified: notes.some(line => line.text.includes('verified and opened')),
    startupError: notes.some(line => line.text.includes('candidate raised startup errors')),
    readinessTimeout: notes.some(line => line.text.includes('candidate readiness timeout')),
  };
}
const lastLogs = async () => console.error(JSON.stringify(await recentDecisions()));
let socket;
try {
  mkdirSync(source);
  git(source, 'init', '--initial-branch=main');
  const v1 = version('v1');
  await waitFor(() => api().then(()=>true,()=>false), 'Studio');
  await api('', { id:'idle', name:'Local test', dme_path:'audit.dme',repo_url:source, branch:'main',
    http_port:gamePort, bind_addr:host, auto_restart:false, admin_token:randomUUID(),
    extra_env:{DMRUN_READY_WHEN:'fixture_ready=1'} });
  assert.equal((await api('/idle/git/sync',{})).commit, v1);
  assert.equal((await api('/idle/prewarm',{})).ok,true);
  assert.ok(!existsSync(marker));
  const pid = (await api('/idle/start',{})).pid;
  await waitFor(async()=> (await getReady()).ready, 'initial boot');
  assert.ok(existsSync(marker));
  console.log('PASS parser-only prewarm, no world start until requested');
  socket = new WebSocket('ws://' + game + '/?key=StudioLocalTest&view=delta');
  await once(socket,'open',{signal:AbortSignal.timeout(6000)});
  await waitFor(async()=> (await getReady()).players===1,'login');
  version('removed-ready-global', '', false);
  await assert.rejects(api('/idle/deploy',{mode:'round_end'}),/prewarm failed/);
  assert.equal((await deployments()).blocked, 'prewarm_failed');
  assert.equal((await runtime()).pending_deploy, false);
  assert.equal((await runtime()).pid,pid);
  assert.equal(revision(),v1);
  assert.equal(socket.readyState, WebSocket.OPEN);
  assert.equal((await getReady()).players,1);
  console.log('PASS invalid readiness declaration blocks the candidate before draining');
  // A valid DM tree with a broken map must also stop here, not during
  // activation after draining the working version. Repeat on a cache hit.
  writeFileSync(join(source,'broken.dmm'), '"a" = (/turf,/area)\n(1,1,1) = {"\naZ\n"}\n');
  git(source,'add','broken.dmm');
  version('bad-map', '#include "broken.dmm"\n');
  for (const mode of ['round_end', 'immediate']) {
    await assert.rejects(api('/idle/deploy',{mode}), /prewarm failed/);
    assert.equal((await deployments()).blocked, 'prewarm_failed');
    assert.equal((await runtime()).pending_deploy, false);
    assert.equal((await runtime()).pid,pid);
    assert.equal(revision(),v1);
    assert.equal(socket.readyState, WebSocket.OPEN);
    assert.equal((await getReady()).players,1);
    assert.equal(readFileSync(marker,'utf8').match(/boot/g).length, 1);
  }
  console.log('PASS damaged active DMM blocks both automatic modes with player still connected');
  const v2 = version('v2');
  await api('/idle/deploy',{mode:'round_end'});
  const firstPlan = (await deployments()).plan;
  assert.equal((await api('/idle/cancel-deploy',{})).ok, true);
  assert.equal((await runtime()).pending_deploy, false);
  assert.equal((await deployments()).phase, 'cancelled');
  const reply = await api('/idle/deploy',{mode:'round_end'});
  assert.notEqual((await deployments()).plan, firstPlan);
  assert.equal((await deployments()).candidate_commit, v2);
  assert.equal(revision(), v1);
  assert.equal((await runtime()).git_commit, v1);
  assert.ok(reply.ok && reply.prewarm.ok && reply.arm_upgrade.pending_deploy);
  let tick = 0;
  for(let i=0;i<2;i++) {
    await waitFor(async()=>{
      const r = await runtime();
      assert.equal(r.pid,pid);
      const t = r.telemetry;
      if(t?.players === 1 && t.tick>tick && r.pending_deploy) {tick=t.tick;return true;}
      return false;
    },'occupied poll');
  }
  assert.equal(socket.readyState, WebSocket.OPEN);
  assert.equal(revision(), v1);
  // The status follows the sample only after the candidate has been verified again.
  await waitFor(async()=> (await deployments()).blocked === 'players','players to block the deployment');
  const sample = (await runtime()).telemetry;
  assert.equal(sample.save_warnings, 0);
  assert.equal(sample.admission_idle, false);
  assert.ok(sample.round.first.ticks > 0);
  assert.ok(sample.round.first_view_ms > 0);
  assert.equal(readFileSync(marker,'utf8').match(/boot/g).length, 1);
  console.log('PASS staged with one player, two polls, same process and socket; armed=' + reply.arm_upgrade.armed_on_server);
  socket.close();
  await waitFor(async()=> (await getReady()).players===0,'logout');
  const start = Date.now();
  await waitFor(async()=> {
    const r = await runtime();
    return r.telemetry?.players===0 && r.pending_deploy && r.pid===pid;
  },'first idle poll');
  console.log('PASS first empty poll leaves process up');
  await waitFor(async()=>{
    const r = await runtime();
    return r.pid && r.pid!==pid && r.deployment.phase==='active' && !r.pending_deploy && (await getReady()).ready;
  },'healthy replacement',35000);
  assert.equal(readFileSync(marker,'utf8').match(/boot/g).length,2);
  console.log('PASS next ready after fresh idle polls (logout to ready ' + (Date.now()-start) + ' ms), exactly two world boots');
  assert.equal(revision(), v2);
  const active = await runtime();
  assert.equal(active.git_commit, v2);
  assert.equal(active.previous_commit, v1);
  assert.match(active.deployment.active_sha256, /^[0-9a-f]{64}$/);
  assert.ok(active.deployment.last_success_ms);
  const bad = '    var/datum/item = null\n    world.log << item.type\n';
  const v3 = version('broken', bad);
  await api('/idle/deploy',{mode:'round_end'});
  assert.equal((await deployments()).candidate_commit, v3);
  await waitFor(async () => (await deployments()).phase === 'rolled_back' && (await getReady()).ready,
    'automatic rollback after boot runtime error', 40000);
  assert.equal(revision(), v2);
  assert.equal((await runtime()).git_commit, v2);
  assert.equal((await deployments()).rollback_count, 1);
  await waitFor(async () => (await recentDecisions()).startupError, 'specific startup error diagnostic');
  assert.match(readFileSync(marker, 'utf8'), /boot broken\s*boot v2/);
  console.log('PASS startup failure restores previous SHA before opening the replacement');

  version('storage-change', '    var/savefile/F = new("changed.sav")\n    F["version"] << "later"\n    F.Flush()\n' + bad);
  await api('/idle/deploy',{mode:'immediate'});
  await waitFor(async () => (await deployments()).blocked === 'rollback_blocked',
    'incompatible data stops rollback', 40000);
  assert.equal((await runtime()).pid, null);
  assert.match(readFileSync(join(live, 'changed.sav'), 'utf8'), /later/);
  assert.equal(readFileSync(marker, 'utf8').trim().split(/boot /).at(-1), 'storage-change');
  console.log('PASS changed save blocks automatic rollback to the old executable');
} finally {
  socket?.close();
  await api('/idle/stop',{}).catch(()=>{});
  if(child.exitCode === null && !child.signalCode) child.kill('SIGTERM');
  await Promise.race([stopped,sleep(3500,undefined,{ref:false})]);
  if(child.pid && child.exitCode === null && !child.signalCode) process.kill(-child.pid, 'SIGKILL');
  await stopped;
  rmSync(directory,{recursive:true,force:true});
}
