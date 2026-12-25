import { spawn, execFileSync } from 'node:child_process';
import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, writeFileSync, readFileSync, existsSync, rmSync, readdirSync, unlinkSync, symlinkSync, readlinkSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { once } from 'node:events';
import { createServer } from 'node:net';
import { setTimeout as sleep } from 'node:timers/promises';
import { randomUUID, createHmac } from 'node:crypto';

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
  throw Error('Timed out waiting for ' + label);
}
const directory = mkdtempSync(join(tmpdir(), 'studio-e2e-'));
const binary = resolve(process.argv[2]);
const cacheTest = process.argv[3] === '--cache' || process.argv[3] === '--projected';
const project = process.argv[3] === '--projected';
if (project) assert.ok(process.platform === 'linux' && process.env.DMRUN_STUDIO_PREWARM_BWRAP);
if (cacheTest && !project) delete process.env.DMRUN_STUDIO_PREWARM_BWRAP;
const host = '127.0.0.1', consolePort = await port(), gamePort = await port();
assert.notEqual(consolePort, gamePort);
const token = randomUUID();
const fixtureKey = randomUUID();
process.env.GIT_CONFIG_NOSYSTEM = '1';
process.env.GIT_CONFIG_GLOBAL = process.platform === 'win32' ? 'NUL' : '/dev/null';
// Legacy state predates listener collision validation and lease metadata.
const source = join(directory, 'seed');
const instances = Object.fromEntries(['idle','legacy'].map(id => [id, {config:{
  id, name:id, repo_url:source, branch:'main', webhook_secret:fixtureKey, http_port:gamePort, dme_path:'audit.dme'
}}]));
mkdirSync(join(directory, 'operator'));
writeFileSync(join(directory, 'operator', 'studio-state.json'),JSON.stringify({schema_version:1, instances}));
const child = spawn(binary, ['studio', '--bind', host, '--port', String(consolePort),
  '--workspace',directory,'--data',join(directory, 'operator')], {
  cwd: directory, env: {...process.env, DMRUN_STUDIO_TOKEN:token}, stdio:'ignore', detached:true,
});
const stopped = once(child, 'close');
const base = 'http://' + host + ':' + consolePort + '/api/v1/instances';
const game = host + ':' + gamePort;
async function api(path = '', body, method) {
  const response = await fetch(base + path, {
    method: method ?? (body === undefined ? 'GET' : 'POST'),
    headers:{Authorization:'Bearer ' + token, 'Content-Type':'application/json'},
    body: body === undefined ? undefined : JSON.stringify(body),
    signal:AbortSignal.timeout(30000),
  });
  const data = await response.json();
  assert.ok(response.ok, 'Studio ' + path + ' HTTP ' + response.status + ' ' + (data.error ?? ''));
  return data;
}
async function notice() {
  const body = JSON.stringify({ref:'refs/heads/main'});
  const headers = {'X-GitHub-Event':'push','Content-Type':'application/json',
    'X-Hub-Signature-256':'sha256=' + createHmac('sha256', fixtureKey).update(body).digest('hex')};
  const r = await fetch('http://' + host + ':' + consolePort + '/api/v1/webhooks/github/idle',
    {method:'POST',headers,body,signal:AbortSignal.timeout(15000)});
  assert.equal(r.status,200);
  return (await r.json()).action;
}
async function runtime() { return (await api('/idle')).instance.runtime; }
const getReady = () => fetch('http://' + game + '/readyz',{signal:AbortSignal.timeout(2000)}).then(r => r.json()).catch(()=>({}));
const live = join(directory, 'operator', 'instances', 'idle', 'repo');
const marker = join(live, 'started');
function git(cwd, ...args) {
  return execFileSync('git', ['-c','commit.gpgsign=false','-c','user.name=Test',
    '-c','user.email=test@example.invalid', ...args], { cwd, encoding:'utf8', stdio:['ignore','pipe','pipe'] }).trim();
}
function version(name, extra = '') {
  if (cacheTest) {
    writeFileSync(join(source, 'audit.dme'), '/world\n    maxx = 9\n    maxy = 9\n    maxz = 1\n#include "detail.dm"\n');
    const rounds = !project ? '' : `    if(fexists("second-round"))
        return
    var/flag = fexists("first-round") ? "second-round" : "first-round"
    spawn(1)
        while(!fexists(flag))
            sleep(1)
        world.Reboot()
`;
    writeFileSync(join(source, 'detail.dm'), '/world/New()\n    world.log << "projection ' + name + ' [__FILE__]"\n    text2file("boot ' + name + '", "started")\n' + rounds);
    git(source, 'add', 'detail.dm');
  } else writeFileSync(join(source, 'audit.dme'), '/world\n    maxx = 9\n    maxy = 9\n    maxz = 1\n/mob/Login()\n    ..()\n    loc = locate(5,5,1)\n/world/New()\n    text2file("boot ' + name + '", "started")\n' + extra);
  git(source, 'add', 'audit.dme');
  git(source, 'commit', '-m', name);
  return git(source, 'rev-parse', 'HEAD');
}
const revision = () => git(live, 'rev-parse', 'HEAD');
const deployments = () => runtime().then(r => r.deployment);
// A normal reboot reuses the world lease. The projected image is optional
// even then: prewarming a later version can already have replaced the file.
async function naturalReboots(pid) {
  const logs = async () => (await api('/idle/logs?tail=500')).lines.map(l => l.text);
  const sentinel = join(live, 'kept.sav');
  const current = revision();
  writeFileSync(sentinel, 'old fixture');
  for (const newer of [false, true]) {
    if (newer) {
      const next = version('vX');
      const planned = await api('/idle/deploy', { mode:'manual' });
      assert.ok(planned.prewarm.ok);
      assert.equal((await deployments()).candidate_commit, next);
      assert.equal(revision(), current);
    }
    const offset = (await logs()).length;
    writeFileSync(join(live, newer ? 'second-round' : 'first-round'), '');
    await waitFor(async () => (await logs()).slice(offset).some(s => s.includes('projection v1 ')) &&
      (await getReady()).ready, 'reboot without activation');
    const notes = (await logs()).slice(offset).filter(s => s.startsWith('[cache]'));
    if (newer) {
      assert.ok(notes.some(s => /prepared image rejected: .*inputs changed/.test(s)), JSON.stringify(notes));
      assert.ok(notes.includes('[cache] stored'), JSON.stringify(notes));
      assert.ok(!notes.includes('[cache] prepared image accepted'));
      await api('/idle/cancel-deploy', {});
    } else {
      assert.ok(notes.includes('[cache] prepared image accepted'));
      assert.ok(notes.includes('[cache] hit'));
    }
    assert.equal(revision(), current);
    assert.equal((await runtime()).pid, pid);
    assert.equal(readFileSync(sentinel, 'utf8'), 'old fixture');
    assert.equal(readFileSync(marker, 'utf8').trim().split('\n').at(-1), 'boot v1');
    console.log('PASS normal reboot', newer ? 'rejects newer prepared image' : 'reuses matching image');
  }
}
async function exerciseParserCache(prepared) {
  const directory = join(live, '..', 'prepared-cache');
  const sentinel = join(live, 'retained.sav');
  writeFileSync(sentinel, 'old fixture');
  const logs = async () => (await api('/idle/logs?tail=500')).lines.map(l => l.text);
  const cacheNotes = lines => lines.filter(text => text.startsWith('[cache]'));
  const hits = lines => lines.filter(text => text === '[cache] prepared image accepted').length;
  assert.equal(hits(await logs()), prepared ? 2 : 0, 'first held activation and normal reboot');
  assert.equal(existsSync(directory), prepared);
  let old;
  // The DME remains identical. Only an equal-length nested source changes.
  for (const [name, damage] of [['v2',''], ['v3','stale'], ['v4','corrupt'], ['v5','absent']]) {
    if (!prepared && damage) break;
    const before = readFileSync(marker);
    const previous = revision();
    const expected = version(name);
    const planned = await api('/idle/deploy', { mode:'manual' });
    assert.ok(planned.prewarm.ok);
    assert.equal(revision(), previous);
    assert.deepEqual(readFileSync(marker), before, 'parser must not execute world/New()');
    if (prepared) {
      const files = readdirSync(directory).filter(n => n.endsWith('.dmrunc'));
      assert.equal(files.length, 1);
      const image = join(directory, files[0]);
      if (!damage) old = readFileSync(image);
      if (damage === 'stale') writeFileSync(image, old);
      if (damage === 'corrupt') writeFileSync(image, 'partial');
      if (damage === 'absent') unlinkSync(image);
    }
    const prior = (await logs()).length;
    await api('/idle/start', {});
    assert.equal((await deployments()).phase, 'active');
    await waitFor(async () => (await logs()).some(line => line.includes('projection ' + name + ' ')), name);
    const activation = (await logs()).slice(prior);
    const notes = cacheNotes(activation);
    assert.equal(hits(activation), prepared && !damage ? 1 : 0, JSON.stringify(notes));
    if (prepared && !damage) assert.ok(notes.includes('[cache] hit'));
    else assert.ok(notes.includes('[cache] stored'), JSON.stringify(notes));
    if (damage === 'stale' || damage === 'corrupt') {
      const rejection = notes.find(text => text.includes('prepared image rejected'));
      assert.ok(rejection);
      if (damage === 'stale') assert.match(rejection, /inputs changed/);
    }
    const location = activation.find(line => line.includes('projection ' + name + ' '));
    assert.ok(location.endsWith(join(live, 'detail.dm')), location);
    assert.equal(revision(), expected);
    assert.equal(readFileSync(sentinel,'utf8'), 'old fixture');
    await api('/idle/stop', {});
    assert.ok(readFileSync(marker, 'utf8').includes('boot ' + name));
    console.log('PASS', name, prepared ? damage || 'projected' : 'separate paths', notes.map(x => x.split(':')[0]));
  }
}

