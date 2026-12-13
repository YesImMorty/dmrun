// Join a running tg as crew: ready up in the lobby, start the round as the
// (localhost) admin, and report what the player becomes and how they look.
// usage: node join.mjs [ws-port] [key]
const [port = '8391', key = 'Crew'] = process.argv.slice(2);
const ws = new WebSocket(`ws://127.0.0.1:${port}/?key=${key}&locale=zh-Hans`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const dec = (h) => { try { return decodeURIComponent(h.replace(/\+/g, ' ')); } catch { return h; } };
let view = null;
let verbs = [];
const pages = [];
const msgs = [];
ws.onmessage = (e) => {
  const m = JSON.parse(e.data);
  if (m.t === 'view') view = m;
  if (m.t === 'verbs') verbs = m.list;
  if (m.t === 'browse') pages.push(m.html);
  if (m.t === 'output') pages.push(m.text);
  if (m.t === 'msg') msgs.push(m.text.replace(/<[^>]+>/g, ''));
  if (m.t === 'winget') {
    const sizes = { map: '960x544', mapwindow: '960x544', mainwindow: '1400x900', split: '1400x900' };
    const values = {};
    for (const c of m.controls) for (const prop of m.props) {
      const leaf = c.split('.').pop();
      values[`${c}.${prop}`] = prop === 'size' ? (sizes[leaf] ?? '') : prop === 'is-maximized' ? 'true' : prop === 'zoom' ? '0' : '';
    }
    ws.send(JSON.stringify({ t: 'winget_reply', id: m.id, values }));
  }
  if (m.t === 'prompt') {
    const pick = m.choices.find((c) => /yes|start now|confirm/i.test(c)) ?? m.choices[0];
    console.log(`[prompt] ${m.message.slice(0, 80)} -> ${pick}`);
    ws.send(JSON.stringify({ t: 'prompt_reply', id: m.id, value: pick }));
  }
};
await new Promise((r) => (ws.onopen = r));
const link = (re) => {
  for (const h of pages) for (const x of dec(h).matchAll(/byond:\/\/\?[^'"]+/g)) if (re.test(x[0])) return x[0];
  return null;
};
let ready = null;
for (let i = 0; i < 60 && !ready; i++) {
  await sleep(500);
  ready = link(/ready/i);
}
console.log('lobby links:', [...new Set(pages.flatMap((h) => [...dec(h).matchAll(/byond:\/\/\?[^'"]+/g)].map((x) => x[0].replace(/src=\[0x[0-9a-f]+\];?/, ''))))].slice(0, 12).join('  '));
if (ready) ws.send(JSON.stringify({ t: 'topic', href: ready }));
// The ready toggle is queued to tg's verb subsystem: give it a few ticks.
await sleep(4000);
ws.send(JSON.stringify({ t: 'command', text: '立即开始' }));

for (let i = 0; i < 120; i++) {
  await sleep(1000);
  if (verbs.length && !verbs.includes('new_player_panel') && view && view.atoms.length > 50 && msgs.some((m) => /回合|round|开始/i.test(m))) break;
}
await sleep(3000);
console.log(`verbs (${verbs.length}): ${verbs.slice(0, 20).join(' ')}`);
console.log(`view: center ${view?.cx},${view?.cy} atoms=${view?.atoms.length}`);
// The player's own mob is the atom at the view center with rank 2 (mob).
const mobs = (view?.atoms ?? []).filter((a) => a[3] === 2 && a[1] === view.cx && a[2] === view.cy);
for (const m of mobs) {
  const count = (app) => 1 + (app.o ?? []).reduce((n, o) => n + count(o), 0) + (app.u ?? []).reduce((n, u) => n + count(u), 0);
  console.log(`me? ${m[4]} layers=${count(m[5])} top=${JSON.stringify(m[5]).slice(0, 4000)}`);
}
console.log('chat tail:', msgs.slice(-8).join(' | ').slice(0, 800));
process.exit(0);
