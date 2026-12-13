// Exercise client.New through normal HTTP/WS entry, including transport cleanup.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { copyFile, mkdtemp, rm } from 'node:fs/promises';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';

const binary = resolve(process.argv[2] ?? fileURLToPath(new URL('../../../server/target/release/dmrun', import.meta.url)));
const cases = [
  ['none', false], ['sync-null', false], ['other', false], ['sync-other', false],
  ['parent', true], ['parent-null', true], ['parent-zero', true], ['parent-other', true], ['late-parent', true], ['manual', true],
];

async function waitFor(label, condition) {
  for (let i = 0; i < 160; i++) {
    if (await condition()) return;
    await delay(50);
  }
  throw Error('Timed out waiting for ' + label);
}

async function check(mode, admitted) {
  const dir = await mkdtemp(join(tmpdir(), 'dmrun-client-new-'));
  let server, stopped, ws;
  try {
    await copyFile(new URL('result.dme', import.meta.url), join(dir, 'room.dme'));
    const reservation = createServer();
    reservation.listen(0, '127.0.0.1');
    await once(reservation, 'listening');
    const port = reservation.address().port;
    await new Promise(ok => reservation.close(ok));
    const status = 'http://127.0.0.1:' + port + '/status';
    server = spawn(binary, ['run', 'room.dme', '--http', String(port)], {
      cwd: dir, env: { ...process.env, DMRUN_CLIENT_RESULT: mode }, stdio: ['ignore', 'pipe', 'pipe'],
    });
    stopped = once(server, 'exit');
    let log = '';
    for (const stream of [server.stdout, server.stderr]) stream.on('data', chunk => { log += chunk; });
    await waitFor('listener', () => log.includes('[net] open http'));
    const denials = [];
    ws = new WebSocket('ws://127.0.0.1:' + port + '/?key=ConstructorFixture');
    ws.onmessage = ({data}) => {
      const msg = JSON.parse(data);
      if (msg.t === 'denied') denials.push(msg.reason);
    };
    await waitFor(mode + ' world observation', () => log.includes('FLOW settled')).catch(err => { throw Error(err.message + '\n' + log); });
    assert.ok(log.includes('FLOW settled clients=' + Number(admitted) + ' attached=' + Number(admitted)
      + ' selected=' + Number(mode === 'manual')), mode + ': ' + log.match(/FLOW settled[^\n]*/)?.[0]);
    assert.deepEqual(denials, admitted ? [] : ['client_new'], mode);
    assert.equal(ws.readyState, admitted ? WebSocket.OPEN : WebSocket.CLOSED, mode);
    assert.equal(log.split('FLOW del').length - 1, admitted ? 0 : 1, mode);
    await waitFor('online count', async () => (await (await fetch(status)).json()).players === Number(admitted));
    console.log('PASS client.New', mode);
  } finally {
    ws?.close();
    if (server) { server.kill(); await stopped; }
    await rm(dir, {recursive: true, force: true});
  }
}

for (const [mode, admitted] of cases) await check(mode, admitted);
