// Connect one client to a running dmrun server and report what it receives.
// usage: node connect.mjs [ws-port] [seconds] [key] [locale]
const [port = '8391', secs = '60', key = 'Tester', locale = 'en'] = process.argv.slice(2);
const ws = new WebSocket(`ws://127.0.0.1:${port}/?key=${key}&locale=${locale}`);
const seen = { msg: 0, view: 0, verbs: 0, other: 0 };
const kinds = {};
let lastView = null;
ws.onopen = () => console.log(`[connected as ${key}]`);
ws.onclose = () => console.log('[closed]');
ws.onmessage = (e) => {
  const m = JSON.parse(e.data);
  if (m.t === 'msg') {
    seen.msg++;
    if (seen.msg <= 40) console.log('msg:', String(m.text).slice(0, 200));
  } else if (m.t === 'view') {
    seen.view++;
    lastView = m;
  } else if (m.t === 'verbs') {
    seen.verbs++;
    console.log(`verbs (${m.list.length}):`, m.list.slice(0, 30).join(', '));
  } else {
    seen.other++;
    kinds[m.t] = (kinds[m.t] ?? 0) + 1;
  }
};
setTimeout(() => {
  console.log('summary', JSON.stringify(seen), JSON.stringify(kinds));
  if (lastView) console.log(`view: center ${lastView.cx},${lastView.cy} r=${lastView.r} atoms=${lastView.atoms.length}`);
  process.exit(0);
}, Number(secs) * 1000);
