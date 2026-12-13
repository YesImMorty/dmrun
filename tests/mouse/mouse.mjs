// Verify mouse event dispatch and BYOND's client-to-atom forwarding over WebSocket.
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { resolve } from 'node:path';

const port = Number(process.env.MOUSE_WS ?? 8385);
const http = Number(process.env.MOUSE_HTTP ?? 8384);
const bin = resolve('server/target/release/dmrun');
const world = resolve('tests/mouse/mouse.dme');
const child = spawn(bin, ['run', world, '--http', String(http), '--ws', String(port)], { stdio: ['ignore', 'pipe', 'pipe'] });
let output = '';
for (const stream of [child.stdout, child.stderr]) stream.on('data', (s) => { output += s; });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let ws;
try {
  for (let i = 0; i < 100; i++) {
    if (output.includes('[net] open')) break;
    if (child.exitCode !== null) throw new Error(`server exited: ${output}`);
    await sleep(100);
  }
  ws = new WebSocket(`ws://127.0.0.1:${port}/?key=MouseTester&locale=en`);
  let view;
  const winsets = [];
  const flicks = [];
  ws.onmessage = (e) => { const msg = JSON.parse(e.data); if (msg.t === 'view') view = msg; if (msg.t === 'winset') winsets.push(msg); if (msg.t === 'flick') flicks.push(msg); };
  await once(ws, 'open');
  for (let i = 0; i < 100 && !view; i++) await sleep(100);
  if (!view) throw new Error('no view');
  for (let i = 0; i < 100 && winsets.length < 3; i++) await sleep(100);
  const winset = winsets.find((m) => m.control === '');
  if (!winset || winset.control !== '') throw new Error(`missing list winset: ${JSON.stringify(winset)}`);
  const shown = winsets.filter((m) => m.control === 'test-window').map((m) => m.params);
  if (shown.join(',') !== 'is-visible=true,is-visible=false') throw new Error(`incorrect winshow: ${JSON.stringify(shown)}`);
  ws.send(JSON.stringify({ t: 'command', text: '.skin-probe' }));
  for (let i = 0; i < 100 && !output.includes('[world.log] skin command invoked'); i++) await sleep(100);
  if (!output.includes('[world.log] skin command invoked')) throw new Error(`skin command not invoked\n${output}`);
  const params = new URLSearchParams(winset.params);
  if (params.get('mapwindow.map.focus') !== '1' || params.get('input.text') !== 'a & b; c') {
    throw new Error(`incorrect list winset: ${JSON.stringify(winset)}`);
  }
  const source = view.atoms.find((a) => a[4] === 'drag source')?.[0];
  const target = view.atoms.find((a) => a[4] === 'drop target')?.[0];
  if (!source || !target) throw new Error(`missing objects: ${JSON.stringify(view)}\n${output}`);
  const particleSpec = () => view.atoms.find(a => a[0] === source)?.[5]?.particles;
  const particle = particleSpec();
  const particleOnly = view.atoms.find(a => a[4] === 'particle only')?.[5]?.particles;
  if (!particleOnly?.id || !particle?.id || !particle.icon?.startsWith('data/dmrun-rsc/icon-') ||
      !particleOnly.icon?.choices?.[0]?.[0]?.startsWith('data/dmrun-rsc/icon-') || particleOnly.icon.choices[0][1] !== 3 ||
      particleOnly.icon.choices[1]?.[0] !== 'mouse.dmi' || particle.width !== 64 || particle.count !== 7 || JSON.stringify(particle.position) !== '[2,3,4]' ||
      JSON.stringify(particle.icon_state?.choices) !== '[["spark",3],["smoke",1]]' ||
      particle.drift?.gen !== 'sphere' || particle.drift?.a !== 1 || particle.drift?.b !== 2 || particle.drift?.rand !== 0 ||
      particle.velocity?.op !== '*' || particle.velocity?.x !== 2 || particle.velocity?.of?.turn !== 90 ||
      particle.velocity?.of?.of?.gen !== 'vector' || JSON.stringify(particle.velocity?.of?.of?.a) !== '[1,2]') {
    throw new Error(`incorrect particle data: ${JSON.stringify({particle, particleOnly})}\n${output}`);
  }
  for (const path of [particle.icon, particleOnly.icon.choices[0][0]]) {
    const response = await fetch(`http://127.0.0.1:${http}/rsc/${path}`);
    if (!response.ok || !(await response.arrayBuffer()).byteLength) throw new Error(`particle icon not served: ${path}`);
  }
  ws.send(JSON.stringify({ t: 'command', text: '.particle-probe' }));
  for (let i = 0; i < 100 && particleSpec()?.count !== 12; i++) await sleep(100);
  if (particleSpec()?.count !== 12 || particleSpec()?.id !== particle.id) throw new Error('particle update missing');
  ws.send(JSON.stringify({ t: 'command', text: '.flick-probe' }));
  for (let i = 0; i < 100 && flicks.length < 4; i++) await sleep(100);
  const image = view.atoms.find(a => a[7] === source)?.[0];
  const arriving = view.atoms.find(a => a[4] === 'arriving')?.[0];
  if (!image || !arriving || flicks.length !== 4 || flicks[0].id !== source || flicks[0].kind !== 'state' || flicks[0].value !== 'blink' ||
      flicks[1].id !== source || flicks[1].kind !== 'icon' || flicks[1].value !== 'mouse.dmi' ||
      flicks[2].id !== image || flicks[2].kind !== 'state' || flicks[2].value !== 'image' ||
      flicks[3].id !== arriving || flicks[3].kind !== 'state' || flicks[3].value !== 'arrival') {
    throw new Error(`incorrect flick events: ${JSON.stringify(flicks)}\n${output}`);
  }
  // A drag cannot be forged without a preceding press from this client.
  ws.send(JSON.stringify({ t: 'mouse_drop', id: target }));
  for (const msg of [
    { t: 'mouse_down', id: source, shift: true },
    { t: 'mouse_drag', id: target },
    { t: 'mouse_drop', id: target },
    { t: 'mouse_up', id: target },
  ]) ws.send(JSON.stringify(msg));
  const expected = [
    'client-down drag source 1 mapwindow.map 1', 'atom-down 1 mapwindow.map',
    'client-drag drag source drop target 1 2', 'atom-drag drop target 1 2',
    'client-drop drag source drop target 1 2 mapwindow.map mapwindow.map', 'atom-drop drop target 1 2',
    'client-up drop target 2', 'atom-up 2',
  ];
  for (let i = 0; i < 100 && !expected.every((line) => output.includes(`[world.log] ${line}`)); i++) await sleep(100);
  const missing = expected.filter((line) => !output.includes(`[world.log] ${line}`));
  if (missing.length) throw new Error(`missing ${missing.join(', ')}\n${output}`);
  let position = -1;
  for (const line of expected) {
    position = output.indexOf(`[world.log] ${line}`, position + 1);
    if (position < 0) throw new Error(`mouse events out of order\n${output}`);
  }
  if (output.split('[world.log] client-drop ').length !== 2) throw new Error(`unexpected drop\n${output}`);
  console.log('PASS mouse dispatch');
} finally {
  ws?.close();
  if (child.exitCode === null && child.signalCode === null) {
    child.kill();
    await once(child, 'exit').catch(() => {});
  }
}
