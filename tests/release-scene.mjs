// The same DM world and lobby -> station -> HUD sequence as native-client's
// live_gameplay_qa. Use the actual web DMRB decoder and delta reconstruction.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { cp, mkdtemp, rm } from 'node:fs/promises';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { DmrbDecoder } from '../client/dist/protocol.js';
import { inflateRawBytes } from '../client/dist/socket.js';
import { applyPoses, applyRows, ViewAppearances } from '../client/dist/view-delta.js';

const host = '127.0.0.1';
const listener = createServer().listen(0, host);
await once(listener, 'listening');
const { port } = listener.address();
await new Promise(done => listener.close(done));
const root = await mkdtemp(join(tmpdir(), 'dmrun-release-scene-'));
let server, closed, socket, log = '';
try {
  await cp(new URL('./native/live_qa_world/', import.meta.url), root, { recursive: true });
  server = spawn(resolve(process.argv[2]), ['run', 'qa_world.dme', '--http', String(port), '--no-cache', '--no-fast-init'], {
    cwd: root, env: { ...process.env, DMRUN_BIND: host }, stdio: ['ignore', 'pipe', 'pipe'],
  });
  closed = once(server, 'close');
  for (const stream of [server.stdout, server.stderr]) stream.on('data', chunk => { log = (log + chunk).slice(-4000); });
  const end = performance.now() + 15000;
  while (!await fetch('http://' + host + ':' + port + '/status', {signal: AbortSignal.timeout(1000)}).then(r => r.ok, () => false)) {
    assert.ok(server.exitCode === null && performance.now() < end, 'world did not start: ' + log);
    await sleep(40);
  }
  const decoder = new DmrbDecoder(), appearances = new ViewAppearances();
  let atoms, screen, center, frames = 0, deltas = 0, clicked = false, joined = false, lobbyClosed = false;
  const seen = new Set();
  socket = new WebSocket('ws://' + host + ':' + port + '/?key=WebQA&view=bin');
  socket.binaryType = 'arraybuffer';
  await new Promise((done, fail) => {
    let queue = Promise.resolve();
    const deadline = setTimeout(() => fail(new Error('scene timed out ' + JSON.stringify({
      seen: [...seen], frames, deltas, center, clicked, joined, lobbyClosed, log,
    }))), 20000);
    const finish = error => { clearTimeout(deadline); error ? fail(error) : done(); };
    socket.onerror = () => finish(new Error('scene WebSocket error: ' + log));
    socket.onclose = () => finish(new Error('scene WebSocket closed early: ' + log));
    socket.onmessage = event => {
      queue = queue.then(async () => {
        const msg = typeof event.data === 'string'
          ? JSON.parse(event.data) : await decoder.decodeAsync(new Uint8Array(event.data), inflateRawBytes);
        if (msg.t === 'browse' && msg.options.includes('window=title_browser')) {
          if (msg.html) {
            assert.match(msg.html, /byond:\/\/\?join=1/);
            seen.add('lobby');
          } else lobbyClosed = true;
        }
        if (msg.t === 'msg') {
          for (const marker of ['QA_LOBBY_READY', 'QA_STATION_JOINED', 'QA_WORLD_READY', 'HUD_CLICK_OK']) {
            if (msg.text.includes(marker)) seen.add(marker);
          }
        }
        if (msg.t === 'view' || msg.t === 'view_delta') {
          assert.ok(event.data instanceof ArrayBuffer, 'DMRB negotiation fell back to JSON');
          appearances.decode(msg);
          center = [msg.cx, msg.cy];
          if (msg.t === 'view') {
            atoms = msg.atoms;
            screen = msg.screen;
          } else {
            atoms = applyPoses(applyRows(atoms, msg.atoms, msg.atom_order), msg.poses);
            screen = applyRows(screen, msg.screen, msg.screen_order);
            deltas++;
          }
          frames++;
        }
        if (!joined && seen.has('lobby') && seen.has('QA_LOBBY_READY') && frames) {
          joined = true;
          socket.send(JSON.stringify({ t: 'topic', href: '?join=1' }));
        }
        const hud = screen?.find(row => row[1] === 'CENTER:0,SOUTH:0');
        if (!clicked && hud && seen.has('QA_WORLD_READY')) {
          assert.equal(hud[3].s, 'hud_btn');
          assert.deepEqual(center, [12, 12]);
          assert.ok(atoms.some(row => row[5].s === 'ghost' && row[1] === 12 && row[2] === 12));
          clicked = true;
          socket.send(JSON.stringify({ t: 'click', id: hud[0] }));
          socket.send(JSON.stringify({ t: 'move', dir: 4 }));
        }
        if (clicked && lobbyClosed && seen.size === 5 && deltas > 0 && center[0] === 13) {
          assert.equal(center[1], 12);
          assert.ok(atoms.some(row => row[5].s === 'ghost' && row[1] === 13 && row[2] === 12));
          finish();
        }
      }).catch(finish);
    };
  });
  console.log('PASS Web DMRB live_qa_world lobby, station, HUD click and incremental views', { frames, deltas });
} finally {
  socket?.close();
  if (server && server.exitCode === null) server.kill('SIGKILL');
  await closed;
  await rm(root, {recursive: true, force: true});
}
