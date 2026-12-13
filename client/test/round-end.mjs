// End a running round as a localhost admin and verify its reboot notification.
// This ends the current game: run only against a disposable test server.
// Usage: node client/test/round-end.mjs [ws-port] [key]
const [port = '8391', key = 'EndVerify'] = process.argv.slice(2);
const ws = new WebSocket(`ws://127.0.0.1:${port}/?key=${encodeURIComponent(key)}&locale=zh-Hans`);
const messages = [];
const events = new EventTarget();
const decode = (text) => { try { return decodeURIComponent(String(text).replace(/\+/g, ' ')); } catch { return String(text); } };
const send = (message) => ws.send(JSON.stringify(message));
ws.addEventListener('message', (event) => {
  const message = JSON.parse(event.data);
  messages.push(message);
  if (message.t === 'winget') {
    const values = {};
    for (const control of message.controls) for (const prop of message.props) {
      values[`${control}.${prop}`] = prop === 'size' ? '960x544' : prop === 'is-maximized' ? 'true' : '';
    }
    send({ t: 'winget_reply', id: message.id, values });
  }
  if (message.t === 'browse') {
    const probe = /asset_cache_confirm_arrival=(\d+)/.exec(message.html ?? '');
    if (probe) send({ t: 'topic', href: `?asset_cache_confirm_arrival=${probe[1]}` });
  }
  events.dispatchEvent(new Event('message'));
});
async function until(predicate, label, seconds = 120) {
  const { promise, resolve, reject } = Promise.withResolvers();
  const timeout = setTimeout(() => { events.removeEventListener('message', check); reject(new Error(`timeout: ${label}`)); }, seconds * 1000);
  function check() {
    const value = predicate();
    if (value) { clearTimeout(timeout); events.removeEventListener('message', check); resolve(value); }
  }
  events.addEventListener('message', check);
  check();
  return promise;
}
function tgui(win, type, payload) {
  const query = new URLSearchParams({ tgui: '1', window_id: win, type });
  if (payload !== undefined) query.set('payload', JSON.stringify(payload));
  send({ t: 'topic', href: `?${query}` });
}
const { promise: connected, resolve, reject } = Promise.withResolvers();
ws.addEventListener('open', resolve, { once: true });
ws.addEventListener('error', reject, { once: true });
await connected;
await until(() => messages.some((m) => m.t === 'browse' && /character_setup=1|late_join=1|toggle_ready=1/.test(decode(m.html ?? ''))), 'admin lobby');
console.log('ok   admin lobby');
const start = messages.length;
send({ t: 'command', text: '结束回合' });
const alert = await until(() => messages.slice(start).find((m) => /(?:window=|^)(tgui-window-\d+)(?:[.;:]|$)/.test(m.options ?? m.control ?? '')), 'end-round confirmation');
const win = /(?:window=|^)(tgui-window-\d+)(?:[.;:]|$)/.exec(alert.options ?? alert.control ?? '')[1];
const readyAt = messages.length;
tgui(win, 'ready');
await until(() => messages.slice(readyAt).some((m) => (m.control ?? '').startsWith(win) && /Yes/.test(decode(m.text ?? ''))), 'confirmation data');
tgui(win, 'act/choose', { choice: 'Yes' });
console.log('ok   round-end confirmed');
await until(() => messages.some((m) => m.t === 'reboot'), 'reboot notification', 900);
console.log('ok   reboot notification');
ws.close();
