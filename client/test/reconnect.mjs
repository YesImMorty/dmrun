// Connect, become an observer, drop the connection, connect again with the
// same key: the player should get their ghost back (BYOND semantics).
const [port = '8391', key = 'Again'] = process.argv.slice(2);
const dec = (h) => { try { return decodeURIComponent(h.replace(/\+/g, ' ')); } catch { return h; } };
async function session(label, observe) {
  const ws = new WebSocket(`ws://127.0.0.1:${port}/?key=${encodeURIComponent(key)}&locale=zh-Hans`);
  const seen = { view: 0, verbs: [] };
  const pages = [];
  const events = new EventTarget();
  ws.onmessage = (e) => {
    const m = JSON.parse(e.data);
    if (m.t === 'view') seen.view = m.atoms.length;
    if (m.t === 'verbs') seen.verbs = m.list;
    if (m.t === 'browse') pages.push(m.html ?? '');
    if (m.t === 'output') pages.push(m.text ?? '');
    if (m.t === 'prompt') ws.send(JSON.stringify({ t: 'prompt_reply', id: m.id, value: m.choices.includes('Yes') ? 'Yes' : m.choices[0] }));
    events.dispatchEvent(new Event('message'));
  };
  function until(predicate, label) {
    const { promise, resolve, reject } = Promise.withResolvers();
    const timer = setTimeout(() => { events.removeEventListener('message', check); reject(new Error(`timeout: ${label}`)); }, 60000);
    function check() {
      const result = predicate();
      if (result) { clearTimeout(timer); events.removeEventListener('message', check); resolve(result); }
    }
    events.addEventListener('message', check);
    check();
    return promise;
  }
  const { promise: connected, resolve, reject } = Promise.withResolvers();
  ws.addEventListener('open', resolve, { once: true });
  ws.addEventListener('error', reject, { once: true });
  await connected;
  if (observe) {
    const link = await until(() => pages.map(dec).join('\n').match(/byond:\/\/\?[^'"]*observe=1[^'"]*/)?.[0], 'observe link');
    ws.send(JSON.stringify({ t: 'topic', href: link }));
  }
  await until(() => seen.view > 50 && seen.verbs.includes('follow'), `${label} observer view`);
  console.log(`ok   ${label}: observer view=${seen.view} verbs=${seen.verbs.length}`);
  const { promise: closed, resolve: onClosed } = Promise.withResolvers();
  ws.addEventListener('close', onClosed, { once: true });
  ws.close();
  await closed;
}
await session('first', true);
await session('again', false);
