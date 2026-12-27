import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { JSDOM } from 'jsdom';
import { SUPPORTED_LOCALES } from '../dist/i18n-locales.js';
import { SettingsOverlay } from '../dist/settings-overlay.js';

const read = path => readFileSync(new URL(path, import.meta.url), 'utf8');
const css = read('../src/flat-theme.css').replace(/\/\*[\s\S]*?\*\//g, '').replace(/url\("[^"]*"\)/g, '');
const flat = ':root[data-style="flat"]';

test('every rule of the flat sheet needs the flat style on the root element', () => {
  const selectors = [...css.matchAll(/([^{};]+)\{/g)].map(([, head]) => head.trim()).filter(head => !head.startsWith('@'));
  assert.ok(selectors.length > 300);
  for (const head of selectors)
    for (const selector of splitSelectors(head)) assert.ok(selector.startsWith(flat), selector);
  assert.doesNotMatch(css, /&|@scope|@import|@keyframes/);
});

test('the flat sheet comes last in all three builds', () => {
  for (const file of ['launcher-web/style.css', 'native-shell/style.css'])
    assert.ok(read('../dist/' + file).trimEnd().endsWith(read('../src/flat-theme.css').trimEnd()), file);
  assert.match(read('../src/game-styles.ts'), /inspector, flat\]/);
});

const launcher = ' body:is([data-launcher-mode="web"], [data-native-mode="launcher"])';
for (const [theme, scope] of [['dark'], ['light'], ['dark', launcher], ['light', launcher]]) {
  test(`flat ${theme}${scope ? ' launcher' : ''} keeps text and controls legible`, () => {
    const colors = palette(theme, scope);
    const atLeast = (ratio, color, surface) => {
      const value = contrast(colors[color] ?? color, colors[surface]);
      assert.ok(value >= ratio, `${theme} ${color} on ${surface}: ${value.toFixed(2)}`);
    };
    for (const surface of ['bg', 'bg-2', 'panel'])
      for (const text of ['fg', 'ink-2', 'muted', 'faint', 'accent', 'ok', 'warn', 'bad']) atLeast(4.5, text, surface);
    for (const surface of ['hover', 'sel', 'sel-hover', 'win-bar', 'win-strip', 'win-list', 'win-selected']) atLeast(4.5, 'fg', surface);
    for (const surface of ['hover', 'sel', 'win-bar', 'win-strip', 'win-selected']) atLeast(4.5, 'muted', surface);
    for (const surface of ['accent-2', 'accent-hover']) atLeast(4.5, '#ffffff', surface);
    atLeast(4.5, 'accent-ink', 'accent');
    atLeast(4.5, 'bg-2', 'bad');
    const dangerMatch = /:root\[data-style="flat"\]\s+\.dm-btn-danger\s*\{([^}]*)\}/.exec(css);
    assert.ok(dangerMatch, 'flat sheet must style resting .dm-btn-danger');
    const dangerBg = /background:\s*var\(--([\w-]+)\)/.exec(dangerMatch[1])?.[1] ?? 'sel';
    atLeast(4.5, 'bad', dangerBg);
    for (const surface of ['bg', 'bg-2', 'panel']) for (const control of ['edge', 'accent']) atLeast(3, control, surface);
  });
}

for (const theme of ['dark', 'light']) for (const art of ['#000000', '#ffffff']) {
  test(`flat ${theme} launcher stays legible over ${art} server art`, () => {
    const colors = palette(theme, launcher);
    const attribute = theme === 'light' ? '[data-theme="light"]' : '';
    const atLeast = (color, surface, name) => assert.ok(contrast(colors[color], surface) >= 4.5, `${color} on ${name}: ${contrast(colors[color], surface).toFixed(2)}`);
    const page = blend(colors.veil, art);
    const home = blend(css.split(`${flat}${attribute} .dm-launcher-root:has(.dm-lbody[data-tab="home"]) { --veil: `)[1].split(';')[0], art);
    for (const text of ['fg', 'ink-2', 'muted']) atLeast(text, page, 'page');
    for (const text of ['fg', 'ink-2']) atLeast(text, home, 'home');
    for (const surface of ['float', 'float-hover', 'float-selected']) {
      const card = blend(colors[surface], home);
      for (const text of ['fg', 'ink-2', 'muted', 'ok', 'bad']) atLeast(text, card, surface);
      atLeast('tag', blend(colors['tag-bg'], card), 'tag on ' + surface);
    }
  });
}

