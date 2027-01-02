import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { JSDOM } from 'jsdom';
import {
  LAUNCHER_COPY,
  LauncherApp,
  NativeLauncherAdapter,
  WebLauncherAdapter,
  bootWebLauncher,
  buildDmrunProtocolUrl,
  buildDmrunStudioProtocolUrl,
  buildReleaseManifestUrls,
  buildStudioRemoteUrl,
  canonicalSsoDomainKey,
  classifyReleaseArtifact,
  decodeHubPassportSummary,
  defaultHeroStationArtUrl,
  deriveHubApiOrigins,
  detectUserOs,
  isLegacyDefaultLocalFavorite,
  isLocalHostAddress,
  linkLook,
  matchSsoProviders,
  normalizeBannerUrls,
  normalizeHttpBase,
  orderReleaseArtifacts,
  resolveHeroArtUrl,
  resolveHeroArtUrls,
  resolveHeroImageFit,
  resolveServerWebUrl,
  safeImageUrl,
  usableStationAddress,
} from '../dist/launcher-app.js';
import { SUPPORTED_LOCALES } from '../dist/i18n-locales.js';
import { ICONS } from '../dist/launcher-icons.js';
import { buildStations, normalizeCodebase } from '../dist/launcher-stations.js';
import { renderMarkdownInto, selectLocalizedReleaseNotes } from '../dist/markdown-lite.js';
import { SettingsOverlay } from '../dist/settings-overlay.js';

const testDir = dirname(fileURLToPath(import.meta.url));
const clientDir = resolve(testDir, '..');

function setupDom(t) {
  globalThis.__DMRUN_LAUNCHER_NO_AUTO_BOOT__ = true;
  const dom = new JSDOM('<!doctype html><html lang="zh-Hans" data-theme="dark"><body><div id="mount"></div><div id="settings"></div></body></html>', {
    url: 'https://dmrun.org/',
    pretendToBeVisual: true,
  });
  const { window } = dom;
  const { document } = window;
  const origCreate = document.createElement.bind(document);
  const sparkOps = [];
  document.createElement = (tag, opts) => {
    const el = origCreate(tag, opts);
    if (String(tag).toLowerCase() === 'canvas') {
      el.getContext = () => ({
        clearRect: () => sparkOps.push('clear'),
        beginPath: () => {},
        moveTo: (x, y) => sparkOps.push(['M', x, y]),
        lineTo: (x, y) => sparkOps.push(['L', x, y]),
        stroke: () => sparkOps.push('stroke'),
        strokeStyle: '',
        lineWidth: 1,
      });
    }
    return el;
  };
  const saved = [];
  for (const [k, v] of Object.entries({
    window,
    document,
    HTMLElement: window.HTMLElement,
    Element: window.Element,
    KeyboardEvent: window.KeyboardEvent,
    MouseEvent: window.MouseEvent,
    AbortController: window.AbortController,
    localStorage: window.localStorage,
  })) {
    saved.push([k, Object.getOwnPropertyDescriptor(globalThis, k)]);
    Object.defineProperty(globalThis, k, { configurable: true, writable: true, value: v });
  }
  t.after(() => {
    dom.window.close();
    for (const [k, desc] of saved.reverse()) {
      if (desc) Object.defineProperty(globalThis, k, desc);
      else delete globalThis[k];
    }
  });
  return { dom, window, document, sparkOps };
}

test('Web, launcher and native shell share legible light and dark theme tokens', () => {
  const tokensCss = readFileSync(resolve(clientDir, 'src/theme-tokens.css'), 'utf8');
  const indexHtml = readFileSync(resolve(clientDir, 'index.html'), 'utf8');
  const launcherCss = readFileSync(resolve(clientDir, 'src/launcher-app.css'), 'utf8');
  const settingsCss = readFileSync(resolve(clientDir, 'src/settings-overlay.css'), 'utf8');
  const nativeCss = readFileSync(resolve(clientDir, 'src/native-shell.css'), 'utf8');
  const webHtml = readFileSync(resolve(clientDir, 'src/launcher-web.html'), 'utf8');
  const palette = (text, theme) => {
    const rule = text.split(':root[data-theme="' + theme + '"] {')[1].split('}')[0];
    return Object.fromEntries([...rule.matchAll(/--([\w-]+):\s*([^;]+);/g)].map(([, key, value]) => [key, value]));
  };
  const luminance = color => {
    assert.match(color, /^#[\da-f]{6}$/i);
    const [r, g, b] = color.slice(1).match(/../g).map(hex => {
      const value = parseInt(hex, 16) / 255;
      return value <= .04045 ? value / 12.92 : ((value + .055) / 1.055) ** 2.4;
    });
    return r * .2126 + g * .7152 + b * .0722;
  };
  for (const [theme, bg, accent] of [['dark', '#2a2a2a', '#8fb4ff'], ['light', '#dedede', '#2459bd']]) {
    const tokens = palette(tokensCss, theme);
    const styles = readFileSync(resolve(clientDir, 'src/game-styles.ts'), 'utf8');
    assert.match(styles, /import tokens from '.\/theme-tokens.css'/);
    assert.match(readFileSync(resolve(clientDir, 'src/entry.ts'), 'utf8'), /game-styles/);
    assert.doesNotMatch(indexHtml, /--(?:bg|panel|fg|accent|muted):/);
    assert.equal(tokens.bg, bg);
    assert.equal(tokens.accent, accent);
    assert.equal(tokens.cyan, accent);
    assert.equal(tokens['accent-2'], theme === 'dark' ? '#2b67d5' : '#2459bd');
    assert.equal(tokens['accent-hover'], theme === 'dark' ? '#2459bd' : '#1d4ca5');
    assert.equal(tokens['accent-strong'], tokens['accent-hover']);
    assert.equal(tokens['accent-rgb'], theme === 'dark' ? '43 103 213' : '36 89 189');
    assert.ok(Object.keys(tokens).length >= 25);
    const contrast = (a, b) => {
      const l1 = luminance(tokens[a] ?? a), l2 = luminance(tokens[b] ?? b);
      assert.ok((Math.max(l1, l2) + .05) / (Math.min(l1, l2) + .05) >= 4.5, theme + ' ' + a + ' on ' + b);
    };
    for (const key of ['fg', 'muted', 'faint', 'accent', 'ok', 'warn', 'bad']) {
      for (const surface of ['bg', 'bg-2', 'panel']) contrast(key, surface);
    }
    contrast('accent-ink', 'accent');
    contrast('#ffffff', 'accent-2');
    contrast('#ffffff', 'accent-hover');
  }
  assert.doesNotMatch(launcherCss, /--(?:bg|panel|fg|accent|muted):/, 'keep the shared palette in theme-tokens.css');
  // Zero purple tones anywhere across Launcher, Settings, Native Shell, or Web Client.
  for (const [name, text] of [
    ['theme-tokens.css', tokensCss],
    ['index.html', indexHtml],
    ['launcher-app.css', launcherCss],
    ['settings-overlay.css', settingsCss],
    ['native-shell.css', nativeCss],
    ['launcher-web.html', webHtml],
  ]) {
    assert.doesNotMatch(text, /#b9a6ff|#674bc4|#8e75f5|#c8b4ff|#9b7ff2|#0e0c16|#1b1728/i, `${name} must not contain purple tones`);
  }
  // Download card must use vertical flex column layout + CSS grid buttons (never squished 2-col grid).
  assert.match(launcherCss, /\.dm-download-card\s*\{[^}]*display:\s*flex;[^}]*flex-direction:\s*column/);
  assert.match(launcherCss, /\.dm-download-links\s*\{[^}]*display:\s*grid;[^}]*minmax\(220px,\s*1fr\)/);
  assert.match(indexHtml, /:root\[data-theme="light"\]/);
  assert.doesNotMatch(indexHtml, /<link\s+rel="stylesheet"/i, 'index.html must stay self-contained single-file HTML');
});

test('favicons, login and titlebar marks match the World Stack master', () => {
  const read = path => readFileSync(resolve(clientDir, path), 'utf8');
  const master = JSDOM.fragment(read('src/brand/dmrun-icon.svg')).querySelector('svg');
  assert.equal(master.querySelector('title').textContent, 'DMRun · World Stack');
  const shapes = svg => Array.from(svg.querySelectorAll('rect, path'), node => node.outerHTML);
  const paths = svg => Array.from(svg.querySelectorAll('path'), node => node.getAttribute('d'));
  const checkBoxed = (svg, source) => {
    assert.equal(svg.getAttribute('viewBox'), '0 0 1024 1024', source);
    assert.deepEqual(shapes(svg), shapes(master), source);
  };
  const checkBare = (svg, source) => {
    assert.equal(svg.getAttribute('viewBox'), '144 132 736 756', source);
    assert.equal(svg.querySelectorAll('rect').length, 0, `${source} bare topbar mark must have no outer tile`);
    assert.deepEqual(paths(svg), paths(master), source);
    const fills = Array.from(svg.querySelectorAll('path'), node => node.getAttribute('fill'));
    assert.deepEqual(fills, [
      'var(--brand-bot, #5c6068)',
      'var(--brand-mid, #828791)',
      'var(--brand-upper, #d4d9e1)',
      'var(--brand-top, #6fa0ff)',
    ], source);
  };
  {
    const doc = JSDOM.fragment(read('index.html'));
    const favicon = doc.querySelector('link[rel="icon"][type="image/svg+xml"]').getAttribute('href');
    assert.match(favicon, /^data:image\/svg\+xml,/);
    const svg = decodeURIComponent(favicon.slice(favicon.indexOf(',') + 1));
    checkBoxed(JSDOM.fragment(svg).querySelector('svg'), 'index.html');
    assert.equal(doc.querySelector('.wordmark').textContent.trim(), 'DMRun');
    checkBare(doc.querySelector('.wordmark svg'), 'login');
  }
  {
    // Launcher Web uses crawlable HTTPS favicon URLs (/favicon.ico + /brand/dmrun-icon.svg + PNGs) for Search engines.
    const doc = JSDOM.fragment(read('src/launcher-web.html'));
    assert.equal(doc.querySelector('link[rel="icon"][href="/favicon.ico"]')?.getAttribute('href'), '/favicon.ico');
    assert.equal(doc.querySelector('link[rel="icon"][type="image/svg+xml"]')?.getAttribute('href'), '/brand/dmrun-icon.svg');
    assert.equal(doc.querySelector('link[rel="icon"][sizes="48x48"]')?.getAttribute('href'), '/brand/dmrun-icon-48.png');
    assert.equal(doc.querySelector('link[rel="canonical"]')?.getAttribute('href'), 'https://dmrun.org/');
    checkBoxed(JSDOM.fragment(read('dist/launcher-web/brand/dmrun-icon.svg')).querySelector('svg'), 'dist/launcher-web/brand/dmrun-icon.svg');
  }
  checkBare(JSDOM.fragment(read('src/native-shell.html')).querySelector('#game-titlebar .gtb-mark'), 'native');
  checkBare(JSDOM.fragment(ICONS.orbit).querySelector('svg'), 'launcher');
});

test('zero hardcoded community SSO branding in core launcher, settings, shell, and auth modules', () => {
  const files = [
    'src/launcher-app.ts',
    'src/settings-overlay.ts',
    'src/auth.ts',
    'src/native-shell.ts',
    'src/native-shell.html',
    'src/launcher-web.html',
  ];
  for (const rel of files) {
    const content = readFileSync(resolve(clientDir, rel), 'utf8');
    assert.doesNotMatch(content, /https?:\/\/(?!127\.0\.0\.1\b)\d{1,3}(?:\.\d{1,3}){3}/i, `${rel} must not hardcode public IP server endpoints`);
  }
  const authTs = readFileSync(resolve(clientDir, 'src/auth.ts'), 'utf8');
  assert.doesNotMatch(authTs, /反馈中心/, 'auth.ts must interpolate {provider} instead of hardcoding 反馈中心');
});

test('URL normalization, dmrun:// builder, safeImageUrl, and dynamic SSO provider matching', () => {
  assert.equal(normalizeHttpBase('station.example.org/'), 'https://station.example.org');
  assert.equal(normalizeHttpBase('127.0.0.1:8380/'), 'http://127.0.0.1:8380');
  assert.equal(normalizeHttpBase('wss://game.example.org/play/'), 'https://game.example.org/play');
  assert.equal(normalizeHttpBase('dmrun://connect?url=https%3A%2F%2Fstation.example.org'), 'https://station.example.org');
  assert.equal(normalizeHttpBase('byond://1.2.3.4:1337/'), 'byond://1.2.3.4:1337');

  assert.equal(
    buildDmrunProtocolUrl('https://station.example.org', 'Alpha'),
    'dmrun://connect?url=https%3A%2F%2Fstation.example.org&title=Alpha',
  );
  assert.equal(buildDmrunStudioProtocolUrl('dmi'), 'dmrun://studio?tool=dmi');
  assert.equal(buildDmrunStudioProtocolUrl('world'), 'dmrun://studio?tool=world');
  assert.equal(buildStudioRemoteUrl('http://127.0.0.1:8394', 'world'), 'http://127.0.0.1:8394/?tool=world#atelier');
  assert.equal(buildDmrunStudioProtocolUrl('developer'), 'dmrun://studio?tool=dev');
  assert.equal(
    buildStudioRemoteUrl('http://127.0.0.1:8394/', 'gags'),
    'http://127.0.0.1:8394/?persona=gags#atelier',
  );
  assert.equal(
    buildStudioRemoteUrl('https://studio.example.org', 'developer', 'tok123'),
    'https://studio.example.org/?persona=dev&token=tok123#developer',
  );
  assert.equal(safeImageUrl('https://cdn.example/banner.png'), 'https://cdn.example/banner.png');
  assert.equal(safeImageUrl('javascript:alert(1)'), '');

  const providers = [
    { id: 'cn-hub', label: '社区通行证', kind: 'server_handoff', entryUrl: 'https://auth.cn/sso', serverMatch: ['*.cn.example'], allowedOrigins: [] },
    { id: 'global', label: 'Global SSO', kind: 'oauth2_pkce', entryUrl: 'https://auth.global/sso', serverMatch: ['*'], allowedOrigins: [] },
  ];
  assert.deepEqual(
    matchSsoProviders('https://alpha.cn.example', providers).map((p) => p.id),
    ['cn-hub', 'global'],
  );
  assert.deepEqual(
    matchSsoProviders('https://eu.other.org', providers).map((p) => p.id),
    ['global'],
  );

  // resolveServerWebUrl: explicit webUrl > http(s) address > null for byond://-only.
  assert.equal(resolveServerWebUrl('https://station.example.org/play/'), 'https://station.example.org/play/');
  assert.equal(resolveServerWebUrl('byond://1.2.3.4:1337', 'https://play.example.org/'), 'https://play.example.org/');
  assert.equal(resolveServerWebUrl('byond://1.2.3.4:1337'), null);

  // detectUserOs across Windows, Debian/Ubuntu, Fedora/RHEL, and generic Linux/NixOS/Arch.
  assert.equal(detectUserOs({ userAgentDataPlatform: 'Windows', userAgent: 'Mozilla/5.0 (Windows NT 10.0; Win64; x64)' }), 'windows');
  assert.equal(detectUserOs({ userAgentDataPlatform: 'Linux', userAgent: 'Mozilla/5.0 (X11; Ubuntu; Linux x86_64; rv:130.0)' }), 'linux-deb');
  assert.equal(detectUserOs({ userAgent: 'Mozilla/5.0 (X11; Linux x86_64) Debian/12' }), 'linux-deb');
  assert.equal(detectUserOs({ userAgent: 'Mozilla/5.0 (X11; Linux x86_64) LinuxMint/22' }), 'linux-deb');
  assert.equal(detectUserOs({ userAgent: 'Mozilla/5.0 (X11; Fedora; Linux x86_64; rv:130.0)' }), 'linux-rpm');
  assert.equal(detectUserOs({ userAgent: 'Mozilla/5.0 (X11; Linux x86_64) openSUSE/15.6' }), 'linux-rpm');
  assert.equal(detectUserOs({ userAgentDataPlatform: 'Linux', userAgent: 'Mozilla/5.0 (X11; Linux x86_64) Chrome/131.0' }), 'linux');

  // orderReleaseArtifacts: overrides GitHub's random alphabetical order with detected OS primary FIRST + fixed order!
  const unsortedGitHub = [
    { os: 'linux', label: 'Fedora', filename: 'dmrun-client-0.1.0-1.x86_64.rpm', url: 'https://dmrun.org/releases/dmrun-client-0.1.0-1.x86_64.rpm' },
    { os: 'linux', label: 'Debian', filename: 'dmrun-client_0.1.0_amd64.deb', url: 'https://dmrun.org/releases/dmrun-client_0.1.0_amd64.deb' },
    { os: 'linux', label: 'Tar', filename: 'dmrun-client-linux-x86_64.tar.gz', url: 'https://dmrun.org/releases/dmrun-client-linux-x86_64.tar.gz' },
    { os: 'linux', label: 'Run', filename: 'dmrun-client-linux-x86_64-installer.run', url: 'https://dmrun.org/releases/dmrun-client-linux-x86_64-installer.run' },
    { os: 'windows', label: 'Zip', filename: 'dmrun-client-windows-x86_64.zip', url: 'https://dmrun.org/releases/dmrun-client-windows-x86_64.zip' },
    { os: 'windows', label: 'Exe', filename: 'DMRun-Client-Setup-x86_64.exe', url: 'https://dmrun.org/releases/DMRun-Client-Setup-x86_64.exe' },
  ];
  assert.equal(classifyReleaseArtifact(unsortedGitHub[5]), 'win-exe');
  assert.deepEqual(
    orderReleaseArtifacts(unsortedGitHub, 'windows').map((a) => [a.kind, a.recommended]),
    [
      ['win-exe', true],
      ['win-zip', false],
      ['linux-run', false],
      ['linux-deb', false],
      ['linux-rpm', false],
      ['linux-targz', false],
    ],
  );
  assert.deepEqual(
    orderReleaseArtifacts(unsortedGitHub, 'linux-deb').map((a) => [a.kind, a.recommended]),
    [
      ['linux-deb', true],
      ['win-exe', false],
      ['win-zip', false],
      ['linux-run', false],
      ['linux-rpm', false],
      ['linux-targz', false],
    ],
  );
  assert.deepEqual(
    orderReleaseArtifacts(unsortedGitHub, 'linux-rpm').map((a) => [a.kind, a.recommended]),
    [
      ['linux-rpm', true],
      ['win-exe', false],
      ['win-zip', false],
      ['linux-run', false],
      ['linux-deb', false],
      ['linux-targz', false],
    ],
  );
  assert.deepEqual(
    orderReleaseArtifacts(unsortedGitHub, 'linux').map((a) => [a.kind, a.recommended]),
    [
      ['linux-run', true],
      ['win-exe', false],
      ['win-zip', false],
      ['linux-deb', false],
      ['linux-rpm', false],
      ['linux-targz', false],
    ],
  );
});

