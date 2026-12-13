import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { copyFile, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { setTimeout as sleep } from 'node:timers/promises';

const dir = await mkdtemp(join(tmpdir(), 'dmrun-native-ui-'));
const bin = fileURLToPath(new URL('../../server/target/release/dmrun', import.meta.url));
const port = Number(process.env.NATIVE_TEST_PORT ?? 18440);
const children = [];
let socket;

async function launch(args, http) {
  const child = spawn(bin, args, { cwd: dir, stdio: ['ignore', 'pipe', 'pipe'] });
  children.push(child);
  let log = '';
  for (const stream of [child.stdout, child.stderr]) stream.on('data', chunk => { log = (log + chunk).slice(-4000); });
  for (let attempt = 0; attempt < 100; attempt++) {
    if (child.exitCode !== null) throw new Error(log);
    if (await fetch(`http://127.0.0.1:${http}/status`).then(r => r.ok, () => false)) return;
    await sleep(50);
  }
  throw new Error(`Listener not ready: ${log}`);
}

try {
  await copyFile(new URL('ui.dme', import.meta.url), join(dir, 'ui.dme'));
  await writeFile(join(dir, 'guest'), 'local dmrun test guest', { mode: 0o600 });
  await launch(['run', 'ui.dme', '--http', String(port), '--byond-native', String(port + 1)], port);
  await launch(['bridge', `127.0.0.1:${port + 1}`, '--auth', 'guest', '--http', String(port + 2)], port + 2);
  const seen = new Set();
  await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`Native UI timed out; saw: ${[...seen]}`)), 12000);
    socket = new WebSocket(`ws://127.0.0.1:${port + 2}/?key=Fixture`);
    socket.onerror = () => reject(new Error('WebSocket error'));
    socket.onclose = () => { clearTimeout(timer); reject(new Error('Bridge closed early')); };
    const send = msg => socket.send(JSON.stringify(msg));
    socket.onmessage = event => {
      try {
        const msg = JSON.parse(event.data);
        if (msg.t === 'msg' && msg.text === 'Found connected client') seen.add('client loop');
        if (msg.t === 'msg' && msg.text === 'A+B %20 punctuation!') seen.add('text');
        if (msg.t === 'output' && msg.control === 'output' && msg.text === 'a+b%20!') seen.add('output');
        if (msg.t === 'winset' && msg.control === 'mainwindow' && msg.params === 'title=WireTest') seen.add('winset');
        if (msg.t === 'browse' && msg.options === 'window=testpage') {
          if (msg.html === '<b>sample</b>') seen.add('open');
          if (msg.html === '' && seen.has('open')) seen.add('close');
        }
        if (msg.t === 'winget') {
          assert.deepEqual([msg.controls, msg.props], [['mainwindow'], ['title']]);
          send({ t: 'winget_reply', id: msg.id, values: { 'mainwindow.title': 'WireTest' } });
        }
        if (msg.t === 'prompt') {
          if (msg.kind === 'list') {
            assert.deepEqual([msg.title, msg.message, msg.default, ...msg.choices], ['Select', 'Pick something', 'Two', 'One', 'Two', 'Three']);
            send({ t: 'prompt_reply', id: msg.id, value: 'Three' });
            return;
          }
          const expected = { alert: ['Choose', 'Pick a button', 'Second'], text: ['Input', 'Enter text', 'a+b%20'], num: ['Number', 'Enter number', '42.5'] }[msg.kind];
          assert.deepEqual([msg.title, msg.message], expected.slice(0, 2));
          if (msg.kind === 'alert') assert.deepEqual(msg.choices, ['First', 'Second', 'Third']);
          else assert.equal(msg.default, msg.kind === 'text' ? 'Initial' : '42');
          send({ t: 'prompt_reply', id: msg.id, value: expected[2] });
        }
        if (msg.t === 'msg' && msg.text === 'RESULT:WireTest|Second|a+b%20|43.5') {
          seen.add('answers');
        }
        if (msg.t === 'msg' && msg.text === 'PICK:Three') { seen.add('list'); send({ t: 'move', dir: 4 }); }
        if (msg.t === 'msg' && msg.text === 'MOVE:3,2') {
          assert.deepEqual(seen, new Set(['client loop', 'text', 'output', 'winset', 'open', 'close', 'answers', 'list']));
          clearTimeout(timer); resolve();
        }
      } catch (error) { clearTimeout(timer); reject(error); }
    };
  });
  console.log('PASS native UI, typed replies and movement (bridge → native dmrun)');
} finally {
  socket?.close();
  await Promise.all(children.map(child => new Promise(resolve => {
    if (child.exitCode !== null || child.signalCode) return resolve();
    child.once('exit', resolve); child.kill();
  })));
  await rm(dir, { recursive: true, force: true });
}
