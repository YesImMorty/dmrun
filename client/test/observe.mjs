// Join a running tg on dmrun, click the lobby "observe" button, report the view.
const [port = '8391', key = 'Tester', locale = 'zh-Hans'] = process.argv.slice(2);
const ws = new WebSocket(`ws://127.0.0.1:${port}/?key=${key}&locale=${locale}`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let view = null;
const msgs = [];
const pages = [];
ws.onmessage = (e) => {
  const m = JSON.parse(e.data);
  if (m.t === 'view') view = m;
  if (m.t === 'msg' && m.text) msgs.push(m.text);
  if (m.t === 'browse' && m.html) pages.push([m.options, m.html]);
  if (m.t === 'prompt') {
    const value = m.choices.includes('Yes') ? 'Yes' : (m.choices[0] ?? '');
    console.log(`[prompt] ${m.message.slice(0, 120)} (${(m.labels ?? m.choices).join('/')}) -> ${value}`);
    ws.send(JSON.stringify({ t: 'prompt_reply', id: m.id, value }));
  }
  if (m.t === 'output' && /title|lobby/i.test(m.control)) pages.push([m.control, m.text]);
};
await new Promise((r) => (ws.onopen = r));
await sleep(8000);
const screen = view?.screen ?? [];
console.log(`HUD objects: ${screen.length}`);
for (const s of screen.slice(0, 40)) console.log('  ', s[0], s[1], JSON.stringify(s[2]), s[5]);
(await import('node:fs')).writeFileSync('/tmp/claude-1000/dmrun-pages.json', JSON.stringify(pages));
console.log(`browse windows: ${pages.map((p) => p[0].slice(0, 40)).join(' | ')}`);
const links = [];
for (const [, html] of pages) for (const m of html.matchAll(/href='(byond:\/\/\?[^']+)'/g)) links.push(m[1]);
console.log(`links: ${[...new Set(links)].slice(0, 15).join('  ')}`);
const obs = links.find((l) => /observe/i.test(l));
if (obs) {
  console.log('topic', obs);
  ws.send(JSON.stringify({ t: 'topic', href: obs }));
  await sleep(10000);
}
const btn = screen.find((s) => /observe/i.test(s[1]));
if (btn && !obs) {
  console.log('clicking', btn[1]);
  ws.send(JSON.stringify({ t: 'click', id: btn[0] }));
  await sleep(8000);
}
console.log(`view: center ${view?.cx},${view?.cy} atoms=${view?.atoms.length}`);
const names = {};
for (const a of view?.atoms ?? []) names[a[4]] = (names[a[4]] ?? 0) + 1;
console.log('visible:', Object.entries(names).sort((a, b) => b[1] - a[1]).slice(0, 25).map(([n, c]) => `${n}×${c}`).join(', '));
console.log('last messages:');
for (const m of msgs.slice(-8)) console.log('  ', m.replace(/<[^>]+>/g, '').slice(0, 160));
process.exit(0);
