// Join a running tg on dmrun as an observer, run a verb, and report the
// TGUI traffic it causes (browse windows, output() calls, winsets).
// usage: node tgui.mjs [ws-port] [verb]
const [port = '8391', verb = 'follow'] = process.argv.slice(2);
const ws = new WebSocket(`ws://127.0.0.1:${port}/?key=Probe&locale=zh-Hans`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let verbs = [];
const pages = [];
const log = (...a) => console.log(...a.map((x) => String(x).slice(0, 300)));
ws.onmessage = (e) => {
  const m = JSON.parse(e.data);
  if (m.t === 'verbs') verbs = m.list;
  if (m.t === 'prompt') ws.send(JSON.stringify({ t: 'prompt_reply', id: m.id, value: m.choices.includes('Yes') ? 'Yes' : m.choices[0] }));
  if (m.t === 'browse') {
    pages.push(m.html);
    log('[browse]', m.options, m.html.length);
  }
  if (m.t === 'output') pages.push(m.text);
  if (m.t === 'output' && m.control.includes(':')) log('[output]', m.control, decodeURIComponent(m.text.replace(/\+/g, ' ')).slice(0, 200));
  if (m.t === 'winset') log('[winset]', m.control, m.params);
  if (m.t === 'msg' && /error|unknown|runtime/i.test(m.text)) log('[msg]', m.text);
};
await new Promise((r) => (ws.onopen = r));
const dec = (h) => { try { return decodeURIComponent(h.replace(/\+/g, ' ')); } catch { return h; } };
let links = [];
for (let i = 0; i < 60 && !links.length; i++) {
  await sleep(500);
  links = pages.flatMap((h) => [...dec(h).matchAll(/byond:\/\/\?[^'"]*observe=1[^'"]*/g)].map((x) => x[0]));
}
log('observe link', links[0]);
if (links[0]) ws.send(JSON.stringify({ t: 'topic', href: links[0] }));
await sleep(3000);
for (let i = 0; i < 20 && !verbs.includes(verb); i++) await sleep(500);
log('verbs has', verb, verbs.includes(verb), verbs.length);
// A verb name, or a whole command line as a macro sends it ("KeyDown T 0 0 480 480").
if (verb.includes(' ')) ws.send(JSON.stringify({ t: 'command', text: verb }));
else ws.send(JSON.stringify({ t: 'cmd', verb, arg: '' }));
await sleep(8000);
process.exit(0);
