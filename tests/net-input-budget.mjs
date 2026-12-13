// Two queued commands must remain in order, with a world tick after the slow one.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';

const scratch = mkdtempSync(join(tmpdir(), 'dmrun-input-budget-'));
const world = join(scratch, 'queue.dme');
writeFileSync(world, `var/measuring = FALSE
/world
    fps = 50
/mob/Login()
    world.log << "connected"
/client/verb/Busy()
    var/start = world.tick_usage
    while(world.tick_usage - start < 110)
        continue
    measuring = TRUE
    world.log << "busy"
/world/Tick()
    if(measuring)
        world.log << "charged [world.tick_usage >= 100]"
        measuring = FALSE
/client/verb/After()
    world.log << "after"
`);
const port = process.env.INPUT_TEST_PORT ?? '8387';
const binary = resolve(process.argv[2] ?? 'server/target/release/dmrun');
const child = spawn(binary, ['run', world, '--http', port]);
const exited = once(child, 'exit');
let output = '';
for (const stream of [child.stdout, child.stderr]) stream.on('data', (s) => { output += s; });
async function until(ready) {
  const end = performance.now() + 10000;
  while (!ready()) {
    if (performance.now() >= end || child.exitCode !== null) throw Error(output);
    await sleep(10);
  }
}
let socket;
try {
  await until(() => output.includes('[net] open'));
  socket = new WebSocket(`ws://127.0.0.1:${port}/?key=QueueTest`);
  await once(socket, 'open');
  await until(() => output.includes('[world.log] connected'));
  for (const text of ['Busy', 'After']) socket.send(JSON.stringify({ t: 'command', text }));
  await until(() => output.includes('[world.log] after'));
  assert.deepEqual(Array.from(output.matchAll(/\[world\.log\] (busy|charged \d|after)/g), (m) => m[1]),
    ['busy', 'charged 1', 'after']);
  console.log('PASS input queue tick budget');
} finally {
  socket?.close();
  child.kill();
  await exited;
  rmSync(scratch, { recursive: true, force: true });
}
