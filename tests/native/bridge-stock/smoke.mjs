import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { setTimeout as pause } from 'node:timers/promises';

const mode = process.argv[2];
const base = 'http://127.0.0.1:18371';
const logPath = `/tmp/evidence/${mode}.stock.log`;

async function until(label, read) {
  const end = Date.now() + 12_000;
  while (Date.now() < end) {
    const result = await read();
    if (result) return result;
    await pause(25);
  }
  throw new Error(`Timed out waiting for ${mode} ${label}`);
}

await until('gateway', () => fetch(base + '/status').then(r => r.ok, () => false));

function connect(key) {
  const ws = new WebSocket(`ws://127.0.0.1:18371/?key=${key}&locale=en`);
  const messages = [];
  let closeEvent;
  ws.addEventListener('message', e => messages.push(JSON.parse(e.data)));
  ws.addEventListener('close', e => { closeEvent = e; }, { once: true });
  const take = (label, match, since = 0) => until(label, () => {
    const result = messages.slice(since).find(match);
    if (!result && ws.readyState === WebSocket.CLOSED) {
      throw new Error(`Socket closed during ${label}: ${JSON.stringify(messages.filter(m => !viewFrame(m)).slice(-6))}`);
    }
    return result;
  });
  const send = message => ws.send(JSON.stringify(message));
  const say = (prefix, since) => take(prefix, m => m.t === 'msg' && m.text.startsWith(prefix), since);
  return { ws, closeEvent: () => closeEvent, messages, take, send, say };
}

const position = (view, x, y, state) => view.atoms.find(a => a[1] === x && a[2] === y && a[5]?.s === state);
const viewFrame = m => m.t === 'view';

async function closeAndCheck(player, count) {
  player.ws.close(1000, 'matrix complete');
  assert.equal((await until('WebSocket close', player.closeEvent)).code, 1000);
  await until('stock Logout and Del', async () => {
    const log = await readFile(logPath, 'utf8');
    return ['LOGOUT', 'DEL'].every(event =>
      log.split(/\r?\n/).filter(line => line === `MATRIX ${event}`).length === count);
  });
}