test('Native mode: 3-tab IA, frameless window buttons, Sites inline Direct Connect, Workshop Local/Host/Studio, Auth SSO & logout/cancel, Ctrl+K', (t) => {
  const { window, document } = setupDom(t);
  const sent = [];
  const adapter = new NativeLauncherAdapter((msg) => sent.push(msg));
  const settings = new SettingsOverlay({
    doc: document,
    mount: document.getElementById('settings'),
    isNative: true,
    callbacks: {
      onUpdateSettings: (patch) => sent.push({ t: 'native_action', action: 'update_settings', payload: patch }),
      onSetTelemetryStream: (enabled) => sent.push({ t: 'native_action', action: 'set_telemetry_stream', payload: { enabled } }),
      onSaveSsoProviders: (providers) => sent.push({ t: 'native_action', action: 'save_sso_providers', payload: { providers } }),
      onSaveDirectoryMirrors: (mirrors) => sent.push({ t: 'native_action', action: 'save_directory_mirrors', payload: { mirrors } }),
    },
  });
  document.body.dataset.nativeMode = 'launcher';
  const app = new LauncherApp({
    doc: document,
    mount: document.getElementById('mount'),
    adapter,
    settingsOverlay: settings,
    locale: 'zh-Hans',
  });
  t.after(() => {
    app.dispose();
    settings.dispose();
  });

  // Three nav tabs in desktop mode: unified home (directory), studio, replays (Local Worlds & Operator Console live inside Workshop).
  const navTabs = [...document.querySelectorAll('[data-launcher-tab]')].map((b) => b.dataset.launcherTab);
  assert.deepEqual(navTabs, ['home', 'studio', 'replays']);

  // Native mode exposes frameless window buttons + drag strip (requiring >=4px drag with LMB held).
  sent.length = 0;
  const dragRegion = document.querySelector('[data-drag-region="true"]');
  // Single click without drag must NOT trigger window_drag.
  dragRegion.dispatchEvent(new window.MouseEvent('mousedown', { button: 0, buttons: 1, clientX: 50, clientY: 12, bubbles: true }));
  window.dispatchEvent(new window.MouseEvent('mouseup', { button: 0, buttons: 0, clientX: 51, clientY: 12, bubbles: true }));
  assert.deepEqual(sent.map((m) => m.action), []);
  // Real drag >= 4px with LMB held triggers window_drag once.
  dragRegion.dispatchEvent(new window.MouseEvent('mousedown', { button: 0, buttons: 1, clientX: 50, clientY: 12, bubbles: true }));
  window.dispatchEvent(new window.MouseEvent('mousemove', { button: 0, buttons: 1, clientX: 56, clientY: 12, bubbles: true }));
  window.dispatchEvent(new window.MouseEvent('mouseup', { button: 0, buttons: 0, clientX: 56, clientY: 12, bubbles: true }));
  document.getElementById('dm-win-min').click();
  document.getElementById('dm-win-max').click();
  document.getElementById('dm-win-close').click();
  assert.deepEqual(
    sent.map((m) => m.action),
    ['window_drag', 'window_minimize', 'window_toggle_maximize', 'window_close'],
  );

  // Theme button opens 3-state popover (Follow System / Light / Dark) with distinct icons.
  const themeBtnDark = document.getElementById('dm-lbar-theme');
  const settingsBtn = document.getElementById('dm-lbar-settings');
  assert.equal(themeBtnDark.dataset.themeIcon, 'moon');
  assert.notEqual(themeBtnDark.innerHTML, settingsBtn.innerHTML);
  assert.equal(settingsBtn.querySelectorAll('circle').length, 3, 'settings icon must be 3-knob horizontal sliders');
  themeBtnDark.click();
  const themeMenu = document.getElementById('dm-theme-menu');
  assert.ok(themeMenu, 'clicking #dm-lbar-theme must open 3-state theme popover');
  assert.deepEqual(
    [...themeMenu.querySelectorAll('[data-theme-option]')].map((el) => el.dataset.themeOption),
    ['system', 'light', 'dark'],
  );
  themeMenu.querySelector('[data-theme-option="light"]').click();
  assert.equal(document.documentElement.dataset.theme, 'light');
  assert.equal(document.getElementById('dm-lbar-theme').dataset.themeIcon, 'sun');
  assert.equal(document.getElementById('dm-theme-menu'), null);
  assert.notEqual(document.getElementById('dm-lbar-theme').innerHTML, document.getElementById('dm-lbar-settings').innerHTML);
  document.getElementById('dm-lbar-theme').click();
  document.querySelector('#dm-theme-menu [data-theme-option="system"]').click();
  assert.equal(document.getElementById('dm-lbar-theme').dataset.themeIcon, 'system');
  document.getElementById('dm-lbar-theme').click();
  document.querySelector('#dm-theme-menu [data-theme-option="dark"]').click();
  assert.equal(document.documentElement.dataset.theme, 'dark');

  // Theme popover stays focused on light/dark/system mode; interface is unified on Flat.
  document.getElementById('dm-lbar-theme').click();
  assert.equal(document.querySelectorAll('#dm-theme-menu [data-style-option]').length, 0);
  assert.equal(document.documentElement.dataset.style, 'flat');
  document.getElementById('dm-lbar-theme').click();

  // Feed launcher_state + custom SSO provider.
  app.applySettingsState({
    themeMode: 'dark',
    locale: 'zh-Hans',
    directoryMirrors: ['https://mirror.example.org/api/v1/servers', 'https://dmrun.org/api/v1/servers'],
    ssoProviders: [{
      id: 'custom-sso',
      label: '星际社区认证',
      labelEn: 'Star Community SSO',
      kind: 'server_handoff',
      entryUrl: 'https://sso.star.example/start',
      loginUrl: 'https://sso.star.example/login',
      serverMatch: ['*.star.example'],
      allowedOrigins: [],
    }],
  });
  app.applyLauncherState({
    t: 'launcher_state',
    version: '1.0.0',
    favorites: [{ name: 'Star One', address: 'https://s1.star.example', description: 'RP Station', featured: true }],
    recentAddresses: ['https://recent.example'],
    directory: {
      loading: false,
      activeMirror: 'https://mirror.example.org/api/v1/servers',
      error: null,
      servers: [
        { id: 'pub-1', name: 'Public Deck', address: 'https://pub.example', tagline: 'Open world', players: 19, maxPlayers: 80, online: true, codebase: 'tgstation', tags: ['RP'] },
      ],
      discoveredMirrors: [],
    },
    probes: {
      'https://s1.star.example': {
        online: true,
        players: 35,
        rttMs: 22,
        authConfig: {
          mode: 'email',
          pubkeyAuth: true,
          sso: { enabled: true, label: '站内通行证', entryUrl: 'https://s1.star.example/sso' },
        },
      },
    },
    sessions: {},
    localIdentityFingerprint: 'ed25519:abcd1234',
    local: {
      dir: '/games',
      entries: [
        { name: 'subdir', path: '/games/subdir', isDir: true },
        { name: 'world.dme', path: '/games/world.dme', isDir: false },
      ],
      error: null,
      runningDme: null,
    },
    studio: {
      workspace: '/games/ws',
      remoteUrl: '',
      remoteTokenSet: false,
      detectedWorkspaces: [{ label: 'ws', path: '/games/ws', hasDme: true }],
      assetCounts: { dmi: 120, dmm: 14, dme: 1, gags: 8 },
      engineAvailable: true,
      enginePath: '/opt/dmrun',
      studioDistAvailable: true,
      vscodeExtPath: '/opt/dmrun/vscode',
      fleet: {
        remote: false,
        loading: false,
        error: null,
        instances: [{ name: 'main-01', state: 'running', online: true, branch: 'master', commit: '12345678', players: 12, httpPort: 8380, connectUrl: 'http://127.0.0.1:8380' }],
      },
    },
  });

  // Unified Home (and legacy 'sites' alias): inline Direct Connect bar + station grid on Home.
  app.selectTab('sites');
  assert.equal(app.getTab(), 'home');
  assert.equal(document.getElementById('dm-station-ribbon'), null);
  const directIn = document.getElementById('dm-direct-input');
  assert.ok(directIn);
  directIn.value = 'https://custom.example';
  directIn.dispatchEvent(new window.Event('input'));
  sent.length = 0;
  document.getElementById('dm-direct-probe').click();
  document.getElementById('dm-direct-go').click();
  assert.deepEqual(
    sent.map((m) => [m.action, m.payload?.address]),
    [['launcher_probe_server', 'https://custom.example'], ['launcher_launch_game', 'https://custom.example']],
  );

  // The builder is distinct from the existing read-only DMM inspector.
  app.selectTab('studio');
  assert.match(document.getElementById('dm-studio-header').textContent, /\.dmi 120/);
  assert.ok(document.querySelector('[data-studio-open-card="local"]'));
  assert.ok(document.querySelector('[data-studio-open-card="host"]'));

  assert.equal(document.querySelector('[data-studio-card]').dataset.studioCard, 'world');
  assert.ok(document.querySelector('button[data-studio-persona="dmm"]'));
  sent.length = 0;
  document.querySelector('button[data-studio-persona="world"]').click();
  const request = sent.find(m => m.action === 'launcher_open_studio').payload;
  assert.equal(request.persona, 'world');
  assert.equal(request.remote, false);
  app.openEmbeddedStudio({
    url: 'http://127.0.0.1:41234/studio-proxy/?persona=atelier-world&tool=world#atelier',
    rawUrl: 'http://127.0.0.1:8394/?token=example&tool=world&dmrun_tok=loopback#atelier',
    persona: 'atelier-world',
  });
  assert.equal(app.getEmbeddedStudio().persona, 'world');
  assert.equal(document.getElementById('dm-studio-embed-badge').textContent, '世界建造');
  document.getElementById('dm-studio-world-browser').click();
  assert.deepEqual(sent.at(-1), { t: 'open_external', url: 'http://127.0.0.1:8394/?tool=world#atelier' });
  document.getElementById('dm-studio-embed-back').click();
  assert.equal(document.activeElement.dataset.studioPersona, 'world');

  // Open Local Worlds sub-view inside Workshop and navigate back.
  document.querySelector('[data-studio-open-card="local"]').click();
  assert.ok(document.getElementById('dm-host-local'));
  assert.match(document.getElementById('dm-host-local').textContent, /world\.dme/);
  const definesIn = document.getElementById('dm-local-defines');
  const pickDme = document.getElementById('dm-local-dme-pick');
  const runDme = document.querySelector('#dm-host-local .dm-file-list .dm-btn-primary');
  pickDme.click();
  assert.equal(sent.at(-1).action, 'launcher_pick_path');
  assert.equal(sent.at(-1).payload.defines, undefined);
  definesIn.value = '  CBT   DEBUG=1  ';
  definesIn.dispatchEvent(new window.Event('input'));
  pickDme.click();
  const localOpts = { port: 8380, lenient: true, defines: ['CBT', 'DEBUG=1'] };
  assert.deepEqual(sent.at(-1).payload, {
    target: 'local_dme', kind: 'dme', initialDir: '/games', ...localOpts,
  });
  runDme.click();
  assert.equal(sent.at(-1).action, 'launcher_run_local_dme');
  assert.deepEqual(sent.at(-1).payload, { dmePath: '/games/world.dme', ...localOpts });
  definesIn.value = '   ';
  definesIn.dispatchEvent(new window.Event('input'));
  runDme.click();
  assert.equal(sent.at(-1).payload.defines, undefined);
  document.getElementById('dm-studio-subview-back').click();
  assert.equal(app.getStudioSubView(), 'hub');
  assert.ok(document.querySelector('[data-studio-open-card="host"]'));

  // Open Operator Console sub-view inside Workshop, launch operator, and navigate back.
  document.querySelector('[data-studio-open-card="host"]').click();
  assert.ok(document.getElementById('dm-host-fleet'));
  assert.match(document.getElementById('dm-host-fleet').textContent, /main-01/);
  sent.length = 0;
  document.getElementById('dm-open-operator').click();
  assert.equal(sent.find((m) => m.action === 'launcher_open_studio')?.payload?.persona, 'operator');
  document.getElementById('dm-studio-subview-back').click();
  assert.equal(app.getStudioSubView(), 'hub');

  // Launch DMI atelier persona + immediate dismissible loading toast + embedded Studio view.
  sent.length = 0;
  document.querySelector('[data-studio-persona="dmi"]').click();
  assert.equal(sent.find((m) => m.action === 'launcher_open_studio')?.payload?.persona, 'dmi');
  const ltoast = document.querySelector('.dm-ltoast');
  assert.ok(ltoast.classList.contains('on'));
  assert.match(ltoast.textContent, /正在启动创作者工坊/);
  const ltoastClose = ltoast.querySelector('.dm-ltoast-close');
  assert.ok(ltoastClose);
  ltoastClose.click();
  assert.equal(ltoast.classList.contains('on'), false);

  app.openEmbeddedStudio({
    url: 'http://127.0.0.1:41234/studio-proxy/?persona=dmi#atelier',
    persona: 'dmi',
    title: 'DMI Atelier',
    rawUrl: 'http://127.0.0.1:8394/?persona=dmi#atelier',
  });
  assert.equal(document.getElementById('dm-studio-embed').hidden, false);
  assert.equal(document.getElementById('dm-studio-embed-url'), null);
  assert.equal(document.getElementById('dm-studio-embed-ext'), null);
  assert.equal(document.getElementById('dm-studio-embed-reload'), null, 'seamless workshop must not show browser reload chrome');
  assert.equal(document.getElementById('dm-studio-embed-close'), null, 'seamless workshop must not show redundant close button');
  assert.ok(document.getElementById('dm-studio-embed-back'), 'minimal native breadcrumb back button must remain');
  assert.ok(document.getElementById('dm-studio-embed-workspace'), 'workspace pill must remain');
  const embedUrl = new URL(document.getElementById('dm-studio-embed-frame').src);
  assert.equal(embedUrl.pathname, '/studio-proxy/');
  assert.equal(embedUrl.searchParams.get('persona'), 'dmi');
  assert.equal(embedUrl.searchParams.get('embed'), '1');
  assert.equal(embedUrl.searchParams.get('theme'), 'dark');
  assert.equal(embedUrl.searchParams.get('lang'), 'zh-Hans');
  assert.equal(embedUrl.hash, '#atelier');
  // Clicking a Launcher nav tab closes the embedded Studio cleanly.
  app.selectTab('home');
  assert.equal(document.getElementById('dm-studio-embed').hidden, true);
  assert.equal(app.getTab(), 'home');

  // Auto-Updater banner renders on available -> downloading -> verifying -> installing and dispatches install_update.
  app.applyUpdaterState({
    t: 'updater_state',
    status: 'available',
    currentVersion: '0.1.0',
    latestVersion: '0.2.0',
    assetName: 'DMRun-Client-Setup-x86_64.exe',
    totalBytes: 44 * 1024 * 1024,
    releaseNotes: 'Warm amber palette + auto-updater',
  });
  const banner = document.getElementById('dm-update-banner');
  assert.equal(banner.hidden, false);
  assert.match(banner.textContent, /v0\.1\.0 → v0\.2\.0/);
  sent.length = 0;
  document.getElementById('dm-update-install-btn').click();
  assert.equal(sent.some((m) => m.action === 'install_update'), true);

  app.applyUpdaterState({
    t: 'updater_state',
    status: 'downloading',
    currentVersion: '0.1.0',
    latestVersion: '0.2.0',
    progressPct: 62,
    downloadedBytes: 27 * 1024 * 1024,
    totalBytes: 44 * 1024 * 1024,
  });
  assert.match(banner.textContent, /62%/);
  assert.equal(banner.querySelector('.dm-update-progress-fill').style.width, '62%');

  app.applyUpdaterState({ t: 'updater_state', status: 'up_to_date', currentVersion: '0.2.0' });
  assert.equal(banner.hidden, true);

  // Auth modal merges server SSO + configured ssoProviders dynamically.
  app.openAuthModal('https://s1.star.example');
  const ssoButtons = [...document.querySelectorAll('#dm-auth-sso-section [data-sso-provider]')];
  assert.equal(ssoButtons.length, 2);
  assert.match(ssoButtons[0].textContent, /站内通行证/);
  assert.match(ssoButtons[1].textContent, /星际社区认证/);
  sent.length = 0;
  ssoButtons[1].click();
  assert.deepEqual(
    sent.find((m) => m.action === 'launcher_start_sso'),
    { t: 'native_action', action: 'launcher_start_sso', payload: { address: 'https://s1.star.example', providerId: 'custom-sso', action: 'entry' } },
  );
  app.applyAuthFeedback({ t: 'launcher_auth_feedback', message: 'Verification code sent', isError: false, cooldownSecs: 60 });
  assert.match(document.getElementById('dm-auth-modal').textContent, /Verification code sent/);

  // Trailing-slash session lookup shows visible titlebar #dm-lbar-logout and auth modal logout button.
  app.applyLauncherState({
    t: 'launcher_state',
    version: '1.0.0',
    favorites: [{ name: 'Star One', address: 'https://s1.star.example', description: 'RP Station', featured: true }],
    recentAddresses: [],
    directory: { loading: false, activeMirror: 'https://dmrun.org/api/v1/servers', error: null, servers: [], discoveredMirrors: [] },
    probes: {
      'https://s1.star.example/': {
        online: true,
        players: 35,
        rttMs: 22,
        authConfig: { mode: 'email', pubkeyAuth: true, sso: { enabled: true, label: '站内通行证', entryUrl: 'https://s1.star.example/sso' } },
      },
    },
    sessions: { 'https://s1.star.example/': true },
    ssoPending: { address: 'https://s1.star.example/', providerId: 'custom-sso' },
    local: { dir: '', entries: [], error: null, runningDme: null },
    studio: {
      workspace: '', remoteUrl: '', remoteTokenSet: false, detectedWorkspaces: [], assetCounts: null,
      engineAvailable: true, enginePath: null, studioDistAvailable: true, vscodeExtPath: null,
      fleet: { remote: false, loading: false, error: null, instances: [] },
    },
  });
  assert.ok(document.getElementById('dm-lbar-logout'), 'titlebar logout button must be visible when signed in');
  assert.equal(document.getElementById('dm-lbar-account').dataset.signedIn, 'true');

  app.openAuthModal('https://s1.star.example');
  const cancelSsoBtn = document.getElementById('dm-auth-sso-cancel');
  assert.ok(cancelSsoBtn, 'SSO cancel button must match trailing-slash normalized address');
  sent.length = 0;
  cancelSsoBtn.click();
  assert.equal(document.getElementById('dm-auth-sso-cancel'), null, 'SSO cancel must immediately clear pending state');
  assert.deepEqual(
    sent.find((m) => m.action === 'launcher_cancel_sso'),
    { t: 'native_action', action: 'launcher_cancel_sso', payload: {} },
  );

  const modalSignOutBtn = document.getElementById('dm-auth-signout');
  assert.ok(modalSignOutBtn, 'auth modal logout button must match trailing-slash session key');
  sent.length = 0;
  modalSignOutBtn.click();
  assert.deepEqual(
    sent.find((m) => m.action === 'launcher_logout_sso'),
    { t: 'native_action', action: 'launcher_logout_sso', payload: { address: 'https://s1.star.example' } },
  );
  assert.equal(document.getElementById('dm-auth-signout'), null);
  assert.equal(document.getElementById('dm-lbar-logout'), null);

  // Other-station session shows "Sign Out All" in modal & titlebar logout button clears it.
  app.applyLauncherState({
    t: 'launcher_state',
    version: '1.0.0',
    favorites: [{ name: 'Star One', address: 'https://s1.star.example', description: 'RP Station', featured: true }],
    recentAddresses: [],
    directory: { loading: false, activeMirror: 'https://dmrun.org/api/v1/servers', error: null, servers: [], discoveredMirrors: [] },
    probes: {},
    sessions: { 'https://other.station.example/': true },
    ssoPending: null,
    local: { dir: '', entries: [], error: null, runningDme: null },
    studio: {
      workspace: '', remoteUrl: '', remoteTokenSet: false, detectedWorkspaces: [], assetCounts: null,
      engineAvailable: true, enginePath: null, studioDistAvailable: true, vscodeExtPath: null,
      fleet: { remote: false, loading: false, error: null, instances: [] },
    },
  });
  app.openAuthModal('https://s1.star.example');
  assert.ok(document.getElementById('dm-auth-signout-all'));
  sent.length = 0;
  document.getElementById('dm-lbar-logout').click();
  assert.deepEqual(
    sent.find((m) => m.action === 'launcher_logout_sso'),
    { t: 'native_action', action: 'launcher_logout_sso', payload: { address: '' } },
  );
  assert.equal(document.getElementById('dm-lbar-logout'), null);

  // Ctrl+K quick connect launches entered URL on Enter.
  app.closeModals();
  window.dispatchEvent(new window.KeyboardEvent('keydown', { key: 'k', ctrlKey: true, bubbles: true }));
  const qIn = document.getElementById('dm-quick-input');
  assert.ok(qIn);
  qIn.value = 'byond://10.0.0.5:1337';
  sent.length = 0;
  qIn.dispatchEvent(new window.KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
  assert.equal(sent.find((m) => m.action === 'launcher_launch_game')?.payload?.address, 'byond://10.0.0.5:1337');
});

test('WebLauncherAdapter: sharpened 3-tab portal, dual server buttons, OS-aware downloads with icons, and Features showcase', async (t) => {
  const { document } = setupDom(t);
  const opened = [];
  const calls = [];
  const mockFetch = async (url) => {
    calls.push(String(url));
    if (url === '/launcher-presets.json') {
      return Response.json({
        brand: { name: 'DMRun Orbit', tagline: 'Cloudflare Unified Launcher' },
        favorites: [{ name: 'Featured Hub', address: 'https://hub.game.example', description: 'Featured', featured: true }],
        directoryMirrors: ['https://mirror-bad.example/api/v1/servers', 'https://mirror-ok.example/api/v1/servers'],
      });
    }
    if (url === 'https://mirror-bad.example/api/v1/servers') {
      return new Response('down', { status: 503 });
    }
    if (url === 'https://mirror-ok.example/api/v1/servers') {
      return Response.json({
        schema_version: 1,
        servers: [
          { id: 'srv-1', name: 'Community Deck', address: 'https://deck.example', web_url: 'https://deck.example/play/', players: 28, online: true },
          { id: 'srv-byond', name: 'Classic BYOND', address: 'byond://classic.example:1337', web_url: null, players: 12, online: true },
        ],
        mirrors: [{ url: 'https://mirror-ok.example/api/v1/servers', region: 'cn' }],
      });
    }
    if (url === '/api/v1/releases') {
      // Deliberately shuffled/alphabetical order like GitHub Releases API to prove logical OS-aware ordering!
      const makeFiles = (base) => [
        { os: 'linux', label: 'Fedora / RHEL (.rpm)', filename: 'dmrun-client-0.1.0-1.x86_64.rpm', url: `${base}/releases/dmrun-client-0.1.0-1.x86_64.rpm`, sizeBytes: 29 * 1024 * 1024 },
        { os: 'linux', label: 'Debian / Ubuntu (.deb)', filename: 'dmrun-client_0.1.0_amd64.deb', url: `${base}/releases/dmrun-client_0.1.0_amd64.deb`, sizeBytes: 28 * 1024 * 1024 },
        { os: 'linux', label: 'Linux Tarball (.tar.gz)', filename: 'dmrun-client-linux-x86_64.tar.gz', url: `${base}/releases/dmrun-client-linux-x86_64.tar.gz`, sizeBytes: 29 * 1024 * 1024 },
        { os: 'linux', label: 'Linux Universal (.run)', filename: 'dmrun-client-linux-x86_64-installer.run', url: `${base}/releases/dmrun-client-linux-x86_64-installer.run`, sizeBytes: 29 * 1024 * 1024 },
        { os: 'windows', label: 'Win Portable (.zip)', filename: 'dmrun-client-windows-x86_64.zip', url: `${base}/releases/dmrun-client-windows-x86_64.zip`, sizeBytes: 30 * 1024 * 1024 },
        { os: 'windows', label: 'Win Setup (.exe)', filename: 'DMRun-Client-Setup-x86_64.exe', url: `${base}/releases/DMRun-Client-Setup-x86_64.exe`, sizeBytes: 42 * 1024 * 1024 },
      ];
      return Response.json({
        version: '0.9.5',
        mirrors: {
          cn: { label: '镜像站 (mirror.example.org)', labelEn: 'Mirror (mirror.example.org)', baseUrl: 'https://mirror.example.org', files: makeFiles('https://mirror.example.org') },
          global: { files: makeFiles('https://dmrun.org') },
        },
      });
    }
    if (url === 'http://127.0.0.1:8394/api/v1/instances') {
      return Response.json({ instances: [{ id: 'dev-1', name: 'Local TG', runtime: { state: 'running' } }] });
    }
    return new Response('not found', { status: 404 });
  };

  const adapter = new WebLauncherAdapter({
    fetchImpl: mockFetch,
    storage: document.defaultView.localStorage,
    openUrl: (url, newTab) => opened.push({ url, newTab }),
  });
  const app = new LauncherApp({
    doc: document,
    mount: document.getElementById('mount'),
    adapter,
    locale: 'zh-Hans',
    detectedOs: 'linux-deb',
  });
  t.after(() => app.dispose());

  // Wait for async initialize, directory fallback, and releases fetch.
  await new Promise((r) => setTimeout(r, 40));

  // Web mode has four portal tabs (home/download/features/replays) and NO native window controls.
  const webTabs = [...document.querySelectorAll('[data-launcher-tab]')].map((b) => b.dataset.launcherTab);
  assert.deepEqual(webTabs, ['home', 'download', 'features', 'replays']);
  assert.equal(document.getElementById('dm-win-close'), null);
  assert.equal(document.getElementById('dm-win-min'), null);
  assert.ok(document.getElementById('dm-lbar-account'), 'Web mode must expose topbar account pill');
  assert.match(document.getElementById('dm-lbar-account').textContent, /登录 \/ 账号/);

  // Mirror fallback succeeded and loaded Community Deck + Classic BYOND + Preset Featured Hub right on Home directory.
  assert.ok(calls.includes('https://mirror-bad.example/api/v1/servers'));
  assert.ok(calls.includes('https://mirror-ok.example/api/v1/servers'));
  assert.match(document.getElementById('mount').textContent, /DMRun Orbit/);
  assert.match(document.getElementById('mount').textContent, /Featured Hub/);
  assert.match(document.getElementById('mount').textContent, /Community Deck/);

  // Play in browser vs Native dmrun:// launch on Hero (initially Featured Hub).
  opened.length = 0;
  document.getElementById('dm-hero-play').click();
  document.getElementById('dm-hero-native').click();
  assert.deepEqual(opened, [
    { url: 'https://hub.game.example', newTab: true },
    { url: 'dmrun://connect?url=https%3A%2F%2Fhub.game.example&title=Featured+Hub', newTab: false },
  ]);

  // Every server card in Web mode renders TWO clear buttons: 网页直玩 + 桌面端启动.
  const stationCards = [...document.querySelectorAll('.dm-station-card')];
  assert.equal(stationCards.length, 3);
  const deckCard = stationCards.find((c) => c.textContent.includes('Community Deck'));
  const byondCard = stationCards.find((c) => c.textContent.includes('Classic BYOND'));
  assert.ok(deckCard);
  assert.ok(byondCard);
  const deckWebBtn = deckCard.querySelector('[data-station-action="play-web"]');
  const deckNativeBtn = deckCard.querySelector('[data-station-action="launch-native"]');
  assert.equal(deckWebBtn.disabled, false);
  opened.length = 0;
  deckWebBtn.click();
  deckNativeBtn.click();
  assert.deepEqual(opened, [
    { url: 'https://deck.example/play/', newTab: true },
    { url: 'dmrun://connect?url=https%3A%2F%2Fdeck.example&title=Community+Deck', newTab: false },
  ]);

  // BYOND-only server without web_url disables 网页直玩 and keeps 桌面端启动 enabled!
  const byondWebBtn = byondCard.querySelector('[data-station-action="play-web"]');
  const byondNativeBtn = byondCard.querySelector('[data-station-action="launch-native"]');
  assert.equal(byondWebBtn.disabled, true);
  assert.equal(byondNativeBtn.disabled, false);
  opened.length = 0;
  byondNativeBtn.click();
  assert.deepEqual(opened, [
    { url: 'dmrun://connect?url=byond%3A%2F%2Fclassic.example%3A1337&title=Classic+BYOND', newTab: false },
  ]);

  // Since Classic BYOND was last selected, Hero's 网页直玩 button is also properly disabled for BYOND-only server.
  assert.equal(document.getElementById('dm-hero-play').disabled, true);

  // Home tab focuses strictly on the community directory without duplicating the download card.
  assert.equal(document.getElementById('dm-web-download-card'), null);

  // Download tab shows OS-aware Download Card + Desktop Highlights.
  app.selectTab('download');
  const dlCard = document.getElementById('dm-web-download-card');
  assert.ok(dlCard);
  assert.equal(dlCard.dataset.detectedOs, 'linux-deb');
  const dlButtons = [...dlCard.querySelectorAll('a.dm-download-btn')];
  assert.deepEqual(
    dlButtons.map((a) => [a.dataset.artifactKind, a.dataset.recommended, a.querySelector('.dm-download-os-ico')?.dataset.osIcon]),
    [
      ['linux-deb', 'true', 'debian'],
      ['win-exe', 'false', 'windows'],
      ['win-zip', 'false', 'archive'],
      ['linux-run', 'false', 'linux'],
      ['linux-rpm', 'false', 'fedora'],
      ['linux-targz', 'false', 'archive'],
    ],
  );
  assert.ok(dlButtons[0].classList.contains('dm-btn-primary'));
  assert.match(dlButtons[0].textContent, /推荐/);
  assert.match(dlCard.textContent, /社区镜像/);
  assert.match(dlCard.textContent, /dmrun\.org/);
  assert.match(dlCard.textContent, /42\.0 MB/);
  assert.equal(dlButtons[1].href, 'https://mirror.example.org/releases/DMRun-Client-Setup-x86_64.exe');
  dlCard.querySelector('button[data-download-mirror="global"]').click();
  assert.equal(document.querySelector('#dm-web-download-card a[data-artifact-kind="win-exe"]').href, 'https://dmrun.org/releases/DMRun-Client-Setup-x86_64.exe');
  assert.equal(document.querySelectorAll('.dm-feature-card').length, 4);

  // Features tab: clean Studio + 1-click dmrun init / dmrun.toml showcase (NO fake local-dme inputs!).
  app.selectTab('features');
  assert.ok(document.getElementById('dm-web-features-studio'));
  assert.ok(document.getElementById('dm-web-features-hosting'));
  assert.equal(document.getElementById('dm-host-local'), null, 'Web mode must not render fake local filesystem browser');
  assert.match(document.getElementById('dm-web-features-hosting').textContent, /dmrun init/);
  assert.match(document.getElementById('dm-web-features-hosting').textContent, /dmrun\.toml/);

  assert.equal(document.querySelector('[data-studio-card]').dataset.studioCard, 'world');
  opened.length = 0;
  document.querySelector('button[data-studio-persona="world"]').click();
  assert.deepEqual(opened, [{ url: 'dmrun://studio?tool=world', newTab: false }]);
  // Clicking Studio showcase card wakes dmrun://studio?tool=dmi!
  opened.length = 0;
  document.querySelector('[data-studio-persona="dmi"]').click();
  assert.deepEqual(opened, [{ url: 'dmrun://studio?tool=dmi', newTab: false }]);

  // Clicking Remote Connect opens the 3-action Studio Launch / Connect Modal and probes /api/v1/instances!
  document.querySelector('[data-studio-remote="dmi"]').click();
  const studioModal = document.getElementById('dm-studio-modal');
  assert.ok(studioModal, 'Remote connect must open Studio Launch/Connect Modal');
  assert.equal(document.getElementById('dm-studio-modal-url').value, 'http://127.0.0.1:8394');

  opened.length = 0;
  document.getElementById('dm-studio-modal-probe').closest('form').dispatchEvent(
    new document.defaultView.Event('submit', { bubbles: true, cancelable: true }),
  );
  await new Promise((r) => setTimeout(r, 20));
  assert.deepEqual(opened, [{ url: 'http://127.0.0.1:8394/?persona=dmi#atelier', newTab: true }]);
  assert.equal(document.getElementById('dm-studio-modal'), null, 'modal closes on successful probe & open');

  // Action 3: Download desktop client button switches cleanly to Download tab.
  app.openStudioModal('dmm');
  document.getElementById('dm-studio-modal-download').click();
  assert.equal(app.getTab(), 'download');
  assert.equal(document.getElementById('dm-studio-modal'), null);

  // WebLauncherAdapter persists developerMode across reloads.
  adapter.updateSettings({ developerMode: true });
  assert.equal(document.defaultView.localStorage.getItem('dmrun-web-launcher:developerMode'), 'true');
  const settings2 = new SettingsOverlay({
    doc: document,
    mount: document.getElementById('settings'),
    isNative: false,
    callbacks: {
      onUpdateSettings: () => {},
      onSetTelemetryStream: () => {},
      onSaveSsoProviders: () => {},
      onSaveDirectoryMirrors: () => {},
    },
  });
  const adapter2 = new WebLauncherAdapter({
    fetchImpl: mockFetch,
    storage: document.defaultView.localStorage,
    openUrl: () => {},
  });
  const mount2 = document.createElement('div');
  document.body.append(mount2);
  const app2 = new LauncherApp({
    doc: document,
    mount: mount2,
    adapter: adapter2,
    settingsOverlay: settings2,
    locale: 'zh-Hans',
  });
  t.after(() => { app2.dispose(); settings2.dispose(); mount2.remove(); });
  await new Promise((r) => setTimeout(r, 40));
  assert.equal(settings2.getState().developerMode, true);
  assert.equal(document.documentElement.dataset.style, 'flat');
});

test('a shared link sets the look for the visit and a choice on the page replaces it', async (t) => {
  assert.deepEqual(linkLook('?style=default'), {});
  assert.deepEqual(linkLook('?style=flat&theme=light&lang=ru-RU'), { themeMode: 'light', locale: 'ru' });
  assert.deepEqual(linkLook('?theme=flat&style=1&lang=xx'), {});

  const { document } = setupDom(t);
  t.mock.method(globalThis, 'fetch', async () => new Response('', { status: 404 }));
  const { location, localStorage } = document.defaultView;
  localStorage.setItem('dmrun-web-launcher:themeMode', '"dark"');
  document.defaultView.history.replaceState(null, '', '/?theme=dark&lang=ru&keep=1');
  const { app, settings, adapter } = bootWebLauncher(document);
  t.after(() => { app.dispose(); settings.dispose(); });
  await new Promise((r) => setTimeout(r, 40));
  assert.equal(document.documentElement.dataset.style, 'flat');
  assert.equal(document.documentElement.dataset.theme, 'dark');
  assert.equal(app.getLocale(), 'ru');
  assert.equal(localStorage.getItem('dmrun-web-launcher:locale'), null);

  adapter.updateSettings({ themeMode: 'light' });
  assert.equal(location.search, '?lang=ru&keep=1');
  adapter.updateSettings({ locale: 'en' });
  assert.equal(location.search, '?keep=1');
});

test('SettingsOverlay updates render/audio/SSO/mirrors and draws 120-frame sparkline', (t) => {
  const { document, sparkOps } = setupDom(t);
  const patches = [];
  const streams = [];
  let savedSso = null;
  let savedMirrors = null;
  let protocolClicks = 0;
  let checkUpdateClicks = 0;
  let installUpdateClicks = 0;

  const overlay = new SettingsOverlay({
    doc: document,
    mount: document.getElementById('settings'),
    isNative: true,
    locale: 'en',
    callbacks: {
      onUpdateSettings: (p) => patches.push(p),
      onSetTelemetryStream: (e) => streams.push(e),
      onRegisterProtocol: () => { protocolClicks += 1; },
      onSaveSsoProviders: (list) => { savedSso = list; },
      onSaveDirectoryMirrors: (list) => { savedMirrors = list; },
      onCheckUpdate: () => { checkUpdateClicks += 1; },
      onInstallUpdate: () => { installUpdateClicks += 1; },
    },
  });
  t.after(() => overlay.dispose());

  overlay.open();
  assert.deepEqual(streams, [true]);

  // Default render settings: VSync ON with maxFps=0 (Match Display Refresh, no contradictory cap).
  assert.equal(overlay.getState().render.vsync, true);
  assert.equal(overlay.getState().render.maxFps, 0);
  assert.equal(document.getElementById('dm-opt-vsync').checked, true);
  assert.equal(document.querySelectorAll('#dm-opt-aa').length, 1);
  assert.equal(document.querySelectorAll('#dm-opt-smooth-cam').length, 1);
  assert.equal(document.querySelectorAll('#dm-opt-fog').length, 1);

  // VSync toggle sits directly above FPS Limit dropdown between Resolution Scale and GI checkbox.
  const resRow = document.getElementById('dm-opt-res-scale').closest('label');
  const vsyncRow = document.getElementById('dm-opt-vsync').closest('label');
  const fpsSel = document.getElementById('dm-opt-max-fps');
  const fpsRow = fpsSel.closest('label');
  const giRow = document.getElementById('dm-opt-gi').closest('label');
  assert.equal(resRow.nextElementSibling, vsyncRow);
  assert.equal(vsyncRow.nextElementSibling, fpsRow);
  assert.equal(fpsRow.nextElementSibling, giRow);
  assert.deepEqual(
    Array.from(fpsSel.options).map((o) => o.value),
    ['vsync', '30', '60', '90', '120', '144', '165', '240', '0'],
  );
  assert.equal(fpsSel.value, 'vsync');
  assert.equal(fpsRow.querySelector('span').textContent, 'FPS Limit');
  assert.equal(fpsSel.options[0].textContent, 'Match Display Refresh');
  assert.equal(fpsSel.options[fpsSel.options.length - 1].textContent, 'Unlimited');
  assert.ok(fpsRow.dataset.tooltip && fpsRow.dataset.tooltip.includes('VSync'));

  // Monitor refresh rate injection (e.g. 165 Hz or non-standard 75 Hz) labels Match Display Refresh and adds fixed option.
  overlay.applySettingsState({ render: { displayRefreshHz: 165 } });
  assert.equal(document.getElementById('dm-opt-max-fps').options[0].textContent, 'Match Display Refresh · 165 Hz');

  // Toggling VSync OFF falls back to display Hz (165); toggling ON restores { vsync: true, maxFps: 0 } and selects 'vsync'.
  const vsyncInputOff = document.getElementById('dm-opt-vsync');
  vsyncInputOff.checked = false;
  vsyncInputOff.dispatchEvent(new document.defaultView.Event('change'));
  assert.equal(overlay.getState().render.vsync, false);
  assert.equal(overlay.getState().render.maxFps, 165);
  assert.deepEqual(patches.at(-1), { render: { preset: 'custom', vsync: false, maxFps: 165 } });
  assert.equal(document.getElementById('dm-opt-max-fps').value, '165');

  const vsyncInputOn = document.getElementById('dm-opt-vsync');
  vsyncInputOn.checked = true;
  vsyncInputOn.dispatchEvent(new document.defaultView.Event('change'));
  assert.equal(overlay.getState().render.vsync, true);
  assert.equal(overlay.getState().render.maxFps, 0);
  assert.deepEqual(patches.at(-1), { render: { preset: 'custom', vsync: true, maxFps: 0 } });
  assert.equal(document.getElementById('dm-opt-max-fps').value, 'vsync');

  const vsyncInput2 = document.getElementById('dm-opt-vsync');
  vsyncInput2.checked = false;
  vsyncInput2.dispatchEvent(new document.defaultView.Event('change'));
  assert.equal(overlay.getState().render.vsync, false);
  assert.equal(overlay.getState().render.maxFps, 165);
  assert.deepEqual(patches.at(-1), { render: { preset: 'custom', vsync: false, maxFps: 165 } });
  assert.equal(document.getElementById('dm-opt-max-fps').value, '165');

  // Non-standard monitor Hz (75 Hz) is automatically added in ascending order.
  overlay.applySettingsState({ render: { displayRefreshHz: 75 } });
  assert.deepEqual(
    Array.from(document.getElementById('dm-opt-max-fps').options).map((o) => o.value),
    ['vsync', '30', '60', '75', '90', '120', '144', '165', '240', '0'],
  );

  // Changing FPS Limit updates local state & emits mutually exclusive { vsync, maxFps } patch.
  const fpsSel2 = document.getElementById('dm-opt-max-fps');
  fpsSel2.value = '120';
  fpsSel2.dispatchEvent(new document.defaultView.Event('change'));
  assert.equal(overlay.getState().render.vsync, false);
  assert.equal(overlay.getState().render.maxFps, 120);
  assert.deepEqual(patches.at(-1), { render: { preset: 'custom', vsync: false, maxFps: 120 } });

  const fpsSel3 = document.getElementById('dm-opt-max-fps');
  fpsSel3.value = 'vsync';
  fpsSel3.dispatchEvent(new document.defaultView.Event('change'));
  assert.equal(overlay.getState().render.vsync, true);
  assert.equal(overlay.getState().render.maxFps, 0);
  assert.equal(document.getElementById('dm-opt-vsync').checked, true);
  assert.deepEqual(patches.at(-1), { render: { preset: 'custom', vsync: true, maxFps: 0 } });

  const fpsSel4 = document.getElementById('dm-opt-max-fps');
  fpsSel4.value = '0';
  fpsSel4.dispatchEvent(new document.defaultView.Event('change'));
  assert.equal(overlay.getState().render.vsync, false);
  assert.equal(overlay.getState().render.maxFps, 0);
  assert.equal(document.getElementById('dm-opt-vsync').checked, false);
  assert.deepEqual(patches.at(-1), { render: { preset: 'custom', vsync: false, maxFps: 0 } });

  // Inbound applySettingsState syncs camelCase & snake_case maxFps and sanitizes invalid values.
  overlay.applySettingsState({ render: { max_fps: 144 } });
  assert.equal(overlay.getState().render.maxFps, 144);
  assert.equal(document.getElementById('dm-opt-max-fps').value, '144');

  overlay.applySettingsState({ render: { maxFps: 90.4 } });
  assert.equal(overlay.getState().render.maxFps, 90);
  assert.equal(document.getElementById('dm-opt-max-fps').value, '90');

  overlay.applySettingsState({ render: { maxFps: -30 } });
  assert.equal(overlay.getState().render.maxFps, 90);
  overlay.applySettingsState({ render: { maxFps: Number.NaN } });
  assert.equal(overlay.getState().render.maxFps, 90);

  overlay.applySettingsState({ render: { vsync: false, maxFps: 0 } });
  assert.equal(overlay.getState().render.maxFps, 0);
  assert.equal(document.getElementById('dm-opt-max-fps').value, '0');
  overlay.applySettingsState({ render: { displayRefreshHz: null, vsync: false, maxFps: 60 } });

  // Verify clean maxFps i18n copy & hover tooltip across all 7 supported locales.
  const expectedFpsCopy = {
    'zh-Hans': ['帧率上限', '跟随显示器刷新率', '无限制'],
    en: ['FPS Limit', 'Match Display Refresh', 'Unlimited'],
    'zh-Hant': ['幀率上限', '跟隨顯示器更新率', '無限制'],
    ja: ['フレームレート上限', 'モニターのリフレッシュレートに合わせる', '無制限'],
    ko: ['프레임 제한', '모니터 주사율에 맞추기', '무제한'],
    ru: ['Лимит FPS', 'По частоте монитора', 'Без ограничений'],
    es: ['Límite de FPS', 'Igualar frecuencia del monitor', 'Sin límite'],
  };
  for (const loc of SUPPORTED_LOCALES) {
    overlay.setLocale(loc.code);
    const sel = document.getElementById('dm-opt-max-fps');
    const row = sel.closest('label');
    const labelText = row.querySelector('span').textContent;
    assert.equal(labelText, expectedFpsCopy[loc.code][0]);
    assert.doesNotMatch(labelText, /[()（）]/, `maxFps label for ${loc.code} must not include parenthetical descriptions`);
    assert.equal(sel.options[0].textContent, expectedFpsCopy[loc.code][1]);
    assert.equal(sel.options[sel.options.length - 1].textContent, expectedFpsCopy[loc.code][2]);
    assert.ok(row.dataset.tooltip && row.dataset.tooltip.length > 10, `tipMaxFps missing for ${loc.code}`);
  }
  overlay.setLocale('en');

  // Toggle Radiance Cascades GI -> emits update_settings patch.
  const giCheck = document.getElementById('dm-opt-gi');
  giCheck.checked = true;
  giCheck.dispatchEvent(new document.defaultView.Event('change'));
  assert.equal(patches.at(-1)?.render?.radianceCascades, true);

  // Register dmrun:// button.
  document.getElementById('dm-opt-register-protocol').click();
  assert.equal(protocolClicks, 1);

  // Add mirror.
  const mirrorIn = document.getElementById('dm-mirror-input');
  mirrorIn.value = 'https://custom-hub.example/api/v1/servers';
  mirrorIn.closest('form').dispatchEvent(new document.defaultView.Event('submit', { bubbles: true, cancelable: true }));
  assert.ok(savedMirrors.includes('https://custom-hub.example/api/v1/servers'));

  // Add custom SSO provider.
  document.getElementById('dm-sso-add-toggle').click();
  const ssoForm = document.querySelector('#dm-settings-overlay .dm-form-grid');
  const ssoInputs = ssoForm.querySelectorAll('input');
  ssoInputs[0].value = 'my-sso';
  ssoInputs[1].value = 'My Community';
  ssoInputs[3].value = 'https://auth.my.example/sso?port={port}&state={state}';
  ssoForm.dispatchEvent(new document.defaultView.Event('submit', { bubbles: true, cancelable: true }));
  assert.equal(savedSso.length, 1);
  assert.equal(savedSso[0].id, 'my-sso');

  // Telemetry draws sparkline on canvas and updates vacuum acoustics.
  overlay.applyTelemetry({
    t: 'native_telemetry',
    fps: 120,
    avgFrameMs: 8.3,
    p99FrameMs: 11.2,
    frameHistoryMs: [8.1, 8.3, 8.4, 8.2],
    gpu: 'RTX',
    backend: 'Vulkan',
    deviceType: 'DiscreteGpu',
    drawCalls: 20,
    spriteInstances: 800,
    uploadedTextures: 10,
    activePlanes: 5,
    gpuParticlesActive: 0,
    radianceCascadesEnabled: false,
    radianceCascadesMs: 0,
    megaAtlas: { activeLayers: 2, maxLayers: 64, entries: 500, utilization: 0.25, evictions: 1 },
    acoustic: {
      inVacuum: true,
      listenerInVacuum: true,
      wallsOccluded: 0,
      lowpassCutoffHz: 420,
      reverbMix: 0,
      vacuumAttenuation: 0.12,
      pan: 0,
      occludedCuesTotal: 1,
      spatialCuesTotal: 5,
    },
  });
  assert.ok(sparkOps.includes('stroke'), 'sparkline should draw on canvas');
  assert.match(document.getElementById('dm-settings-overlay').textContent, /VACUUM/);

  // Auto-Updater section inside SettingsOverlay: check button, release notes, progress bar, install button.
  const updaterCard = document.getElementById('dm-settings-updater-card');
  assert.ok(updaterCard);
  document.getElementById('dm-updater-check-btn').click();
  assert.equal(checkUpdateClicks, 1);
  overlay.applyUpdaterState({
    t: 'updater_state',
    status: 'available',
    currentVersion: '0.1.0',
    latestVersion: '0.2.0',
    assetName: 'DMRun-Client-Setup-x86_64.exe',
    totalBytes: 30 * 1024 * 1024,
    releaseNotes: 'Fixes & amber palette',
  });
  assert.match(updaterCard.textContent, /v0\.1\.0 → v0\.2\.0/);
  assert.match(updaterCard.textContent, /Fixes & amber palette/);
  document.getElementById('dm-updater-install-btn').click();
  assert.equal(installUpdateClicks, 1);

  overlay.close();
  assert.deepEqual(streams, [true, false]);
});

test('Hero Station UI, banner resolution + fallback, Station Ribbon, Dossier modal, Add Station modal, 7-language picker, and live OS System Theme sync', (t) => {
  const { window, document } = setupDom(t);
  let osPrefersLight = false;
  const mediaListeners = new Set();
  window.matchMedia = (query) => ({
    matches: query.includes('light') ? osPrefersLight : !osPrefersLight,
    media: query,
    onchange: null,
    addEventListener: (_ev, fn, opts) => {
      mediaListeners.add(fn);
      opts?.signal?.addEventListener?.('abort', () => mediaListeners.delete(fn), { once: true });
    },
    removeEventListener: (_ev, fn) => mediaListeners.delete(fn),
    addListener: (fn) => mediaListeners.add(fn),
    removeListener: (fn) => mediaListeners.delete(fn),
    dispatchEvent: () => true,
  });

  // Verify 100% 7-language COPY coverage across all SUPPORTED_LOCALES.
  const baseKeys = Object.keys(LAUNCHER_COPY['zh-Hans']).sort();
  for (const loc of SUPPORTED_LOCALES) {
    assert.ok(LAUNCHER_COPY[loc.code], `LAUNCHER_COPY missing locale ${loc.code}`);
    assert.deepEqual(
      Object.keys(LAUNCHER_COPY[loc.code]).sort(),
      baseKeys,
      `LAUNCHER_COPY[${loc.code}] must define every key`,
    );
  }

  // Verify artwork resolution priority & local host detection helpers.
  assert.equal(defaultHeroStationArtUrl('web'), './brand/hero-station.webp');
  assert.equal(defaultHeroStationArtUrl('native'), './hero-station.webp');
  assert.equal(
    resolveHeroArtUrl({ bannerUrl: 'https://cdn.example/s.webp', presetBanner: 'https://p.example/p.webp', mode: 'native' }),
    'https://cdn.example/s.webp',
  );
  assert.equal(
    resolveHeroArtUrl({ bannerUrl: null, presetBanner: 'https://p.example/p.webp', mode: 'native' }),
    'https://p.example/p.webp',
  );
  assert.equal(
    resolveHeroArtUrl({ bannerUrl: 'javascript:evil()', presetBanner: null, mode: 'web' }),
    './brand/hero-station.webp',
  );
  assert.equal(isLocalHostAddress('http://127.0.0.1:8380'), true);
  assert.equal(isLocalHostAddress('http://localhost:8380'), true);
  assert.equal(isLocalHostAddress('https://station.example.org'), false);

  const sent = [];
  const adapter = new NativeLauncherAdapter((msg) => sent.push(msg));
  document.body.dataset.nativeMode = 'launcher';
  const app = new LauncherApp({
    doc: document,
    mount: document.getElementById('mount'),
    adapter,
    locale: 'zh-Hans',
    themeMode: 'system',
  });
  t.after(() => app.dispose());

  // Live OS matchMedia change immediately updates data-theme when themeMode === 'system'.
  assert.equal(document.documentElement.dataset.theme, 'dark');
  assert.equal(document.getElementById('dm-lbar-theme').dataset.themeIcon, 'system');
  osPrefersLight = true;
  for (const fn of mediaListeners) fn({ matches: true });
  assert.equal(document.documentElement.dataset.theme, 'light', 'OS switch to light must immediately update theme in system mode');
  osPrefersLight = false;
  for (const fn of mediaListeners) fn({ matches: false });
  assert.equal(document.documentElement.dataset.theme, 'dark', 'OS switch back to dark must immediately update theme in system mode');

  // Feed featured station with bannerUrl + local station without bannerUrl + remote station without bannerUrl.
  app.applyLauncherState({
    t: 'launcher_state',
    version: '1.2.0',
    favorites: [
      { name: 'Orbital Prime', address: 'https://prime.station.example', description: 'Main MRP Station', featured: true },
      { name: 'Local Dev', address: 'http://127.0.0.1:8380', description: 'Local test world' },
    ],
    recentAddresses: [],
    directory: {
      loading: false,
      activeMirror: 'https://dmrun.org/api/v1/servers',
      error: null,
      servers: [
        {
          id: 'remote-2',
          name: 'Frontier Outpost',
          address: 'https://frontier.example',
          tagline: 'Deep space frontier',
          codebase: 'NovaSector',
          tags: ['MRP', 'CN'],
          players: 42,
          maxPlayers: 100,
          online: true,
        },
      ],
      discoveredMirrors: [],
    },
    probes: {
      'https://prime.station.example': {
        online: true,
        name: '[MRP] Orbital Prime Live',
        players: 1,
        rttMs: 34,
        codebase: 'NovaSector',
        tags: ['MRP', 'Roleplay'],
        bannerUrl: 'https://cdn.example/prime-banner.webp',
      },
    },
    sessions: {},
    local: { dir: '', entries: [], error: null, runningDme: null },
    studio: {
      workspace: '/ws/demo', remoteUrl: '', remoteTokenSet: false, detectedWorkspaces: [], assetCounts: null,
      engineAvailable: true, enginePath: null, studioDistAvailable: true, vscodeExtPath: null,
      fleet: { remote: false, loading: false, error: null, instances: [] },
    },
  });

  // Hero Stage checks: banner_url priority, onerror fallback, 4 viewfinder corners, editorial eyebrow & slash metadata.
  const hero = document.getElementById('dm-home-hero');
  assert.ok(hero);
  assert.equal(hero.querySelectorAll('.dm-vf-corner').length, 4, 'Hero Stage must render 4 viewfinder corners');
  const heroImg = document.getElementById('dm-hero-art-img');
  const heroArt = () => document.querySelector('.dm-launcher-root').style.getPropertyValue('--hero-art');
  assert.equal(heroImg.getAttribute('src'), 'https://cdn.example/prime-banner.webp');
  assert.equal(heroArt(), 'url("https://cdn.example/prime-banner.webp")');
  heroImg.dispatchEvent(new window.Event('error'));
  assert.equal(heroImg.getAttribute('src'), './hero-station.webp', 'Hero art error must fall back to built-in station artwork');
  assert.equal(heroArt(), `url("${heroImg.src}")`, 'the page backdrop must follow the fallback');
  assert.match(hero.textContent, /精选世界/);
  assert.match(hero.textContent, /Orbital Prime/);
  assert.match(hero.textContent, /1 名玩家/);
  assert.match(hero.textContent, /34 ms/);
  assert.match(hero.textContent, /NovaSector/);

  // Clicking Dossier opens #dm-dossier-modal with probe and favorite; per-server auth is hidden when station did not declare own auth.
  document.getElementById('dm-hero-dossier').click();
  const dossier = document.getElementById('dm-dossier-modal');
  assert.ok(dossier);
  assert.match(dossier.textContent, /prime\.station\.example/);
  sent.length = 0;
  document.getElementById('dm-dossier-probe').click();
  assert.equal(sent.find((m) => m.action === 'launcher_probe_server')?.payload?.address, 'https://prime.station.example');
  assert.equal(document.getElementById('dm-dossier-auth'), null, 'Dossier must hide per-server auth when station did not declare its own account system');
  assert.equal(document.getElementById('dm-hero-auth'), null, 'Hero must hide per-server auth when station did not declare its own account system');
  app.closeModals();

  // Unified Home directory (same structure on Desktop & Web): no duplicate station ribbon; cards select Hero, launch, and Add Station saves favorite.
  assert.equal(document.getElementById('dm-station-ribbon'), null);
  const localCard = document.querySelector('.dm-station-card[data-station-key="http://127.0.0.1:8380"]');
  assert.ok(localCard);
  assert.match(localCard.textContent, /127\.0\.0\.1:8380/);
  const remoteCard = document.querySelector('.dm-station-card[data-station-key="https://frontier.example"]');
  assert.ok(remoteCard);

  // Selecting remoteCard updates Hero Stage to Frontier Outpost and switches eyebrow to 当前空间站.
  remoteCard.click();
  assert.match(document.getElementById('dm-home-hero').textContent, /当前空间站/);
  assert.match(document.getElementById('dm-home-hero').textContent, /Frontier Outpost/);
  sent.length = 0;
  document.querySelector('.dm-station-card[data-station-key="https://frontier.example"] [data-station-action="play-native"]').click();
  assert.equal(sent.find((m) => m.action === 'launcher_launch_game')?.payload?.address, 'https://frontier.example');

  // Inline "+ Add station" toggle in directory toolbar opens form and submits favorite.
  document.getElementById('dm-add-station-toggle').click();
  assert.ok(document.getElementById('dm-add-name'));
  document.getElementById('dm-add-name').value = 'New Outpost';
  document.getElementById('dm-add-address').value = 'https://new.outpost.example';
  sent.length = 0;
  document.querySelector('.dm-add-form').dispatchEvent(new window.Event('submit', { bubbles: true, cancelable: true }));
  assert.equal(sent.find((m) => m.action === 'launcher_save_favorite')?.payload?.address, 'https://new.outpost.example');
  assert.equal(document.querySelector('.dm-add-form'), null);

  // Legacy selectTab('sites') aliases cleanly onto unified Home.
  app.selectTab('sites');
  assert.equal(app.getTab(), 'home');

  // Classic 文/A icon + 7-language dropdown picker updates UI & syncs embedded Studio lang!
  const localeBtn = document.getElementById('dm-lbar-locale');
  assert.ok(localeBtn.querySelector('svg'), '#dm-lbar-locale must display canonical 文/A SVG icon');
  localeBtn.click();
  const localeMenu = document.getElementById('dm-locale-menu');
  assert.ok(localeMenu);
  const localeCodes = [...localeMenu.querySelectorAll('[data-locale-option]')].map((el) => el.dataset.localeOption);
  assert.deepEqual(localeCodes, ['zh-Hans', 'zh-Hant', 'en', 'ja', 'ko', 'ru', 'es']);
  sent.length = 0;
  localeMenu.querySelector('[data-locale-option="ja"]').click();
  assert.equal(app.getLocale(), 'ja');
  assert.equal(document.documentElement.lang, 'ja');
  assert.equal(sent.find((m) => m.action === 'update_settings')?.payload?.locale, 'ja');
  assert.match(document.getElementById('dm-tab-home').textContent, /コミュニティ一覧/);

  // Embedded Studio URL picks up the active 7-language locale (`ja`).
  app.openEmbeddedStudio({
    url: 'http://127.0.0.1:41234/studio-proxy/?persona=gags#atelier',
    persona: 'gags',
    title: 'GAGS',
  });
  const jaEmbedUrl = new URL(document.getElementById('dm-studio-embed-frame').src);
  assert.equal(jaEmbedUrl.searchParams.get('lang'), 'ja');
  assert.equal(jaEmbedUrl.searchParams.get('theme'), 'dark');
  app.closeEmbeddedStudio();

  // Escape closes open popover cleanly.
  document.getElementById('dm-lbar-locale').click();
  assert.ok(document.getElementById('dm-locale-menu'));
  window.dispatchEvent(new window.KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  assert.equal(document.getElementById('dm-locale-menu'), null);
});

test('Markdown release notes render safely in Settings, Desktop Changelog modal, and Web Launcher Download tab', async (t) => {
  const { document } = setupDom(t);
  const sampleMd = [
    '## v0.1.2 更新亮点',
    '- **连续轨迹**：支持 `SS14` 风格平滑移动与 [发布页](https://dmrun.org/releases) 链接',
    '- 忽略危险链接 [点我](javascript:alert(1)) 与 <script>alert(2)</script>',
    '> 无弹窗 Windows 更新器',
  ].join('\n');

  // 1. Direct renderMarkdownInto XSS & structure check
  const box = document.createElement('div');
  renderMarkdownInto(document, box, sampleMd);
  assert.equal(box.querySelector('script'), null, 'must never create script elements');
  assert.equal(box.querySelector('h4.dm-md-h2')?.textContent, 'v0.1.2 更新亮点');
  assert.equal(box.querySelectorAll('ul.dm-md-list li').length, 2);
  assert.equal(box.querySelector('strong')?.textContent, '连续轨迹');
  assert.equal(box.querySelector('code')?.textContent, 'SS14');
  assert.equal(box.querySelector('blockquote.dm-md-quote')?.textContent, '无弹窗 Windows 更新器');
  const links = [...box.querySelectorAll('a')];
  assert.equal(links.length, 1, 'javascript: links must be downgraded to plain text');
  assert.equal(links[0].href, 'https://dmrun.org/releases');

  // 2. SettingsOverlay renders Markdown in updater card (no raw ## / ** markers)
  const overlay = new SettingsOverlay({
    doc: document,
    mount: document.getElementById('settings'),
    isNative: true,
    locale: 'zh-Hans',
    callbacks: { onUpdateSettings: () => {}, onSetTelemetryStream: () => {} },
  });
  overlay.open('update');
  overlay.applyUpdaterState({
    t: 'updater_state',
    status: 'available',
    currentVersion: '0.1.1',
    latestVersion: '0.1.2',
    releaseNotes: sampleMd,
  });
  const notesEl = document.querySelector('#dm-settings-updater-card .dm-updater-notes');
  assert.ok(notesEl, 'updater notes container must exist');
  assert.equal(notesEl.querySelector('h4.dm-md-h2')?.textContent, 'v0.1.2 更新亮点');
  assert.equal(notesEl.querySelectorAll('ul li').length, 2);
  assert.doesNotMatch(notesEl.textContent, /^##|\*\*连续轨迹\*\*/);
  overlay.close();

  // 3. WebLauncherAdapter parses release_notes + published_at and renders Changelog card + modal
  const adapter = new WebLauncherAdapter({
    fetchImpl: async (url) => {
      if (String(url).includes('/api/v1/releases')) {
        return {
          ok: true,
          json: async () => ({
            version: '0.1.2',
            published_at: '2026-12-10T02:00:00Z',
            release_notes: sampleMd,
            artifacts: [
              {
                platform: 'windows',
                label: 'Windows Installer (.exe)',
                label_zh: 'Windows 安装包 (.exe)',
                filename: 'DMRun-Client-Setup-0.1.2-x86_64.exe',
                urls: {
                  cn: 'https://mirror.example.org/releases/DMRun-Client-Setup-0.1.2-x86_64.exe',
                  global: 'https://dmrun.org/releases/DMRun-Client-Setup-0.1.2-x86_64.exe',
                },
              },
            ],
          }),
        };
      }
      return { ok: false, status: 404, json: async () => ({}) };
    },
    storage: null,
  });
  const app = new LauncherApp({
    doc: document,
    mount: document.getElementById('mount'),
    adapter,
    locale: 'zh-Hans',
  });
  await new Promise((r) => setTimeout(r, 25));

  // Web Download tab displays rendered Markdown changelog card
  app.selectTab('download');
  const clCard = document.getElementById('dm-web-changelog-card');
  assert.ok(clCard, 'Web Download tab must render #dm-web-changelog-card');
  assert.match(clCard.textContent, /2026-12-10/);
  assert.equal(clCard.querySelector('#dm-web-changelog-body h4.dm-md-h2')?.textContent, 'v0.1.2 更新亮点');
  assert.equal(clCard.querySelector('#dm-web-changelog-body script'), null);

  // Clicking the Changelog pill button on the Download card opens #dm-changelog-modal with rendered Markdown
  const clBtn = document.getElementById('dm-download-changelog-btn');
  assert.ok(clBtn, 'Download card must include #dm-download-changelog-btn');
  clBtn.click();
  const clModal = document.getElementById('dm-changelog-modal');
  assert.ok(clModal, 'Changelog modal must open');
  assert.equal(clModal.querySelector('#dm-changelog-modal-body strong')?.textContent, '连续轨迹');
  app.closeModals();

  // Clicking the topbar version badge also opens #dm-changelog-modal
  const verBtn = document.getElementById('dm-lbar-changelog');
  assert.ok(verBtn, 'Topbar version badge must be clickable for changelog');
  verBtn.click();
  assert.ok(document.getElementById('dm-changelog-modal'));
  app.closeModals();
  app.dispose();
  overlay.dispose();
});

test('selectLocalizedReleaseNotes switches bilingual changelogs automatically between Chinese and English across UI surfaces', async (t) => {
  const { document } = setupDom(t);

  const headedNotes = [
    '## DMRun v0.1.22',
    '',
    '### English',
    '',
    '#### World Builder',
    '- Playtest rooms live in an isolated world process.',
    '',
    '---',
    '',
    '### 简体中文',
    '',
    '#### 世界建造',
    '- 在独立世界进程中实时试玩房间。',
  ].join('\n');

  const hrNotes = [
    '- Fixed SIDE_MAP character depth sorting in both desktop and web clients.',
    '- Added federated Hub registry validation.',
    '',
    '---',
    '',
    '- 修复桌面端与网页端在 SIDE_MAP 模式下的角色图层遮挡问题。',
    '- 新增联邦化 Hub 注册表校验。',
  ].join('\n');

  const monoNotes = '- Single-language hotfix for connection timeouts.';

  // 1. Explicit English / 简体中文 headings
  const zhHeaded = selectLocalizedReleaseNotes(headedNotes, 'zh-Hans');
  assert.match(zhHeaded, /DMRun v0\.1\.22/);
  assert.match(zhHeaded, /世界建造/);
  assert.doesNotMatch(zhHeaded, /World Builder/);
  assert.doesNotMatch(zhHeaded, /### 简体中文/);

  const zhHantHeaded = selectLocalizedReleaseNotes(headedNotes, 'zh-Hant');
  assert.match(zhHantHeaded, /世界建造/);
  assert.doesNotMatch(zhHantHeaded, /World Builder/);

  for (const loc of ['en', 'ja', 'ko', 'ru', 'es']) {
    const enHeaded = selectLocalizedReleaseNotes(headedNotes, loc);
    assert.match(enHeaded, /DMRun v0\.1\.22/);
    assert.match(enHeaded, /World Builder/);
    assert.doesNotMatch(enHeaded, /世界建造/);
    assert.doesNotMatch(enHeaded, /### English/);
  }

  // 2. Horizontal-rule separated bilingual notes (v0.1.21 style)
  const zhHr = selectLocalizedReleaseNotes(hrNotes, 'zh-Hans');
  assert.match(zhHr, /图层遮挡问题/);
  assert.doesNotMatch(zhHr, /depth sorting/);

  const enHr = selectLocalizedReleaseNotes(hrNotes, 'en');
  assert.match(enHr, /depth sorting/);
  assert.doesNotMatch(enHr, /图层遮挡问题/);

  const jaHr = selectLocalizedReleaseNotes(hrNotes, 'ja');
  assert.match(jaHr, /depth sorting/);
  assert.doesNotMatch(jaHr, /图层遮挡问题/);

  // 3. Monolingual notes remain intact
  assert.equal(selectLocalizedReleaseNotes(monoNotes, 'zh-Hans'), monoNotes);
  assert.equal(selectLocalizedReleaseNotes(monoNotes, 'en'), monoNotes);

  // 4. LauncherApp dynamically switches changelog, release history, modal, and SettingsOverlay on setLocale()
  const adapter = new WebLauncherAdapter({
    fetchImpl: async (url) => {
      if (String(url).includes('/api/v1/releases')) {
        return {
          ok: true,
          json: async () => ({
            version: '0.1.22',
            published_at: '2026-12-14T05:00:00Z',
            release_notes: headedNotes,
            artifacts: [
              {
                platform: 'windows',
                label: 'Windows Installer (.exe)',
                label_zh: 'Windows 安装包 (.exe)',
                filename: 'DMRun-Client-Setup-x86_64.exe',
                urls: {
                  cn: 'https://mirror.example.org/releases/DMRun-Client-Setup-x86_64.exe',
                  global: 'https://dmrun.org/releases/DMRun-Client-Setup-x86_64.exe',
                },
              },
            ],
            history: [
              {
                version: '0.1.22',
                tag: 'v0.1.22',
                published_at: '2026-12-14T05:00:00Z',
                is_latest: true,
                release_notes: headedNotes,
                artifacts: [
                  {
                    platform: 'windows',
                    label: 'Windows Installer (.exe)',
                    label_zh: 'Windows 安装包 (.exe)',
                    filename: 'DMRun-Client-Setup-x86_64.exe',
                    urls: {
                      cn: 'https://mirror.example.org/releases/v0.1.22/DMRun-Client-Setup-x86_64.exe',
                      global: 'https://dmrun.org/releases/v0.1.22/DMRun-Client-Setup-x86_64.exe',
                    },
                  },
                ],
              },
              {
                version: '0.1.21',
                tag: 'v0.1.21',
                published_at: '2026-12-13T09:00:00Z',
                is_latest: false,
                release_notes: hrNotes,
                artifacts: [
                  {
                    platform: 'windows',
                    label: 'Windows Installer (.exe)',
                    label_zh: 'Windows 安装包 (.exe)',
                    filename: 'DMRun-Client-Setup-x86_64.exe',
                    urls: {
                      cn: 'https://mirror.example.org/releases/v0.1.21/DMRun-Client-Setup-x86_64.exe',
                      global: 'https://dmrun.org/releases/v0.1.21/DMRun-Client-Setup-x86_64.exe',
                    },
                  },
                ],
              },
            ],
          }),
        };
      }
      return { ok: false, status: 404, json: async () => ({}) };
    },
    storage: null,
  });

  const app = new LauncherApp({
    doc: document,
    mount: document.getElementById('mount'),
    adapter,
    locale: 'zh-Hans',
  });
  await new Promise((r) => setTimeout(r, 25));
  app.selectTab('download');

  const v21HistoryNotes = () =>
    document.querySelector('[data-history-tag="v0.1.21"] .dm-history-notes-body')?.textContent ?? '';
  assert.match(document.getElementById('dm-web-changelog-body')?.textContent ?? '', /世界建造/);
  assert.doesNotMatch(document.getElementById('dm-web-changelog-body')?.textContent ?? '', /World Builder/);
  assert.match(v21HistoryNotes(), /图层遮挡问题/);
  assert.doesNotMatch(v21HistoryNotes(), /depth sorting/);

  app.setLocale('en');
  assert.match(document.getElementById('dm-web-changelog-body')?.textContent ?? '', /World Builder/);
  assert.doesNotMatch(document.getElementById('dm-web-changelog-body')?.textContent ?? '', /世界建造/);
  assert.match(v21HistoryNotes(), /depth sorting/);
  assert.doesNotMatch(v21HistoryNotes(), /图层遮挡问题/);

  app.setLocale('ja');
  assert.match(document.getElementById('dm-web-changelog-body')?.textContent ?? '', /World Builder/);
  assert.doesNotMatch(document.getElementById('dm-web-changelog-body')?.textContent ?? '', /世界建造/);

  document.getElementById('dm-download-changelog-btn')?.click();
  assert.match(document.getElementById('dm-changelog-modal-body')?.textContent ?? '', /World Builder/);
  assert.doesNotMatch(document.getElementById('dm-changelog-modal-body')?.textContent ?? '', /世界建造/);
  app.closeModals();

  const overlay = new SettingsOverlay({
    doc: document,
    mount: document.getElementById('settings'),
    isNative: true,
    locale: 'en',
    callbacks: { onUpdateSettings: () => {}, onSetTelemetryStream: () => {} },
  });
  overlay.open('update');
  overlay.applyUpdaterState({
    t: 'updater_state',
    status: 'available',
    currentVersion: '0.1.21',
    latestVersion: '0.1.22',
    releaseNotes: headedNotes,
  });
  assert.match(document.querySelector('#dm-settings-updater-card .dm-updater-notes')?.textContent ?? '', /World Builder/);
  assert.doesNotMatch(document.querySelector('#dm-settings-updater-card .dm-updater-notes')?.textContent ?? '', /世界建造/);
  overlay.setLocale('zh-Hans');
  assert.match(document.querySelector('#dm-settings-updater-card .dm-updater-notes')?.textContent ?? '', /世界建造/);
  assert.doesNotMatch(document.querySelector('#dm-settings-updater-card .dm-updater-notes')?.textContent ?? '', /World Builder/);
  overlay.dispose();
  app.dispose();
});

test('WebLauncherAdapter defaults to empty favorites and prunes legacy cached Local DMRun Server without removing custom favorites', async (t) => {
  const { document } = setupDom(t);

  // Helper checks: matches only legacy auto-seeded Local DMRun Server, never custom user favorites.
  assert.equal(isLegacyDefaultLocalFavorite({ name: 'Local DMRun Server', address: 'http://127.0.0.1:8380', description: '' }), true);
  assert.equal(
    isLegacyDefaultLocalFavorite({ name: 'Custom Name', address: 'http://127.0.0.1:8380/', description: 'Local development instance (dmrun run ... --http 8380)' }),
    true,
  );
  assert.equal(isLegacyDefaultLocalFavorite({ name: 'Local Dev', address: 'http://127.0.0.1:8380', description: 'Local test world' }), false);
  assert.equal(isLegacyDefaultLocalFavorite({ name: 'Local DMRun Server', address: 'https://real.example', description: '' }), false);

  // 1. Fresh WebLauncherAdapter starts with empty favorites (no hardcoded Local DMRun Server).
  const freshAdapter = new WebLauncherAdapter({
    fetchImpl: async () => new Response('not found', { status: 404 }),
    storage: document.defaultView.localStorage,
    openUrl: () => {},
  });
  const freshApp = new LauncherApp({
    doc: document,
    mount: document.getElementById('mount'),
    adapter: freshAdapter,
    locale: 'zh-Hans',
  });
  t.after(() => freshApp.dispose());
  await new Promise((r) => setTimeout(r, 25));
  assert.equal(document.querySelectorAll('.dm-station-card').length, 0);
  assert.doesNotMatch(document.getElementById('mount').textContent, /Local DMRun Server/);

  // 2. Legacy cached localStorage entries are pruned on construction while preserving custom user favorites.
  document.defaultView.localStorage.setItem(
    'dmrun-web-launcher:favorites',
    JSON.stringify([
      { name: 'Local DMRun Server', address: 'http://127.0.0.1:8380', description: 'Local development instance (dmrun run ... --http 8380)' },
      { name: 'Old Seed', address: 'http://127.0.0.1:8380', description: 'Local development instance' },
      { name: 'Custom Local', address: 'http://127.0.0.1:8380', description: 'My personal dev box' },
      { name: 'Orbital Relay', address: 'https://relay.example', description: 'Community station' },
    ]),
  );
  const mount2 = document.createElement('div');
  document.body.append(mount2);
  const migratedAdapter = new WebLauncherAdapter({
    fetchImpl: async () => new Response('not found', { status: 404 }),
    storage: document.defaultView.localStorage,
    openUrl: () => {},
  });
  const migratedApp = new LauncherApp({
    doc: document,
    mount: mount2,
    adapter: migratedAdapter,
    locale: 'zh-Hans',
  });
  t.after(() => { migratedApp.dispose(); mount2.remove(); });
  await new Promise((r) => setTimeout(r, 25));

  const persistedFavs = JSON.parse(document.defaultView.localStorage.getItem('dmrun-web-launcher:favorites'));
  assert.deepEqual(
    persistedFavs.map((f) => f.name),
    ['Custom Local', 'Orbital Relay'],
    'one-time localStorage cleanup must prune legacy Local DMRun Server while keeping custom favorites',
  );
  assert.doesNotMatch(mount2.textContent, /Local DMRun Server/);
  assert.match(mount2.textContent, /Custom Local/);
  assert.match(mount2.textContent, /Orbital Relay/);

  // 3. Even if a native host sends legacy Local DMRun Server in launcher_state, Discover/Home omits it.
  const mount3 = document.createElement('div');
  document.body.append(mount3);
  const nativeApp = new LauncherApp({
    doc: document,
    mount: mount3,
    adapter: new NativeLauncherAdapter(() => {}),
    locale: 'zh-Hans',
  });
  t.after(() => { nativeApp.dispose(); mount3.remove(); });
  nativeApp.applyLauncherState({
    t: 'launcher_state',
    version: '1.0.0',
    favorites: [
      { name: 'Local DMRun Server', address: 'http://127.0.0.1:8380', description: 'Local development instance (dmrun run ... --http 8380)' },
    ],
    recentAddresses: [],
    directory: {
      loading: false,
      activeMirror: 'https://dmrun.org/api/v1/servers',
      error: null,
      servers: [
        { id: 's1', name: 'Discovered Station', address: 'https://discovered.example', players: 12, online: true },
      ],
      discoveredMirrors: [],
    },
    probes: {},
    sessions: {},
    local: { dir: '', entries: [], error: null, runningDme: null },
    studio: {
      workspace: '', remoteUrl: '', remoteTokenSet: false, detectedWorkspaces: [], assetCounts: null,
      engineAvailable: true, enginePath: null, studioDistAvailable: true, vscodeExtPath: null,
      fleet: { remote: false, loading: false, error: null, instances: [] },
    },
  });
  assert.doesNotMatch(mount3.textContent, /Local DMRun Server/);
  assert.match(mount3.textContent, /Discovered Station/);
  assert.equal(mount3.querySelectorAll('.dm-station-card').length, 1);
});

test('Home Hero auto-rotation advances across stations, renders carousel controls, pauses on hover/modal/ribbon-pin, and cleans up on dispose', async (t) => {
  const { window, document } = setupDom(t);
  document.body.dataset.nativeMode = 'launcher';
  const adapter = new NativeLauncherAdapter(() => {});
  const app = new LauncherApp({
    doc: document,
    mount: document.getElementById('mount'),
    adapter,
    locale: 'zh-Hans',
    heroRotateIntervalMs: 40,
  });
  t.after(() => app.dispose());

  const waitForCondition = async (pred, timeoutMs = 500) => {
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
      if (pred()) return true;
      await new Promise((r) => setTimeout(r, 10));
    }
    return pred();
  };

  // With only 1 station, carousel controls must NOT appear.
  const makeState = (servers) => ({
    t: 'launcher_state',
    version: '1.0.0',
    favorites: [],
    recentAddresses: [],
    directory: {
      loading: false,
      activeMirror: 'https://dmrun.org/api/v1/servers',
      error: null,
      servers,
      discoveredMirrors: [],
    },
    probes: {},
    sessions: {},
    local: { dir: '', entries: [], error: null, runningDme: null },
    studio: {
      workspace: '', remoteUrl: '', remoteTokenSet: false, detectedWorkspaces: [], assetCounts: null,
      engineAvailable: true, enginePath: null, studioDistAvailable: true, vscodeExtPath: null,
      fleet: { remote: false, loading: false, error: null, instances: [] },
    },
  });

  app.applyLauncherState(makeState([
    { id: 'a', name: 'Alpha Deck', address: 'https://alpha.example', players: 30, online: true },
  ]));
  assert.equal(document.getElementById('dm-hero-carousel-controls'), null);

  // With 2 online + 1 offline station, rotationList contains the 2 online stations.
  app.applyLauncherState(makeState([
    { id: 'a', name: 'Alpha Deck', address: 'https://alpha.example', players: 30, online: true },
    { id: 'b', name: 'Beta Outpost', address: 'https://beta.example', players: 20, online: true },
    { id: 'c', name: 'Gamma Offline', address: 'https://gamma.example', players: 0, online: false },
  ]));

  const controls = document.getElementById('dm-hero-carousel-controls');
  assert.ok(controls, 'Hero carousel controls must render when >= 2 rotation candidates exist');
  assert.ok(document.getElementById('dm-hero-prev'));
  assert.ok(document.getElementById('dm-hero-next'));
  assert.equal(controls.querySelectorAll('.dm-hero-dot').length, 2, 'must rotate only online stations when >= 2 are online');
  assert.equal(controls.querySelector('.dm-hero-carousel-count').textContent, '1 / 2');
  assert.match(document.getElementById('dm-home-hero').textContent, /精选世界/);
  assert.match(document.getElementById('dm-home-hero').textContent, /Alpha Deck/);

  // Auto-rotation tick advances Alpha Deck -> Beta Outpost.
  assert.equal(
    await waitForCondition(() => /Beta Outpost/.test(document.getElementById('dm-home-hero')?.textContent ?? '')),
    true,
    'auto-rotation must advance Hero to Beta Outpost',
  );
  assert.equal(document.querySelector('.dm-hero-carousel-count').textContent, '2 / 2');
  assert.ok(document.querySelectorAll('.dm-hero-dot')[1].classList.contains('active'));

  // Hovering #dm-home-hero pauses auto-rotation.
  document.getElementById('dm-home-hero').dispatchEvent(new window.MouseEvent('mouseenter'));
  await new Promise((r) => setTimeout(r, 110));
  assert.match(document.getElementById('dm-home-hero').textContent, /Beta Outpost/, 'hover must pause rotation');
  document.getElementById('dm-home-hero').dispatchEvent(new window.MouseEvent('mouseleave'));

  // Opening a modal also pauses auto-rotation.
  document.getElementById('dm-hero-prev').click();
  assert.match(document.getElementById('dm-home-hero').textContent, /Alpha Deck/);
  app.openDossierModal('https://alpha.example');
  await new Promise((r) => setTimeout(r, 110));
  assert.match(document.getElementById('dm-home-hero').textContent, /Alpha Deck/, 'open modal must pause rotation');
  app.closeModals();

  // Clicking #dm-hero-next / #dm-hero-prev / .dm-hero-dot navigates cleanly.
  document.getElementById('dm-hero-next').click();
  assert.match(document.getElementById('dm-home-hero').textContent, /Beta Outpost/);
  document.querySelectorAll('.dm-hero-dot')[0].click();
  assert.match(document.getElementById('dm-home-hero').textContent, /Alpha Deck/);

  // Clicking a directory station card pins the selection and pauses auto-rotation.
  document.querySelector('.dm-station-card[data-station-key="https://beta.example"]').click();
  assert.match(document.getElementById('dm-home-hero').textContent, /当前空间站/);
  assert.match(document.getElementById('dm-home-hero').textContent, /Beta Outpost/);
  await new Promise((r) => setTimeout(r, 110));
  assert.match(document.getElementById('dm-home-hero').textContent, /Beta Outpost/, 'directory card selection must stay pinned');

  // Resuming via carousel toggle re-enables auto-rotation.
  document.getElementById('dm-hero-rotate-toggle').click();
  assert.match(document.getElementById('dm-home-hero').textContent, /精选世界/);
  assert.equal(
    await waitForCondition(() => /Alpha Deck/.test(document.getElementById('dm-home-hero')?.textContent ?? '')),
    true,
    'resuming rotation must advance Hero back to Alpha Deck',
  );

  // Fallback: when fewer than 2 stations are online, rotates across all discovered stations.
  app.applyLauncherState(makeState([
    { id: 'a', name: 'Alpha Deck', address: 'https://alpha.example', players: 10, online: true },
    { id: 'c', name: 'Gamma Offline', address: 'https://gamma.example', players: 0, online: false },
  ]));
  assert.equal(document.querySelectorAll('.dm-hero-dot').length, 2);
  assert.equal(
    await waitForCondition(() => /Gamma Offline/.test(document.getElementById('dm-home-hero')?.textContent ?? '')),
    true,
    'when fewer than 2 stations are online, rotation must cover all discovered stations',
  );

  // Entering native in-game mode (nativeMode !== 'launcher') pauses hero rotation immediately.
  document.body.dataset.nativeMode = 'ingame';
  const beforeIngame = document.getElementById('dm-home-hero').textContent;
  await new Promise((r) => setTimeout(r, 110));
  assert.equal(document.getElementById('dm-home-hero').textContent, beforeIngame, 'nativeMode="ingame" must pause hero rotation');
  document.body.dataset.nativeMode = 'launcher';

  // Window blur pauses hero rotation and window focus resumes it cleanly.
  window.dispatchEvent(new window.Event('blur'));
  const beforeBlur = document.getElementById('dm-home-hero').textContent;
  await new Promise((r) => setTimeout(r, 110));
  assert.equal(document.getElementById('dm-home-hero').textContent, beforeBlur, 'window blur must pause hero rotation');
  window.dispatchEvent(new window.Event('focus'));
  const resumedTarget = /Gamma Offline/.test(beforeBlur) ? /Alpha Deck/ : /Gamma Offline/;
  assert.equal(
    await waitForCondition(() => resumedTarget.test(document.getElementById('dm-home-hero')?.textContent ?? '')),
    true,
    'window focus must resume hero rotation',
  );

  // Switching away from Home tab and disposing must cleanly stop the rotation timer (zero leaked ticks).
  app.selectTab('studio');
  app.dispose();
  let ticksAfterDispose = 0;
  const origRender = app.renderBody.bind(app);
  app.renderBody = () => { ticksAfterDispose += 1; return origRender(); };
  await new Promise((r) => setTimeout(r, 110));
  assert.equal(ticksAfterDispose, 0, 'dispose must clear hero rotation timer cleanly');
});

test('WebLauncherAdapter.fetchReleases fails over across mirror origins and canonical dmrun.org', async (t) => {
  const { document } = setupDom(t);

  // 1. URL builder maps hub.dmrun.org to portal origin, deduplicates, and appends canonical dmrun.org.
  assert.deepEqual(
    buildReleaseManifestUrls('/api/v1/releases', [
      'https://mirror-cn.example/api/v1/servers',
      'https://hub.dmrun.org/api/v1/servers',
      'https://mirror.custom.example:8443/api/v1/servers',
      'https://dmrun.org/api/v1/servers',
    ]),
    [
      '/api/v1/releases',
      'https://mirror-cn.example/api/v1/releases',
      'https://dmrun.org/api/v1/releases',
      'https://mirror.custom.example:8443/api/v1/releases',
    ],
  );

  // 2. End-to-end failover: primary 503 -> mirror 1 invalid JSON -> mirror 2 throws -> canonical dmrun.org 200 succeeds!
  const fetchedReleasesUrls = [];
  const mockFetch = async (url) => {
    const s = String(url);
    if (s.endsWith('/api/v1/releases')) fetchedReleasesUrls.push(s);
    if (s === '/api/v1/releases') return new Response('primary down', { status: 503 });
    if (s === 'https://mirror-empty.example/api/v1/releases') return Response.json({ ok: true });
    if (s === 'https://mirror-cn.example/api/v1/releases') throw new Error('ECONNRESET');
    if (s === 'https://dmrun.org/api/v1/releases') {
      return Response.json({
        version: '0.4.2',
        published_at: '2026-12-10T06:00:00Z',
        release_notes: '## Failover Verified\n- Mirror failover active',
        artifacts: [
          {
            platform: 'windows',
            label: 'Windows Installer (.exe)',
            filename: 'DMRun-Client-Setup-0.4.2-x86_64.exe',
            urls: {
              cn: 'https://mirror-cn.example/releases/DMRun-Client-Setup-0.4.2-x86_64.exe',
              global: 'https://dmrun.org/releases/DMRun-Client-Setup-0.4.2-x86_64.exe',
            },
          },
        ],
      });
    }
    return new Response('not found', { status: 404 });
  };

  const adapter = new WebLauncherAdapter({
    fetchImpl: mockFetch,
    storage: null,
    defaultMirrors: [
      'https://mirror-empty.example/api/v1/servers',
      'https://mirror-cn.example/api/v1/servers',
    ],
    openUrl: () => {},
  });
  const app = new LauncherApp({
    doc: document,
    mount: document.getElementById('mount'),
    adapter,
    locale: 'zh-Hans',
  });
  t.after(() => app.dispose());

  await new Promise((r) => setTimeout(r, 40));

  assert.deepEqual(fetchedReleasesUrls, [
    '/api/v1/releases',
    'https://mirror-empty.example/api/v1/releases',
    'https://mirror-cn.example/api/v1/releases',
    'https://dmrun.org/api/v1/releases',
  ]);
  assert.equal(document.getElementById('dm-lbar-changelog')?.textContent, 'v0.4.2');
  app.selectTab('download');
  assert.match(document.getElementById('dm-web-changelog-body')?.textContent ?? '', /Failover Verified/);
  assert.equal(
    document.querySelector('#dm-web-download-card a[data-artifact-kind="win-exe"]')?.href,
    'https://mirror-cn.example/releases/DMRun-Client-Setup-0.4.2-x86_64.exe',
  );
});

test('Hub Unified Login: BYOND One-Click failover + poll + Bind DMRun, 8-char fallback redeem, pure dmrun.org claim/link, and Host @dmrun ckey notice', async (t) => {
  const { window, document } = setupDom(t);

  const makePassport = (claims) => {
    const payload = Buffer.from(JSON.stringify({
      iss: 'https://dmrun.org',
      sub: 'user-1',
      iat: Math.floor(Date.now() / 1000) - 10,
      exp: Math.floor(Date.now() / 1000) + 3600,
      namespace: 'dmrun',
      ...claims,
    }), 'utf8').toString('base64url');
    return `dmrp1.${payload}.fakesig`;
  };

  // 1. deriveHubApiOrigins puts pageOrigin first, deduplicates, and ends with https://dmrun.org.
  assert.deepEqual(
    deriveHubApiOrigins(
      [
        'https://mirror-cn.example/api/v1/servers',
        'https://custom.mirror.example:8443/api/v1/servers',
      ],
      'https://mirror-edge.example',
    ),
    [
      'https://mirror-edge.example',
      'https://mirror-cn.example',
      'https://custom.mirror.example:8443',
      'https://dmrun.org',
    ],
  );
  assert.deepEqual(
    deriveHubApiOrigins(['https://hub.dmrun.org/api/v1/servers']),
    ['https://dmrun.org'],
  );

  // 2. decodeHubPassportSummary decodes valid tokens and rejects expired tokens.
  const expiredToken = makePassport({
    key: 'OldUser',
    ckey: 'olduser',
    exp: Math.floor(Date.now() / 1000) - 5,
  });
  assert.equal(decodeHubPassportSummary(expiredToken), null);
  const byondOnlyPassport = makePassport({
    key: 'Alice',
    ckey: 'alice',
    email: null,
    email_verified: false,
    byond_ckey: 'alice',
    byond_display_key: 'Alice',
    byond_verified: true,
    has_dmrun_account: false,
  });
  const boundPassport = makePassport({
    key: 'Alice',
    ckey: 'alice',
    email: 'alice@example.com',
    email_verified: true,
    byond_ckey: 'alice',
    byond_display_key: 'Alice',
    byond_verified: true,
    has_dmrun_account: true,
  });
  const decoded = decodeHubPassportSummary(byondOnlyPassport);
  assert.equal(decoded?.byondVerified, true);
  assert.equal(decoded?.hasDmrunAccount, false);
  assert.equal(decoded?.byondDisplayKey, 'Alice');

  const waitFor = async (pred, timeoutMs = 800) => {
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
      if (pred()) return true;
      await new Promise((r) => setTimeout(r, 10));
    }
    return pred();
  };

  // 3. End-to-end WebLauncherAdapter BYOND One-Click with mirror failover -> poll verified -> Bind DMRun account!
  const opened = [];
  const apiCalls = [];
  let pollCount = 0;
  const mockFetch = async (url, init = {}) => {
    const s = String(url);
    const body = init.body ? JSON.parse(String(init.body)) : null;
    const authHeader = init.headers?.Authorization ?? init.headers?.authorization ?? null;
    if (s.includes('/api/v1/auth/')) {
      apiCalls.push({ url: s, method: init.method || 'GET', body, authHeader });
    }
    if (s === 'https://mirror-down.example/api/v1/auth/byond/start') {
      return new Response('mirror down', { status: 503 });
    }
    if (s === 'https://dmrun.org/api/v1/auth/byond/start') {
      return Response.json({
        ok: true,
        session_id: 'sess-oneclick-1',
        mode: body?.mode || 'login',
        byond_url: 'byond://auth.dmrun.org:8382',
        expires_in: 300,
      });
    }
    if (s === 'https://dmrun.org/api/v1/auth/byond/poll?session_id=sess-oneclick-1') {
      pollCount += 1;
      if (pollCount <= 1) return Response.json({ status: 'pending' });
      return Response.json({
        status: 'verified',
        passport: byondOnlyPassport,
      });
    }
    if (s === 'https://dmrun.org/api/v1/auth/send-code') {
      return Response.json({ ok: true, expires_in: 900, cooldown: 60 });
    }
    if (s === 'https://dmrun.org/api/v1/auth/byond/bind-dmrun') {
      assert.equal(authHeader, `Bearer ${byondOnlyPassport}`);
      assert.equal(body.email, 'alice@example.com');
      assert.equal(body.code, '654321');
      assert.equal(body.password, 'supersecret8');
      return Response.json({ ok: true, passport: boundPassport });
    }
    if (s === 'https://dmrun.org/api/v1/auth/byond/redeem') {
      assert.equal(body.code, 'WXYZ-1234');
      return Response.json({ ok: true, passport: byondOnlyPassport });
    }
    return new Response('not found', { status: 404 });
  };

  const adapter = new WebLauncherAdapter({
    fetchImpl: mockFetch,
    storage: window.localStorage,
    openUrl: (url, newTab) => opened.push({ url, newTab }),
    defaultMirrors: ['https://mirror-down.example/api/v1/servers'],
    hubOrigin: null,
    hubPollIntervalMs: 15,
  });
  const app = new LauncherApp({
    doc: document,
    mount: document.getElementById('mount'),
    adapter,
    locale: 'zh-Hans',
  });
  t.after(() => app.dispose());

  // Open auth modal from Web topbar account pill!
  document.getElementById('dm-lbar-account').click();
  assert.ok(document.getElementById('dm-auth-modal'));
  const oneClickBtn = document.getElementById('dm-btn-byond-oneclick');
  assert.ok(oneClickBtn, '#dm-btn-byond-oneclick must render in Auth modal');
  assert.match(oneClickBtn.textContent, /BYOND 一键登录/);

  // Click BYOND One-Click -> fails over from mirror-down.example to dmrun.org -> opens DreamSeeker -> polls to verified!
  oneClickBtn.click();
  assert.equal(
    await waitFor(() => Boolean(document.getElementById('dm-btn-byond-cancel'))),
    true,
    'pending waiting box must appear after start',
  );
  assert.deepEqual(opened, [{ url: 'byond://auth.dmrun.org:8382', newTab: false }]);
  assert.equal(document.getElementById('dm-btn-byond-reopen')?.getAttribute('href'), 'byond://auth.dmrun.org:8382');
  assert.ok(
    apiCalls.some((c) => c.url === 'https://mirror-down.example/api/v1/auth/byond/start'),
    'must attempt first mirror before failing over',
  );
  assert.ok(
    apiCalls.some((c) => c.url === 'https://dmrun.org/api/v1/auth/byond/start'),
    'must fail over to dmrun.org',
  );

  // Wait for poll -> verified -> displays BYOND Verified badge (no @dmrun) + Bind DMRun button!
  assert.equal(
    await waitFor(() => Boolean(document.getElementById('dm-hub-account-card'))),
    true,
    'poll verified must transition to #dm-hub-account-card',
  );
  assert.equal(window.localStorage.getItem('dmrun-web-launcher:hubPassport'), byondOnlyPassport);
  const hubCard = document.getElementById('dm-hub-account-card');
  assert.match(hubCard.textContent, /BYOND 已验证 · Alice/);
  assert.doesNotMatch(hubCard.textContent, /Alice@dmrun/);
  assert.equal(document.getElementById('dm-lbar-account')?.dataset.signedIn, 'true');

  // Toggle Bind DMRun form, send purpose:'bind' code, and submit hub_bind_dmrun!
  const openBindBtn = document.getElementById('dm-btn-open-bind-dmrun');
  assert.ok(openBindBtn, '#dm-btn-open-bind-dmrun must be shown when !hasDmrunAccount');
  openBindBtn.click();
  const bindForm = document.getElementById('dm-bind-dmrun-form');
  assert.ok(bindForm);
  const emailIn = document.getElementById('dm-bind-email');
  emailIn.value = 'alice@example.com';
  emailIn.dispatchEvent(new window.Event('input'));
  document.getElementById('dm-btn-bind-send-code').click();
  assert.equal(
    await waitFor(() => apiCalls.some((c) => c.url.endsWith('/api/v1/auth/send-code') && c.body?.purpose === 'bind')),
    true,
    'must call send-code with purpose=bind',
  );

  const codeIn = document.getElementById('dm-bind-code');
  const passIn = document.getElementById('dm-bind-password');
  codeIn.value = '654321';
  codeIn.dispatchEvent(new window.Event('input'));
  passIn.value = 'supersecret8';
  passIn.dispatchEvent(new window.Event('input'));
  document.getElementById('dm-bind-dmrun-form').dispatchEvent(new window.Event('submit', { bubbles: true, cancelable: true }));

  assert.equal(
    await waitFor(() => /已绑定 DMRun 账号 \(alice@example\.com\)/.test(document.getElementById('dm-hub-account-card')?.textContent ?? '')),
    true,
    'binding DMRun account must update card to show bound email pill',
  );
  assert.equal(document.getElementById('dm-btn-open-bind-dmrun'), null);
  assert.equal(window.localStorage.getItem('dmrun-web-launcher:hubPassport'), boundPassport);

  // Logout clears passport & localStorage, then test 8-char fallback code redemption!
  document.getElementById('dm-btn-hub-logout').click();
  assert.equal(window.localStorage.getItem('dmrun-web-launcher:hubPassport'), null);
  assert.ok(document.getElementById('dm-btn-byond-oneclick'));

  // Start again with poll stuck pending, verify copyable address + Ctrl+O hint, then redeem via 8-char fallback code!
  pollCount = -100; // keep poll pending
  document.getElementById('dm-btn-byond-oneclick').click();
  assert.equal(
    await waitFor(() => Boolean(document.getElementById('dm-byond-fallback-code'))),
    true,
  );
  const addrInput = document.getElementById('dm-byond-addr');
  const copyBtn = document.getElementById('dm-btn-byond-copy');
  assert.ok(addrInput && addrInput.readOnly, 'must render readonly #dm-byond-addr input');
  assert.equal(addrInput.value, 'byond://auth.dmrun.org:8382');
  assert.ok(copyBtn, 'must render #dm-btn-byond-copy button');
  const hintText = document.querySelector('.dm-byond-fallback-hint')?.textContent ?? '';
  assert.match(hintText, /Ctrl\+O/);
  assert.match(hintText, /DreamSeeker/);
  const copiedValues = [];
  Object.defineProperty(window.navigator, 'clipboard', {
    configurable: true,
    value: { writeText: async (text) => { copiedValues.push(text); } },
  });
  copyBtn.click();
  assert.equal(await waitFor(() => copyBtn.textContent === '已复制'), true);
  assert.equal(copiedValues[0], 'byond://auth.dmrun.org:8382');

  const fbInput = document.getElementById('dm-byond-fallback-code');
  fbInput.value = 'WXYZ-1234';
  fbInput.dispatchEvent(new window.Event('input'));
  document.getElementById('dm-btn-byond-redeem').closest('form').dispatchEvent(
    new window.Event('submit', { bubbles: true, cancelable: true }),
  );
  assert.equal(
    await waitFor(() => Boolean(document.getElementById('dm-hub-account-card'))),
    true,
    '8-char fallback code redeem must authenticate and render #dm-hub-account-card',
  );

  // 4. Web Features tab renders #dm-host-ckey-notice reminding hosts about @dmrun in admins.txt / whitelists / configs!
  app.closeModals();
  app.selectTab('features');
  const webNotice = document.getElementById('dm-host-ckey-notice');
  assert.ok(webNotice, 'Web Features host guide must render #dm-host-ckey-notice');
  assert.match(webNotice.textContent, /@dmrun/);
  assert.match(webNotice.textContent, /admins\.txt/);

  // 5. Native mode: pure dmrun.org account shows <key>@dmrun + #dm-btn-claim-byond (mode:'link'),
  //    1-click Passport apply to passport_hub station, and Native Workshop Host card renders #dm-host-ckey-notice!
  const mountNative = document.createElement('div');
  document.body.append(mountNative);
  const sent = [];
  const nativeApp = new LauncherApp({
    doc: document,
    mount: mountNative,
    adapter: new NativeLauncherAdapter((msg) => sent.push(msg)),
    locale: 'zh-Hans',
  });
  t.after(() => { nativeApp.dispose(); mountNative.remove(); });

  const pureDmrunPassport = makePassport({
    key: 'Bob',
    ckey: 'bob',
    email: 'bob@example.com',
    email_verified: true,
    byond_verified: false,
    has_dmrun_account: true,
  });
  nativeApp.applyLauncherState({
    t: 'launcher_state',
    version: '1.0.0',
    favorites: [{ name: 'Passport Station', address: 'https://pass.station.example', description: 'Hub Passport' }],
    recentAddresses: [],
    directory: { loading: false, activeMirror: 'https://dmrun.org/api/v1/servers', error: null, servers: [], discoveredMirrors: [] },
    probes: {
      'https://pass.station.example': {
        online: true,
        players: 10,
        authConfig: { mode: 'email', passportHub: { enabled: true, issuer: 'https://dmrun.org' } },
      },
    },
    sessions: {},
    hubAccount: {
      key: 'Bob',
      ckey: 'bob',
      email: 'bob@example.com',
      emailVerified: true,
      byondVerified: false,
      hasDmrunAccount: true,
      passport: pureDmrunPassport,
    },
    local: { dir: '', entries: [], error: null, runningDme: null },
    studio: {
      workspace: '/ws', remoteUrl: '', remoteTokenSet: false, detectedWorkspaces: [], assetCounts: null,
      engineAvailable: true, enginePath: null, studioDistAvailable: true, vscodeExtPath: null,
      fleet: { remote: false, loading: false, error: null, instances: [] },
    },
  });

  nativeApp.openAuthModal('https://pass.station.example');
  const nativeHubCard = mountNative.querySelector('#dm-hub-account-card');
  assert.ok(nativeHubCard);
  assert.match(nativeHubCard.textContent, /Bob@dmrun/);
  const claimBtn = mountNative.querySelector('#dm-btn-claim-byond');
  assert.ok(claimBtn, 'pure dmrun.org account must display #dm-btn-claim-byond');
  sent.length = 0;
  claimBtn.click();
  assert.deepEqual(
    sent.find((m) => m.action === 'launcher_auth_submit')?.payload,
    { kind: 'hub_byond_start', mode: 'link', address: 'https://pass.station.example' },
  );

  const applyBtn = mountNative.querySelector('#dm-btn-apply-hub-passport');
  assert.ok(applyBtn, 'station with passportHub enabled must show 1-click apply button');
  sent.length = 0;
  applyBtn.click();
  assert.equal(sent.find((m) => m.action === 'launcher_auth_submit')?.payload?.kind, 'paste_passport');
  assert.equal(sent.find((m) => m.action === 'launcher_auth_submit')?.payload?.value, pureDmrunPassport);

  // Native Workshop Host card renders #dm-host-ckey-notice!
  nativeApp.closeModals();
  nativeApp.selectTab('host');
  const nativeNotice = mountNative.querySelector('#dm-host-ckey-notice');
  assert.ok(nativeNotice, 'Native Workshop Host card must render #dm-host-ckey-notice');
  assert.match(nativeNotice.textContent, /@dmrun/);
  assert.match(nativeNotice.textContent, /admins\.txt/);
});

test('SettingsOverlay preserves scrollTop on toggle/applySettingsState and resets on tab switch or fresh open', (t) => {
  const { document } = setupDom(t);
  const patches = [];
  const overlay = new SettingsOverlay({
    doc: document,
    mount: document.getElementById('settings'),
    isNative: true,
    locale: 'zh-Hans',
    callbacks: {
      onUpdateSettings: (p) => patches.push(p),
      onSetTelemetryStream: () => {},
    },
  });
  t.after(() => overlay.dispose());

  overlay.open();
  const drawer = document.querySelector('.dm-settings-drawer');
  const bodyEl = document.querySelector('.dm-settings-body');
  assert.ok(drawer && bodyEl, 'drawer and bodyEl must mount');

  // Emulate real Chromium/WebView2 behavior: detaching bodyEl inside replaceChildren() resets scrollTop to 0.
  const origReplace = drawer.replaceChildren.bind(drawer);
  drawer.replaceChildren = (...nodes) => {
    origReplace(...nodes);
    if (!drawer.contains(bodyEl)) bodyEl.scrollTop = 0;
  };

  bodyEl.scrollTop = 340;
  const spatialCb = document.getElementById('dm-opt-spatial');
  assert.ok(spatialCb, 'spatial acoustics checkbox must exist');
  spatialCb.focus();
  assert.equal(document.activeElement, spatialCb);

  // Toggle "空间声学" and round-trip applySettingsState() as Rust does.
  spatialCb.checked = false;
  spatialCb.dispatchEvent(new document.defaultView.Event('change'));
  assert.deepEqual(patches.at(-1), { audio: { spatialAcoustics: false } });
  overlay.applySettingsState({ audio: { spatial_acoustics: false } });

  assert.equal(bodyEl.scrollTop, 340, 'bodyEl.scrollTop must be preserved across applySettingsState()');
  assert.equal(document.activeElement?.id, 'dm-opt-spatial', 'focus must stay on toggled control');
  const tooltip = document.querySelector('.dm-settings-tooltip');
  assert.equal(tooltip?.classList.contains('open'), false, 'focus restoration must not pop a stray tooltip');

  // Clicking the already-active section tab keeps current scroll position.
  const allTab = drawer.querySelector('[data-settings-tab="all"]');
  allTab.click();
  assert.equal(bodyEl.scrollTop, 340);

  // Switching to a different category tab explicitly resets scrollTop to 0.
  const audioTab = drawer.querySelector('[data-settings-tab="audio"]');
  audioTab.click();
  assert.equal(bodyEl.scrollTop, 0, 'switching section tab must reset scrollTop to 0');

  // Scrolling, closing, and opening fresh resets scrollTop to 0.
  bodyEl.scrollTop = 210;
  overlay.close();
  overlay.open();
  assert.equal(bodyEl.scrollTop, 0, 'opening SettingsOverlay fresh from closed state must reset scrollTop to 0');
});

test('SettingsOverlay search looks through all sections and survives a rebuild', (t) => {
  const { document } = setupDom(t);
  const { Event, KeyboardEvent } = document.defaultView;
  const overlay = new SettingsOverlay({
    doc: document,
    mount: document.getElementById('settings'),
    isNative: true,
    locale: 'en',
    callbacks: { onUpdateSettings: () => {}, onSetTelemetryStream: () => {} },
  });
  t.after(() => overlay.dispose());
  overlay.open('general');
  const get = id => document.getElementById(id);
  const search = get('dm-settings-search');
  const type = value => {
    search.value = value;
    search.dispatchEvent(new Event('input'));
  };
  const listed = id => !get(id).closest('.dm-settings-miss, [hidden]');
  const tab = () => document.querySelector('[data-settings-tab][aria-pressed="true"]')?.dataset.settingsTab;
  const escape = () => search.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  assert.ok(listed('dm-opt-ui-scale'));
  assert.equal(listed('dm-opt-vsync'), false);

  search.focus();
  type(' vertical SYNC');
  assert.ok(listed('dm-opt-vsync'));
  assert.equal(listed('dm-opt-ui-scale'), false);
  assert.equal(listed('dm-opt-aa'), false);
  assert.equal(get('dm-opt-vol-master').closest('section').hidden, true);
  assert.equal(tab(), undefined);
  search.setSelectionRange(3, 5);
  get('dm-opt-vsync').click();
  assert.equal(document.activeElement, search);
  assert.deepEqual([search.value, search.selectionStart, search.selectionEnd], [' vertical SYNC', 3, 5]);
  assert.ok(listed('dm-opt-vsync'));
  assert.equal(listed('dm-opt-aa'), false);

  type('SMAA');
  assert.ok(listed('dm-opt-aa'), 'a choice of the row');
  type('muffle');
  assert.ok(listed('dm-opt-occlusion'), 'the description of the row');
  type('appearance');
  assert.ok(listed('dm-opt-ui-scale') && listed('dm-opt-locale'), 'the title of the card');

  type('rodio');
  assert.ok(document.querySelector('.dm-settings-none'), 'a readout of developer mode stays hidden');
  type('evictions');
  assert.ok(document.querySelector('.dm-settings-none'), 'a card of developer mode stays hidden');
  overlay.applySettingsState({ developerMode: true });
  assert.equal(document.querySelector('.dm-settings-none'), null);
  const telemetryCard = document.querySelector('[data-section="telemetry"]');
  assert.equal(telemetryCard.hidden, false);
  assert.equal(telemetryCard.getAttribute('aria-hidden'), 'false');
  overlay.applySettingsState({ developerMode: false });
  assert.equal(document.querySelector('[data-section="telemetry"]').getAttribute('aria-hidden'), 'true');

  type('check for updates');
  overlay.applyUpdaterState({ t: 'updater_state', status: 'up_to_date', currentVersion: '1.0.0' });
  assert.ok(listed('dm-updater-check-btn'));
  type('vertical');
  overlay.applyUpdaterState({ t: 'updater_state', status: 'idle', currentVersion: '1.0.0' });
  assert.equal(listed('dm-updater-check-btn'), false);

  escape();
  assert.equal(search.value, '');
  assert.ok(overlay.isOpen);
  assert.equal(tab(), 'general');
  assert.ok(listed('dm-opt-ui-scale'));
  assert.equal(listed('dm-opt-vsync'), false);
  escape();
  assert.equal(overlay.isOpen, false);

  overlay.open();
  type('vertical');
  document.querySelector('[data-settings-tab="audio"]').click();
  assert.equal(search.value, '');
  assert.ok(listed('dm-opt-vol-master'));
  for (const { code } of SUPPORTED_LOCALES) {
    overlay.setLocale(code);
    type('language');
    assert.ok(listed('dm-opt-locale'), code);
    type('qqq');
    assert.ok(document.querySelector('.dm-settings-none').textContent, code);
    type('');
  }
});

test('LauncherApp hides Local Key auth when pubkey_auth is false, auto-switches tabs, and localizes 404/pubkey_disabled', (t) => {
  const { document } = setupDom(t);
  const mount = document.createElement('div');
  document.body.append(mount);
  const sent = [];
  const app = new LauncherApp({
    doc: document,
    mount,
    adapter: new NativeLauncherAdapter((msg) => sent.push(msg)),
    locale: 'zh-Hans',
  });
  t.after(() => { app.dispose(); mount.remove(); });

  const makeState = (probes) => ({
    t: 'launcher_state',
    version: '1.0.0',
    localIdentityFingerprint: 'aa:bb:cc:dd:ee',
    favorites: [
      { name: 'EmailStation', address: 'https://email.station.example/play/', description: 'No pubkey' },
      { name: 'KeyStation', address: 'https://pubkey.station.example', description: 'Pubkey enabled' },
      { name: 'TokenStation', address: 'https://token.station.example', description: 'Token only' },
    ],
    recentAddresses: [],
    directory: {
      loading: false,
      activeMirror: 'https://dmrun.org/api/v1/servers',
      error: null,
      servers: [
        // Stale directory entry claims pubkeyAuth=true, but probe explicitly reports pubkey_auth=false.
        { name: 'EmailStation', address: 'https://email.station.example/play/', pubkeyAuth: true },
      ],
      discoveredMirrors: [],
    },
    probes,
    sessions: {},
    hubAccount: null,
    local: { dir: '', entries: [], error: null, runningDme: null },
    studio: {
      workspace: '/ws', remoteUrl: '', remoteTokenSet: false, detectedWorkspaces: [], assetCounts: null,
      engineAvailable: true, enginePath: null, studioDistAvailable: true, vscodeExtPath: null,
      fleet: { remote: false, loading: false, error: null, instances: [] },
    },
  });

  app.applyLauncherState(makeState({
    'https://email.station.example/play': {
      online: true,
      players: 12,
      authConfig: { mode: 'email', pubkey_auth: false, passport_hub: { enabled: true } },
    },
    'https://pubkey.station.example': {
      online: true,
      players: 4,
      authConfig: { mode: 'email', pubkeyAuth: true },
    },
    'https://token.station.example': {
      online: true,
      players: 1,
      authConfig: { mode: 'token', pubkeyAuth: false },
    },
  }));

  // 1. Server with pubkeyAuth=true exposes #dm-auth-pubkey-btn directly, and formats 404/pubkey_disabled cleanly.
  app.openAuthModal('https://pubkey.station.example');
  const keyBtn = mount.querySelector('#dm-auth-pubkey-btn');
  assert.ok(keyBtn, 'server with pubkeyAuth=true must render #dm-auth-pubkey-btn');
  sent.length = 0;
  keyBtn.click();
  assert.deepEqual(
    sent.find((m) => m.action === 'launcher_auth_submit')?.payload,
    { address: 'https://pubkey.station.example', kind: 'pubkey' },
  );

  // Raw HTTP 404 from pubkey submit renders friendly Chinese copy instead of "not_found (HTTP 404)".
  app.applyAuthFeedback({
    t: 'launcher_auth_feedback',
    address: 'https://pubkey.station.example',
    isError: true,
    message: 'not_found (HTTP 404)',
  });
  const feedbackEl = mount.querySelector('.dm-feedback-box.err');
  assert.ok(feedbackEl);
  assert.match(feedbackEl.textContent, /该服务器未启用本机密钥指纹登录/);
  assert.doesNotMatch(feedbackEl.textContent, /not_found \(HTTP 404\)/);

  // Explicit pubkey_disabled error formats cleanly in English too.
  app.setLocale('en');
  app.applyAuthFeedback({
    t: 'launcher_auth_feedback',
    address: 'https://pubkey.station.example',
    isError: true,
    message: 'pubkey_disabled',
  });
  assert.match(mount.querySelector('.dm-feedback-box.err').textContent, /does not have local key fingerprint sign-in enabled/);
  app.setLocale('zh-Hans');

  // 2. Opening server with pubkey_auth=false hides Local Key button and offers clean DMRun email OTP.
  app.openAuthModal('https://email.station.example/play/');
  assert.equal(mount.querySelector('#dm-auth-pubkey-btn'), null, 'Local Key button must be hidden when pubkey_auth=false');
  assert.ok(mount.querySelector('#dm-auth-otp-form'), 'Hub-enabled station opens clean DMRun email OTP form');

  // 3. Token-only station hides Local Key button and exposes manual token entry under advanced details.
  app.openAuthModal('https://token.station.example');
  assert.equal(mount.querySelector('#dm-auth-pubkey-btn'), null);
  assert.ok(mount.querySelector('#dm-auth-token'));
  assert.equal(mount.querySelector('#dm-auth-email-scope'), null, 'must never render cluttered hub-vs-server scope radio');

  // 4. Live probe update disabling pubkey_auth while modal is open hides #dm-auth-pubkey-btn immediately.
  app.openAuthModal('https://pubkey.station.example');
  assert.ok(mount.querySelector('#dm-auth-pubkey-btn'));
  app.applyLauncherState(makeState({
    'https://pubkey.station.example': {
      online: true,
      players: 4,
      authConfig: { mode: 'email', pubkey_auth: false },
    },
  }));
  assert.equal(mount.querySelector('#dm-auth-pubkey-btn'), null);
});

test('web Download tab renders recent 5 historical versions and switches mirror URLs cleanly', (t) => {
  const { document } = setupDom(t);
  const mount = document.getElementById('mount');
  const adapter = new WebLauncherAdapter({
    fetchImpl: async () => new Response('not needed', { status: 404 }),
    storage: null,
    openUrl: () => {},
  });
  const app = new LauncherApp({
    doc: document,
    mount,
    adapter,
    locale: 'zh-Hans',
  });
  t.after(() => app.dispose());
  app.selectTab('download');

  const makeHistoryEntry = (v, isLatest) => ({
    version: v,
    tag: `v${v}`,
    published_at: `2026-12-1${v.endsWith('11') ? '1' : '0'}T12:00:00Z`,
    release_notes: `## v${v}\n- Notes for ${v}`,
    is_latest: isLatest,
    mirrors: {
      cn: {
        label: '社区直连镜像',
        baseUrl: 'https://mirror.example.org',
        files: [
          {
            os: 'windows',
            label: 'Windows Installer (.exe)',
            label_zh: 'Windows 一键安装程序 (.exe)',
            filename: 'DMRun-Client-Setup-x86_64.exe',
            url: `https://mirror.example.org/releases/v${v}/DMRun-Client-Setup-x86_64.exe`,
            sha256: 'a'.repeat(64),
            sizeBytes: 36_000_000,
          },
          {
            os: 'linux',
            label: 'Linux Portable (.tar.gz)',
            label_zh: 'Linux 便携压缩包 (.tar.gz)',
            filename: 'dmrun-client-linux-x86_64.tar.gz',
            url: `https://mirror.example.org/releases/v${v}/dmrun-client-linux-x86_64.tar.gz`,
            sha256: 'b'.repeat(64),
            sizeBytes: 24_000_000,
          },
        ],
      },
      global: {
        label: 'Global CDN',
        baseUrl: 'https://dmrun.org',
        files: [
          {
            os: 'windows',
            label: 'Windows Installer (.exe)',
            label_zh: 'Windows 一键安装程序 (.exe)',
            filename: 'DMRun-Client-Setup-x86_64.exe',
            url: `https://dmrun.org/releases/v${v}/DMRun-Client-Setup-x86_64.exe`,
            sha256: 'a'.repeat(64),
            sizeBytes: 36_000_000,
          },
          {
            os: 'linux',
            label: 'Linux Portable (.tar.gz)',
            label_zh: 'Linux 便携压缩包 (.tar.gz)',
            filename: 'dmrun-client-linux-x86_64.tar.gz',
            url: `https://dmrun.org/releases/v${v}/dmrun-client-linux-x86_64.tar.gz`,
            sha256: 'b'.repeat(64),
            sizeBytes: 24_000_000,
          },
        ],
      },
    },
  });

  // Pass 6 entries -> UI must strictly cap at 5.
  app.applyReleasesManifest({
    version: '0.1.11',
    published_at: '2026-12-11T12:00:00Z',
    release_notes: '## v0.1.11\n- Smooth 90 FPS animations',
    mirrors: makeHistoryEntry('0.1.11', true).mirrors,
    history: [
      makeHistoryEntry('0.1.11', true),
      makeHistoryEntry('0.1.10', false),
      makeHistoryEntry('0.1.9', false),
      makeHistoryEntry('0.1.8', false),
      makeHistoryEntry('0.1.7', false),
      makeHistoryEntry('0.1.6', false),
    ],
  });

  const histCard = document.getElementById('dm-web-history-card');
  assert.ok(histCard, 'history card must render when >=2 releases exist');
  const rows = Array.from(histCard.querySelectorAll('.dm-history-item'));
  assert.equal(rows.length, 5, 'history card must display at most 5 recent versions');
  assert.deepEqual(
    rows.map((el) => el.dataset.historyTag),
    ['v0.1.11', 'v0.1.10', 'v0.1.9', 'v0.1.8', 'v0.1.7'],
  );
  // First previous release (v0.1.10) is expanded by default for instant rollback access.
  assert.equal(rows[0].open, false);
  assert.equal(rows[1].open, true);

  // Default zh-Hans uses mirror URLs.
  const v0110LinkCn = histCard.querySelector('a[data-history-artifact="v0.1.10"]');
  assert.ok(v0110LinkCn);
  assert.match(v0110LinkCn.href, /^https:\/\/mirror\.example\.org\/releases\/v0\.1\.10\//);

  // Switching mirror toggle to global updates all historical download URLs immediately.
  const globalBtn = document.querySelector('#dm-download-mirror-seg button[data-download-mirror="global"]');
  assert.ok(globalBtn);
  globalBtn.click();
  const v0110LinkGlobal = document.querySelector('#dm-web-history-card a[data-history-artifact="v0.1.10"]');
  assert.ok(v0110LinkGlobal);
  assert.match(v0110LinkGlobal.href, /^https:\/\/dmrun\.org\/releases\/v0\.1\.10\//);

  // Verify every supported locale defines the 4 new history copy keys.
  for (const loc of SUPPORTED_LOCALES) {
    assert.ok(LAUNCHER_COPY[loc.code].historyTitle, `missing historyTitle in ${loc.code}`);
    assert.ok(LAUNCHER_COPY[loc.code].historySubtitle, `missing historySubtitle in ${loc.code}`);
    assert.ok(LAUNCHER_COPY[loc.code].historyLatestBadge, `missing historyLatestBadge in ${loc.code}`);
    assert.ok(LAUNCHER_COPY[loc.code].historyNotesToggle, `missing historyNotesToggle in ${loc.code}`);
  }
});

test('SettingsOverlay Performance preset, Ultra -> Balanced GI reset, reducePlaneFilters, gpuPreference across 7 locales, and launcher shortcut shield', (t) => {
  const { window, document } = setupDom(t);
  const patches = [];
  const overlay = new SettingsOverlay({
    doc: document,
    mount: document.body,
    isNative: true,
    locale: 'zh-Hans',
    callbacks: {
      onUpdateSettings: (patch) => patches.push(patch),
      onSetTelemetryStream: () => {},
      onSaveSsoProviders: () => {},
      onSaveDirectoryMirrors: () => {},
    },
  });
  overlay.open('display');

  // 1) Performance preset button exists first and applies full low-end GPU bundle.
  const presetBtns = Array.from(document.querySelectorAll('[data-preset-option]'));
  assert.deepEqual(
    presetBtns.map((b) => b.dataset.presetOption),
    ['performance', 'original', 'high', 'ultra'],
  );
  assert.equal(presetBtns[0].textContent, '极速 / 低配');
  assert.doesNotMatch(presetBtns[0].textContent, /[()（）]/);
  assert.ok(presetBtns[0].dataset.tooltip && presetBtns[0].dataset.tooltip.length > 10);

  patches.length = 0;
  presetBtns[0].click();
  assert.equal(overlay.getState().render.preset, 'performance');
  assert.equal(overlay.getState().render.resolutionScale, 1.0);
  assert.equal(overlay.getState().render.antiAliasing, 'off');
  assert.equal(overlay.getState().render.fogOfWar, false);
  assert.equal(overlay.getState().render.radianceCascades, false);
  assert.equal(overlay.getState().render.reducePlaneFilters, true);
  assert.equal(patches.at(-1)?.render?.preset, 'performance');
  assert.equal(patches.at(-1)?.render?.reducePlaneFilters, true);

  // 2) Ultra -> Balanced resets radianceCascades to false (regression fix) and reducePlaneFilters to false.
  document.querySelector('[data-preset-option="ultra"]').click();
  assert.equal(overlay.getState().render.radianceCascades, true);
  assert.equal(overlay.getState().render.fogOfWar, true);
  assert.equal(overlay.getState().render.antiAliasing, 'smaa');
  assert.equal(overlay.getState().render.reducePlaneFilters, false);

  document.querySelector('[data-preset-option="high"]').click();
  assert.equal(overlay.getState().render.preset, 'high');
  assert.equal(overlay.getState().render.antiAliasing, 'sharp-bilinear');
  assert.equal(overlay.getState().render.radianceCascades, false);
  assert.equal(overlay.getState().render.reducePlaneFilters, false);
  assert.equal(patches.at(-1)?.render?.radianceCascades, false);

  // Ultra -> Crisp Pixel also resets radianceCascades & antiAliasing & resolutionScale.
  document.querySelector('[data-preset-option="ultra"]').click();
  document.querySelector('[data-preset-option="original"]').click();
  assert.equal(overlay.getState().render.preset, 'original');
  assert.equal(overlay.getState().render.resolutionScale, 1.0);
  assert.equal(overlay.getState().render.antiAliasing, 'off');
  assert.equal(overlay.getState().render.radianceCascades, false);
  assert.equal(overlay.getState().render.reducePlaneFilters, false);

  // 3) reducePlaneFilters toggle + snake_case / camelCase inbound parsing.
  overlay.applySettingsState({ render: { reduce_plane_filters: true, gpu_preference: 'low_power' } });
  assert.equal(overlay.getState().render.reducePlaneFilters, true);
  assert.equal(overlay.getState().render.gpuPreference, 'low_power');
  const filterChk = document.getElementById('dm-opt-reduce-filters');
  const gpuSel = document.getElementById('dm-opt-gpu-pref');
  assert.equal(filterChk.checked, true);
  assert.equal(gpuSel.value, 'low_power');

  patches.length = 0;
  filterChk.checked = false;
  filterChk.dispatchEvent(new window.Event('change'));
  assert.deepEqual(patches.at(-1), { render: { preset: 'custom', reducePlaneFilters: false } });

  patches.length = 0;
  gpuSel.value = 'high_performance';
  gpuSel.dispatchEvent(new window.Event('change'));
  assert.equal(overlay.getState().render.gpuPreference, 'high_performance');
  assert.deepEqual(patches.at(-1), { render: { gpuPreference: 'high_performance' } });

  // 4) All 7 locales have concise, parenthetical-free labels and populated tooltips for all new controls.
  for (const loc of SUPPORTED_LOCALES) {
    overlay.setLocale(loc.code);
    const perfBtn = document.querySelector('[data-preset-option="performance"]');
    const fRow = document.getElementById('dm-opt-reduce-filters').closest('label');
    const gSel = document.getElementById('dm-opt-gpu-pref');
    const gRow = gSel.closest('label');
    assert.ok(perfBtn.textContent.trim().length > 0, `presetPerformance missing for ${loc.code}`);
    assert.doesNotMatch(perfBtn.textContent, /[()（）]/, `presetPerformance for ${loc.code} must be concise`);
    assert.ok(perfBtn.dataset.tooltip && perfBtn.dataset.tooltip.length > 10, `tipPresetPerformance missing for ${loc.code}`);
    assert.ok(fRow.textContent.trim().length > 0, `reducePlaneFilters missing for ${loc.code}`);
    assert.doesNotMatch(fRow.textContent, /[()（）]/, `reducePlaneFilters for ${loc.code} must be concise`);
    assert.ok(fRow.dataset.tooltip && fRow.dataset.tooltip.length > 10, `tipReducePlaneFilters missing for ${loc.code}`);
    assert.equal(gSel.options.length, 3);
    assert.ok(gRow.dataset.tooltip && gRow.dataset.tooltip.length > 10, `tipGpuPreference missing for ${loc.code}`);
  }
  overlay.close();

  // 5) LauncherApp prevents F3/F5/F7/Ctrl+S/Ctrl+F/Alt+Left and dragover/drop while keeping Ctrl+K and Ctrl+C.
  document.body.dataset.nativeMode = 'launcher';
  const mount = document.createElement('div');
  document.body.append(mount);
  const app = new LauncherApp({
    doc: document,
    mount,
    adapter: new NativeLauncherAdapter(() => {}),
    locale: 'zh-Hans',
  });
  for (const init of [
    { code: 'F3', key: 'F3' },
    { code: 'F5', key: 'F5' },
    { code: 'F7', key: 'F7' },
    { code: 'KeyF', key: 'f', ctrlKey: true },
    { code: 'KeyG', key: 'g', ctrlKey: true },
    { code: 'KeyP', key: 'p', ctrlKey: true },
    { code: 'KeyR', key: 'r', ctrlKey: true },
    { code: 'KeyS', key: 's', ctrlKey: true },
    { code: 'KeyU', key: 'u', ctrlKey: true },
    { code: 'ArrowLeft', key: 'ArrowLeft', altKey: true },
    { code: 'ArrowRight', key: 'ArrowRight', altKey: true },
  ]) {
    const ev = new window.KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init });
    window.dispatchEvent(ev);
    assert.equal(ev.defaultPrevented, true, `launcher must prevent ${init.code}`);
  }
  const ctrlC = new window.KeyboardEvent('keydown', { code: 'KeyC', key: 'c', ctrlKey: true, bubbles: true, cancelable: true });
  window.dispatchEvent(ctrlC);
  assert.equal(ctrlC.defaultPrevented, false, 'launcher must not block Ctrl+C');
  const dragEv = new window.Event('dragover', { bubbles: true, cancelable: true });
  document.dispatchEvent(dragEv);
  assert.equal(dragEv.defaultPrevented, true);
  const dropEv = new window.Event('drop', { bubbles: true, cancelable: true });
  document.dispatchEvent(dropEv);
  assert.equal(dropEv.defaultPrevented, true);
  app.dispose();
});

test('built native-shell and launcher-web bundles exist when built', () => {
  const nativeStyle = resolve(clientDir, 'dist/native-shell/style.css');
  const webIndex = resolve(clientDir, 'dist/launcher-web/index.html');
  if (existsSync(nativeStyle)) {
    const css = readFileSync(nativeStyle, 'utf8');
    assert.match(css, /--bg:\s*#2a2a2a/);
    assert.match(css, /--accent:\s*#8fb4ff/);
    assert.match(css, /--accent:\s*#2459bd/);
    assert.doesNotMatch(css, /#b9a6ff|#674bc4|#8e75f5/i);
    assert.match(css, /\.dm-launcher-root/);
    assert.match(css, /\.dm-hero-stage/);
    assert.match(css, /\.dm-settings-drawer/);
    assert.match(css, /#game-titlebar/);
    assert.ok(existsSync(resolve(clientDir, 'dist/native-shell/hero-station.webp')));
  }
  if (existsSync(webIndex)) {
    assert.ok(existsSync(resolve(clientDir, 'dist/launcher-web/app.js')));
    const css = readFileSync(resolve(clientDir, 'dist/launcher-web/style.css'), 'utf8');
    assert.match(css, /--bg:\s*#2a2a2a/);
    assert.match(css, /--accent:\s*#8fb4ff/);
    assert.ok(existsSync(resolve(clientDir, 'dist/launcher-web/brand/dmrun-icon.png')));
    assert.ok(existsSync(resolve(clientDir, 'dist/launcher-web/brand/hero-station.webp')));
  }
});

test('Home direct connect and directory retry survive probes, text composition and station drafts', async (t) => {
  const { window, document } = setupDom(t);
  const sent = [];
  const app = new LauncherApp({
    doc: document,
    mount: document.getElementById('mount'),
    adapter: new NativeLauncherAdapter((msg) => sent.push(msg)),
    locale: 'zh-Hans',
  });
  t.after(() => app.dispose());
  const el = (id) => document.getElementById(id);
  const mirror = 'https://mirror.test/servers';
  const state = (servers = [], error = null) => ({
    t: 'launcher_state',
    directory: { loading: false, activeMirror: mirror, servers, error },
  });
  const type = (field, text) => {
    field.value = text;
    field.dispatchEvent(new window.Event('input', { bubbles: true }));
  };
  app.applyLauncherState(state([], 'unreachable'));
  assert.equal(document.querySelector('.dm-directory-notice').dataset.state, 'error');
  assert.equal(el('dm-direct-connect').closest('.dm-home-stage-shell') !== null, true);
  el('dm-directory-retry').click();
  assert.deepEqual(sent.at(-1), { t: 'native_action', action: 'launcher_refresh_directory', payload: { mirror } });
  el('dm-hero-play').click();
  const address = el('dm-direct-input');
  assert.equal(document.activeElement, address);
  type(address, 'https://station.test');
  address.setSelectionRange(3, 7, 'backward');
  app.applyLauncherState(state());
  assert.equal(document.activeElement, el('dm-direct-input'));
  assert.equal(document.activeElement.selectionStart, 3);
  assert.equal(document.activeElement.selectionEnd, 7);
  assert.equal(document.activeElement.selectionDirection, 'backward');
  el('dm-direct-go').click();
  assert.equal(sent.at(-1).payload.address, 'https://station.test');

  app.selectTab('sites');
  assert.equal(document.querySelectorAll('#dm-direct-input').length, 1);
  const server = { id: 'a', name: '星港', address: 'https://station.test', players: 2, online: true };
  const search = el('dm-sites-search');
  search.focus();
  search.dispatchEvent(new window.CompositionEvent('compositionstart', { bubbles: true }));
  type(search, 'xing');
  app.applyLauncherState(state([server]));
  app.applyLauncherState(state([server], 'timeout'));
  assert.equal(el('dm-sites-search'), search, 'the composing node must stay attached');
  search.dispatchEvent(new window.CompositionEvent('compositionend', { bubbles: true }));
  type(search, '星港');
  await new Promise((resolve) => setTimeout(resolve, 0));
  assert.equal(document.activeElement, el('dm-sites-search'));
  assert.equal(document.activeElement.value, '星港');
  assert.equal(document.querySelector('.dm-directory-notice').dataset.state, 'stale');
  assert.equal(document.querySelectorAll('.dm-station-card').length, 1);

  el('dm-add-station-toggle').click();
  type(el('dm-add-name'), 'My station');
  type(el('dm-add-address'), 'https://my.test');
  el('dm-add-description').focus();
  type(el('dm-add-description'), 'draft');
  app.applyLauncherState(state([server]));
  assert.equal(el('dm-add-name').value, 'My station');
  assert.equal(el('dm-add-address').value, 'https://my.test');
  assert.equal(document.activeElement.value, 'draft');
  document.querySelector('.dm-add-form button[type=button]').click();
  el('dm-add-station-toggle').click();
  assert.equal(el('dm-add-name').value, '', 'cancel discards the draft');
});

test('Web directory ignores a superseded response, falls back on bad JSON shape and aborts on dispose', async (t) => {
  const cases = JSON.parse(readFileSync(resolve(clientDir, '../native-client/tests/launcher-addresses.json'), 'utf8'));
  for (const key of ['valid', 'invalid']) {
    for (const address of cases[key]) assert.equal(usableStationAddress(address), key === 'valid', address);
  }
  const { document } = setupDom(t);
  const primary = 'https://one.test/directory';
  const secondary = 'https://two.test/directory';
  const hub = 'https://hub.test/';
  let resolveBody;
  let signal;
  let mode = 'delayed';
  const attempts = [];
  const adapter = new WebLauncherAdapter({
    defaultMirrors: [primary, secondary],
    fetchImpl: async (url, options) => {
      if (url === hub) return Response.json({ service: 'dmrun-hub', protocol: 'dmrun-hub/v1', servers: { dynamic: 1 } });
      if (url === hub + 'api/v1/servers') {
        return Response.json({ schema_version: 1, servers: [{ name: 'Self-hosted', address: 'byond://station.test:8382' }] });
      }
      if (url !== primary && url !== secondary) return new Response('', { status: 404 });
      attempts.push(url);
      if (url === primary) {
        if (mode === 'invalid') return Response.json({ unexpected: [] });
        if (mode === 'bad-address') return Response.json({ servers: cases.invalid.map(address => ({ address })) });
        if (mode === 'legacy-admin') return Response.json({ servers: [{ name: 'Wrong format', play_url: 'https://one.test/' }] });
        signal = options.signal;
        // Deliberately ignore the abort so a late body still settles.
        return { ok: true, json: () => new Promise((done) => { resolveBody = done; }) };
      }
      const servers = [{ name: 'Latest', address: 'https://latest.test', online: false }];
      return Response.json(mode === 'invalid' ? servers : { servers });
    },
    openUrl: () => {},
  });
  const app = new LauncherApp({ doc: document, mount: document.getElementById('mount'), adapter });
  const flush = () => new Promise((resolve) => setImmediate(resolve));
  t.after(() => app.dispose());
  await flush();
  assert.equal(document.querySelector('.dm-directory-notice').dataset.state, 'loading');
  assert.equal(typeof resolveBody, 'function');
  adapter.refreshDirectory(secondary);
  assert.equal(signal.aborted, true);
  await flush();
  resolveBody({ servers: [] });
  await flush();
  assert.equal(document.getElementById('dm-mirror-select').value, secondary);
  assert.match(document.querySelector('.dm-station-card').textContent, /Latest/);
  mode = 'invalid';
  adapter.refreshDirectory(primary);
  await flush();
  assert.deepEqual(attempts.slice(-2), [primary, secondary]);
  assert.equal(document.getElementById('dm-mirror-select').value, secondary);
  assert.match(document.querySelector('.dm-station-card').textContent, /Latest/, 'legacy array mirrors remain usable');
  for (mode of ['legacy-admin', 'bad-address']) {
    adapter.refreshDirectory(primary);
    await flush();
    assert.deepEqual(attempts.slice(-2), [primary, secondary]);
    assert.equal(document.getElementById('dm-mirror-select').value, secondary);
  }
  adapter.refreshDirectory(hub);
  await flush();
  assert.match(document.querySelector('.dm-station-card').textContent, /Self-hosted/);
  mode = 'delayed';
  adapter.refreshDirectory(primary);
  await flush();
  app.dispose();
  assert.equal(signal.aborted, true);
  resolveBody({ servers: [] });
  await flush();
  assert.equal(document.querySelector('.dm-launcher-root'), null);
});

test('Web refresh replaces stale probes, bounds warmups and tolerates malformed optional fields', async (t) => {
  const { document } = setupDom(t);
  const mirror = 'https://directory.test/servers';
  const first = { name: 'Port', address: 'https://port.test', players: 12, online: true,
    web_url: 42, banner_url: {}, tagline: [], codebase: 7, auth_mode: true };
  let servers = [first];
  let round = 0;
  let completeOldBody;
  let oldSignal;
  const requests = [];
  const adapter = new WebLauncherAdapter({
    defaultMirrors: [mirror],
    fetchImpl: async (url, options) => {
      if (url === mirror) return Response.json({ servers });
      if (!url.endsWith('/status')) return new Response('', { status: 404 });
      requests.push(url);
      if (round === 0) return new Response('', { status: 503 });
      if (round === 1) {
        oldSignal = options.signal;
        return { ok: true, json: () => new Promise((resolve) => { completeOldBody = resolve; }) };
      }
      return Response.json({ players: 37 });
    },
  });
  const app = new LauncherApp({ doc: document, mount: document.getElementById('mount'), adapter });
  t.after(() => app.dispose());
  const flush = () => new Promise((resolve) => setImmediate(resolve));
  const meta = () => document.querySelector('.dm-hero-meta');
  await flush();
  assert.match(document.querySelector('.dm-station-card').textContent, /Port/);
  assert.ok(meta().querySelector('.offline'));
  assert.equal(document.getElementById('dm-hero-play').disabled, false);

  round = 1;
  adapter.refreshDirectory(mirror);
  await flush();
  assert.ok(meta().querySelector('.online'), 'new directory overrides previous failed probe');
  assert.match(meta().textContent, /12/);
  assert.equal(typeof completeOldBody, 'function');
  round = 2;
  adapter.refreshDirectory(mirror);
  await flush();
  assert.equal(oldSignal.aborted, true);
  completeOldBody({ players: 99 });
  await flush();
  assert.match(meta().textContent, /37/);
  assert.equal(requests.length, 3);

  servers = [{ ...first, online: false, players: 0 }];
  adapter.refreshDirectory(mirror);
  await flush();
  assert.ok(meta().querySelector('.offline'));
  assert.doesNotMatch(meta().textContent, /37/);
  assert.equal(requests.length, 3, 'offline stations are not probed');

  requests.length = 0;
  servers = [first, first, ...Array.from({ length: 9 }, (_, i) => ({ address: 'https://s' + i + '.test' }))];
  adapter.refreshDirectory(mirror);
  await flush();
  assert.equal(requests.length, 8);
  assert.equal(new Set(requests).size, 8);
});

test('station updates preserve DOM identity and remove stale status without disabling connections', t => {
  const { document } = setupDom(t);
  const launched = [];
  const app = new LauncherApp({
    doc: document, mount: document.getElementById('mount'), heroRotateIntervalMs: 0,
    adapter: { mode: 'web', launchGame: opts => launched.push(opts), probeServer: () => {} },
  });
  t.after(() => app.dispose());
  const first = { address: 'https://alpha.test', name: 'Alpha', online: true, players: 22, webUrl: 'https://web.test/play' };
  const second = { address: 'https://beta.test', name: 'Beta', online: true, players: 10 };
  const apply = (players, error = null) => app.applyLauncherState({
    t: 'launcher_state', recentAddresses: [first.address], directory: {
      activeMirror: 'https://mirror.test/', servers: [first, { ...second, players }], loading: false, error,
    },
  });
  apply(10);
  const el = selector => document.querySelector(selector);
  assert.equal(el('#dm-station-ribbon'), null, 'Web mode should not duplicate the station directory with a station ribbon');
  const keep = ['#dm-direct-input', '#dm-sites-search', '#dm-home-hero',
    '.dm-station-card', '#dm-lbar-account', '#dm-resume'].map(selector => [selector, el(selector)]);
  const input = el('#dm-direct-input');
  input.focus();
  input.value = 'https://cursor.test';
  input.dispatchEvent(new document.defaultView.Event('input'));
  input.setSelectionRange(3, 9);
  apply(11);
  for (const [selector, original] of keep) {
    if (selector === '#dm-resume') continue; // Direct panel changed when the user typed.
    assert.equal(el(selector), original, selector + ' should survive an unrelated probe');
  }
  assert.equal(document.activeElement, input);
  assert.equal(input.selectionStart, 3);
  assert.match(document.querySelectorAll('.dm-station-card')[1].textContent, /11/);
  apply(11, 'unavailable');
  assert.ok(el('.dm-directory-notice[data-state=stale]'));
  assert.equal(el('.dm-status-dot.online'), null);
  assert.doesNotMatch(el('.dm-hero-meta').textContent, /11/);
  el('#dm-resume').click();
  assert.deepEqual(launched.at(-1), { address: first.address, title: first.name, webUrl: first.webUrl });
  apply(27);
  assert.equal(el('.dm-directory-notice'), null);
  assert.equal(el('.dm-station-card .dm-station-name').textContent, 'Beta');
});

test('keyboard navigation restores focus, keeps web browser commands, and never launches on IME confirmation', t => {
  const { document, window } = setupDom(t);
  const launched = [];
  const app = new LauncherApp({
    doc: document, mount: document.getElementById('mount'),
    adapter: { mode: 'web', launchGame: opts => launched.push(opts) },
  });
  t.after(() => app.dispose());
  const press = (key, options = {}) => {
    const e = new window.KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...options });
    document.activeElement.dispatchEvent(e);
    return e.defaultPrevented;
  };
  const focus = id => document.getElementById(id).focus();
  focus('dm-lbar-theme');
  assert.ok(press('ArrowDown'));
  assert.equal(document.activeElement.getAttribute('role'), 'menuitemradio');
  press('End');
  assert.equal(document.activeElement.dataset.themeOption, 'dark');
  press('Escape');
  assert.equal(document.activeElement.id, 'dm-lbar-theme');
  focus('dm-tab-home');
  press('ArrowRight');
  assert.equal(app.getTab(), 'download');
  assert.equal(document.activeElement.id, 'dm-tab-download');
  press('Home');
  assert.equal(app.getTab(), 'home');
  assert.equal(press('F5'), false);
  assert.equal(press('f', { code: 'KeyF', ctrlKey: true }), false);
  focus('dm-lbar-search');
  assert.ok(press('k', { ctrlKey: true }));
  const quick = document.activeElement;
  assert.equal(quick.id, 'dm-quick-input');
  quick.value = 'station.test';
  quick.dispatchEvent(new window.Event('input', { bubbles: true }));
  press('Enter', { isComposing: true });
  press('Escape', { isComposing: true });
  assert.equal(launched.length, 0);
  assert.equal(document.activeElement, quick);
  press('ArrowDown');
  assert.ok(document.activeElement.classList.contains('dm-palette-item'));
  press('Escape');
  assert.equal(document.activeElement.id, 'dm-lbar-search');
  assert.equal(launched.length, 0);
});

test('paused desktop stations stay inspectable and refresh never queues a login', t => {
  const { document, window } = setupDom(t);
  const sent = [];
  const adapter = new NativeLauncherAdapter(msg => sent.push(msg));
  const app = new LauncherApp({
    doc: document, mount: document.getElementById('mount'), adapter, heroRotateIntervalMs: 0,
  });
  t.after(() => app.dispose());
  const address = 'https://port.test/map';
  const station = { address, name: 'Port', online: true, players: 9 };
  const update = (probe, error = null) => app.applyLauncherState({
    t: 'launcher_state', favorites: [station], recentAddresses: [address],
    probes: { [address + '/']: { online: true, ...probe } }, directory: { servers: [station], error },
  });
  const el = selector => document.querySelector(selector);
  update({ admissionOpen: false });
  for (const { code } of SUPPORTED_LOCALES) {
    app.setLocale(code);
    const label = LAUNCHER_COPY[code].admissionClosed;
    assert.ok(label && el('.dm-hero-meta').textContent.includes(label), code);
    assert.equal(el('.dm-station-card .dm-status-dot').getAttribute('aria-label'), label, code);
    assert.equal(el('#dm-hero-play').textContent, LAUNCHER_COPY[code].refresh);
    assert.equal(el('.dm-status-dot.online, .dm-status-dot.offline'), null);
  }
  app.setLocale('zh-Hans');
  sent.length = 0;
  el('#dm-hero-play').click();
  el('.dm-station-card [data-station-action="play-native"]').click();
  el('#dm-hero-dossier').click();
  assert.match(el('#dm-dossier-modal').textContent, /暂未开放/);
  assert.match(el('#dm-dossier-modal').textContent, /port\.test/);
  assert.equal(el('#dm-dossier-play').disabled, true);
  el('#dm-dossier-probe').click();
  app.closeModals();
  app.selectTab('sites');
  const input = el('#dm-direct-input');
  input.value = address;
  input.dispatchEvent(new window.Event('input'));
  assert.match(el('.dm-probe-strip').textContent, /暂未开放/);
  assert.equal(el('#dm-direct-go').disabled, true);
  el('#dm-direct-probe').click();
  assert.equal(input.value, address);
  assert.match(el('#dm-resume').textContent, /暂未开放/);
  el('#dm-resume').click();
  assert.equal(sent.filter(msg => msg.action === 'launcher_probe_server' && msg.payload.address === address).length, 5);
  input.value = 'https://other.test';
  input.dispatchEvent(new window.Event('input'));
  assert.equal(el('#dm-direct-go').disabled, false);
  update({ admissionOpen: false }, 'unavailable');
  assert.match(el('.dm-station-card').textContent, /暂未开放/);
  app.openQuickConnect();
  el('.dm-palette-item').click();
  const pausedCard = el('.dm-station-card');
  assert.ok(el('.dm-ltoast.on'));
  update({}, 'unavailable');
  assert.equal(el('.dm-ltoast.on, .dm-ltoast-close'), null);
  assert.notEqual(el('.dm-station-card'), pausedCard, 'status changed while offline and online dots both stay neutral');
  assert.doesNotMatch(el('.dm-station-card').textContent, /暂未开放/);
  update({});
  assert.equal(sent.some(msg => msg.action === 'launcher_launch_game'), false);
  assert.doesNotMatch(el('.dm-station-card').textContent, /暂未开放/);
  app.openQuickConnect();
  const stale = el('.dm-palette-item');
  stale.focus();
  update({ admissionOpen: false });
  stale.click();
  assert.equal(sent.at(-1).action, 'launcher_probe_server');
  app.showToast('新的消息');
  update({ online: false, admissionOpen: false });
  assert.equal(el('.dm-ltoast.on .dm-ltoast-text').textContent, '新的消息');
  assert.doesNotMatch(el('.dm-station-card').textContent, /暂未开放/);
  update({ admissionOpen: 'false' });
  el('#dm-resume').click();
  assert.equal(sent.filter(msg => msg.action === 'launcher_launch_game').length, 1);
});

test('saving a Web favorite follows the directory mount and its admission signal across releases', async t => {
  const { document } = setupDom(t);
  const mirror = 'https://directory.test/servers';
  const address = 'https://port.test';
  let web = address + '/first';
  const opened = [], probes = [];
  const adapter = new WebLauncherAdapter({
    defaultMirrors: [mirror], openUrl: url => opened.push(url),
    fetchImpl: async url => {
      if (url === mirror) return Response.json({ servers: [{ id: 'port', name: 'Port', address, web_url: web }] });
      if (!url.endsWith('/status')) return new Response('', { status: 404 });
      probes.push(url);
      return Response.json({ admission_open: web.endsWith('/next') });
    },
  });
  const app = new LauncherApp({ doc: document, mount: document.getElementById('mount'), adapter });
  t.after(() => app.dispose());
  const flush = () => new Promise(resolve => setImmediate(resolve));
  const el = id => document.getElementById(id);
  await flush();
  el('dm-hero-dossier').click();
  el('dm-dossier-fav').click();
  assert.equal(el('dm-dossier-play').disabled, true);
  app.closeModals();
  assert.equal(el('dm-hero-native').disabled, true);
  el('dm-hero-play').click();
  await flush();
  assert.deepEqual(probes, [web + '/status', web + '/status']);
  assert.deepEqual(opened, []);
  web = address + '/next';
  adapter.refreshDirectory(mirror);
  await flush();
  assert.equal(probes.at(-1), web + '/status');
  assert.deepEqual(opened, [], 'reopening never launches automatically');
  el('dm-hero-play').click();
  assert.deepEqual(opened, [web]);
});

test('explicit favorite mounts win and a standalone address remains playable', t => {
  const { document } = setupDom(t);
  const launched = [];
  const app = new LauncherApp({
    doc: document, mount: document.getElementById('mount'),
    adapter: { mode: 'web', launchGame: opts => launched.push(opts.webUrl) },
  });
  t.after(() => app.dispose());
  const address = 'https://port.test/';
  const saved = address + 'saved';
  const listed = address + 'listed';
  const apply = (webUrl, servers) => app.applyLauncherState({
    t: 'launcher_state', favorites: [{ address, name: 'Port', webUrl }], directory: { servers },
    probes: { [listed]: { online: true, admissionOpen: false } },
  });
  apply(saved, [{ address, webUrl: listed, name: 'Port', online: true }]);
  document.getElementById('dm-hero-play').click();
  apply(undefined, []);
  document.getElementById('dm-hero-play').click();
  assert.deepEqual(launched, [saved, address]);
});

test('a focused quick-connect result cannot open a replaced or removed station', t => {
  const { document } = setupDom(t);
  const launched = [];
  const app = new LauncherApp({
    doc: document, mount: document.getElementById('mount'),
    adapter: { mode: 'web', launchGame: opts => launched.push(opts.webUrl) },
  });
  t.after(() => app.dispose());
  const address = 'https://port.test';
  const update = webUrl => app.applyLauncherState({
    t: 'launcher_state', directory: { servers: webUrl ? [{ id: 'port', name: 'Port', address, webUrl }] : [] },
  });
  const row = () => document.querySelector('.dm-palette-item');
  const input = () => document.getElementById('dm-quick-input');
  update(address + '/first');
  app.openQuickConnect();
  const old = row();
  old.focus();
  update(address + '/next');
  assert.equal(document.activeElement, old);
  old.click();
  assert.deepEqual(launched, []);
  assert.ok(input());
  assert.equal(document.activeElement, input());
  assert.notEqual(row(), old);
  row().click();
  assert.deepEqual(launched, [address + '/next']);
  app.openQuickConnect();
  const removed = row();
  removed.focus();
  update(null);
  removed.click();
  assert.deepEqual(launched, [address + '/next']);
  assert.ok(input());
  assert.equal(document.activeElement, input());
  assert.equal(row(), null);
});

test('a deferred IME render cannot launch the previous Web mount', t => {
  const { document, window } = setupDom(t);
  const launched = [];
  const app = new LauncherApp({
    doc: document, mount: document.getElementById('mount'),
    adapter: { mode: 'web', launchGame: opts => launched.push(opts.webUrl) },
  });
  t.after(() => app.dispose());
  const address = 'https://port.test';
  const update = webUrl => app.applyLauncherState({
    t: 'launcher_state', directory: { servers: [{ id: 'port', name: 'Port', address, webUrl }] },
  });
  update(address + '/first');
  const input = document.getElementById('dm-direct-input');
  const before = document.getElementById('dm-hero-play');
  input.focus();
  input.dispatchEvent(new window.Event('compositionstart', { bubbles: true }));
  update(address + '/next');
  assert.equal(document.getElementById('dm-hero-play'), before);
  input.dispatchEvent(new window.Event('compositionend', { bubbles: true }));
  before.click();
  assert.deepEqual(launched, []);
  document.getElementById('dm-hero-play').click();
  assert.deepEqual(launched, [address + '/next']);
});

test('desktop cards localize only the phase from the endpoint pausing entry', t => {
  const { document } = setupDom(t);
  const sent = [];
  const app = new LauncherApp({
    doc: document, mount: document.getElementById('mount'), heroRotateIntervalMs: 0,
    adapter: new NativeLauncherAdapter(msg => sent.push(msg)),
  });
  t.after(() => app.dispose());
  const address = 'https://probe.test/port', webUrl = address + '/play';
  const station = { address, webUrl, name: 'Port', online: true, players: 2 };
  const update = (probe, webProbe) => app.applyLauncherState({
    t: 'launcher_state', favorites: [station], directory: { servers: [station] },
    probes: { [address + '/']: probe, ...(webProbe ? { [webUrl]: webProbe } : {}) },
  });
  const paused = admissionPhase => ({ online: true, admissionOpen: false, admissionPhase });
  const el = selector => document.querySelector(selector);
  const phases = [['booting', 'admissionBooting'], ['verifying', 'admissionVerifying'], ['shutting_down', 'admissionShuttingDown']];
  for (const { code } of SUPPORTED_LOCALES) {
    app.setLocale(code);
    const copy = LAUNCHER_COPY[code];
    assert.equal(new Set([copy.admissionClosed, ...phases.map(([, key]) => copy[key])]).size, 4);
    for (const [phase, key] of phases) {
      update(paused(phase));
      assert.ok(copy[key] && el('.dm-hero-meta').textContent.includes(copy[key]), code);
      assert.equal(el('.dm-station-card .dm-status-dot').getAttribute('aria-label'), copy[key], code);
      assert.ok(el('.dm-station-stats').textContent.startsWith(copy[key]), code);
      assert.equal(el('#dm-hero-play').textContent, copy.refresh);
    }
  }
  app.setLocale('zh-Hans');
  update(paused('booting'), paused('shutting_down'));
  el('#dm-hero-dossier').click();
  assert.equal(el('#dm-dossier-modal .dm-pill').textContent, '启动中');
  update(paused('verifying'));
  assert.equal(el('#dm-dossier-play').title, '验证中');
  assert.equal(el('#dm-dossier-play').disabled, true);
  app.closeModals();
  app.selectTab('sites');
  assert.equal(el('.dm-station-card .dm-status-dot').getAttribute('aria-label'), '验证中');
  update(paused('shutting_down'));
  assert.match(el('.dm-station-stats').textContent, /^正在关闭/);
  update(paused('<unknown>'), paused('booting'));
  assert.match(el('.dm-station-stats').textContent, /^暂未开放/);
  assert.doesNotMatch(document.body.textContent, /<unknown>/);
  update({ online: true, admissionOpen: true, admissionPhase: 'verifying' }, paused('booting'));
  assert.match(el('.dm-station-stats').textContent, /^启动中/);
  update({ ...paused('booting'), online: false });
  assert.ok(el('.dm-station-card .offline'));
  assert.doesNotMatch(el('.dm-station-stats').textContent, /启动中|暂未开放/);
  assert.equal(sent.some(msg => ['launcher_probe_server', 'launcher_launch_game'].includes(msg.action)), false);
});

test('Web adapter only pauses for literal false and rechecks the exact mount before manual entry', async t => {
  const { document } = setupDom(t);
  const mirror = 'https://directory.test/servers';
  const address = 'https://port.test';
  const web = address + '/play';
  const opened = [], probes = [];
  let status = { admission_open: false };
  const adapter = new WebLauncherAdapter({
    defaultMirrors: [mirror], openUrl: url => opened.push(url),
    fetchImpl: async (url, options) => {
      if (url === mirror) return Response.json({ servers: [{ name: 'Port', address, online: true, web_url: web }] });
      if (url.endsWith('/auth/config')) return new Response('broken');
      if (!url.endsWith('/status')) return new Response('', { status: 404 });
      probes.push([url, options.cache]);
      return { ok: true, json: () => status };
    },
  });
  const app = new LauncherApp({ doc: document, mount: document.getElementById('mount'), adapter, locale: 'zh-Hans' });
  t.after(() => app.dispose());
  const flush = () => new Promise(resolve => setImmediate(resolve));
  const el = selector => document.querySelector(selector);
  await flush();
  assert.match(el('.dm-hero-meta').textContent, /暂未开放/);
  assert.match(el('.dm-station-card').textContent, /暂未开放/);
  assert.equal(el('#dm-hero-native').disabled, true);
  assert.equal(el('[data-station-action="launch-native"]').disabled, true);
  const retry = el('[data-station-action="play-web"]');
  retry.click();
  await flush();
  assert.deepEqual(probes, [[web + '/status', 'no-store'], [web + '/status', 'no-store']]);
  let finishOld;
  status = new Promise(resolve => { finishOld = resolve; });
  adapter.refreshDirectory(mirror);
  await flush();
  assert.match(el('.dm-hero-meta').textContent, /暂未开放/, 'a directory refresh cannot briefly release a pending check');
  status = {};
  el('#dm-hero-play').click();
  assert.ok(el('.dm-ltoast.on'));
  await flush();
  assert.equal(el('.dm-ltoast.on, .dm-ltoast-close'), null, 'fresh availability cancels the pending notice');
  assert.equal(el('.dm-ltoast').textContent, '');
  finishOld({ admission_open: false });
  await flush();
  assert.notEqual(el('[data-station-action="play-web"]'), retry);
  assert.equal(el('#dm-hero-native').disabled, false);
  const before = probes.length;
  for (const [phase, label] of [
    ['booting', '启动中'], ['verifying', '验证中'], ['shutting_down', '正在关闭'],
    ['<future>', '暂未开放'], [{ booting: null }, '暂未开放'], [['booting'], '暂未开放'],
  ]) {
    status = { admission_open: false, admission_phase: phase };
    adapter.probeServer(web);
    await flush();
    assert.ok(el('.dm-station-stats').textContent.startsWith(label));
    assert.equal(el('#dm-hero-native').title, label);
    assert.equal(el('[data-station-action="launch-native"]').title, label);
    assert.equal(el('[data-station-action="launch-native"]').disabled, true);
    assert.doesNotMatch(document.body.textContent, /<future>/);
  }
  assert.equal(probes.length, before + 6);
  for (const value of [true, 'false', 0, null, {}, []]) {
    status = { admission_open: value, admission_phase: 'booting' };
    adapter.probeServer(web);
    await flush();
    assert.ok(el('.dm-hero-meta .online'));
    assert.doesNotMatch(el('.dm-station-card').textContent, /暂未开放|启动中/);
  }
  assert.deepEqual(opened, []);
  el('[data-station-action="play-web"]').click();
  assert.deepEqual(opened, [web]);
});

test('Topbar GitHub repository link opens sernseek/dmrun in Web and Native modes with localized labels', (t) => {
  const { document } = setupDom(t);
  const webAdapter = new WebLauncherAdapter({
    fetchImpl: async () => new Response('not found', { status: 404 }),
    storage: document.defaultView.localStorage,
    openUrl: () => {},
  });
  const webApp = new LauncherApp({
    doc: document,
    mount: document.getElementById('mount'),
    adapter: webAdapter,
    locale: 'zh-Hans',
  });
  t.after(() => webApp.dispose());

  const webLink = document.getElementById('dm-lbar-github');
  assert.ok(webLink, 'Web launcher topbar must render #dm-lbar-github');
  assert.equal(webLink.tagName, 'A');
  assert.equal(webLink.getAttribute('href'), 'https://github.com/sernseek/dmrun');
  assert.equal(webLink.getAttribute('target'), '_blank');
  assert.equal(webLink.getAttribute('rel'), 'noopener noreferrer');
  assert.equal(webLink.getAttribute('title'), 'GitHub 开源仓库');
  assert.equal(webLink.getAttribute('aria-label'), 'GitHub 开源仓库');
  assert.ok(webLink.querySelector('svg'), '#dm-lbar-github must contain the GitHub SVG mark');

  webApp.setLocale('en');
  const enLink = document.getElementById('dm-lbar-github');
  assert.equal(enLink.getAttribute('title'), 'GitHub Repository');
  assert.equal(enLink.getAttribute('aria-label'), 'GitHub Repository');

  // Native mode intercepts click and opens the repo via host openExternal.
  webApp.dispose();
  const sent = [];
  const nativeAdapter = new NativeLauncherAdapter((msg) => sent.push(msg));
  const nativeApp = new LauncherApp({
    doc: document,
    mount: document.getElementById('mount'),
    adapter: nativeAdapter,
    locale: 'en',
  });
  t.after(() => nativeApp.dispose());

  const nativeLink = document.getElementById('dm-lbar-github');
  assert.ok(nativeLink, 'Native launcher topbar must render #dm-lbar-github');
  assert.equal(nativeLink.getAttribute('href'), 'https://github.com/sernseek/dmrun');
  sent.length = 0;
  nativeLink.click();
  assert.deepEqual(
    sent.find((m) => m.t === 'open_external'),
    { t: 'open_external', url: 'https://github.com/sernseek/dmrun' },
  );
});

test('unified DMRun global email OTP auth modal supports passwordless login, deferred username, optional password, and server-declared auth only', (t) => {
  const { document, window } = setupDom(t);
  const sent = [];
  const app = new LauncherApp({ doc: document, mount: document.getElementById('mount'),
    adapter: new NativeLauncherAdapter(msg => sent.push(msg)), locale: 'en' });
  t.after(() => app.dispose());
  const find = selector => document.querySelector('#dm-auth-modal ' + selector);
  const click = selector => find(selector).click();
  const primary = () => {
    assert.equal(document.querySelectorAll('#dm-auth-modal .dm-btn-primary').length, 1);
    return find('.dm-btn-primary');
  };
  const address = 'https://station.example/play';
  const state = { t: 'launcher_state', probes: { [address]: { online: true,
    authConfig: { mode: 'email', passportHub: { enabled: true } } } } };
  app.applyLauncherState(state);

  // 1. Global Account modal opens clean without target server bar, tabs, or scope radio.
  app.openAuthModal('');
  assert.equal(find('#dm-auth-target'), null);
  assert.equal(find('.dm-auth-tabs'), null);
  assert.equal(find('#dm-auth-email-scope'), null);
  assert.equal(find('input[type=password]'), null, 'default email OTP form hides password input');
  assert.equal(primary().id, 'dm-auth-otp-submit');

  const email = 'pilot@example.test';
  const emailIn = find('#dm-auth-email');
  emailIn.value = email;
  emailIn.dispatchEvent(new window.Event('input'));
  click('#dm-auth-send-code');
  assert.deepEqual(sent.at(-1).payload, { kind: 'hub_send_code', email, purpose: 'otp' });
  const codeIn = find('#dm-auth-otp-code');
  codeIn.value = '123456';
  codeIn.dispatchEvent(new window.Event('input'));
  primary().click();
  assert.deepEqual(sent.at(-1).payload, { kind: 'hub_email_otp', email, code: '123456' });

  // 2. When Hub responds with needs_username -> renders deferred username + optional password setup step.
  app.applyLauncherState({
    ...state,
    hubSetupPending: { setupToken: 'dmrs1.setup.sig', email, hasPassword: false },
  });
  assert.ok(find('#dm-hub-setup-form'));
  assert.equal(primary().id, 'dm-hub-setup-submit');
  assert.equal(find('#dm-hub-setup-password').required, false);
  find('#dm-hub-setup-key').value = 'Pilot';
  primary().click();
  assert.deepEqual(sent.at(-1).payload, {
    kind: 'hub_complete_profile',
    setupToken: 'dmrs1.setup.sig',
    key: 'Pilot',
  });

  // 3. Optional password login toggle & password reset remain cleanly accessible.
  app.applyLauncherState({ ...state, hubSetupPending: null });
  click('#dm-auth-mode-password');
  assert.equal(primary().id, 'dm-auth-pass-submit');
  find('#dm-auth-email').value = email;
  find('#dm-auth-password').value = 'test-password';
  primary().click();
  assert.deepEqual(sent.at(-1).payload, { kind: 'hub_email_login', email, password: 'test-password' });

  click('#dm-auth-mode-reset');
  find('#dm-auth-email').value = email;
  click('#dm-auth-send-code');
  assert.deepEqual(sent.at(-1).payload, { kind: 'hub_send_code', email, purpose: 'reset' });
  find('#dm-auth-otp-code').value = '654321';
  find('#dm-auth-password').value = 'new-password';
  primary().click();
  assert.deepEqual(sent.at(-1).payload, {
    kind: 'hub_reset_password', email, code: '654321', password: 'new-password',
  });

  // 4. Advanced token paste works under collapsible <details>.
  for (const [value, kind] of [['dmrp1.example', 'paste_passport'], ['test', 'paste_token']]) {
    find('#dm-auth-token').value = value;
    click('#dm-auth-apply-token');
    assert.deepEqual(sent.at(-1).payload, { kind, value });
  }

  // 5. Signed-in passwordless DMRun account can optionally set a password from Account card.
  app.applyLauncherState({
    ...state,
    hubAccount: { key: 'Pilot', ckey: 'pilot', email, hasDmrunAccount: true, hasPassword: false, byondVerified: false },
  });
  assert.ok(find('#dm-hub-account-card'));
  click('#dm-btn-open-set-password');
  find('#dm-hub-new-password').value = 'optional-pass-123';
  click('#dm-hub-set-password-submit');
  assert.deepEqual(sent.at(-1).payload, { kind: 'hub_set_password', password: 'optional-pass-123' });
});

test('Plan A+B unified auth modal renders Hub external SSO providers, Plan B SSO domains, and dispatches domain logout', (t) => {
  const { document } = setupDom(t);
  const sent = [];
  const adapter = new NativeLauncherAdapter((msg) => sent.push(msg));
  const app = new LauncherApp({
    doc: document,
    mount: document.getElementById('mount'),
    adapter,
    locale: 'zh-Hans',
  });
  t.after(() => app.dispose());

  // canonicalSsoDomainKey parity checks
  assert.equal(
    canonicalSsoDomainKey('https://play.community.example/s1/', { enabled: true, providerId: 'community-sso', loginUrl: '/feedback/', label: 'SSO' }),
    canonicalSsoDomainKey('https://play.community.example/s2/', { enabled: true, providerId: 'community-sso', loginUrl: '/feedback/', label: 'SSO' }),
  );
  assert.equal(
    canonicalSsoDomainKey('https://s1.community.example/', { enabled: true, providerId: 'station-portal', loginUrl: '/portal/', label: 'Portal' }),
    'site:community.example|station-portal',
  );

  // Topbar account pill is visible in Native mode even before login
  const pillBefore = document.getElementById('dm-lbar-account');
  assert.ok(pillBefore);
  assert.equal(pillBefore.dataset.signedIn, 'false');
  assert.match(pillBefore.textContent, /登录 \/ 账号/);

  // Apply Hub external providers + active Plan B SSO domain session
  app.applyLauncherState({
    t: 'launcher_state',
    favorites: [],
    recentAddresses: [],
    directory: { loading: false, servers: [], discoveredMirrors: [] },
    probes: {
      'https://play.community.example/s2': {
        online: true,
        authConfig: {
          mode: 'email',
          sso: {
            enabled: true,
            providerId: 'Community-PORTAL',
            domain: 'https://sso.community.example',
            entryUrl: 'auth/sso/feedback',
            loginUrl: 'https://sso.community.example/login',
            label: '社区通行证',
            labelEn: 'Community Portal',
          },
          passportHub: { enabled: true, issuer: 'https://dmrun.org' },
        },
      },
    },
    sessions: {},
    ssoDomains: [
      {
        domainKey: 'domain:https://sso.community.example|community-portal',
        providerId: 'community-portal',
        label: '社区通行证',
        labelEn: 'Community Portal',
        key: 'CaptPilot',
        ckey: 'captpilot',
        stations: ['https://play.community.example/s1'],
      },
    ],
    hubExternalProviders: [
      {
        id: 'community-portal',
        label: '社区通行证',
        labelEn: 'Community Portal',
        protocol: 'signed_handoff',
      },
    ],
    local: { dir: '', entries: [] },
    studio: { workspace: '', remoteUrl: '', remoteTokenSet: false, detectedWorkspaces: [], engineAvailable: false, studioDistAvailable: false, fleet: { remote: false, loading: false, instances: [] } },
  });

  // Topbar reflects Plan B SSO domain identity
  const pillSigned = document.getElementById('dm-lbar-account');
  assert.equal(pillSigned.dataset.signedIn, 'true');
  assert.match(pillSigned.textContent, /CaptPilot/);

  app.openAuthModal('https://play.community.example/s2');

  // Different ID casing still yields a single community row and a local-only link.
  assert.equal(document.querySelectorAll('#dm-auth-modal .dm-auth-provider').length, 1);
  assert.equal(document.querySelectorAll('#dm-auth-modal .dm-btn-primary').length, 1);
  assert.equal(document.querySelector('#dm-auth-modal input[type=password]'), null);
  const fallback = document.querySelector('.dm-auth-fallback [data-sso-provider=server]');
  assert.equal(fallback.textContent, '仅登录当前站点');
  fallback.click();
  assert.deepEqual(sent.at(-1).payload, { address: 'https://play.community.example/s2', action: 'entry' });

  const extBtn = document.querySelector('#dm-hub-external-providers [data-hub-external-provider="community-portal"]');
  assert.ok(extBtn, 'Hub external provider button must render in Tier 1 card');
  sent.length = 0;
  extBtn.click();
  assert.deepEqual(
    sent.find((m) => m.action === 'launcher_auth_submit')?.payload,
    {
      kind: 'hub_external_start',
      mode: 'login',
      providerId: 'community-portal',
      address: 'https://play.community.example/s2',
    },
  );

  // The status strip and domain logout remain directly accessible in the modal.
  const domainLogout = document.querySelector('#dm-auth-sso-domains [data-sso-domain-logout="domain:https://sso.community.example|community-portal"]');
  assert.ok(domainLogout, 'Plan B active SSO domain badge and sign-out button must render');
  sent.length = 0;
  domainLogout.click();
  assert.deepEqual(
    sent.find((m) => m.action === 'launcher_logout_sso')?.payload,
    {
      address: 'https://play.community.example/s2',
      domainKey: 'domain:https://sso.community.example|community-portal',
    },
  );
});

test('WebLauncherAdapter fetches Hub external providers, starts web_redirect flow, and consumes #dmrun_passport callback', async (t) => {
  const { document, window } = setupDom(t);
  window.history.replaceState(null, '', '/?passport_return=https%3A%2F%2Fstation.example%2Fplay%2F');
  const opened = [];
  const replaced = [];
  const exp = Math.floor(Date.now() / 1000) + 3600;
  const fakePayload = Buffer.from(JSON.stringify({
    iss: 'https://dmrun.org',
    sub: 'u-ext-1',
    key: 'SpaceNav',
    ckey: 'spacenav',
    byond_ckey: 'spacenav',
    byond_display_key: 'SpaceNav',
    byond_verified: true,
    has_dmrun_account: false,
    exp,
  })).toString('base64url');
  const fakePassport = `dmrp1.${fakePayload}.sig123456`;

  let startBody = null;
  const adapter = new WebLauncherAdapter({
    hubOrigin: 'https://dmrun.org',
    defaultMirrors: ['https://dmrun.org/api/v1/servers'],
    storage: window.localStorage,
    openUrl: (url) => opened.push(url),
    replaceUrl: (url) => replaced.push(url),
    fetchImpl: async (url, init) => {
      const u = String(url);
      if (u.endsWith('/api/v1/auth/config')) {
        return Response.json({
          issuer: 'https://dmrun.org',
          external_providers: [{ id: 'station-oidc', label: '站点 OIDC', label_en: 'Station OIDC', protocol: 'oauth2' }],
        });
      }
      if (u.endsWith('/api/v1/auth/external/station-oidc/start')) {
        startBody = JSON.parse(String(init?.body ?? '{}'));
        return Response.json({ ok: true, session_id: 'abc', authorize_url: 'https://oidc.example/auth?state=abc' });
      }
      if (u.startsWith('https://station.example/play/auth/config')) {
        return Response.json({ mode: 'email', passport_hub: { enabled: true, issuer: 'https://dmrun.org' } });
      }
      if (u.endsWith('/api/v1/servers')) return Response.json({ servers: [] });
      return new Response('', { status: 404 });
    },
  });
  const app = new LauncherApp({ doc: document, mount: document.getElementById('mount'), adapter, locale: 'zh-Hans' });
  t.after(() => app.dispose());
  await new Promise((r) => setTimeout(r, 20));

  // Verify external provider is hidden in Global modal (when no station declared it),
  // and renders cleanly when opened for a station that declares matching SSO providerId!
  assert.equal(document.querySelector('[data-hub-external-provider="station-oidc"]'), null);
  app.applyLauncherState({
    t: 'launcher_state',
    probes: {
      'https://station.example/play': {
        online: true,
        authConfig: {
          mode: 'email',
          sso: { enabled: true, providerId: 'station-oidc', label: '站点 OIDC', labelEn: 'Station OIDC' },
          passportHub: { enabled: true, issuer: 'https://dmrun.org' },
        },
      },
    },
    hubExternalProviders: [{ id: 'station-oidc', label: '站点 OIDC', labelEn: 'Station OIDC', protocol: 'oauth2' }],
  });
  app.openAuthModal('https://station.example/play');
  const extBtn = document.querySelector('[data-hub-external-provider="station-oidc"]');
  assert.ok(extBtn, 'WebLauncherAdapter must surface Hub external_providers when declared by the station');
  extBtn.click();
  await new Promise((r) => setTimeout(r, 20));
  assert.equal(startBody?.return_mode, 'web_redirect');
  assert.equal(opened.at(-1), 'https://oidc.example/auth?state=abc');

  // Simulate returning from Hub callback with `#dmrun_passport=...` while passport_return is preserved in sessionStorage
  window.history.replaceState(null, '', `/#dmrun_passport=${encodeURIComponent(fakePassport)}&dmrun_hub=https%3A%2F%2Fdmrun.org`);
  const adapter2 = new WebLauncherAdapter({
    hubOrigin: 'https://dmrun.org',
    defaultMirrors: ['https://dmrun.org/api/v1/servers'],
    storage: window.localStorage,
    openUrl: (url) => opened.push(url),
    replaceUrl: (url) => replaced.push(url),
    fetchImpl: async (url) => {
      const u = String(url);
      if (u.startsWith('https://station.example/play/auth/config')) {
        return Response.json({ mode: 'email', passport_hub: { enabled: true, issuer: 'https://dmrun.org' } });
      }
      if (u.endsWith('/api/v1/auth/config')) return Response.json({ issuer: 'https://dmrun.org', external_providers: [] });
      if (u.endsWith('/api/v1/servers')) return Response.json({ servers: [] });
      return new Response('', { status: 404 });
    },
  });
  const app2 = new LauncherApp({ doc: document, mount: document.getElementById('mount'), adapter: adapter2, locale: 'zh-Hans' });
  t.after(() => app2.dispose());
  await new Promise((r) => setTimeout(r, 30));

  assert.equal(adapter2.getHubPassport(), fakePassport);
  assert.ok(
    replaced.some((u) => u.startsWith('https://station.example/play/#dmrun_passport=')),
    `expected automatic location.replace back to station with #dmrun_passport, got ${JSON.stringify(replaced)}`,
  );
});

test('embedded Studio dmrun:open-external-url opens loopback URLs via adapter.openExternal and rejects unsafe or wrong-source messages', (t) => {
  globalThis.__DMRUN_LAUNCHER_NO_AUTO_BOOT__ = true;
  const dom = new JSDOM('<!doctype html><html lang="zh-Hans" data-theme="dark"><body data-native-mode="launcher"><div id="mount"></div></body></html>', {
    url: 'http://127.0.0.1:41234/native-shell.html',
    pretendToBeVisual: true,
  });
  const { window } = dom;
  const { document } = window;
  t.after(() => dom.window.close());

  const sent = [];
  const adapter = new NativeLauncherAdapter((msg) => sent.push(msg));
  const app = new LauncherApp({
    doc: document,
    mount: document.getElementById('mount'),
    adapter,
    locale: 'zh-Hans',
    heroRotateIntervalMs: 0,
  });
  t.after(() => app.dispose());

  app.openEmbeddedStudio({
    url: 'http://127.0.0.1:41234/studio-proxy/?persona=world#atelier',
    persona: 'world',
    title: 'World Builder',
  });
  const frame = document.getElementById('dm-studio-embed-frame');
  assert.ok(frame?.contentWindow, 'embedded Studio iframe contentWindow must exist');

  const dispatchMsg = (data, { origin = 'http://127.0.0.1:41234', source = frame.contentWindow } = {}) => {
    window.dispatchEvent(new window.MessageEvent('message', { data, origin, source }));
  };

  // Valid loopback and remote HTTP(S) URLs from the trusted Studio iframe are accepted.
  sent.length = 0;
  dispatchMsg({ type: 'dmrun:open-external-url', url: 'http://127.0.0.1:45678/?autoconnect=1&player=Mapper' });
  assert.deepEqual(sent, [{ t: 'open_external', url: 'http://127.0.0.1:45678/?autoconnect=1&player=Mapper' }]);

  sent.length = 0;
  dispatchMsg({ type: 'dmrun:open-external-url', url: 'http://localhost:45678/?autoconnect=1' });
  assert.deepEqual(sent, [{ t: 'open_external', url: 'http://localhost:45678/?autoconnect=1' }]);

  sent.length = 0;
  dispatchMsg({ type: 'dmrun:open-external-url', url: 'http://[::1]:45678/' });
  assert.deepEqual(sent, [{ t: 'open_external', url: 'http://[::1]:45678/' }]);

  sent.length = 0;
  dispatchMsg({ type: 'dmrun:open-external-url', url: 'https://spacestation14cn.com/play/' });
  assert.deepEqual(sent, [{ t: 'open_external', url: 'https://spacestation14cn.com/play/' }]);

  sent.length = 0;
  dispatchMsg({ type: 'dmrun:open-native-game', url: 'https://spacestation14cn.com/play/', title: 'Main Station' });
  assert.deepEqual(sent, [{
    t: 'native_action',
    action: 'launcher_launch_game',
    payload: { address: 'https://spacestation14cn.com/play/', title: 'Main Station' },
  }]);

  // Reject credentialed, non-HTTP, unspecified-host, control-char, and empty URLs.
  sent.length = 0;
  for (const badUrl of [
    'file:///etc/passwd',
    'javascript:alert(1)',
    'data:text/html,<h1>x</h1>',
    'http://user:pass@127.0.0.1:45678/',
    'https://user:pass@spacestation14cn.com/play/',
    'http://0.0.0.0:8380/',
    'https://spacestation14cn.com/play/\nEvil',
    '',
    null,
  ]) {
    dispatchMsg({ type: 'dmrun:open-external-url', url: badUrl });
    dispatchMsg({ type: 'dmrun:open-native-game', url: badUrl });
  }
  assert.deepEqual(sent, [], 'unsafe / invalid URLs must never trigger openExternal or launchGame');

  // Reject wrong source and wrong origin even for valid loopback URLs.
  dispatchMsg({ type: 'dmrun:open-external-url', url: 'http://127.0.0.1:45678/' }, { source: window });
  dispatchMsg({ type: 'dmrun:open-external-url', url: 'http://127.0.0.1:45678/' }, { source: null });
  dispatchMsg({ type: 'dmrun:open-external-url', url: 'http://127.0.0.1:45678/' }, { origin: 'https://evil.example' });
  assert.deepEqual(sent, [], 'wrong-source / wrong-origin messages must be rejected');

  // Web mode must ignore dmrun:open-external-url even from the iframe.
  const webOpened = [];
  const webMount = document.createElement('div');
  document.body.append(webMount);
  const webAdapter = new WebLauncherAdapter({
    openUrl: (u) => webOpened.push(u),
    storage: window.localStorage,
    fetchImpl: async () => new Response('', { status: 404 }),
  });
  const webApp = new LauncherApp({
    doc: document,
    mount: webMount,
    adapter: webAdapter,
    locale: 'zh-Hans',
    heroRotateIntervalMs: 0,
  });
  t.after(() => webApp.dispose());
  webApp.openEmbeddedStudio({
    url: 'http://127.0.0.1:41234/studio-proxy/?persona=world#atelier',
    persona: 'world',
  });
  const webFrame = webMount.querySelector('#dm-studio-embed-frame');
  window.dispatchEvent(new window.MessageEvent('message', {
    data: { type: 'dmrun:open-external-url', url: 'http://127.0.0.1:45678/' },
    origin: 'http://127.0.0.1:41234',
    source: webFrame.contentWindow,
  }));
  assert.deepEqual(webOpened, [], 'web mode must not handle dmrun:open-external-url');
});

test('unsaved World Studio draft uses styled Launcher confirmation modal instead of window.confirm', (t) => {
  for (const { code: loc } of SUPPORTED_LOCALES) {
    assert.ok(LAUNCHER_COPY[loc].toolWorldDiscardTitle?.trim(), `${loc} missing toolWorldDiscardTitle`);
    assert.ok(LAUNCHER_COPY[loc].toolWorldDiscardKeep?.trim(), `${loc} missing toolWorldDiscardKeep`);
    assert.ok(LAUNCHER_COPY[loc].toolWorldDiscardLeave?.trim(), `${loc} missing toolWorldDiscardLeave`);
  }

  globalThis.__DMRUN_LAUNCHER_NO_AUTO_BOOT__ = true;
  const dom = new JSDOM('<!doctype html><html lang="zh-Hans" data-theme="dark"><body data-native-mode="launcher"><div id="mount"></div></body></html>', {
    url: 'http://127.0.0.1:41234/native-shell.html',
    pretendToBeVisual: true,
  });
  const { window } = dom;
  const { document } = window;
  t.after(() => dom.window.close());

  window.confirm = () => {
    assert.fail('window.confirm must never be called for unsaved World Studio draft');
  };

  const sent = [];
  const adapter = new NativeLauncherAdapter((msg) => sent.push(msg));
  const app = new LauncherApp({
    doc: document,
    mount: document.getElementById('mount'),
    adapter,
    locale: 'zh-Hans',
    heroRotateIntervalMs: 0,
  });
  t.after(() => app.dispose());

  const openDirtyWorld = () => {
    app.openEmbeddedStudio({
      url: 'http://127.0.0.1:41234/studio-proxy/?persona=world#atelier',
      persona: 'world',
      title: 'World Builder',
    });
    const frame = document.getElementById('dm-studio-embed-frame');
    const doc = frame.contentDocument;
    doc.open();
    doc.write('<!doctype html><html data-world-dirty="true"><body><section class="wb" data-dirty="true"></section></body></html>');
    doc.close();
    frame.dispatchEvent(new window.Event('load'));
    return frame;
  };

  openDirtyWorld();

  // 1. Switching tabs with a dirty draft opens the styled Launcher modal (not window.confirm).
  app.selectTab('home');
  const modal = document.getElementById('dm-confirm-discard-modal');
  assert.ok(modal, 'styled discard confirmation modal must open');
  assert.equal(document.querySelector('.dm-modal-back').classList.contains('open'), true);
  assert.equal(document.getElementById('dm-confirm-discard-title').textContent, '未保存的地图草稿');
  assert.equal(document.getElementById('dm-confirm-discard-message').textContent, LAUNCHER_COPY['zh-Hans'].toolWorldDiscard);
  const cancelBtn = document.getElementById('dm-confirm-discard-cancel');
  const confirmBtn = document.getElementById('dm-confirm-discard-confirm');
  assert.equal(cancelBtn.textContent, '继续编辑');
  assert.equal(confirmBtn.textContent, '放弃并离开');
  assert.equal(confirmBtn.classList.contains('dm-btn-danger'), true);
  assert.equal(document.activeElement, cancelBtn, 'safe cancel button must receive initial focus');
  assert.ok(app.getEmbeddedStudio(), 'embedded Studio must stay open while modal is awaiting decision');
  assert.equal(document.getElementById('dm-studio-embed').hidden, false);

  // 2. Clicking "继续编辑" cancels and stays in Studio.
  cancelBtn.click();
  assert.equal(document.getElementById('dm-confirm-discard-modal'), null);
  assert.equal(document.querySelector('.dm-modal-back').classList.contains('open'), false);
  assert.ok(app.getEmbeddedStudio());
  assert.equal(app.getTab(), 'studio');

  // 3. Pressing Escape cancels and stays in Studio.
  document.getElementById('dm-studio-embed-back').click();
  assert.ok(document.getElementById('dm-confirm-discard-modal'));
  window.dispatchEvent(new window.KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  assert.equal(document.getElementById('dm-confirm-discard-modal'), null);
  assert.ok(app.getEmbeddedStudio());

  // 4. Clicking backdrop cancels and stays in Studio.
  app.selectTab('sites');
  assert.ok(document.getElementById('dm-confirm-discard-modal'));
  const modalBack = document.querySelector('.dm-modal-back');
  modalBack.dispatchEvent(new window.Event('pointerdown', { bubbles: true }));
  assert.equal(document.getElementById('dm-confirm-discard-modal'), null);
  assert.ok(app.getEmbeddedStudio());
  assert.equal(app.getTab(), 'studio');

  // 5. English locale renders English modal copy and clicking "Discard & Leave" closes Studio, clears dirty state & completes tab switch.
  app.setLocale('en');
  app.selectTab('home');
  assert.equal(document.getElementById('dm-confirm-discard-title').textContent, 'Unsaved Map Draft');
  assert.equal(document.getElementById('dm-confirm-discard-cancel').textContent, 'Keep Editing');
  assert.equal(document.getElementById('dm-confirm-discard-confirm').textContent, 'Discard & Leave');
  assert.equal(sent.filter((m) => m.action === 'studio_draft_dirty').at(-1)?.payload?.dirty, true);
  document.getElementById('dm-confirm-discard-confirm').click();
  assert.equal(document.getElementById('dm-confirm-discard-modal'), null);
  assert.equal(app.getEmbeddedStudio(), null);
  assert.equal(document.getElementById('dm-studio-embed').hidden, true);
  assert.equal(app.getTab(), 'home');
  assert.equal(sent.filter((m) => m.action === 'studio_draft_dirty').at(-1)?.payload?.dirty, false);

  // 6. Back button confirm flow returns to Studio hub and focuses World Builder card button.
  openDirtyWorld();
  document.getElementById('dm-studio-embed-back').click();
  assert.ok(document.getElementById('dm-confirm-discard-modal'));
  document.getElementById('dm-confirm-discard-confirm').click();
  assert.equal(app.getEmbeddedStudio(), null);
  assert.equal(app.getTab(), 'studio');
  assert.equal(app.getStudioSubView(), 'hub');
  assert.equal(document.activeElement?.dataset?.studioPersona, 'world');

  // 7. Switching to another embedded Studio tool or studio subview with dirty draft also gates via modal.
  openDirtyWorld();
  app.openEmbeddedStudio({
    url: 'http://127.0.0.1:41234/studio-proxy/?persona=dmi#atelier',
    persona: 'dmi',
    title: 'DMI Atelier',
  });
  assert.ok(document.getElementById('dm-confirm-discard-modal'));
  assert.equal(app.getEmbeddedStudio()?.persona, 'world');
  document.getElementById('dm-confirm-discard-confirm').click();
  assert.equal(app.getEmbeddedStudio()?.persona, 'dmi');

  // 8. Direct closeEmbeddedStudio() with dirty draft opens modal and returns false until confirmed.
  openDirtyWorld();
  assert.equal(app.closeEmbeddedStudio(), false);
  assert.ok(document.getElementById('dm-confirm-discard-modal'));
  document.getElementById('dm-confirm-discard-confirm').click();
  assert.equal(app.getEmbeddedStudio(), null);

  // 9. Clean (non-dirty) Studio closes synchronously without opening the modal.
  app.openEmbeddedStudio({
    url: 'http://127.0.0.1:41234/studio-proxy/?persona=world#atelier',
    persona: 'world',
  });
  app.selectTab('home');
  assert.equal(document.getElementById('dm-confirm-discard-modal'), null);
  assert.equal(app.getEmbeddedStudio(), null);
  assert.equal(app.getTab(), 'home');
});

test('Workshop remote switcher, Operator fleet World Builder attach, and embedded Studio view switcher stay unified', (t) => {
  for (const { code: loc } of SUPPORTED_LOCALES) {
    assert.ok(LAUNCHER_COPY[loc].studioModeLocal?.trim(), `${loc} missing studioModeLocal`);
    assert.ok(LAUNCHER_COPY[loc].studioModeRemote?.trim(), `${loc} missing studioModeRemote`);
    assert.ok(LAUNCHER_COPY[loc].fleetWorldBuilder?.trim(), `${loc} missing fleetWorldBuilder`);
    assert.ok(LAUNCHER_COPY[loc].studioNavOverview?.trim(), `${loc} missing studioNavOverview`);
    assert.ok(LAUNCHER_COPY[loc].studioNavAccess?.trim(), `${loc} missing studioNavAccess`);
  }

  globalThis.__DMRUN_LAUNCHER_NO_AUTO_BOOT__ = true;
  const dom = new JSDOM('<!doctype html><html lang="zh-Hans" data-theme="dark"><body data-native-mode="launcher"><div id="mount"></div></body></html>', {
    url: 'http://127.0.0.1:41234/native-shell.html',
    pretendToBeVisual: true,
  });
  const { window } = dom;
  const { document } = window;
  t.after(() => dom.window.close());

  const sent = [];
  const adapter = new NativeLauncherAdapter((msg) => sent.push(msg));
  const app = new LauncherApp({
    doc: document,
    mount: document.getElementById('mount'),
    adapter,
    locale: 'zh-Hans',
    heroRotateIntervalMs: 0,
  });
  t.after(() => app.dispose());

  app.applyLauncherState({
    t: 'launcher_state',
    version: '0.2.0',
    favorites: [],
    recentAddresses: [],
    directory: { loading: false, servers: [], discoveredMirrors: [] },
    probes: {},
    sessions: {},
    local: { dir: '/workspace', entries: [] },
    studio: {
      workspace: '/workspace/tgstation',
      remoteUrl: 'https://studio.spacestation14cn.com',
      remoteTokenSet: true,
      detectedWorkspaces: [],
      engineAvailable: true,
      studioDistAvailable: true,
      fleet: {
        remote: true,
        loading: false,
        instances: [
          {
            id: 'main-01',
            name: '天官十三主服',
            state: 'running',
            online: true,
            branch: 'master',
            commit: 'abcdef12',
            players: 18,
            httpPort: 8380,
            connectUrl: 'https://spacestation14cn.com/play/',
          },
          {
            id: 'dev-02',
            name: '停机测试服',
            state: 'stopped',
            online: false,
            players: 0,
            httpPort: 8381,
            connectUrl: 'http://127.0.0.1:8381',
          },
        ],
      },
    },
  });

  // 1. Switch Workshop to Remote Studio mode and verify synced remote launch from Workshop cards.
  app.selectTab('studio');
  const remoteModeBtn = document.querySelector('[data-studio-mode="remote"]');
  assert.ok(remoteModeBtn, 'Workshop target bar must expose remote Studio mode toggle');
  remoteModeBtn.click();
  assert.equal(document.getElementById('dm-studio-remote-host')?.textContent, 'studio.spacestation14cn.com');
  assert.match(document.getElementById('dm-studio-remote-status')?.textContent || '', /2/);

  sent.length = 0;
  document.querySelector('button[data-studio-persona="world"]').click();
  const worldReq = sent.find((m) => m.action === 'launcher_open_studio')?.payload;
  assert.equal(worldReq?.persona, 'world');
  assert.equal(worldReq?.remote, true);
  assert.equal(worldReq?.remoteUrl, 'https://studio.spacestation14cn.com');

  // 2. Open Operator Console sub-view -> running instance has "建造世界", stopped instance does not.
  document.querySelector('[data-studio-open-card="host"]').click();
  const buildRunningBtn = document.querySelector('[data-fleet-world-builder="main-01"]');
  const buildStoppedBtn = document.querySelector('[data-fleet-world-builder="dev-02"]');
  assert.ok(buildRunningBtn, 'running fleet instance must show direct World Builder button');
  assert.equal(buildStoppedBtn, null, 'stopped fleet instance must not show direct World Builder button');

  // Clicking fleet World Builder sets pending instance ID and launches remote World Builder.
  sent.length = 0;
  buildRunningBtn.click();
  const fleetWorldReq = sent.find((m) => m.action === 'launcher_open_studio')?.payload;
  assert.equal(fleetWorldReq?.persona, 'world');
  assert.equal(fleetWorldReq?.remote, true);
  assert.equal(fleetWorldReq?.remoteUrl, 'https://studio.spacestation14cn.com');

  // Opening embedded Studio carries ?instance=main-01 and shows remote host badge on ALL views.
  app.openEmbeddedStudio({
    url: 'http://127.0.0.1:41234/studio-proxy/?persona=atelier-world&tool=world#atelier',
    rawUrl: 'https://studio.spacestation14cn.com/?tool=world#atelier',
    persona: 'world',
    title: '世界建造',
  });
  const frame = document.getElementById('dm-studio-embed-frame');
  const frameUrl = new URL(frame.src);
  assert.equal(frameUrl.searchParams.get('instance'), 'main-01');
  assert.equal(document.getElementById('dm-studio-embed-workspace')?.textContent, 'studio.spacestation14cn.com');

  // 3. Top view switcher in dm-studio-embed-bar switches views via postMessage without reloading iframe.
  const nav = document.getElementById('dm-studio-embed-nav');
  assert.ok(nav, 'embedded Studio bar must contain view switcher nav');
  assert.equal(nav.style.borderRadius, '', 'flat-theme.css should control embed nav borderRadius');
  for (const btn of nav.querySelectorAll('button')) {
    assert.equal(btn.style.borderRadius, '', 'flat-theme.css should control embed nav tab borderRadius');
  }
  const views = Array.from(nav.querySelectorAll('[data-studio-embed-view]')).map((b) => b.dataset.studioEmbedView);
  assert.deepEqual(views, ['overview', 'operator', 'atelier', 'developer', 'access']);
  assert.equal(nav.querySelector('[data-studio-embed-view="atelier"]').getAttribute('aria-pressed'), 'true');

  const posted = [];
  const origPost = frame.contentWindow.postMessage.bind(frame.contentWindow);
  frame.contentWindow.postMessage = (msg, targetOrigin) => {
    posted.push({ msg, targetOrigin });
    return origPost(msg, targetOrigin);
  };
  const originalSrc = frame.src;

  nav.querySelector('[data-studio-embed-view="operator"]').click();
  assert.equal(document.getElementById('dm-studio-embed-frame'), frame, 'switching view must NOT reload/replace iframe');
  assert.equal(frame.src, originalSrc, 'switching view must keep iframe src untouched');
  assert.equal(
    document.querySelector('#dm-studio-embed-nav [data-studio-embed-view="operator"]').getAttribute('aria-pressed'),
    'true',
  );
  assert.equal(document.getElementById('dm-studio-embed-workspace')?.textContent, 'studio.spacestation14cn.com');
  const syncCall = posted.find((p) => p.msg?.type === 'dmrun-studio-sync' && p.msg?.view === 'operator');
  assert.ok(syncCall, 'clicking view tab must post dmrun-studio-sync with target view');
  assert.equal(syncCall.targetOrigin, 'http://127.0.0.1:41234');

  // 4. Internal Studio view change (dmrun:studio-view-changed) keeps active pill & remote host badge in sync.
  window.dispatchEvent(new window.MessageEvent('message', {
    data: { type: 'dmrun:studio-view-changed', view: 'access' },
    origin: 'http://127.0.0.1:41234',
    source: frame.contentWindow,
  }));
  assert.equal(
    document.querySelector('#dm-studio-embed-nav [data-studio-embed-view="access"]').getAttribute('aria-pressed'),
    'true',
  );
  assert.equal(document.getElementById('dm-studio-embed-workspace')?.textContent, 'studio.spacestation14cn.com');
});

test('native play button shows instant launching feedback and resets on completion toast or auth modal', (t) => {
  const { document } = setupDom(t);
  const sent = [];
  const app = new LauncherApp({
    doc: document,
    mount: document.getElementById('mount'),
    locale: 'zh-Hans',
    heroRotateIntervalMs: 0,
    adapter: new NativeLauncherAdapter((msg) => sent.push(msg)),
  });
  t.after(() => app.dispose());

  app.applyLauncherState({
    t: 'launcher_state',
    directory: {
      servers: [
        { id: 's1', name: 'TG Station CN', address: 'https://tg.example.org', online: true, players: 42 },
      ],
    },
  });

  const heroBtn = document.getElementById('dm-hero-play');
  assert.ok(heroBtn);
  assert.equal(heroBtn.textContent, '进入世界');
  assert.equal(heroBtn.dataset.launching, 'false');

  heroBtn.click();
  assert.equal(heroBtn.textContent, '正在启动…');
  assert.equal(heroBtn.dataset.launching, 'true');
  assert.equal(heroBtn.getAttribute('aria-busy'), 'true');
  assert.ok(heroBtn.classList.contains('is-launching'));
  assert.ok(sent.some((m) => m.action === 'launcher_launch_game' && m.payload?.address === 'https://tg.example.org'));

  // Progress info toasts keep the launching feedback active while preflight / passport exchange run.
  app.showToast('正在连接站点…', 'info', 4000);
  assert.equal(heroBtn.textContent, '正在启动…');
  assert.equal(heroBtn.dataset.launching, 'true');

  // Completion toast resets the button cleanly.
  app.showToast('已启动独立游戏窗口：TG Station CN', 'success', 3500);
  assert.equal(heroBtn.textContent, '进入世界');
  assert.equal(heroBtn.dataset.launching, 'false');
  assert.equal(heroBtn.getAttribute('aria-busy'), null);

  // Clicking again and receiving an auth prompt also resets launching state.
  heroBtn.click();
  assert.equal(heroBtn.textContent, '正在启动…');
  app.applyAuthFeedback({ address: 'https://tg.example.org', message: '请先登录', isError: false, openModal: true });
  assert.equal(heroBtn.textContent, '进入世界');
  assert.equal(heroBtn.dataset.launching, 'false');
});

test('dmrun.org web launcher and changelog markdown allow text selection and nested links', () => {
  const css = readFileSync(new URL('../src/launcher-app.css', import.meta.url), 'utf8');
  assert.match(
    css,
    /\.dm-launcher-root\[data-launcher-host="web"\][\s\S]*?user-select:\s*text/,
    'web launcher root (dmrun.org) must allow standard browser text selection',
  );
  assert.match(
    css,
    /\.dm-launcher-root\s+\.dm-md-body[\s\S]*?user-select:\s*text/,
    'release note / changelog markdown body must remain selectable in both web and native modes',
  );

  const dom = new JSDOM('<!doctype html><div id="out"></div>');
  const out = dom.window.document.getElementById('out');
  const bilingual = [
    '## 更新亮点（v0.1.69）',
    '- **透明叠加物体可直接点击（[FB-287](https://spacestation14cn.com/feedback/post/287)）**：感谢 [@YesImMorty](https://github.com/YesImMorty)。',
    '---',
    '## Highlights (v0.1.69)',
    '- **Direct Clicking ([FB-287](https://spacestation14cn.com/feedback/post/287))**: Thanks [@YesImMorty](https://github.com/YesImMorty).',
  ].join('\n');

  const zhSection = selectLocalizedReleaseNotes(bilingual, 'zh-Hans');
  assert.ok(zhSection.includes('更新亮点') && !zhSection.includes('Highlights'));
  renderMarkdownInto(dom.window.document, out, zhSection);
  const links = [...out.querySelectorAll('a')].map((a) => ({ text: a.textContent, href: a.getAttribute('href') }));
  assert.deepEqual(links, [
    { text: 'FB-287', href: 'https://spacestation14cn.com/feedback/post/287' },
    { text: '@YesImMorty', href: 'https://github.com/YesImMorty' },
  ]);
});

test('Hero Stage cycles multi-banner cover URLs smoothly with indicators and error fallback', async (t) => {
  assert.deepEqual(
    normalizeBannerUrls('https://cdn.example/a.webp', [
      'https://cdn.example/b.webp',
      'https://cdn.example/a.webp',
      'javascript:alert(1)',
      'https://cdn.example/c.webp',
    ]),
    ['https://cdn.example/a.webp', 'https://cdn.example/b.webp', 'https://cdn.example/c.webp'],
  );
  assert.deepEqual(
    resolveHeroArtUrls({
      bannerUrl: 'https://cdn.example/a.webp',
      bannerUrls: ['https://cdn.example/a.webp', 'https://cdn.example/b.webp'],
      presetBanner: 'https://cdn.example/preset.webp',
      mode: 'web',
    }),
    ['https://cdn.example/a.webp', 'https://cdn.example/b.webp'],
  );

  const { window, document } = setupDom(t);
  const sent = [];
  const adapter = new NativeLauncherAdapter((msg) => sent.push(msg));
  document.body.dataset.nativeMode = 'launcher';
  const app = new LauncherApp({
    doc: document,
    mount: document.getElementById('mount'),
    adapter,
    locale: 'zh-Hans',
    heroRotateIntervalMs: 0,
    heroBannerRotateIntervalMs: 0,
  });
  t.after(() => app.dispose());

  app.applyLauncherState({
    t: 'launcher_state',
    version: '1.2.0',
    favorites: [],
    recentAddresses: [],
    directory: {
      loading: false,
      activeMirror: 'https://dmrun.org/api/v1/servers',
      error: null,
      servers: [
        {
          id: 'multi-cover',
          name: 'Multi Cover Station',
          address: 'https://multi.example/play/',
          bannerUrl: 'https://cdn.example/1.webp',
          bannerUrls: [
            'https://cdn.example/1.webp',
            'https://cdn.example/2.webp',
            'https://cdn.example/3.webp',
          ],
          players: 28,
          maxPlayers: 200,
          online: true,
        },
      ],
      discoveredMirrors: [],
    },
    probes: {},
    sessions: {},
    local: { dir: '', entries: [], error: null, runningDme: null },
    studio: {
      workspace: '', remoteUrl: '', remoteTokenSet: false, detectedWorkspaces: [], assetCounts: null,
      engineAvailable: false, enginePath: null, studioDistAvailable: false, vscodeExtPath: null,
      fleet: { remote: false, loading: false, error: null, instances: [] },
    },
  });

  const heroImg = document.getElementById('dm-hero-art-img');
  const overlayImg = document.querySelector('.dm-hero-stage-img-next');
  const dotsWrap = document.getElementById('dm-hero-banner-dots');
  assert.ok(heroImg && overlayImg && dotsWrap);
  assert.equal(heroImg.getAttribute('src'), 'https://cdn.example/1.webp');
  const dots = [...dotsWrap.querySelectorAll('.dm-hero-banner-dot')];
  assert.equal(dots.length, 3);
  assert.ok(dots[0].classList.contains('active'));

  // Clicking the second indicator preloads into overlay and fades it in on load.
  dots[1].click();
  assert.equal(overlayImg.getAttribute('src'), 'https://cdn.example/2.webp');
  assert.ok(dots[1].classList.contains('active'));
  overlayImg.dispatchEvent(new window.Event('load'));
  assert.ok(overlayImg.classList.contains('is-visible'));

  // An error on the third cover marks it failed and skips cleanly to a usable cover.
  dots[2].click();
  assert.equal(overlayImg.getAttribute('src'), 'https://cdn.example/3.webp');
  overlayImg.dispatchEvent(new window.Event('error'));
  assert.equal(dots[2].hidden, true);
  assert.equal(overlayImg.getAttribute('src'), 'https://cdn.example/1.webp');

  // Player count updates preserve current cover index instead of snapping back to slide 0.
  dots[1].click();
  overlayImg.dispatchEvent(new window.Event('load'));
  app.applyLauncherState({
    t: 'launcher_state',
    version: '1.2.0',
    favorites: [],
    recentAddresses: [],
    directory: {
      loading: false,
      activeMirror: 'https://dmrun.org/api/v1/servers',
      error: null,
      servers: [
        {
          id: 'multi-cover',
          name: 'Multi Cover Station',
          address: 'https://multi.example/play/',
          bannerUrl: 'https://cdn.example/1.webp',
          bannerUrls: [
            'https://cdn.example/1.webp',
            'https://cdn.example/2.webp',
            'https://cdn.example/3.webp',
          ],
          players: 29,
          maxPlayers: 200,
          online: true,
        },
      ],
      discoveredMirrors: [],
    },
    probes: {},
    sessions: {},
    local: { dir: '', entries: [], error: null, runningDme: null },
    studio: {
      workspace: '', remoteUrl: '', remoteTokenSet: false, detectedWorkspaces: [], assetCounts: null,
      engineAvailable: false, enginePath: null, studioDistAvailable: false, vscodeExtPath: null,
      fleet: { remote: false, loading: false, error: null, instances: [] },
    },
  });
  assert.equal(document.getElementById('dm-hero-art-img').getAttribute('src'), 'https://cdn.example/2.webp');
});

test('Web Launcher suppresses default hero art flash during initial load and reuses cached hero banner on reload', async (t) => {
  const css = readFileSync(new URL('../src/launcher-app.css', import.meta.url), 'utf8');
  assert.match(
    css,
    /\.dm-lbar-brand\s*>\s*span:nth-child\(2\)\s*\{[^}]*max-width:\s*clamp\(/,
    'titlebar brand name must allow long localized mirror names like "DMRun 中国镜像站" without 14ch truncation',
  );

  // 1. Cold visit: while Web directory is still loading, do not flash built-in default artwork.
  const { window, document } = setupDom(t);
  let resolveDir;
  const dirPromise = new Promise((r) => { resolveDir = r; });
  const adapter = new WebLauncherAdapter({
    storage: window.localStorage,
    fetchImpl: async (url) => {
      const s = String(url);
      if (s.includes('/launcher-presets.json')) {
        return new Response(JSON.stringify({ brand: { name: 'DMRun 中国镜像站' } }), { status: 200 });
      }
      if (s.includes('/api/v1/servers')) {
        await dirPromise;
        return new Response(JSON.stringify({
          servers: [{
            id: 'station-1',
            name: 'TianGuan13',
            address: 'https://spacestation14cn.com/play/',
            banner_url: 'https://spacestation14cn.com/banners/hole.webp',
            banner_urls: [
              'https://spacestation14cn.com/banners/hole.webp',
              'https://spacestation14cn.com/banners/honk.webp',
            ],
            players: 37,
            online: true,
          }],
        }), { status: 200 });
      }
      return new Response('{}', { status: 404 });
    },
  });
  const app = new LauncherApp({
    doc: document,
    mount: document.getElementById('mount'),
    adapter,
    locale: 'zh-Hans',
    heroRotateIntervalMs: 0,
    heroBannerRotateIntervalMs: 0,
  });
  t.after(() => app.dispose());

  // Immediately after boot (before directory responds), default hero-station.webp must NOT be shown.
  const initialImg = document.getElementById('dm-hero-art-img');
  assert.equal(initialImg.hidden, true);
  assert.equal(initialImg.getAttribute('src'), null);

  // Once directory resolves, declared banner paints and gets cached in localStorage.
  resolveDir();
  for (let i = 0; i < 12; i++) await new Promise((r) => setTimeout(r, 5));
  const loadedImg = document.getElementById('dm-hero-art-img');
  assert.equal(loadedImg.hidden, false);
  assert.equal(loadedImg.getAttribute('src'), 'https://spacestation14cn.com/banners/hole.webp');
  assert.equal(
    window.localStorage.getItem('dmrun-web-launcher:lastHeroBanner'),
    'https://spacestation14cn.com/banners/hole.webp',
  );

  // 2. Simulated reload: second LauncherApp instance paints cached declared banner at 0ms before fetch resolves.
  const mount2 = document.createElement('div');
  document.body.append(mount2);
  const neverAdapter = new WebLauncherAdapter({
    storage: window.localStorage,
    fetchImpl: () => new Promise(() => {}),
  });
  const app2 = new LauncherApp({
    doc: document,
    mount: mount2,
    adapter: neverAdapter,
    locale: 'zh-Hans',
    heroRotateIntervalMs: 0,
    heroBannerRotateIntervalMs: 0,
  });
  t.after(() => { app2.dispose(); mount2.remove(); });
  const reloadImg = mount2.querySelector('#dm-hero-art-img');
  assert.equal(reloadImg.hidden, false);
  assert.equal(reloadImg.getAttribute('src'), 'https://spacestation14cn.com/banners/hole.webp');
});

test('adaptive hero image fit switches tall/4:3/7:5 custom art to contain while keeping widescreen & default cover', async (t) => {
  // 7:5 SS13 cover art in 1920x580 and 1366x533 hero stages would lose ~45-58% vertically under cover -> contain.
  assert.equal(resolveHeroImageFit({ naturalWidth: 2688, naturalHeight: 1920, boxWidth: 1920, boxHeight: 580 }), 'contain');
  assert.equal(resolveHeroImageFit({ naturalWidth: 2688, naturalHeight: 1920, boxWidth: 1366, boxHeight: 533 }), 'contain');
  // 16:9 art in a well-matched 1061x530 stage stays full-bleed cover; in an ultrawide 2560x580 stage switches to contain.
  assert.equal(resolveHeroImageFit({ naturalWidth: 1920, naturalHeight: 1080, boxWidth: 1061, boxHeight: 530 }), 'cover');
  assert.equal(resolveHeroImageFit({ naturalWidth: 1920, naturalHeight: 1080, boxWidth: 2560, boxHeight: 580 }), 'contain');
  // Built-in default station artwork stays cover regardless of aspect ratio.
  assert.equal(resolveHeroImageFit({ naturalWidth: 1920, naturalHeight: 1080, boxWidth: 2560, boxHeight: 580, isDefaultArt: true }), 'cover');
  // Missing/zero dimensions default safely to cover.
  assert.equal(resolveHeroImageFit({ naturalWidth: 0, naturalHeight: 0, boxWidth: 1920, boxHeight: 580 }), 'cover');

  const { document, window } = setupDom(t);
  const adapter = new WebLauncherAdapter({
    storage: window.localStorage,
    fetchImpl: async (url) => {
      const s = String(url);
      if (s.includes('/api/v1/servers')) {
        return new Response(JSON.stringify({
          servers: [{
            id: 'tg',
            name: 'TianGuan13',
            address: 'https://spacestation14cn.com/play/',
            online: true,
            players: 26,
            banner_url: 'https://spacestation14cn.com/banners/uar2_wumu.webp',
            banner_urls: [
              'https://spacestation14cn.com/banners/uar2_wumu.webp',
              'https://spacestation14cn.com/banners/shocked_warden_lanhongqiu.webp',
            ],
          }],
        }), { status: 200 });
      }
      return new Response('{}', { status: 404 });
    },
  });
  const app = new LauncherApp({
    doc: document,
    mount: document.getElementById('mount'),
    adapter,
    locale: 'zh-Hans',
    heroRotateIntervalMs: 0,
    heroBannerRotateIntervalMs: 0,
  });
  t.after(() => app.dispose());
  for (let i = 0; i < 12; i++) await new Promise((r) => setTimeout(r, 5));
  const media = document.querySelector('.dm-hero-stage-media');
  const img = document.getElementById('dm-hero-art-img');
  media.getBoundingClientRect = () => ({ width: 1920, height: 580, left: 0, top: 0, right: 1920, bottom: 580 });
  Object.defineProperty(img, 'naturalWidth', { configurable: true, value: 2688 });
  Object.defineProperty(img, 'naturalHeight', { configurable: true, value: 1920 });
  img.dispatchEvent(new window.Event('load'));
  assert.equal(media.dataset.fit, 'contain');
  assert.equal(img.dataset.fit, 'contain');
});

test('fb-357: SettingsOverlay slider drag & keyboard adjustment preserve DOM node and avoid stale-echo rubber-banding', (t) => {
  const { window, document } = setupDom(t);
  const { Event } = window;
  const patches = [];
  const overlay = new SettingsOverlay({
    doc: document,
    mount: document.getElementById('settings'),
    isNative: true,
    locale: 'zh-Hans',
    callbacks: {
      onUpdateSettings: (p) => patches.push(p),
      onSetTelemetryStream: () => {},
      onSaveSsoProviders: () => {},
      onSaveDirectoryMirrors: () => {},
    },
  });
  t.after(() => overlay.dispose());

  const makeFullHostState = (overrides = {}) => ({
    t: 'native_settings_state',
    themeMode: 'dark',
    uiScale: 1.0,
    locale: 'zh-Hans',
    playerName: 'Spaceman',
    preferBinaryView: true,
    autoSaveReplayOnExit: false,
    standaloneGameWindows: true,
    developerMode: false,
    render: {
      preset: 'ultra',
      resolutionScale: 1.0,
      smoothCamera: true,
      dragGhost: true,
      antiAliasing: 'smaa',
      smoothLighting: true,
      bloom: 'medium',
      tonemap: 'aces',
      sharpening: 0.25,
      hidpiMaptext: true,
      atmosphere: false,
      fogOfWar: true,
      radianceCascades: true,
      giIntensity: 0.7,
      volumetricBeams: true,
      dustDensity: 0.35,
      vsync: true,
      maxFps: 0,
      mapScaling: 'fit',
      displayRefreshHz: 144,
      reducePlaneFilters: false,
      gpuPreference: 'auto',
      ...(overrides.render ?? {}),
    },
    audio: {
      muted: false,
      master: 0.85,
      music: 0.7,
      sfx: 0.9,
      ambience: 0.65,
      backgroundAudio: 'duck',
      spatialAcoustics: true,
      occlusionStrength: 1.0,
      reverbAmount: 0.35,
      ...(overrides.audio ?? {}),
    },
    directoryMirrors: [...(overrides.directoryMirrors ?? ['https://dmrun.org/api/v1/servers'])],
    ssoProviders: [...(overrides.ssoProviders ?? [])],
    backends: {
      audio: 'Rodio',
      webview: 'WebView2',
      gpu: 'RTX 4070',
      gpuBackend: 'Vulkan',
      gpuDeviceType: 'DiscreteGpu',
      ...(overrides.backends ?? {}),
    },
    ...(overrides.top ?? {}),
  });

  overlay.applySettingsState(makeFullHostState());
  overlay.open('display');

  // 1) Pointer drag with interleaved + out-of-order echoes + f32 precision drift + final host clamp sync.
  const giSlider = document.getElementById('dm-opt-gi-intensity');
  const giOut = giSlider.nextElementSibling;
  assert.ok(giSlider && giOut);

  giSlider.dispatchEvent(new Event('pointerdown', { bubbles: true }));
  giSlider.value = '0.9';
  giSlider.dispatchEvent(new Event('input', { bubbles: true }));
  giSlider.value = '1.15';
  giSlider.dispatchEvent(new Event('input', { bubbles: true }));
  giSlider.value = '1.4';
  giSlider.dispatchEvent(new Event('input', { bubbles: true }));

  // Out-of-order echo: 1.15 (with Rust f32 precision noise) arrives BEFORE 0.9 while thumb is at 1.4!
  overlay.applySettingsState(makeFullHostState({ render: { preset: 'custom', giIntensity: 1.1500000953674316 } }));
  assert.equal(document.getElementById('dm-opt-gi-intensity'), giSlider, 'slider DOM node must not be replaced during drag');
  assert.equal(giSlider.value, '1.4', 'stale intermediate echo must not rubber-band thumb');
  assert.equal(giOut.textContent, '140%');
  assert.equal(overlay.getState().render.giIntensity, 1.4);

  // Delayed out-of-order echo 0.9 arrives next — must ALSO not rubber-band!
  overlay.applySettingsState(makeFullHostState({ render: { preset: 'custom', giIntensity: 0.8999999761581421 } }));
  assert.equal(document.getElementById('dm-opt-gi-intensity'), giSlider);
  assert.equal(giSlider.value, '1.4', 'out-of-order older echo must not rubber-band thumb');
  assert.equal(giOut.textContent, '140%');
  assert.equal(overlay.getState().render.giIntensity, 1.4);

  // Host clamps final 1.4 -> 1.25 while pointer is STILL held down:
  // thumb stays steady during drag, then snaps to authoritative 1.25 on pointerup.
  overlay.applySettingsState(makeFullHostState({ render: { preset: 'custom', giIntensity: 1.25 } }));
  assert.equal(document.getElementById('dm-opt-gi-intensity'), giSlider);
  assert.equal(giSlider.value, '1.4', 'actively dragged thumb must not jump before pointerup');
  assert.equal(giOut.textContent, '140%');

  window.dispatchEvent(new Event('pointerup', { bubbles: true }));
  assert.equal(document.getElementById('dm-opt-gi-intensity'), giSlider, 'pointerup re-sync must happen in place');
  assert.equal(giSlider.value, '1.25', 'pointerup must sync clamped authoritative host value');
  assert.equal(giOut.textContent, '125%');
  assert.equal(overlay.getState().render.giIntensity, 1.25);

  // Also test normal pointer drag completion on resolution scale slider (matching final f32 echo).
  const resSlider = document.getElementById('dm-opt-res-scale');
  const resOut = resSlider.nextElementSibling;
  resSlider.dispatchEvent(new Event('pointerdown', { bubbles: true }));
  resSlider.value = '1.25';
  resSlider.dispatchEvent(new Event('input', { bubbles: true }));
  resSlider.value = '1.5';
  resSlider.dispatchEvent(new Event('input', { bubbles: true }));
  overlay.applySettingsState(makeFullHostState({ render: { preset: 'custom', giIntensity: 1.25, resolutionScale: 1.25 } }));
  assert.equal(document.getElementById('dm-opt-res-scale'), resSlider);
  assert.equal(resSlider.value, '1.5');
  assert.equal(resOut.textContent, '150%');
  overlay.applySettingsState(makeFullHostState({ render: { preset: 'custom', giIntensity: 1.25, resolutionScale: 1.50000001 } }));
  window.dispatchEvent(new Event('pointerup', { bubbles: true }));
  assert.equal(document.getElementById('dm-opt-res-scale'), resSlider);
  assert.equal(resSlider.value, '1.5');
  assert.equal(resOut.textContent, '150%');

  // 2) Keyboard arrow-key slider adjustment (NO pointerdown): keeps node, focus, and prevents stale-echo rubber-banding.
  overlay.open('audio');
  const masterSlider = document.getElementById('dm-opt-vol-master');
  const masterOut = masterSlider.nextElementSibling;
  masterSlider.focus();
  assert.equal(document.activeElement, masterSlider);

  masterSlider.value = '0.86';
  masterSlider.dispatchEvent(new Event('input', { bubbles: true }));
  masterSlider.value = '0.87';
  masterSlider.dispatchEvent(new Event('input', { bubbles: true }));
  masterSlider.value = '0.88';
  masterSlider.dispatchEvent(new Event('input', { bubbles: true }));

  overlay.applySettingsState(makeFullHostState({ audio: { master: 0.8600000143051147 } }));
  assert.equal(document.getElementById('dm-opt-vol-master'), masterSlider, 'keyboard slider node must survive echo');
  assert.equal(document.activeElement, masterSlider, 'keyboard slider must retain focus across echo');
  assert.equal(masterSlider.value, '0.88', 'stale keyboard echo must not rubber-band');
  assert.equal(masterOut.textContent, '88%');

  overlay.applySettingsState(makeFullHostState({ audio: { master: 0.87 } }));
  assert.equal(masterSlider.value, '0.88');
  overlay.applySettingsState(makeFullHostState({ audio: { master: 0.88 } }));
  assert.equal(document.getElementById('dm-opt-vol-master'), masterSlider);
  assert.equal(document.activeElement, masterSlider);
  assert.equal(masterSlider.value, '0.88');

  // External authoritative update while idle applies cleanly in-place.
  overlay.applySettingsState(makeFullHostState({ audio: { master: 0.4 } }));
  assert.equal(document.getElementById('dm-opt-vol-master'), masterSlider);
  assert.equal(masterSlider.value, '0.4');
  assert.equal(masterOut.textContent, '40%');
});

test('fb-357: SettingsOverlay defers structural updates during active slider drag, preserves select focus, and keeps unsaved drafts', async (t) => {
  const { window, document } = setupDom(t);
  const { Event } = window;
  const overlay = new SettingsOverlay({
    doc: document,
    mount: document.getElementById('settings'),
    isNative: true,
    locale: 'en',
    callbacks: {
      onUpdateSettings: () => {},
      onSetTelemetryStream: () => {},
      onSaveSsoProviders: () => {},
      onSaveDirectoryMirrors: () => {},
    },
  });
  t.after(() => overlay.dispose());
  overlay.open('all');

  // Wait a microtask so custom-select MutationObserver mounts trigger buttons.
  await Promise.resolve();

  // 1) Structural applySettingsState during active slider drag is deferred until pointerup;
  //    non-active controls still sync in-place immediately.
  const dustSlider = document.getElementById('dm-opt-dust');
  const muteChk = document.getElementById('dm-opt-mute');
  assert.equal(document.querySelector('[data-settings-tab="telemetry"]').hidden, true);

  dustSlider.dispatchEvent(new Event('pointerdown', { bubbles: true }));
  dustSlider.value = '0.75';
  dustSlider.dispatchEvent(new Event('input', { bubbles: true }));

  overlay.applySettingsState({ developerMode: true, audio: { muted: true } });
  assert.equal(document.getElementById('dm-opt-dust'), dustSlider, 'structural update must not tear down active slider');
  assert.equal(dustSlider.value, '0.75');
  assert.equal(muteChk.checked, true, 'non-active controls must still sync in-place while structural render is deferred');
  assert.equal(document.querySelector('[data-settings-tab="telemetry"]').hidden, true, 'structural rebuild must remain deferred until pointerup');

  window.dispatchEvent(new Event('pointerup', { bubbles: true }));
  assert.equal(document.querySelector('[data-settings-tab="telemetry"]').hidden, false, 'deferred structural render must flush on pointerup');
  assert.equal(document.getElementById('dm-opt-dust').value, '0.75');

  // 2) <select> change + scalar echo preserves exact <select> node, custom trigger node, and focus.
  await Promise.resolve();
  const aaSel = document.getElementById('dm-opt-aa');
  const aaTrigger = document.querySelector('[data-select-id="dm-opt-aa"]');
  assert.ok(aaSel && aaTrigger, 'custom select trigger must be mounted for #dm-opt-aa');
  aaTrigger.focus();
  assert.equal(document.activeElement, aaTrigger);

  aaSel.value = 'smaa';
  aaSel.dispatchEvent(new Event('change', { bubbles: true }));
  overlay.applySettingsState({ render: { preset: 'custom', antiAliasing: 'smaa', bloom: 'subtle' } });

  assert.equal(document.getElementById('dm-opt-aa'), aaSel, 'scalar echo must preserve <select> node');
  assert.equal(document.querySelector('[data-select-id="dm-opt-aa"]'), aaTrigger, 'scalar echo must preserve custom trigger');
  assert.equal(document.activeElement, aaTrigger, 'scalar echo must preserve focus on custom select trigger');
  assert.equal(document.getElementById('dm-opt-bloom').value, 'subtle');

  // VSync <-> FPS limit mutual sync stays in-place when option exists.
  const fpsSel = document.getElementById('dm-opt-max-fps');
  const fpsTrigger = document.querySelector('[data-select-id="dm-opt-max-fps"]');
  fpsTrigger.focus();
  fpsSel.value = '120';
  fpsSel.dispatchEvent(new Event('change', { bubbles: true }));
  overlay.applySettingsState({ render: { preset: 'custom', vsync: false, maxFps: 120 } });
  assert.equal(document.getElementById('dm-opt-max-fps'), fpsSel, 'FPS select change must sync VSync in-place');
  assert.equal(document.getElementById('dm-opt-vsync').checked, false);
  assert.equal(document.activeElement, fpsTrigger, 'FPS select trigger must keep focus');

  // Structural rebuild (locale change) restores focus to custom select trigger via data-select-id.
  const localeSel = document.getElementById('dm-opt-locale');
  const localeTrigger = document.querySelector('[data-select-id="dm-opt-locale"]');
  assert.ok(localeSel && localeTrigger);
  localeTrigger.focus();
  assert.equal(document.activeElement, localeTrigger);
  localeSel.value = 'zh-Hans';
  localeSel.dispatchEvent(new Event('change', { bubbles: true }));
  assert.equal(document.activeElement?.dataset?.selectId, 'dm-opt-locale', 'structural rebuild must restore focus to custom select trigger');

  // 3) Unsaved #dm-mirror-input & SSO .dm-form-grid drafts survive scalar echoes (and structural echoes while focused).
  const ssoToggle = document.getElementById('dm-sso-add-toggle');
  ssoToggle.click();
  const ssoForm = document.querySelector('.dm-form-grid');
  const ssoInputs = ssoForm.querySelectorAll('input');
  const mirrorInput = document.getElementById('dm-mirror-input');
  assert.ok(ssoForm && ssoInputs.length >= 2 && mirrorInput);

  ssoInputs[0].value = 'my-station-sso';
  ssoInputs[1].value = 'My Station';
  mirrorInput.value = 'https://draft-mirror.example/api';

  // Scalar echo while unfocused leaves both drafts intact.
  overlay.applySettingsState({ audio: { sfx: 0.42 }, render: { sharpening: 0.5 } });
  assert.equal(document.getElementById('dm-mirror-input'), mirrorInput);
  assert.equal(mirrorInput.value, 'https://draft-mirror.example/api');
  assert.equal(document.querySelector('.dm-form-grid'), ssoForm);
  assert.equal(ssoInputs[0].value, 'my-station-sso');
  assert.equal(ssoInputs[1].value, 'My Station');

  // Structural echo while focused inside #dm-mirror-input defers until blur, preserving draft & input node.
  mirrorInput.focus();
  assert.equal(document.activeElement, mirrorInput);
  overlay.applySettingsState({ render: { displayRefreshHz: 165 } });
  assert.equal(document.getElementById('dm-mirror-input'), mirrorInput, 'focused mirror input must defer structural rebuild');
  assert.equal(mirrorInput.value, 'https://draft-mirror.example/api');
  assert.equal(document.getElementById('dm-opt-max-fps').options[0].textContent.includes('165 Hz'), false);

  mirrorInput.blur();
  assert.equal(document.getElementById('dm-opt-max-fps').options[0].textContent.includes('165 Hz'), true, 'deferred structural rebuild must flush on blur');
});

test('normalizeCodebase filters unknown fallback and Hero subtitle avoids duplicate station names', (t) => {
  // 1. normalizeCodebase strips empty / "unknown" (case-insensitive) and trims valid values.
  assert.equal(normalizeCodebase(undefined), null);
  assert.equal(normalizeCodebase(null), null);
  assert.equal(normalizeCodebase(''), null);
  assert.equal(normalizeCodebase('   '), null);
  assert.equal(normalizeCodebase('unknown'), null);
  assert.equal(normalizeCodebase('UNKNOWN'), null);
  assert.equal(normalizeCodebase('  Unknown  '), null);
  assert.equal(normalizeCodebase('  TianGuan13  '), 'TianGuan13');

  // 2. buildStations ignores "unknown" codebase from both probe and directory.
  const stations = buildStations({
    version: '1.0.0',
    favorites: [{ name: 'Fav Station', address: 'https://fav.example', description: 'Fav desc', featured: true }],
    recentAddresses: [],
    directory: {
      loading: false,
      activeMirror: '',
      error: null,
      servers: [
        { id: 'fav', name: 'Fav Station', address: 'https://fav.example', tagline: 'Fav desc', players: 3, online: true, codebase: 'unknown', tags: [] },
        { id: 'dir-unk', name: 'Dir Unknown', address: 'https://unk.example', tagline: '', players: 2, online: true, codebase: 'UNKNOWN', tags: [] },
        { id: 'dir-probe', name: 'Dir Probe', address: 'https://probe.example', tagline: '', players: 1, online: true, codebase: 'unknown', tags: [] },
      ],
      discoveredMirrors: [],
    },
    probes: {
      'https://fav.example': { online: true, players: 3, codebase: 'unknown' },
      'https://probe.example': { online: true, players: 1, codebase: ' TianGuan13 ' },
    },
    sessions: {},
    local: { dir: '', entries: [], error: null, runningDme: null },
    studio: {
      workspace: '', remoteUrl: '', remoteTokenSet: false, detectedWorkspaces: [], assetCounts: null,
      engineAvailable: false, enginePath: null, studioDistAvailable: false, vscodeExtPath: null,
      fleet: { remote: false, loading: false, error: null, instances: [] },
    },
  });
  assert.equal(stations.find((s) => s.address === 'https://fav.example')?.codebase, null);
  assert.equal(stations.find((s) => s.address === 'https://unk.example')?.codebase, null);
  assert.equal(stations.find((s) => s.address === 'https://probe.example')?.codebase, 'TianGuan13');

  // 3. Hero subtitle avoids repeating station name when liveName only differs by whitespace or "· DMRun" suffix.
  const { document } = setupDom(t);
  const adapter = new NativeLauncherAdapter(() => {});
  const app = new LauncherApp({
    doc: document,
    mount: document.getElementById('mount'),
    adapter,
    locale: 'zh-Hans',
  });
  t.after(() => app.dispose());

  const makeState = (name, liveName, description, codebase = 'unknown') => ({
    t: 'launcher_state',
    version: '1.0.0',
    favorites: [{ name, address: 'https://tg.example', description, featured: true }],
    recentAddresses: [],
    directory: { loading: false, activeMirror: '', error: null, servers: [], discoveredMirrors: [] },
    probes: {
      'https://tg.example': { online: true, players: 5, name: liveName, codebase, tags: ['MRP'] },
    },
    sessions: {},
    local: { dir: '', entries: [], error: null, runningDme: null },
    studio: {
      workspace: '', remoteUrl: '', remoteTokenSet: false, detectedWorkspaces: [], assetCounts: null,
      engineAvailable: false, enginePath: null, studioDistAvailable: false, vscodeExtPath: null,
      fleet: { remote: false, loading: false, error: null, instances: [] },
    },
  });

  // Same name modulo " · DMRun" suffix and whitespace -> subtitle shows only description, and "unknown" codebase is absent.
  app.applyLauncherState(makeState('天关十三站 · DMRun', '  天关十三站  ', '中文空间站社区', 'unknown'));
  assert.equal(document.querySelector('.dm-hero-headline')?.textContent, '天关十三站');
  assert.equal(document.querySelector('.dm-hero-subtitle')?.textContent, '中文空间站社区');
  assert.doesNotMatch(document.querySelector('.dm-hero-meta')?.textContent ?? '', /unknown/i);

  // Reverse direction: favorite has clean name, probe liveName carries " · DMRun" -> still no duplication.
  app.applyLauncherState(makeState('天关十三站', '天关十三站 · DMRun', '中文空间站社区', 'TianGuan13'));
  assert.equal(document.querySelector('.dm-hero-subtitle')?.textContent, '中文空间站社区');
  assert.match(document.querySelector('.dm-hero-meta')?.textContent ?? '', /TianGuan13/);

  // Distinct liveName still displays "liveName · description".
  app.applyLauncherState(makeState('天关十三站', '天关十三站 测试服 · DMRun', '中文空间站社区', 'TianGuan13'));
  assert.equal(document.querySelector('.dm-hero-subtitle')?.textContent, '天关十三站 测试服 · 中文空间站社区');
});
