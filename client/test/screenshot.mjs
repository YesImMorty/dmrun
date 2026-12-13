// Headless Chromium via the DevTools protocol: open a URL, wait, save a PNG.
// usage: node screenshot.mjs <url> <out.png> [wait-seconds] [reload-after-seconds]
// With a reload time, the page reloads once (state the page saved survives).
import { spawn } from 'node:child_process';
import { writeFileSync, mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
const [url, out, wait = '25', reloadAt] = process.argv.slice(2);
const port = Number(process.env.CDP_PORT ?? 9333);
const profile = mkdtempSync(join(tmpdir(), 'dmrun-chrome-'));
const chrome = spawn('chromium', ['--headless=new', `--remote-debugging-port=${port}`, `--user-data-dir=${profile}`, '--window-size=1500,950', '--no-first-run', 'about:blank'], { stdio: 'ignore' });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let target;
for (let i = 0; i < 50 && !target; i++) {
  await sleep(200);
  try {
    target = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find((t) => t.type === 'page');
  } catch {}
}
const ws = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((r) => (ws.onopen = r));
let id = 0;
const pending = new Map();
ws.onmessage = (e) => {
  const m = JSON.parse(e.data);
  if (m.id && pending.has(m.id)) pending.get(m.id)(m.result);
  // Console output and errors from the page and its windows (debugging).
  if (m.method === 'Runtime.consoleAPICalled') {
    console.log(`[console.${m.params.type}]`, m.params.args.map((a) => a.value ?? a.description ?? '').join(' ').slice(0, 400));
  }
  if (m.method === 'Runtime.exceptionThrown') {
    const d = m.params.exceptionDetails;
    console.log('[exception]', (d.exception?.description ?? d.text).slice(0, 600));
  }
  if (m.method === 'Log.entryAdded') console.log(`[log.${m.params.entry.level}]`, m.params.entry.text.slice(0, 300), m.params.entry.url ?? '');
};
const cmd = (method, params = {}) => new Promise((r) => { pending.set(++id, r); ws.send(JSON.stringify({ id, method, params })); });
await cmd('Page.enable');
await cmd('Runtime.enable');
// Headless pages are never "focused"; let focus() inside the page work.
await cmd('Emulation.setFocusEmulationEnabled', { enabled: true });
await cmd('Log.enable');
await cmd('Page.navigate', { url });
if (reloadAt) {
  await sleep(Number(reloadAt) * 1000);
  console.log('[reload]');
  await cmd('Page.reload');
}
await sleep(Number(wait) * 1000);
if (process.env.SHOT_WAIT_FOR) {
  const deadline = Date.now() + 60_000;
  let ready = false;
  while (!ready && Date.now() < deadline) {
    const result = await cmd('Runtime.evaluate', {expression: process.env.SHOT_WAIT_FOR, returnByValue:true});
    ready = result?.result?.value === true;
    if (!ready) await sleep(250);
  }
  if (!ready) { chrome.kill(); throw Error('Timed out waiting for page state'); }
}
// SHOT_KEYS='key:t,wait:2,text:hi,key:Enter': input to replay before the shot.
// Also click:x:y, move:x:y (mouse moves there), eval:expr, shot:path (a PNG now).
const KEYS = { Enter: [13, 'Enter', '\r'], Escape: [27, 'Escape', ''], t: [84, 'KeyT', 't'], o: [79, 'KeyO', 'o'] };
for (const step of (process.env.SHOT_KEYS ?? '').split(/,(?=(?:key|wait|text|eval|click|move|shot):)/).filter(Boolean)) {
  const [kind, arg] = [step.slice(0, step.indexOf(':')), step.slice(step.indexOf(':') + 1)];
  if (kind === 'wait') await sleep(Number(arg) * 1000);
  if (kind === 'text') await cmd('Input.insertText', { text: arg });
  if (kind === 'click') {
    const [x, y] = arg.split(':').map(Number);
    for (const type of ['mousePressed', 'mouseReleased']) {
      await cmd('Input.dispatchMouseEvent', { type, x, y, button: 'left', clickCount: 1 });
    }
  }
  if (kind === 'move') {
    const [x, y] = arg.split(':').map(Number);
    await cmd('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y });
  }
  if (kind === 'shot') {
    const shot = await cmd('Page.captureScreenshot', { format: 'png' });
    writeFileSync(arg, Buffer.from(shot.data, 'base64'));
  }
  if (kind === 'eval') {
    const r = await cmd('Runtime.evaluate', { expression: arg, returnByValue: true });
    console.log('[eval-step]', JSON.stringify(r.result?.value ?? r.result?.description));
  }
  if (kind === 'key') {
    const [code, name, text] = KEYS[arg] ?? [0, arg, ''];
    const base = { key: arg, code: name, windowsVirtualKeyCode: code, nativeVirtualKeyCode: code };
    await cmd('Input.dispatchKeyEvent', { type: 'keyDown', ...base, text });
    await cmd('Input.dispatchKeyEvent', { type: 'keyUp', ...base });
  }
  console.log('[input]', step);
}
await sleep(process.env.SHOT_KEYS ? 3000 : 0);
// SHOT_EVAL='expr': print a page expression's value before the screenshot.
if (process.env.SHOT_EVAL) {
  const r = await cmd('Runtime.evaluate', { expression: process.env.SHOT_EVAL, returnByValue: true });
  console.log('[eval]', JSON.stringify(r.result?.value ?? r.result?.description ?? r).slice(0, 2000));
}
const shot = await cmd('Page.captureScreenshot', { format: 'png' });
writeFileSync(out, Buffer.from(shot.data, 'base64'));
console.log(`saved ${out}`);
chrome.kill();
process.exit(0);
