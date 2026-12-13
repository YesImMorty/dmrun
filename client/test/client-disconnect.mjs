// Run dmrun on tests/diff/client_disconnect.dme with -D DISCONNECT_NETWORK.
// The room reports the previous disconnect from the returning player's own mob.
import assert from 'node:assert/strict';
import { setTimeout as wait } from 'node:timers/promises';

const port = Number(process.argv[2]);
assert.ok(Number.isInteger(port) && port > 0 && port <= 65535, 'expected an isolated room port');
let testToken;

const deadline = Date.now() + 10000;
while (!(await fetch(`http://127.0.0.1:${port}/status`).catch(() => null))?.ok) {
  assert.ok(Date.now() < deadline, 'isolated room did not start');
  await wait(50);
}

function session() {
  return new Promise((resolve, reject) => {
    const url = new URL(`ws://127.0.0.1:${port}/?key=DisconnectTest`);
    if (testToken) url.searchParams.set('token', testToken);
    const ws = new WebSocket(url);
    let report;
    const timer = setTimeout(() => {
      reject(new Error('timed out waiting for room or socket close'));
      ws.close();
    }, 10000);
    ws.onmessage = ({data}) => {
      const msg = JSON.parse(data);
      if (msg.t === 'token') testToken = msg.token;
      if (msg.t === 'msg' && msg.text?.startsWith('SESSION ')) {
        report = msg.text;
        ws.close();
      }
    };
    ws.onerror = () => { clearTimeout(timer); reject(new Error('socket failed')); };
    ws.onclose = () => { clearTimeout(timer); resolve(report); };
  });
}

assert.equal(await session(), 'SESSION 1:');
assert.ok(testToken, 'expected a fresh account in the isolated room');
for (const visit of [2, 3]) {
  const expected = `SESSION ${visit}:Del(1),removed,Logout(0),parent returned`;
  assert.equal(await session(), expected);
  console.log(expected);
}
const afterMissingParent = 'SESSION 4:Del(1),removed,no parent,Logout(0)';
assert.equal(await session(), afterMissingParent);
console.log(afterMissingParent);
