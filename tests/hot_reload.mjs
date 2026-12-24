// Exercise the real tick loop, including suspended callers and exec at round end.
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { once } from 'node:events';
import { chmodSync, copyFileSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:net';
import { networkInterfaces, tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';

const binary = resolve(process.argv[2] ?? process.env.DMRUN ?? 'server/target/fast-release/dmrun');
const artifacts = resolve('examples/hello/icons');
async function wait(fn, label, timeout = 5000) {
  const end = performance.now() + timeout;
  while (performance.now() < end) {
    const result = await fn();
    if (result) return result;
    await delay(10);
  }
  throw new Error('Timed out waiting for ' + label);
}
const game = version => `/world
    fps = 40
    mob = /mob/player
    maxx = 2
    maxy = 2
    maxz = 1
/turf
    name = "floor tile"
    icon = 'art.dmi'
/mob/player/Login()
    ..()
    loc = locate(1,1,1)
var/global/released = 0
/proc/current()
    var/local = VALUE("${version}")
    return local
/mob/proc/message()
    return current()
/mob/player/message()
    var/parent_message = ..()
    return parent_message + copytext("-child${version}",1,7)
/mob/player/verb/Check()
    src << message()
/mob/player/verb/Parked()
    src << "parked"
    while(!released)
        sleep(1)
    src << "old:${version}/nested:[message()]"
/mob/player/verb/Counter()
    var/static/count = 0
    count++
    src << "count:[count]"
/mob/player/verb/Release()
    released = 1
/mob/player/verb/Identity()
    src << "identity:\\ref[src]/\\ref[client]"
/mob/player/Logout()
    world.log << "LOGOUT"
    del(src)
/mob/player/verb/Restart()
    world.Reboot()
/obj/base
/obj/other
/obj/example
    parent_type = /obj/base
    var/old_field
`;
async function scenario(watch) {
  const root = mkdtempSync(join(tmpdir(),'dmrun-hot-'));
  const binPath = join(root, process.platform === 'win32' ? 'dmrun.exe' : 'dmrun');
  copyFileSync(binary, binPath);
  const client = join(root,'client');
  mkdirSync(join(client,'dist'),{recursive:true});
  writeFileSync(join(client,'index.html'),'<html></html>');
  writeFileSync(join(client,'dist','app.js'),'// v1');
  const world = join(root,'world');
  mkdirSync(join(world,'i18n'),{recursive:true});
  const file = (name,data) => writeFileSync(join(world,name),data);
  const skin = title => 'window "mainwindow"\n\telem "mainwindow"\n\t\ttype = MAIN\n\t\ttitle = "'+title+'"\n';
  file('fixture.dme','#include "macros.dm"\n#include "game.dm"\n#undef VALUE\n#include "skin.dmf"\n#include "extra.dmf"\n');
  file('macros.dm','#ifdef FIXTURE\n#define VALUE(X) X\n#endif\n');
  file('game.dm',game('v1'));
  file('skin.dmf',skin('Before'));
  file('extra.dmf',skin('Second').replaceAll('mainwindow','extra'));
  file('i18n/zh-Hans.json','{"names":{"/turf":"初始"}}');
  copyFileSync(join(artifacts,'pets.dmi'),join(world,'art.dmi'));
  const listener = createServer().listen(0,'127.0.0.1');
  await once(listener,'listening');
  const port = listener.address().port;
  await new Promise(done => listener.close(done));
  const base = 'http://127.0.0.1:'+port;
  const environment = { ...process.env, DMRUN_VM:watch?'on':'off', DMRUN_TEST_BINARY:binary };
  delete environment.DMRUN_ADMIN_TOKEN;
  if (!watch) environment.DMRUN_ADMIN_TOKEN = 'fixture-secret';
  if (!watch) {
    const warm = spawnSync(binPath,['run','fixture.dme','--headless','--fast','--ticks','1','-D','FIXTURE'],
      {cwd:world,env:environment,encoding:'utf8'});
    assert.equal(warm.status,0,warm.stderr);
  }
  const child = spawn(binPath,['run','fixture.dme','--http',String(port),'--behind-proxy','-D','FIXTURE',
    ...(watch ? ['--watch','--hot-reload-interval','250'] : [])],{cwd:world,env:environment});
  const closed = once(child,'close');
  let log = '';
  for (const stream of [child.stderr,child.stdout]) stream.on('data',data => { log += data; });
  const sockets = [];
  const status = async () => (await fetch(base+'/status')).json();
  const post = (action,paths,headers={}) => fetch(base+'/admin/'+action,{method:'POST',
    headers: {...(watch?{}:{Authorization:'Bearer fixture-secret'}), ...headers},
    body: paths === undefined ? undefined : JSON.stringify({paths})});
  const run = async (action,paths) => {
    const res = await post(action,paths);
    assert.equal(res.status,200);
    return res.json();
  };
  async function connect(extra='') {
    const ws = new WebSocket(`ws://127.0.0.1:${port}/?key=Tester&locale=zh-Hans&cid=123${extra}`);
    sockets.push(ws);
    const frames = [];
    ws.addEventListener('message',e => frames.push(JSON.parse(e.data)));
    await once(ws,'open',{signal:AbortSignal.timeout(5000)});
    const take = async predicate => wait(() => {
      const i = frames.findIndex(predicate);
      return i < 0 ? null : frames.splice(i,1)[0];
    },String(predicate));
    await take(f=>f.t==='verbs');
    return { ws, take, frames, command: text=>ws.send(JSON.stringify({t:'command',text})),
      msg: text=>take(f=>f.t==='msg' && f.text===text) };
  }
  try {
    await wait(()=>log.includes('[net] open') || child.exitCode!==null,'server');
    assert.equal(child.exitCode,null,log);
    const originalBoot = (await wait(async()=> (await status()).boot,'boot'));
    if (!watch) assert.match(log,/\[cache\] hit/);
    const s = await connect();
    const query = async (text,c=s) => { c.command('Check'); await c.msg(text+'-child'); };
    const identity = async c => { c.command('Identity'); return (await c.take(f=>f.t==='msg' && f.text.startsWith('identity:'))).text; };
    const player = await identity(s);
    await s.take(f=>f.t==='view' && JSON.stringify(f.atoms).includes('初始'));
    const account = (await s.take(f=>f.t==='token')).token;
    await query('v1');
    s.command('Counter'); await s.msg('count:1');
    file('game.dm',game('v1').replace('count++','count += 3'));
    const one = await run('reload',['game.dm']);
    // The watcher can publish the change before the explicit HTTP request.
    assert.ok(one.ok && (one.procs_reloaded === 1 || (watch && one.procs_reloaded === 0)), JSON.stringify(one));
    s.command('Counter'); await s.msg('count:4');
    s.command('Parked');
    await s.msg('parked');
    if (!watch) {
      // Editing a macro header cannot retroactively change another file's boot context.
      file('macros.dm','#define VALUE(X) "wrong"\n');
    }
    file('game.dm',game('v2'));
    const patch = await run('reload',['game.dm']);
    assert.ok(patch.ok,JSON.stringify(patch));
    assert.deepEqual(patch.needs_reboot,[]);
    await query('v2');
    s.command('Release');
    await s.msg('old:v1/nested:v2-child');
    file('game.dm',game('v2')+'\n/proc/broken(\n');
    const bad = await run('reload',['game.dm']);
    assert.equal(bad.ok,false,JSON.stringify(bad));
    assert.ok(bad.errors.join().includes('game.dm'));
    await query('v2');
    const v3 = game('v3').replace('parent_type = /obj/base','parent_type = /obj/other')
      .replace('var/old_field','var/new_field')+'/obj/brand_new\n';
    file('game.dm',v3);
    if (!watch) child.kill('SIGUSR1');
    await wait(()=>log.includes('new type /obj/brand_new'),'watch or SIGUSR1');
    // Atomic hot-reload keeps v2 active whenever unsupported structural changes require a reboot.
    await query('v2');
    const report = await run('reload',['game.dm']);
    assert.equal(report.procs_reloaded,0,JSON.stringify(report));
    for (const name of ['old_field','parent_type','brand_new']) assert.match(report.needs_reboot.join(),new RegExp(name));
    // Supported structural addition (new constant-initialized var) + proc update reloads cleanly.
    if (!watch) file('macros.dm','#ifdef FIXTURE\n#define VALUE(X) X\n#endif\n');
    file('game.dm',game('v3')+'    var/new_field = "hot"\n');
    const clean = await run('reload',['game.dm']);
    assert.ok(clean.ok && clean.needs_reboot.length===0 && clean.vars_reloaded>=(watch ? 0 : 1),JSON.stringify(clean));
    const statusRes = await fetch(base+'/admin/hot-reload/status',{headers:watch?{}:{Authorization:'Bearer fixture-secret'}});
    assert.equal(statusRes.status,200);
    const reloadStatus = await statusRes.json();
    assert.ok(reloadStatus.ok && reloadStatus.total_vars_reloaded >= 1,JSON.stringify(reloadStatus));
    await query('v3');
    const meta = async () => (await fetch(base+'/meta/art.dmi')).json();
    const oldMeta = await meta();
    copyFileSync(join(artifacts,'floors.dmi'),join(world,'art.dmi'));
    file('skin.dmf',skin('After'));
    file('extra.dmf',skin('Updated second').replaceAll('mainwindow','extra'));
    file('i18n/zh-Hans.json','{"names":{"/turf":"新名字"}}');
    const media = await run('reload',['skin.dmf','extra.dmf','art.dmi','i18n/zh-Hans.json']);
    assert.ok(media.ok && media.skin_reloaded && media.i18n_reloaded && media.assets_reloaded===1,JSON.stringify(media));
    assert.ok((await s.take(f=>f.t==='reload_assets' && f.paths.includes('art.dmi'))).rev > 0);
    await s.take(f=>f.t==='reload_skin');
    assert.notDeepEqual(await meta(),oldMeta);
    if (watch) {
      const generated = ['data/spritesheets/generated.dmi', 'tmp/generated.dmi'];
      for (const dir of ['data/spritesheets', 'tmp']) mkdirSync(join(world,dir),{recursive:true});
      const writeGenerated = stamp => {
        for (const path of generated) {
          copyFileSync(join(artifacts,stamp),join(world,path));
        }
      };
      const checkAutomatic = async stamp => {
        // The watched asset acknowledges a poll after both generated writes.
        copyFileSync(join(artifacts,stamp),join(world,'watched.dmi'));
        const event = await s.take(f=>f.t==='reload_assets' && f.paths.includes('watched.dmi'));
        assert.deepEqual(event.paths,['watched.dmi']);
        assert.ok(!s.frames.some(f=>f.t==='reload_assets' && f.paths.some(path=>generated.includes(path))));
      };
      writeGenerated('pets.dmi');
      await checkAutomatic('pets.dmi');
      const manual = await run('reload',generated);
      assert.equal(manual.assets_reloaded,2,JSON.stringify(manual));
      const event = await s.take(f=>f.t==='reload_assets' && f.paths.some(path=>generated.includes(path)));
      assert.deepEqual(event.paths,generated);
      writeGenerated('floors.dmi');
      await checkAutomatic('floors.dmi');
    }
    const {windows} = await (await fetch(base+'/skin')).json();
    assert.equal(windows.mainwindow.elems[0].title,'After');
    assert.equal(windows.extra.elems[0].title,'Updated second');
    await s.take(f=>f.t==='view' && JSON.stringify(f.atoms).includes('新名字'));
    assert.equal(await identity(s),player);
    assert.equal((await status()).boot,originalBoot);
    if (watch) {
      assert.equal((await post('arm-upgrade',undefined,{'X-Forwarded-For':'127.0.0.1'})).status,403);
      const address = Object.values(networkInterfaces()).flat().find(ip=>ip && !ip.internal && ip.family==='IPv4')?.address;
      if (address) assert.equal((await fetch(`http://${address}:${port}/admin/reboot`,{method:'POST'})).status,403);
    } else {
      assert.equal((await post('reboot',undefined,{Authorization:'Bearer wrong'})).status,403);
      assert.equal((await fetch(base+'/admin/reboot',{method:'POST'})).status,403);
    }
    if (!watch) {
      child.kill('SIGUSR2');
      await wait(async()=> (await status()).upgrade_armed,'SIGUSR2');
    }
    assert.ok((await run('arm-upgrade')).ok);
    assert.equal((await status()).upgrade_armed,true);
    assert.equal((await status()).boot,originalBoot);
    assert.ok((await run('reload-client')).ok);
    const reload = await s.take(f=>f.t==='reload_client');
    const begin = performance.now();
    const end = once(s.ws,'close');
    s.ws.close(); await end;
    const resumed = await connect('&token='+account+'&resume='+reload.resume);
    assert.equal(await identity(resumed),player);
    const ms = Math.round(performance.now()-begin);
    assert.ok(ms < 1000, `resume and identity check took ${ms} ms`);
    assert.ok(!log.includes('[world.log] LOGOUT'),log);
    if (watch) {
      const old = await fetch(base+'/dist/app.js');
      const etag = old.headers.get('ETag');
      assert.equal(await old.text(),'// v1');
      writeFileSync(join(client,'dist','app.js'),'// v2');
      await wait(async()=> (await status()).hot_reload.client_rev > reload.rev,'silent client revision');
      assert.equal((await status()).hot_reload.client_watch_silent,true);
      assert.equal(await identity(resumed),player);
      assert.ok(!resumed.frames.some(frame=>frame.t==='reload_client'));
      const latest = await fetch(base+'/dist/app.js',{headers:{'If-None-Match':etag}});
      assert.equal(await latest.text(),'// v2');
    }
    if (process.platform !== 'win32') {
      // Replace the on-disk executable atomically. A marker distinguishes a
      // new exec from continued execution of the boot inode.
      const replacement = join(root,'replacement');
      writeFileSync(replacement,'#!/bin/sh\nprintf upgraded > "$PWD/upgraded"\nexec "$DMRUN_TEST_BINARY" "$@"\n');
      chmodSync(replacement,0o755);
      renameSync(replacement,binPath);
      if (watch) resumed.command('Restart'); else assert.ok((await run('reboot')).ok);
      await resumed.take(f=>f.t==='reboot');
      await wait(async()=>{try { const b=(await status()).boot; return b && b!==originalBoot; }catch{return false;}},'new boot');
      assert.equal(readFileSync(join(world,'upgraded'),'utf8'),'upgraded');
    }
    console.log(`PASS ${watch?'watch + bytecode':'signals + AST'}; transport resume and identity check ${ms} ms`);
  } catch(e) { console.error(log); throw e; }
  finally {
    for (const ws of sockets) ws.close();
    if (child.exitCode===null && child.signalCode===null) child.kill('SIGKILL');
    await closed;
    rmSync(root,{recursive:true,force:true});
  }
}
await scenario(true);
if (process.platform !== 'win32') await scenario(false);