test('the pages put on the stored style before their first paint', () => {
  const web = style => ({ 'dmrun-themeStyle': style });
  const launcher = style => ({ 'dmrun-web-launcher:themeStyle': style });
  for (const [page, stored, search, expected] of [
    ['../index.html', web('flat'), '', 'flat'],
    ['../index.html', web('default'), '', undefined],
    ['../index.html', web('neon'), '', undefined],
    ['../index.html', {}, '', undefined],
    ['../index.html', web('flat'), '?replay=1', undefined],
    ['../src/launcher-web.html', launcher('"flat"'), '', 'flat'],
    ['../src/launcher-web.html', launcher('"neon"'), '', undefined],
    ['../src/launcher-web.html', {}, '', undefined],
    ['../src/launcher-web.html', {}, '?style=flat', 'flat'],
    ['../src/launcher-web.html', {}, '?theme=flat', undefined],
    ['../src/launcher-web.html', launcher('"flat"'), '?style=default', undefined],
    ['../src/launcher-web.html', launcher('"flat"'), '?theme=light', 'flat'],
  ]) {
    const { window } = new JSDOM(read(page), {
      url: 'https://game.example/' + search,
      runScripts: 'dangerously',
      beforeParse: win => { for (const [key, value] of Object.entries(stored)) win.localStorage.setItem(key, value); },
    });
    assert.equal(window.document.documentElement.dataset.style, expected, `${page} ${JSON.stringify(stored)} ${search}`);
    window.close();
  }
});

test('the style setting sits under the theme, applies at once and falls back to the default', t => {
  const { window } = new JSDOM('<!doctype html><html data-theme="dark"><body></body></html>', { url: 'https://game.example/' });
  const { document } = window;
  const patches = [];
  const overlay = new SettingsOverlay({ doc: document, mount: document.body, isNative: true, locale: 'en', callbacks: {
    onUpdateSettings: patch => patches.push(patch), onSetTelemetryStream() {}, onSaveSsoProviders() {}, onSaveDirectoryMirrors() {},
  } });
  t.after(() => { overlay.dispose(); window.close(); });
  overlay.open('general');
  const select = () => document.getElementById('dm-opt-theme-style');
  assert.ok(select().closest('label').previousElementSibling.classList.contains('dm-seg-group'));
  assert.deepEqual([...select().options].map(option => [option.value, option.textContent]), [['default', 'Default'], ['flat', 'Flat']]);
  assert.equal(select().value, 'default');

  select().value = 'flat';
  select().dispatchEvent(new window.Event('change', { bubbles: true }));
  assert.deepEqual(patches.at(-1), { themeStyle: 'flat' });
  assert.equal(document.documentElement.dataset.style, 'flat');

  for (const [state, style, attribute] of [
    [{ themeStyle: 'default' }, 'default', undefined], [{ theme_style: 'flat' }, 'flat', 'flat'], [{ themeMode: 'light' }, 'flat', 'flat'], [{ themeStyle: 'neon' }, 'default', undefined],
  ]) {
    overlay.applySettingsState(state);
    assert.equal(overlay.getState().themeStyle, style);
    assert.equal(document.documentElement.dataset.style, attribute);
  }
});

test('the style setting has its own texts in every language', t => {
  const { window } = new JSDOM('<!doctype html><html><body></body></html>', { url: 'https://game.example/' });
  t.after(() => window.close());
  const texts = SUPPORTED_LOCALES.map(({ code }) => {
    const overlay = new SettingsOverlay({ doc: window.document, mount: window.document.body, isNative: true, locale: code, callbacks: { onSetTelemetryStream() {} } });
    overlay.open('general');
    const row = window.document.getElementById('dm-opt-theme-style').closest('label');
    const text = [row.querySelector('span').textContent, ...[...row.querySelectorAll('option')].map(option => option.textContent)];
    overlay.dispose();
    return text;
  });
  assert.equal(texts.length, 7);
  assert.ok(texts.flat().every(Boolean));
  assert.equal(new Set(texts.map(text => text.join())).size, 7);
});

function splitSelectors(head) {
  const parts = [''];
  let depth = 0;
  for (const char of head) {
    if (char === '(') depth++;
    if (char === ')') depth--;
    if (char === ',' && !depth) parts.push('');
    else parts[parts.length - 1] += char;
  }
  return parts.map(part => part.trim());
}

function palette(theme, scope = '') {
  const values = selector => Object.fromEntries([...css.split(selector + ' {')[1].split('}')[0]
    .matchAll(/--([\w-]+):\s*(#[\da-f]{6}|rgb\([^)]*\));/g)].map(([, key, value]) => [key, value]));
  const light = flat + '[data-theme="light"]';
  return Object.assign({}, ...[flat, theme === 'light' && light, scope && flat + scope, theme === 'light' && scope && light + scope].filter(Boolean).map(values));
}

function blend(over, under) {
  const [r, g, b, alpha] = over.match(/[\d.]+/g).map(Number);
  return '#' + under.slice(1).match(/../g).map((hex, i) => Math.round([r, g, b][i] * alpha + parseInt(hex, 16) * (1 - alpha)).toString(16).padStart(2, '0')).join('');
}

function contrast(a, b) {
  const [low, high] = [luminance(a), luminance(b)].sort((x, y) => x - y);
  return (high + .05) / (low + .05);
}

function luminance(color) {
  const [r, g, b] = color.slice(1).match(/../g).map(hex => {
    const value = parseInt(hex, 16) / 255;
    return value <= .04045 ? value / 12.92 : ((value + .055) / 1.055) ** 2.4;
  });
  return r * .2126 + g * .7152 + b * .0722;
}
