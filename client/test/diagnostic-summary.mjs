import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { setImmediate as tick } from 'node:timers/promises';
import { JSDOM } from 'jsdom';
import { bindDiagnosticSummary, diagnosticSummary } from '../dist/diagnostic-summary.js';
import { SoundPlayer } from '../dist/sound.js';

const web = {
  client: 'web', connected: true, fullscreen: false, theme: 'dark', width: 791, density: 1.89732,
  uiScale: 1.15, scaling: 'pixel', resolution: 'auto-integer', preset: 'original',
  requested: 'webgpu', renderer: 'canvas', fallback: 'render_error',
  chatOwnedByGame: true, audio: 'interrupted', muted: true, background: 'mute',
  master: .142857, ambience: 0, music: 0, sfx: .7,
};

test('the report has a closed vocabulary and never serializes raw input, identifiers or precise values', () => {
  const raw = 'SECRET\nhttps://example.invalid/player?id=1234\n/tmp/secret\nGPU 6543';
  const untrusted = Object.fromEntries(Object.keys(web).map(k => [k, raw]));
  Object.defineProperty(untrusted, 'playerName', { enumerable: true, get() { throw new Error('private'); } });
  assert.doesNotMatch(diagnosticSummary(untrusted), /SECRET|player|secret|GPU|example|tmp|6543|1234/);
  const object = { toString: () => { throw new Error('do not coerce'); } };
  const malformed = Object.fromEntries(Object.keys(web).map(k => [k, object]));
  assert.doesNotThrow(() => diagnosticSummary(malformed));
  assert.equal(diagnosticSummary({ ...web, error: raw, ua: raw, address: raw, driver: raw, locale: raw }), [
    'DMRun client diagnostics v1',
    'client=web connected=yes',
    'mode=windowed theme=dark',
    'layout=compact density=high',
    'ui-scale~115% map=pixel',
    'resolution~auto-integer quality=original',
    'renderer=canvas requested=webgpu',
    'fallback=render_error',
    'game-chat-input=yes',
    'audio-context=interrupted',
    'muted=yes background=mute',
    'master=nonzero music=zero',
    'sfx=nonzero ambience=zero',
  ].join('\n'));
  assert.match(diagnosticSummary({ ...web, requested: 'auto', fallback: 'software_webgl' }),
    /renderer=canvas requested=auto\nfallback=software_webgl\n/);
  const native = { ...web, client: 'native', renderer: 'DX12', resolution: .754, preset: 'crisp_pixel',
    audio: 'Audio output unavailable (retry pending)', fullscreen: true };
  const report = diagnosticSummary(native);
  assert.match(report, /mode=fullscreen/);
  assert.match(report, /resolution~75% quality=crisp_pixel/);
  assert.match(report, /renderer=DX12/);
  assert.match(diagnosticSummary({ ...native, uiScale: Math.fround(1.15), resolution: .5 }), /ui-scale~115% map=pixel\nresolution~50%/);
  assert.match(report, /audio-backend=unavailable/);
  assert.doesNotMatch(report, /791|89732|754|142857|fallback|webgpu|error/);
  for (const message of ['Rodio', 'Rodio + Symphonia + ProTracker MOD (3A Spatial DSP)']) {
    assert.match(diagnosticSummary({ ...native, audio: message }), /audio-backend=rodio/);
  }
  assert.match(diagnosticSummary({ ...native, renderer: 'Vulkan ' + raw, audio: 'Rodio ' + raw }),
    /renderer=unknown\ngame-chat-input=yes\naudio-backend=unknown/);
  const player = new SoundPlayer(() => { throw new Error('no resources'); });
  assert.equal(player.outputState, 'idle');
});

for (const file of ['index.html', 'src/native-shell.html']) {
  test(file + ' previews first, copies exactly the approved snapshot and isolates late responses', async t => {
    const html = readFileSync(new URL('../' + file, import.meta.url), 'utf8');
    const { window } = new JSDOM(html);
    t.after(() => window.close());
    const doc = window.document;
    const dialog = doc.querySelector('#controls-help');
    const get = id => doc.querySelector('#diagnostic-' + id);
    const field = get('text');
    let reads = 0, finish;
    const writes = [];
    const clipboard = { writeText(value) {
      writes.push(value);
      return new Promise(resolve => { finish = resolve; });
    } };
    Object.defineProperty(window.navigator, 'clipboard', { configurable: true, value: clipboard });
    const reset = bindDiagnosticSummary(dialog, () => ({ ...web, muted: ++reads === 1 }));
    get('open').click();
    assert.equal(reads, 0);
    dialog.open = true;
    get('copy').click();
    get('open').click();
    assert.equal(reads, 1);
    assert.equal(field.readOnly, true);
    assert.equal(field.value, diagnosticSummary(web));
    assert.equal(doc.activeElement, field);
    assert.equal(writes.length, 0);
    get('cancel').click();
    assert.equal(doc.activeElement, get('open'));
    assert.equal(field.value, '');
    assert.equal(writes.length, 0);
    get('open').click();
    const approved = field.value;
    assert.match(approved, /muted=no/);
    field.value = 'unexpected DOM change';
    get('copy').click();
    get('copy').click();
    assert.equal(reads, 2);
    assert.deepEqual(writes, [approved]);
    assert.equal(get('copy').disabled, true);
    reset();
    get('open').click();
    finish();
    await tick();
    assert.equal(get('copied').hidden, true);
    assert.equal(get('copy').disabled, false);
    get('copy').click();
    finish();
    await tick();
    assert.equal(get('copied').hidden, false);
    reset();
    assert.equal(get('copied').hidden, true);
    for (const api of [undefined, { writeText: async () => { throw new Error('SECRET'); } }]) {
      Object.defineProperty(window.navigator, 'clipboard', { value: api });
      get('open').click();
      get('copy').click();
      await tick();
      assert.equal(get('manual').hidden, false);
      assert.equal(doc.activeElement, field);
      assert.equal(field.selectionStart, 0);
      assert.equal(field.selectionEnd, field.value.length);
      assert.doesNotMatch(dialog.textContent, /SECRET/);
      dialog.open = false;
      dialog.dispatchEvent(new window.Event('close'));
      assert.equal(field.value, '');
      dialog.open = true;
    }
  });
}