const player = connect('MatrixFixture');
let rejoined;
try {
  const { send, take, say, messages } = player;
  const entry = await say('ENTER ');
  assert.match(entry.text, mode === 'guest' ? /^ENTER Guest-\d+$/ : /^ENTER MatrixFixture$/i);
  const first = await take('initial map, HUD, images, visual child, plane master and particles', m =>
    viewFrame(m) && m.cx === 5 && m.cy === 5 && m.pipeline
    && m.atoms.some(a => a[5]?.s === 'floor' && a[5].i)
    && m.screen.some(a => a[3]?.s === 'badge')
    && m.screen.some(a => a[3]?.rt === '*matrix' && a[3].p === 12)
    && position(m, 7, 5, 'badge')?.[7] != null
    && position(m, 6, 5, 'jacket')?.[5]?.o?.some(o => o.s === 'pack' && o.vi)
    && position(m, 6, 5, 'jacket')?.[5]?.particles?.count === 41);
  const target = position(first, 6, 5, 'jacket')[0];
  const destination = position(first, 6, 6, 'pocket')[0];
  const mouse = (t, id, sl) => send({ t, id, sl, ix: 15, iy: 15, button: 'left' });
  let start = messages.length;
  mouse('mouse_entered', target, '6:15,5:15');
  assert.equal((await say('HOVER ', start)).text, 'HOVER entered');
  send({ t: 'cmd', verb: 'matrix hover update', arg: '' });
  await take('overlay update while hovered', m => viewFrame(m)
    && m.atoms.some(a => a[0] === target && a[5]?.o?.some(o => o.s === 'badge')), start);
  assert.deepEqual(messages.slice(start).filter(m => m.text?.startsWith('HOVER ')).map(m => m.text), ['HOVER entered']);
  mouse('mouse_exited', target, '6:15,5:15');
  await say('HOVER exited', start);

  start = messages.length;
  mouse('click', target, '6:15,5:15');
  assert.match((await say('CLICK ', start)).text, /^CLICK matrix target /);
  start = messages.length;
  mouse('dblclick', target, '6:15,5:15');
  assert.match((await say('DOUBLE ', start)).text, /^DOUBLE matrix target /);
  start = messages.length;
  mouse('mouse_down', target, '6:15,5:15');
  mouse('mouse_drag', destination, '6:15,6:15');
  mouse('mouse_drop', destination, '6:15,6:15');
  mouse('mouse_up', destination, '6:15,6:15');
  assert.equal((await say('DRAG ', start)).text, 'DRAG matrix target matrix destination');
  assert.equal((await say('DROP ', start)).text, 'DROP matrix target matrix destination');

  await take('Actions tab', m => m.t === 'statpanels' && m.panels.some(p => p.name === 'Actions'));
  send({ t: 'statpanel', name: 'Actions' });
  const panel = await take('selected Actions tab and clickable stat row', m => m.t === 'statpanels' && m.active === 'Actions'
    && m.panels.find(p => p.name === 'Actions')?.lines.some(row => row[1] === 'matrix target' && row[2]));
  const statRow = panel.panels.find(p => p.name === 'Actions').lines.find(row => row[1] === 'matrix target');
  start = messages.length;
  send({ t: 'stat_click', id: statRow[2] });
  assert.match((await say('CLICK ', start)).text, /^CLICK matrix target .*stats/);

  start = messages.length;
  send({ t: 'move', dir: 4 });
  await take('eastward movement', m => viewFrame(m) && m.cx === 6 && m.cy === 5, start);

  const verbs = await take('published verb', m => m.t === 'verbs' && m.list.some(v => /^matrix probe$/i.test(v)));
  send({ t: 'cmd', verb: verbs.list.find(v => /^matrix probe$/i.test(v)), arg: '' });
  await say('VERB reached');

  const page = await take('Topic link', m => m.t === 'browse' && m.html.includes('Matrix link'));
  const href = /href=['"]([^'"]+)/.exec(page.html)?.[1];
  assert.ok(href);
  send({ t: 'topic', href });
  await say('TOPIC reached');
  send({ t: 'cmd', verb: 'matrix dynamic', arg: '' });
  const dynamic = await take('dynamic icon resource', m => viewFrame(m)
    && m.atoms.some(a => a[1] === 7 && a[2] === 6 && a[3] === 1 && a[5]?.i));
  const asset = dynamic.atoms.find(a => a[1] === 7 && a[2] === 6 && a[3] === 1 && a[5]?.i)[5].i;
  assert.match(asset, /\/dynamic\/[0-9a-f]{8}\.dmi$/);
  const response = await fetch(base + '/rsc/' + asset);
  assert.equal(response.status, 200);
  const png = Buffer.from(await response.arrayBuffer());
  assert.equal(png.subarray(0, 8).toString('hex'), '89504e470d0a1a0a');
  assert.deepEqual([png.readUInt32BE(16), png.readUInt32BE(20)], [32, 32]);

  send({ t: 'cmd', verb: 'matrix effects', arg: '' });

  const sound = await take('spatial audio', m => m.t === 'sound' && m.channel === 5 && m.file);
  assert.ok(Math.abs(sound.volume - 127 / 2.55) < 0.01, 'stock quantizes volume to one byte');
  assert.deepEqual([sound.x, sound.y, sound.z, sound.falloff, sound.environment], [2, -1, 3, 2, 1]);
  assert.deepEqual([sound.repeat, sound.wait, sound.frequency, sound.pan], [1, 1, 1.5, 29]);
  assert.ok(Math.abs(sound.offset - 0.1) < 0.000001);
  const soundAsset = await fetch(base + '/rsc/' + sound.file);
  assert.equal(soundAsset.status, 200);
  assert.equal(Buffer.from(await soundAsset.arrayBuffer()).subarray(0, 4).toString(), 'RIFF');

  const flick = await take('flick cue', m => m.t === 'flick' && m.id === target && m.kind === 'state' && m.value === 'badge');
  assert.equal(flick.icon, position(first, 6, 5, 'jacket')[5].i);
  const animation = await take('animation timeline', m => viewFrame(m)
    && m.atoms.some(a => a[0] === target && a[5]?.an?.length));
  const tracks = animation.atoms.find(a => a[0] === target)[5].an;
  assert.ok(tracks.some(track => track.st.some(step => step.t === 10
    && step.v.some(([key, , to]) => key === 'a' && to === 128)
    && step.v.some(([key, , to]) => key === 'x' && to === 16))));

  start = messages.length;
  send({ t: 'cmd', verb: 'matrix balloon', arg: '' });
  const balloon = await take('balloon rise and parallel fade sequence', m => viewFrame(m)
    && m.atoms.some(a => a[5]?.mt === 'Balloon' && a[5]?.an?.length === 2), start);
  const [rise, fade] = balloon.atoms.find(a => a[5]?.mt === 'Balloon')[5].an;
  assert.deepEqual(rise.st.map(step => step.t), [20]);
  assert.deepEqual(fade.st.map(step => step.t), [2, 18]);
  assert.equal(fade.mode, 'parallel');
  assert.ok(Math.abs(fade.s - rise.s) <= 1);

  await closeAndCheck(player, 1);
  rejoined = connect('MatrixFixture');
  const second = await rejoined.say('ENTER ');
  assert.match(second.text, mode === 'guest' ? /^ENTER Guest-\d+$/ : /^ENTER MatrixFixture$/i);
  await rejoined.take('fresh map after reconnect', m => viewFrame(m) && m.cx === 5 && m.cy === 5);
  await closeAndCheck(rejoined, 2);
  console.log(`PASS ${mode}: login, map, HUD, images, vis_contents, plane master, particles, movement, Click,`
    + ' DblClick, hover across an overlay update, MouseDrag, MouseDrop, Stat tab and click, verb, Topic, DDMI,'
    + ' flick, parallel animation steps, spatial sound, reconnect, Del and Logout');
} catch (error) {
  const m = player.messages.filter(m => !viewFrame(m)).slice(-18);
  const v = player.messages.findLast(viewFrame);
  console.error(JSON.stringify({ messages: m, view: v && {
    cx: v.cx, cy: v.cy, pipeline: v.pipeline, screen: v.screen,
    selected: v.atoms.filter(a => a[1] >= 5 && a[1] <= 7 && a[2] >= 5 && a[2] <= 6)
  } }));
  throw error;
} finally {
  player.ws.close();
  rejoined?.ws.close();
}
