// Two clients, two locales, one world. Prints what each player sees.
const port = process.env.WS_PORT ?? '8381';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function join(key, locale, clientPort = port, delta = false) {
  const ws = new WebSocket(`ws://127.0.0.1:${clientPort}/?key=${encodeURIComponent(key)}&locale=${locale}${delta ? "&view=delta" : ""}`);
  const c = { ws, key, log: [], view: null, windows: {}, deltas: 0 };
  ws.onmessage = (e) => {
    const m = JSON.parse(e.data);
    if (m.t === 'browse') c.windows[m.options] = m.html;
    if (m.t === 'prompt') {
      c.log.push(`[prompt ${m.kind}] ${m.title}: ${m.message} (${(m.labels ?? m.choices).join('/')} -> ${m.choices.join('/')})`);
      const value = m.kind === 'text' ? 'Bobby' : m.choices.includes('Yes') ? 'Yes' : m.choices[0];
      ws.send(JSON.stringify({ t: 'prompt_reply', id: m.id, value }));
    }
    if (m.t === 'msg') c.log.push(m.text);
    if (m.t === 'view') c.view = m;
    if (m.t === 'view_delta') {
      c.deltas++;
      const rows = (before, changed, order) => { const byId = new Map([...before, ...changed].map((r) => [r[0], r])); return order.map((id) => { if (!byId.has(id)) throw new Error(`missing row ${id}`); return byId.get(id); }); };
      c.view = { ...m, t: 'view', atoms: rows(c.view.atoms, m.atoms, m.atom_order), screen: rows(c.view.screen, m.screen, m.screen_order) };
    }
  };
  c.send = (o) => ws.send(JSON.stringify(o));
  c.ready = new Promise((r) => (ws.onopen = r));
  return c;
}

const alice = join('Alice', 'en');
const bob = join('李雷', 'zh-Hans', process.env.WS_PORT_SECOND ?? port, true);
await Promise.all([alice.ready, bob.ready]);
await sleep(400);

const near = (c, pred) => c.view.atoms.find(pred);
alice.send({ t: 'cmd', verb: 'say', arg: 'hello there' });
bob.send({ t: 'cmd', verb: 'look', arg: '' });
bob.send({ t: 'cmd', verb: 'count_cats', arg: '' });
bob.send({ t: 'cmd', verb: 'bytes', arg: '你好 cat' });
alice.send({ t: 'cmd', verb: 'who', arg: '' });
bob.send({ t: 'cmd', verb: 'who', arg: '' });
await sleep(300);
const toy = near(bob, (a) => a[5].i?.includes('toy'));
if (toy) bob.send({ t: 'click', id: toy[0] });
const wall = near(alice, (a) => a[5].s === 'riveted');
if (wall) alice.send({ t: 'click', id: wall[0] });
for (let i = 0; i < 5; i++) { alice.send({ t: 'move', dir: 8 }); await sleep(120); }   // walk into the west wall
for (let i = 0; i < 6; i++) { bob.send({ t: 'move', dir: 4 }); await sleep(120); }     // toward the AI core
bob.send({ t: 'click', id: 999999 }); // not in view: must be ignored
bob.send({ t: 'cmd', verb: 'rename', arg: '' });
bob.send({ t: 'cmd', verb: 'notebook', arg: '' });
await sleep(300);
const page = Object.values(bob.windows)[0] ?? '';
const wave = page.match(/href='([^']*action=wave)'/);
if (wave) bob.send({ t: 'topic', href: wave[1] });
console.log(`[notebook window] ${Object.keys(bob.windows).join(', ')} link=${wave ? wave[1] : 'none'}`);
bob.send({ t: 'locale', locale: 'en' });
bob.send({ t: 'cmd', verb: 'look', arg: '' });
await sleep(2500);

for (const c of [alice, bob]) {
  console.log(`\n===== ${c.key} =====`);
  for (const l of c.log) console.log('  ' + l);
  console.log(`  [view] ${c.view?.atoms.length} atoms, names: ${[...new Set(c.view?.atoms.map((a) => a[4]))].join(' / ')}`);
}
if (!bob.deltas) throw new Error('negotiated client received no view deltas');
console.log(`incremental views: ${bob.deltas}`);
process.exit(0);
