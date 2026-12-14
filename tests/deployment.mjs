// Exercise a real child pipe and all advertised game listeners on loopback.
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { once } from 'node:events';
import { copyFileSync, existsSync, mkdtempSync, readFileSync, renameSync, rmSync, statSync, unlinkSync, writeFileSync } from 'node:fs';
import { createServer as createHttpServer } from 'node:http';
import { connect, createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';

const root = mkdtempSync(join(tmpdir(), 'dmrun-deploy-'));
const binary = resolve(process.argv[2]);
const protocol = 'dmrun-deploy-v1';
const host = '127.0.0.1';
const listeners = Array.from({length: 4}, () => createServer().listen(0, host));
await Promise.all(listeners.map(s => once(s, 'listening')));
const [http, ws, native, topic] = listeners.map(s => s.address().port);
await Promise.all(listeners.map(s => new Promise(resolve => s.close(resolve))));
const base = 'http://' + host + ':' + http;
const get = path => fetch(base + path, {signal: AbortSignal.timeout(2000)}).then(r => r.json());
const status = async () => (await get('/healthz')).deployment;
const ready = () => get('/readyz');
const sockets = [];
const announcements = [];
const hub = createHttpServer((req, res) => {
  let body = '';
  req.setEncoding('utf8');
  req.on('data', chunk => body += chunk);
  req.on('end', () => {
    assert.equal(req.url, '/api/v1/servers/heartbeat');
    const heartbeat = JSON.parse(body);
    announcements.push(heartbeat.online);
    res.end('{}');
  });
});
let state;

function start(source, env = {}, executable = binary, extra = []) {
  writeFileSync(join(root, 'test.dme'), source);
  const child = spawn(executable, ['run', 'test.dme', '--no-fast-init', '--http', String(http),
    '--ws', String(ws), '--byond-native', String(native), '--byond-topic', String(topic), ...extra], {
    cwd: root, env: {...process.env, DMRUN_BIND: host, DMRUN_DEPLOY_CHANNEL: protocol, ...env},
  });
  state = { child, closed: once(child, 'close'), log: '' };
  const current = state;
  for (const stream of [child.stdout, child.stderr]) {
    stream.setEncoding('utf8').on('data', chunk => current.log += chunk);
  }
}

async function until(predicate) {
  const end = performance.now() + 16000;
  while (performance.now() < end) {
    if (await predicate()) return;
    if (state.child.exitCode !== null || state.child.signalCode) break;
    await sleep(20);
  }
  assert.fail(state.log);
}

async function request(plan, operation, overrides = {}) {
  const {epoch, serial} = await status();
  const {tick} = await ready();
  const v = {epoch, serial, tick, issued: Date.now(), ...overrides};
  state.child.stdin.write([protocol, operation, v.epoch, v.serial, v.tick, plan, v.issued].join(' ') + '\n');
}

async function rejected(plan, op, reason, overrides) {
  await request(plan, op, overrides);
  await until(async () => (await status()).plan === plan);
  assert.equal((await status()).result, reason, state.log);
  assert.equal(state.child.exitCode, null);
}
async function boot() {
  await until(() => ready().then(r => r.tick > 0, () => false));
  assert.equal((await status()).protocol, protocol);
}
async function watchReboot(key) {
  const socket = new WebSocket('ws://' + host + ':' + http + '/?key=' + key);
  sockets.push(socket);
  let notified = false;
  socket.addEventListener('message', ({data}) => {
    if (typeof data === 'string' && JSON.parse(data).t === 'reboot') notified = true;
  });
  await once(socket, 'open', {signal: AbortSignal.timeout(5000)});
  await until(async () => (await ready()).players === 1);
  return {socket, notified: () => notified};
}

async function drained() {
  await request(120, 'drain');
  await until(() => state.child.exitCode !== null);
  assert.equal((await state.closed)[0], 75, state.log);
}

try {
  // This held candidate did not prewarm. An object tree alone cannot prove
  // the included map is loadable, even if the DME itself is valid.
  writeFileSync(join(root, 'invalid.dmm'), '"a" = (/turf,/area)\n(1,1,1) = {"\naZ\n"}\n');
  const hold = {DMRUN_DEPLOY_HOLD: '9', DMRUN_CACHE: '0'};
  const invalid = '#include "invalid.dmm"\n/world/New()\n    text2file("bad", "invalid-started")\n';
  async function expectMapFailure() {
    const [code, signal] = await Promise.race([
      state.closed, sleep(10000, null, {ref:false}).then(() => { throw Error('invalid map was not refused'); }),
    ]);
    assert.equal(signal, null);
    assert.notEqual(code, 0, state.log);
    assert.match(state.log, /invalid startup map .*invalid\.dmm/);
    assert.match(state.log, /undefined DMM key/);
    assert.doesNotMatch(state.log, /gameplay ready/);
    assert.equal(existsSync(join(root, 'invalid-started')), false);
  }
  start(invalid, hold);
  await expectMapFailure();
  console.log('PASS held startup rejects incomplete map before world/New');

  // A turf variable initializer can suspend the entire boot task. Keep the
  // second map pending until a control request has actually been answered.
  writeFileSync(join(root, 'slow.dmm'), '"a" = (/turf/slow,/area)\n(1,1,1) = {"\na\n"}\n');
  const first = `#include "slow.dmm"
/proc/wait_for_map()
    while(!fexists("continue-map"))
        sleep(1)
    return 1
/turf/slow
    var/result = wait_for_map()
`;
  const gate = join(root, 'continue-map');
  async function checkMapGate() {
    // Startup has no published tick yet. A control request naming the first
    // tick must still be denied if it arrives while an initializer sleeps.
    await until(() => ready().then(r => !!r.phase, () => false));
    assert.equal((await ready()).phase, 'booting');
    await rejected(9, 'open', 'busy', {tick: 1});
  }
  start(first + invalid, hold);
  await checkMapGate();
  writeFileSync(gate, '');
  await expectMapFailure();
  unlinkSync(gate);
  console.log('PASS held startup propagates a second map error after a sleeping initializer');

  writeFileSync(join(root, 'valid.dmm'), '"a" = (/turf,/area)\n(1,1,1) = {"\na\n"}\n');
  start(first + `#include "valid.dmm"
/world/New()
    text2file("z=[world.maxz]", "valid-started")
    sleep(1000)
`, hold);
  await checkMapGate();
  assert.equal(existsSync(join(root, 'valid-started')), false);
  writeFileSync(gate, '');
  await until(async () => (await ready()).phase === 'verifying');
  assert.equal(readFileSync(join(root, 'valid-started'), 'utf8').trim(), 'z=2');
  await request(9, 'open');
  await until(async () => (await ready()).ready);
  await drained();
  console.log('PASS opening waits for all maps but allows world/New to sleep');

  // Unmanaged boots may log and skip an invalid map. A snapshot of one
  // must not bypass the held candidate's stronger startup checks.
  writeFileSync(join(root, 'test.dme'), invalid);
  const standalone = spawnSync(binary, [
    'run', 'test.dme', '--headless', '--no-cache', '--save-snapshot', 'loose.dmsnap',
  ], {cwd: root, timeout: 10000, encoding: 'utf8'});
  assert.equal(standalone.status, 0, standalone.stderr);
  assert.ok(statSync(join(root, 'loose.dmsnap')).size > 0);
  unlinkSync(join(root, 'invalid-started'));
  start(invalid, hold, binary, ['--load-snapshot', 'loose.dmsnap']);
  await expectMapFailure();
  console.log('PASS held snapshot restore rechecks the active maps');

  // A restore error must not turn into an admissible cold world. A good
  // restore must still pass normal candidate verification without world/New.
  const restored = '/world/New()\n    text2file("cold", "cold-started")\n';
  const coldMarker = join(root, 'cold-started');
  const older = join(root, 'previous.dmsnap');
  writeFileSync(join(root, 'test.dme'), restored);
  const snapshot = spawnSync(binary, [
    'run', 'test.dme', '--headless', '--no-cache', '--save-snapshot', 'previous.dmsnap',
  ], {cwd: root, timeout: 10000, encoding: 'utf8'});
  assert.equal(snapshot.status, 0, snapshot.stderr);
  unlinkSync(coldMarker);
  const previous = readFileSync(older);
  for (const [args, reason] of [
    [['--load-snapshot', 'previous.dmsnap', '--save-snapshot', 'previous.dmsnap'], /stale snapshot/],
    [['--load-snapshot=missing.dmsnap'], /snapshot restore failed/],
    [['--load-snapshot', 'previous.dmsnap', '--allow-snapshot-fallback'], /only available for standalone/],
  ]) {
    start('var/global/new_version = 1\n' + restored, hold, binary, args);
    const [code, signal] = await Promise.race([
      state.closed, sleep(10000, null, {ref:false}).then(() => { throw Error('failed restore kept running'); }),
    ]);
    assert.equal(signal, null);
    assert.notEqual(code, 0, state.log);
    assert.match(state.log, reason);
    assert.doesNotMatch(state.log, /gameplay ready|falling back to normal boot/);
    assert.equal(existsSync(coldMarker), false);
    assert.deepEqual(readFileSync(older), previous);
  }
  start(restored, hold, binary, ['--load-snapshot', 'previous.dmsnap']);
  await boot();
  assert.equal((await ready()).phase, 'verifying');
  await request(9, 'open');
  await until(async () => (await ready()).ready);
  await drained();
  assert.match(state.log, /\[snapshot\] restored/);
  assert.equal(existsSync(coldMarker), false);
  assert.deepEqual(readFileSync(older), previous);
  console.log('PASS held snapshot refuses cold fallback and verifies a good restore before opening');

  start('/world/New()\n    ..()\n', {DMRUN_DEPLOY_HOLD: '11'});
  await boot();
  assert.equal((await ready()).phase, 'verifying');
  assert.equal((await fetch(base + '/readyz')).status, 503);
  const denied = new WebSocket('ws://' + host + ':' + http + '/?key=Held');
  await once(denied, 'error', {signal: AbortSignal.timeout(3000)});
  await rejected(10, 'open', 'wrong_plan');
  await rejected(11, 'open', 'expired', {issued: Date.now() - 6000});
  await request(11, 'open');
  await until(async () => (await ready()).ready);
  const old = await status();
  assert.equal(old.result, 'opened');
  if (process.platform === 'linux') {
    for (const port of [http, ws, native, topic]) {
      const socket = connect(port, '127.0.0.2');
      sockets.push(socket);
      await assert.rejects(once(socket, 'connect', {signal: AbortSignal.timeout(2000)}), {code:'ECONNREFUSED'});
    }
  }
  console.log('PASS held boot, wrong and expired plan, binding for HTTP, WS, native and Topic');

  for (const port of [ws, native]) {
    const socket = connect(port, host);
    sockets.push(socket);
    await once(socket, 'connect');
    await until(async () => !(await status()).idle);
    await rejected(port, 'drain', 'busy');
    socket.destroy();
    await until(async () => (await status()).idle);
  }
  const player = new WebSocket('ws://' + host + ':' + http + '/?key=Protected');
  sockets.push(player);
  await once(player, 'open', {signal: AbortSignal.timeout(5000)});
  await until(async () => (await ready()).players === 1);
  await rejected(20, 'drain', 'busy');
  assert.equal(player.readyState, WebSocket.OPEN);
  player.close();
  await until(async () => (await ready()).players === 0 && (await status()).idle);
  await rejected(21, 'drain', 'busy', {serial: old.serial});
  await rejected(22, 'drain', 'expired', {epoch: old.epoch + 1});
  await rejected(23, 'drain', 'expired', {tick: Number.MAX_SAFE_INTEGER});
  await drained();
  console.log('PASS raw handshakes, connected player, intervening join and stale probes defer the drain');

  start(`/world/New()
    var/savefile/F = new("blocked/test.sav")
    text2file("obstruction", "blocked")
    F["x"] << "confirmed"
    try
        F.Flush()
    catch
        world.log << "flush failed"
    spawn(1)
        while(!fexists("attempt-reboot"))
            sleep(1)
        try
            world.Reboot()
        catch
            text2file("failed", "reboot-failed")
`);
  await boot();
  await rejected(24, 'drain', 'expired', {epoch: old.epoch});
  await rejected(25, 'drain', 'flush_failed');
  assert.equal((await ready()).ready, true);
  const survivor = await watchReboot('Survivor');
  const beforeFailure = await status();
  writeFileSync(join(root, 'attempt-reboot'), 'go');
  await until(() => existsSync(join(root, 'reboot-failed')));
  assert.equal((await status()).epoch, beforeFailure.epoch);
  assert.equal((await ready()).ready, true);
  const listing = await get('/status');
  assert.equal(listing.admission_open, undefined);
  assert.equal(listing.admission_phase, undefined);
  assert.equal(survivor.notified(), false);
  assert.equal(survivor.socket.readyState, WebSocket.OPEN);
  survivor.socket.close();
  await until(async () => (await ready()).players === 0 && (await status()).idle);
  console.log('PASS failed world.Reboot preserves admission, readiness and connected player');
  unlinkSync(join(root, 'blocked'));
  await drained();
  assert.match(readFileSync(join(root, 'blocked/test.sav'), 'utf8'), /confirmed/);
  console.log('PASS new epoch rejects replay, failed flush preserves process and retry persists');
  if (process.platform === 'linux') {
    // A natural round change must never run an unverified replacement at
    // the pinned pathname, even after the original release was unlinked.
    hub.listen(0, host);
    await once(hub, 'listening');
    const pinned = join(root, 'managed');
    copyFileSync(binary, pinned);
    start(`/world/New()
    ..()
    if(fexists("last-round"))
        return
    var/flag = fexists("next-round") ? "last-round" : "next-round"
    spawn(1)
        while(!fexists(flag))
            sleep(1)
        world.Reboot()
`, {
      DMRUN_REBOOT_EXE: pinned, DMRUN_DEPLOY_HOLD: '41',
      DMRUN_HUB_URL: 'http://' + host + ':' + hub.address().port, DMRUN_HUB_URLS: '',
      DMRUN_HUB_TOKEN: 'fixture', DMRUN_PUBLIC_URL: base, DMRUN_SERVER_ID: 'test-reboot',
    }, pinned);
    await boot();
    const running = '/proc/' + state.child.pid + '/exe';
    const inode = statSync(running).ino;
    const replacement = join(root, 'replacement');
    writeFileSync(replacement, '#!/bin/sh\nexit 91\n', { mode: 0o700 });
    renameSync(replacement, pinned);
    assert.notEqual(statSync(pinned).ino, inode);
    const reboot = async (flag, watcher) => {
      const {epoch, serial} = await status();
      writeFileSync(join(root, flag), 'go');
      if (watcher) {
        // Observe the old process *after* its reboot notice but before exec.
        await until(watcher.notified);
        const [probe, listing] = await Promise.all([
          fetch(base + '/readyz', {signal: AbortSignal.timeout(2000)}), get('/status'),
        ]);
        assert.equal(probe.status, 503);
        assert.deepEqual(await probe.json(), {ready:false, phase:'shutting_down'});
        assert.equal(listing.admission_open, false);
        assert.equal(listing.admission_phase, 'shutting_down');
        const late = new WebSocket('ws://' + host + ':' + http + '/?key=LateArrival');
        sockets.push(late);
        await once(late, 'error', {signal: AbortSignal.timeout(2000)});
        const retiring = await status();
        assert.equal(retiring.epoch, epoch);
        assert.equal(retiring.serial, serial);
        console.log('PASS old round closes admission and readiness before reboot notice');
      }
      await until(() => status().then(s => s.epoch !== epoch, () => false));
      await boot();
      assert.equal(statSync(running).ino, inode);
    };
    await reboot('next-round');
    assert.equal((await ready()).phase, 'verifying');
    assert.deepEqual(announcements, []);
    await request(41, 'open');
    await until(async () => (await ready()).ready && announcements[0] === true);
    await reboot('last-round', await watchReboot('Witness'));
    await until(async () => (await ready()).ready && announcements.length >= 2);
    // The retiring worker has the existing 500 ms notice interval to notify the local Hub.
    assert.equal(announcements[1], false, 'expected a retiring round to withdraw its Hub listing');
    await until(() => announcements[2] === true);
    console.log('PASS held round stays private and an open round withdraws then republishes on reboot');
    await drained();
    console.log('PASS managed round reuses running executable after replacement, retains only an unconfirmed hold');
  }
} finally {
  for (const s of sockets) s.destroy ? s.destroy() : s.close();
  if (state) {
    if (state.child.exitCode === null) state.child.kill('SIGTERM');
    await state.closed;
  }
  if (hub.listening) {
    hub.close();
    hub.closeAllConnections();
  }
  rmSync(root, {recursive:true, force:true});
}
