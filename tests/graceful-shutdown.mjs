import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { copyFileSync, cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, unlinkSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';

if (process.platform !== 'linux') {
  console.log('SKIP graceful world shutdown on this platform');
  process.exit(0);
}

const binary = resolve(process.argv[2] ?? 'server/target/release/dmrun');
const scratch = mkdtempSync(join(tmpdir(), 'dmrun-shutdown-'));
const processes = [];
const sockets = [];
const source = join(scratch, 'shutdown.dme');
writeFileSync(source, `var/savefile/Player
/world/New()
    ..()
    Player = new("state/player.sav")
    if(fexists("state/player.sav"))
        var/name
        var/logout
        var/stopped
        Player["name"] >> name
        Player["logout"] >> logout
        Player["stopped"] >> stopped
        world.log << "restored [name] [logout] [stopped]"
        shutdown()
    text2file("block directory creation", "state")
/world/Del()
    // Positive sleeps last at least one tick. Use a short finalizer tick so
    // the deadline measures waking the ten-second normal loop on SIGTERM.
    world.tick_lag = 1
    sleep(1)
    Player["stopped"] << "world saved"
    world.log << "world closing"
/mob/Login()
    world.log << "client ready"
/mob/Logout()
    Player["logout"] << "logged out"
    world.log << "client logout"
/client/verb/Prepare()
    Player["name"] << "Janitor"
    try
        Player.Flush()
    catch
        world.log << "flush failed"
    world.tick_lag = 100
    world.log << "waiting for stop"
`);

async function freePort() {
  const listener = createServer().listen(0, '127.0.0.1');
  await once(listener, 'listening');
  const { port } = listener.address();
  await new Promise((resolve, reject) => listener.close(error => error ? reject(error) : resolve()));
  return port;
}

function launch(directory, args, env = process.env) {
  const child = spawn(binary, ['run', join(directory, 'shutdown.dme'), ...args], { env });
  const state = { child, exited: once(child, 'close'), output: '' };
  processes.push(state);
  for (const stream of [child.stdout, child.stderr]) {
    stream.setEncoding('utf8').on('data', data => { state.output += data; });
  }
  return state;
}

async function until(state, predicate, timeoutMs = 10000) {
  const deadline = performance.now() + timeoutMs;
  while (!predicate()) {
    assert.ok(performance.now() < deadline, state.output);
    await sleep(10);
  }
}

function stopped(state) {
  return state.child.exitCode !== null || state.child.signalCode !== null;
}

async function prepare(directory) {
  mkdirSync(directory);
  copyFileSync(source, join(directory, 'shutdown.dme'));
  const port = await freePort();
  const state = launch(directory, ['--http', String(port)]);
  await until(state, () => stopped(state) || state.output.includes('[net] open'));
  assert.ok(!stopped(state), state.output);
  const socket = new WebSocket(`ws://127.0.0.1:${port}/?key=ShutdownTest`);
  sockets.push(socket);
  await once(socket, 'open', { signal: AbortSignal.timeout(5000) });
  await until(state, () => stopped(state) || state.output.includes('[world.log] client ready'));
  assert.ok(!stopped(state), state.output);
  socket.send(JSON.stringify({ t: 'command', text: 'Prepare' }));
  await until(state, () => stopped(state) || state.output.includes('[world.log] waiting for stop'));
  assert.match(state.output, /\[world\.log\] flush failed/);
  assert.ok(!stopped(state), state.output);
  return state;
}

try {
  const world = join(scratch, 'world');
  const original = await prepare(world);
  unlinkSync(join(world, 'state'));
  assert.ok(original.child.kill('SIGTERM'));
  // The simulated tick can wait ten seconds. Shutdown must wake earlier.
  await until(original, () => stopped(original), 4000);
  assert.deepEqual(await original.exited, [0, null], original.output);
  assert.match(original.output, /\[world\.log\] client logout/);
  assert.match(original.output, /\[world\.log\] world closing/);

  const backup = join(scratch, 'backup');
  cpSync(world, backup, { recursive: true });
  for (const directory of [world, backup]) {
    const recovery = launch(directory, ['--headless', '--fast']);
    await until(recovery, () => stopped(recovery));
    assert.deepEqual(await recovery.exited, [0, null], recovery.output);
    assert.match(recovery.output, /\[world\.log\] restored Janitor logged out world saved/);
  }

  const blocked = await prepare(join(scratch, 'blocked'));
  assert.ok(blocked.child.kill('SIGINT'));
  await until(blocked, () => stopped(blocked), 4000);
  assert.deepEqual(await blocked.exited, [1, null], blocked.output);
  assert.match(blocked.output, /Error: write savefile/);

  // An optional idle update can wait for storage to recover. Stage the target
  // after boot, as the server compares its canonical path every ten seconds.
  const idle = join(scratch, 'idle');
  mkdirSync(idle);
  writeFileSync(join(idle, 'shutdown.dme'), `/world/New()
    var/savefile/F = new("state/player.sav")
    F["name"] << "Janitor"
    text2file("block directory creation", "state")
    try
        F.Flush()
    catch
        world.log << "flush failed"
`);
  const staged = join(idle, 'next');
  const update = launch(idle, ['--http', String(await freePort()), '--auto-reboot-idle', '1'], {
    ...process.env,
    DMRUN_REBOOT_EXE: staged,
    TEST_SAVE: join(idle, 'state', 'player.sav'),
  });
  await until(update, () => stopped(update) || update.output.includes('[world.log] flush failed'));
  assert.ok(!stopped(update), update.output);
  writeFileSync(staged, '#!/bin/sh\ntest -s "$TEST_SAVE"\n', { mode: 0o700 });
  await until(update, () => stopped(update) || update.output.includes('idle reboot deferred'), 20000);
  assert.ok(!stopped(update), update.output);
  assert.doesNotMatch(update.output, /world\.Reboot\(\): restarting/);
  unlinkSync(join(idle, 'state'));
  await until(update, () => stopped(update));
  assert.deepEqual(await update.exited, [0, null], update.output);
  assert.match(update.output, /world\.Reboot\(\): switching binary/);
  assert.match(readFileSync(join(idle, 'state', 'player.sav'), 'utf8'), /"Janitor"/);
  console.log('PASS graceful shutdown signals, logout, savefile retry, backup recovery and idle update deferral');
} finally {
  for (const socket of sockets) socket.close();
  for (const state of processes) {
    if (!stopped(state)) state.child.kill('SIGKILL');
    await state.exited.catch(() => {});
  }
  rmSync(scratch, { recursive: true, force: true });
}