async function run() {
  mkdirSync(source);
  git(source, 'init', '--initial-branch=main');
  const v1 = version('v1');
  await waitFor(() => api().then(()=>true,()=>false), 'Studio');
  const deploy = mode => api('/idle/deploy',{mode});
  const stop = () => api('/idle/stop',{});
  const start = () => api('/idle/start',{});
  const cancel = () => api('/idle/cancel-deploy',{});
  const sync = () => api('/idle/git/sync',{});
  const first = await deploy('manual');
  assert.ok(first.prewarm.ok && !first.restarted_pid);
  assert.equal((await deployments()).phase,'prepared_offline');
  assert.equal(existsSync(live),false);
  assert.equal(await notice(),'ignored');
  assert.equal((await deployments()).phase,'prepared_offline');
  await cancel();
  assert.equal((await deployments()).phase,'cancelled');
  assert.equal(existsSync(live),false);
  await deploy('round_end');
  const pid = (await start()).pid;
  assert.equal(revision(),v1);
  assert.equal((await deployments()).phase,'active');
  assert.ok((await getReady()).ready);
  console.log('PASS initial offline prewarm, cancel and held first install');

  await assert.rejects(api('', {id:'new',name:'new',http_port:gamePort,bind_addr:'0.0.0.0'}),/HTTP listener/);
  const alternate = await port();
  await assert.rejects(api('/legacy',{http_port:alternate,name:'blocked'},'PATCH'),/409/);
  assert.ok((await api('/legacy',{http_port:alternate},'PATCH')).ok);
  await assert.rejects(api('/legacy',{http_port:gamePort},'PATCH'),/HTTP listener/);
  assert.equal((await runtime()).pid,pid);
  assert.ok((await getReady()).ready);
  if (project) await naturalReboots(pid);
  await stop();
  console.log('PASS duplicate listener refusal and legacy port-only repair with world online');

  if (cacheTest) return exerciseParserCache(project);
  const sentinel = join(live,'retained.sav');
  writeFileSync(sentinel,'old fixture');
  const v2 = version('v2');
  await api('/idle/test-merges',{pr_number:12,enabled:true});
  await assert.rejects(deploy('immediate'),/test merge/);
  assert.equal(revision(),v1);
  assert.equal((await runtime()).git_commit,v1);
  assert.equal((await runtime()).pid,null);
  await api('/idle/test-merges/12',{enabled:false},'PATCH');
  git(source,'rm','audit.dme');
  git(source,'commit','-m','missing dme');
  await assert.rejects(deploy('manual'),/prewarm failed/);
  assert.equal(revision(),v1);
  assert.equal(readFileSync(sentinel,'utf8'),'old fixture');
  git(source,'checkout','-B','main',v2);
  await deploy('manual');
  assert.equal((await deployments()).candidate_commit,v2);
  assert.equal(revision(),v1);
  assert.equal(readFileSync(marker,'utf8').match(/boot/g).length,1);
  await cancel();
  await start();
  await waitFor(async()=> (await getReady()).ready,'original after cancellation');
  assert.equal(revision(),v1);
  await stop();
  console.log('PASS failed PR, failed prewarm, corrected retry and cancel leave old checkout and save intact');

  writeFileSync(join(source,'retained.sav'),'candidate copy');
  git(source,'add','retained.sav');
  git(source,'commit','-m','mistaken save');
  await assert.rejects(deploy('manual'),/runtime data/);
  assert.equal(revision(),v1);
  assert.equal(readFileSync(sentinel,'utf8'),'old fixture');
  git(source,'rm','retained.sav');
  git(source,'commit','-m','remove mistaken save');
  const corrected = git(source,'rev-parse','HEAD');
  await deploy('manual');
  assert.equal((await deployments()).candidate_commit,corrected);
  assert.equal(revision(),v1);
  await cancel();
  console.log('PASS a rejected tracked save can be removed upstream and retried safely');

  const tip = version('pr12');
  git(source,'update-ref','refs/pull/12/head',tip);
  git(source,'checkout','-B','main',corrected);
  await api('/idle/test-merges/12',{enabled:true},'PATCH');
  const merged = (await sync()).commit;
  await sleep(1100);
  assert.equal((await sync()).commit,merged);
  assert.equal(revision(),merged);
  assert.equal((await runtime()).previous_commit,v1);
  const opened = await deploy('immediate');
  assert.ok(opened.restarted_pid && (await getReady()).ready);
  assert.equal(await notice(),'unchanged');
  assert.equal((await deployments()).phase,'active');
  assert.equal((await runtime()).pid,opened.restarted_pid);
  const repeat = await sync();
  assert.equal(repeat.previous_commit,merged);
  assert.equal(repeat.commit,merged);
  assert.deepEqual(repeat.changed_files,[]);
  await stop();
  await api('/idle/test-merges/12',{enabled:false},'PATCH');
  console.log('PASS unchanged PR inputs produce one revision across separate checkouts');

  const bad = '    var/datum/item = null\n    world.log << item.type\n';
  version('rejected',bad);
  await assert.rejects(deploy('immediate'),/candidate rejected/);
  assert.equal((await deployments()).phase,'rolled_back');
  assert.equal((await runtime()).pid,null);
  assert.equal(revision(),merged);
  assert.equal(readFileSync(sentinel,'utf8'),'old fixture');
  await assert.rejects(api('/legacy/deploy',{mode:'immediate'}),/no prior version/);
  await assert.rejects(api('/legacy/start',{}),/no prior version/);
  const legacy = (await api('/legacy')).instance.runtime;
  assert.equal(legacy.pid,null);
  assert.equal(legacy.deployment.phase,'failed');
  assert.equal(legacy.deployment.rollback_count,0);
  const good = version('fixed');
  await api('/legacy/deploy',{mode:'manual'});
  await api('/legacy/start',{});
  assert.equal((await api('/legacy')).instance.runtime.deployment.phase,'active');
  await api('/legacy/stop',{});
  console.log('PASS first install with no fallback verifies retries and cannot claim a rollback');
  const next = await deploy('immediate');
  assert.ok(next.restarted_pid && (await getReady()).ready);
  assert.equal(revision(),good);
  assert.equal((await runtime()).previous_commit,merged);
  await stop();
  console.log('PASS rejected held boot restores the stopped version, fixed candidate opens normally');

  const changed = version('storage-change','    var/savefile/F = new("changed.sav")\n    F["version"] << "later"\n    F.Flush()\n' + bad);
  await assert.rejects(deploy('immediate'),/rollback blocked/);
  assert.equal((await deployments()).blocked,'rollback_blocked');
  assert.equal((await runtime()).pid,null);
  assert.equal(revision(),changed);
  assert.equal((await runtime()).git_commit,changed);
  assert.equal(readFileSync(sentinel,'utf8'),'old fixture');
  assert.match(readFileSync(join(live,'changed.sav'),'utf8'),/later/);
  await assert.rejects(api('/idle/git/rollback',{commit:good}),/interrupted deployment/);
  console.log('PASS changed saves block rollback when a stopped deployment fails at startup');

  const builds = join(directory, 'builds.log'), refuse = join(directory, 'build.refuse');
  const hook = join(directory, 'build.sh');
  writeFileSync(hook, '#!/bin/sh\nhead=$(git rev-parse HEAD)\n' +
    'echo "$DMRUN_STUDIO_BUILD_STAGE $head" >> "' + builds + '"\n' +
    '[ "$DMRUN_STUDIO_BUILD_STAGE" = live ] && [ "$(cat "' + refuse + '" 2>/dev/null)" = "$head" ] && exit 4\n' +
    'echo "$head" > built.txt\n', {mode:0o755});
  await api('/legacy',{build_command:[hook]},'PATCH');
  const legacyLive = join(directory, 'operator', 'instances', 'legacy', 'repo');
  const seen = () => readFileSync(join(legacyLive, 'seen'), 'utf8').trim();
  const reads = '    fdel("seen")\n    text2file(file2text("built.txt"), "seen")\n';
  const built = version('built', reads);
  await api('/legacy/deploy',{mode:'immediate'});
  assert.equal((await api('/legacy')).instance.runtime.deployment.phase,'active');
  assert.equal(seen(), built);
  assert.deepEqual(readFileSync(builds,'utf8').trim().split('\n'), ['candidate ' + built, 'live ' + built]);
  await api('/legacy/stop',{});
  const broken = version('build-refused', reads);
  writeFileSync(refuse, broken);
  await assert.rejects(api('/legacy/deploy',{mode:'immediate'}),/build failed before startup/);
  const refused = (await api('/legacy')).instance.runtime;
  assert.equal(refused.deployment.phase,'rolled_back');
  assert.equal(git(legacyLive,'rev-parse','HEAD'), built);
  await api('/legacy/start',{});
  await waitFor(async () => existsSync(join(legacyLive, 'seen')) && seen() === built, 'rebuilt previous version');
  assert.deepEqual(readFileSync(builds,'utf8').trim().split('\n').slice(2),
    ['candidate ' + broken, 'live ' + broken, 'live ' + built]);
  await api('/legacy/stop',{});
  await api('/legacy',{build_command:[]},'PATCH');
  console.log('PASS build hook prepares the candidate, rebuilds the live checkout at activation and after a refused build');

  const shared = join(directory, 'shared-data');
  mkdirSync(shared);
  writeFileSync(join(shared, 'kept.sav'), 'outside');
  symlinkSync(directory, join(shared, 'asset-store'));
  writeFileSync(join(source, 'map_icon.txt'), 'tracked\n');
  git(source, 'add', 'map_icon.txt');
  const world = '    text2file("rewritten", "map_icon.txt")\n    fdel("seen")\n    text2file(file2text("data/kept.sav"), "seen")\n';
  const generated = version('generated', world);
  rmSync(join(legacyLive, 'data'), {recursive:true, force:true});
  symlinkSync(shared, join(legacyLive, 'data'));
  await assert.rejects(api('/legacy/deploy',{mode:'immediate'}),/independent rollback check/);
  unlinkSync(join(legacyLive, 'data'));
  await api('/legacy',{external_storage:{data:shared}, runtime_generated:['map_icon.txt']},'PATCH');
  await api('/legacy/deploy',{mode:'immediate'});
  assert.equal((await api('/legacy')).instance.runtime.deployment.phase,'active');
  assert.equal(git(legacyLive,'rev-parse','HEAD'), generated);
  assert.equal(readlinkSync(join(legacyLive, 'data')), shared);
  assert.equal(readFileSync(join(legacyLive, 'seen'),'utf8').trim(), 'outside');
  assert.match(readFileSync(join(legacyLive, 'map_icon.txt'),'utf8'), /rewritten/);
  assert.equal(git(legacyLive,'status','--porcelain','--untracked-files=no'), 'M map_icon.txt');
  assert.equal((await api('/legacy')).instance.runtime.git_dirty, false);
  const later = version('generated-later', world);
  await api('/legacy/deploy',{mode:'round_end'});
  await waitFor(async () => (await api('/legacy')).instance.runtime.deployment.phase === 'active'
    && git(legacyLive,'rev-parse','HEAD') === later, 'round-end switch over a rewritten tracked file', 40000);
  assert.equal(readFileSync(join(shared, 'kept.sav'),'utf8'), 'outside');
  assert.equal(readFileSync(join(legacyLive, 'map_icon.txt'),'utf8').match(/rewritten/g).length, 1);
  await api('/legacy/stop',{});
  console.log('PASS declared external data and runtime-generated files let Deploy switch a live checkout');
}
try {
  await run();
} finally {
  await api('/legacy/stop',{}).catch(()=>{});
  await api('/idle/stop',{}).catch(()=>{});
  if(child.exitCode === null && !child.signalCode) child.kill('SIGTERM');
  await Promise.race([stopped,sleep(3500,undefined,{ref:false})]);
  if(child.pid && child.exitCode === null && !child.signalCode) process.kill(-child.pid, 'SIGKILL');
  await stopped;
  rmSync(directory,{recursive:true,force:true});
}
