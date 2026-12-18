import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { JSDOM } from 'jsdom';
import { startAuth } from '../dist/auth.js';
import { clearDesktopSso, getDesktopSso, takeDesktopSsoInitialAction } from '../dist/shell.js';

const html = await readFile(new URL('../index.html', import.meta.url), 'utf8');
const user = { key: 'Old Key', ckey: 'oldkey', byond_ckey: null, email: 'player@example.com' };
const turn = () => new Promise(r => setImmediate(r));

function page(t, mode, replies = {}, native = true, sso, hash = '', query = '?autologin=SomeoneElse', extra = {}) {
  const dom = new JSDOM(html, { url: 'https://game.example/play/' + query + hash });
  const w = dom.window;
  const doc = w.document;
  const calls = [];
  const hubCalls = [];
  const statusRequests = [];
  const navigated = [];
  const config = {
    mode,
    byond_native_enabled: native,
    byond_port: native ? 8382 : null,
    mail_enabled: true,
    sso,
    ...(extra.passport_hub ? { passport_hub: extra.passport_hub } : {}),
  };
  const fetch = async (url, opts = {}) => {
    if (url === '/play/status') {
      statusRequests.push(url);
      return Response.json({ name: 'Space Station', players: 3 });
    }
    if (extra.hubFetch && /^https?:\/\//.test(String(url))) {
      const body = opts.body && JSON.parse(opts.body);
      const bearer = opts.headers?.get?.('Authorization') ?? null;
      hubCalls.push({ url: String(url), method: opts.method || 'GET', body, bearer });
      return extra.hubFetch(String(url), { ...opts, body, bearer });
    }
    assert.ok(url.startsWith('/play/auth/'), 'auth request stays within the mount');
    assert.equal(w.location.hash, '', 'login fragment has already been cleared');
    const path = url.replace('/play/auth/', '');
    const body = opts.body && JSON.parse(opts.body);
    const bearer = opts.headers.get('Authorization');
    calls.push({ path, body, bearer });
    const reply = replies[path];
    const result = typeof reply === 'function' ? await reply() : reply ?? (path === 'config' ? config : undefined);
    assert.ok(result, 'unexpected endpoint ' + path);
    return result instanceof Response ? result : Response.json(result);
  };
  for (const [key, value] of Object.entries({
    document: doc, location: w.location, localStorage: w.localStorage, sessionStorage: w.sessionStorage, navigator: w.navigator, fetch,
  })) {
    const original = Object.getOwnPropertyDescriptor(globalThis, key);
    Object.defineProperty(globalThis, key, { configurable: true, value });
    t.after(() => original ? Object.defineProperty(globalThis, key, original) : delete globalThis[key]);
  }
  t.after(() => w.close());
  doc.querySelector('dialog').showModal = function() { this.open = true; };
  doc.querySelector('dialog').close = function() { this.open = false; };
  const joined = [];
  const nav = {
    assign: url => navigated.push({ kind: 'assign', url }),
    replace: url => navigated.push({ kind: 'replace', url }),
    ...(extra.pollIntervalMs ? { pollIntervalMs: extra.pollIntervalMs } : {}),
  };
  const start = () => startAuth(() => joined.push('legacy'), (...args) => joined.push(args), nav);
  const button = name => Array.from(doc.querySelectorAll('button')).find(b => b.textContent === name);
  const input = (name, value) => { doc.querySelector(`form input[name="${name}"]`).value = value; };
  const submit = async () => { doc.querySelector('.auth-card form').dispatchEvent(new w.Event('submit', { cancelable: true })); await turn(); };
  return { doc, location: w.location, store: w.localStorage, session: w.sessionStorage, calls, hubCalls, statusRequests, joined, navigated, start, button, input, submit };
}

test('legacy keeps quick-name login and ignores email sessions', async t => {
  const p = page(t, 'legacy');
  p.store.setItem('dmrun-session./play/', 'old');
  const form = p.doc.querySelector('#login-form');
  await p.start();
  assert.deepEqual(p.joined, ['legacy']);
  assert.deepEqual(p.calls.map(c => c.path), ['config']);
  assert.equal(p.doc.querySelector('#login-form'), form);
  assert.equal(p.doc.querySelector('#auth-account').hidden, true);
});

test('cold email-verify localizes and fetches mounted status before auth config finishes', async t => {
  const config = Promise.withResolvers();
  const p = page(t, 'email-verify', { config: () => config.promise });
  const get = id => p.doc.getElementById(id);
  p.store.setItem('dmrun-locale', 'en');

  const auth = p.start();
  assert.equal(p.doc.documentElement.lang, 'en');
  assert.equal(get('locale-label').textContent, 'Language');
  assert.equal(get('auth-progress').textContent, 'Connecting to server…');
  assert.equal(get('auth-progress').hidden, false);
  assert.ok(!get('login-form').inert);
  await turn();
  assert.deepEqual(p.statusRequests, ['/play/status']);
  assert.equal(get('server-name').textContent, 'Space Station');
  assert.match(get('server-meta').textContent, /Players: 3/);

  p.button('简体中文').click();
  assert.equal(get('auth-progress').textContent, '正在连接服务器…');
  config.resolve({ mode: 'email-verify', mail_enabled: true });
  await auth;
  assert.equal(get('server-name').textContent, 'Space Station');
  assert.match(get('server-meta').textContent, /在线人数 3/);
  p.button('邮箱注册').click();
  p.input('email', user.email);
  p.button('English').click();
  assert.match(get('server-meta').textContent, /Players: 3/);
  assert.ok(p.button('Send code'));
  assert.equal(p.doc.querySelector('input[name=email]').value, user.email);
});

test('config failure retries once and offers localized recovery in the same page', async t => {
  let attempts = 0;
  const p = page(t, 'email-verify', { config: () => {
    attempts++;
    if (attempts === 1) throw new TypeError('network unavailable');
    if (attempts === 2) return Response.json({}, { status: 503 });
    return { mode: 'email-verify', mail_enabled: true };
  } });
  p.store.setItem('dmrun-locale', 'en');
  await p.start();
  assert.equal(attempts, 2);
  const error = p.doc.getElementById('auth-config-error');
  assert.equal(error.hidden, false);
  assert.match(error.textContent, /Account service unavailable/);
  assert.equal(p.doc.getElementById('auth-progress').hidden, true);
  p.button('简体中文').click();
  assert.match(error.textContent, /无法连接账号服务/);
  assert.equal(p.doc.getElementById('server-name').textContent, 'Space Station');
  p.button('重试').click();
  await turn();
  assert.equal(attempts, 3);
  assert.ok(p.button('邮箱登录'));
  assert.deepEqual(p.statusRequests, ['/play/status']);
});

test('config automatically recovers from a transient error on its second attempt', async t => {
  let attempts = 0;
  const p = page(t, 'email-verify', { config: () => ++attempts === 1
    ? Response.json({}, { status: 503 }) : { mode: 'email-verify' } });
  p.store.setItem('dmrun-locale', 'en');
  await p.start();
  assert.equal(attempts, 2);
  assert.ok(p.button('Sign in'));
  assert.equal(p.doc.getElementById('auth-config-error'), null);
});

test('email registration uses the chosen language, signed-in account can request a native binding', async t => {
  const p = page(t, 'email', { register: { ...user, session_token: 'secret' }, me: user, 'byond/link-start': { code: 'A7K9-M2P4' } });
  p.store.setItem('dmrun-locale', 'en');
  await p.start();
  assert.deepEqual(p.joined, []);
  p.button('Register').click();
  p.input('email', user.email); p.input('key', 'Old Key'); p.input('password', 'long password');
  assert.equal(p.doc.querySelector('input[name=code]'), null);
  p.button('简体中文').click();
  assert.equal(p.doc.querySelector('input[name=key]').value, 'Old Key');
  await p.submit();
  assert.deepEqual(p.joined, [['Old Key', 'zh-Hans', 'secret']]);
  assert.equal(p.store.getItem('dmrun-session./play/'), 'secret');
  assert.deepEqual(p.calls[1].body, { email: user.email, key: 'Old Key', password: 'long password' });
  // Feedback #195: no standalone quick logout button in the in-game sidebar; logout lives inside the Account modal.
  assert.equal(p.doc.getElementById('auth-logout'), null);
  assert.equal(p.doc.getElementById('shell-logout'), null);
  assert.equal(p.doc.getElementById('auth-account').hidden, false);
  assert.equal(p.doc.getElementById('settings-session').hidden, true);
  p.button('账号').click(); await turn();
  p.button('绑定原版 BYOND 账号 / 继承旧 ckey').click(); await turn();
  assert.match(p.doc.querySelector('dialog').textContent, /oldkey/);
  assert.equal(p.doc.querySelector('dialog code').textContent, '.byondlink A7K9-M2P4');
  assert.equal(p.doc.querySelector('dialog a').href, 'byond://game.example:8382');
  assert.equal(p.calls.at(-1).bearer, 'Bearer secret');
  p.button('更改密码').click();
  assert.ok(p.doc.querySelector('dialog input[autocomplete=new-password]'));
  const dialogLogout = p.doc.querySelector('#auth-dialog #auth-dialog-logout');
  assert.ok(dialogLogout);
  assert.equal(dialogLogout.textContent, '退出登录');
  assert.ok(p.button('退出登录'));
});

test('email-verify sends a code, counts down, and resets a password', async t => {
  const p = page(t, 'email-verify', { 'send-code': { ok: true }, 'reset-password': { ok: true } }, false);
  p.store.setItem('dmrun-locale', 'en');
  await p.start();
  assert.equal(p.button('BYOND login'), undefined);
  p.button('Register').click();
  assert.ok(p.doc.querySelector('input[name=code]'));
  p.input('email', user.email);
  p.button('Send code').click(); await turn();
  assert.deepEqual(p.calls.at(-1).body, { email: user.email, purpose: 'register' });
  assert.ok(p.button('Send code (60s)').disabled);
  p.button('Sign in').click(); p.button('Forgot password?').click();
  p.input('email', user.email); p.input('new_password', 'new password'); p.input('code', '123456');
  await p.submit();
  assert.deepEqual(p.calls.at(-1).body, { email: user.email, new_password: 'new password', code: '123456' });
  assert.match(p.doc.querySelector('.auth-feedback').textContent, /Password reset/);
});

test('BYOND tab redeems one login code and offers email attachment', async t => {
  const p = page(t, 'email-verify', { 'byond/redeem': { ...user, byond_ckey: 'oldkey', email: null, session_token: 'ticketSession' } });
  p.store.setItem('dmrun-locale', 'zh-Hans');
  await p.start();
  p.button('BYOND 登录').click();
  assert.match(p.doc.querySelector('.auth-card').textContent, /\.weblogin/);
  p.input('code', 'A7K9-M2P4');
  await p.submit();
  assert.deepEqual(p.calls.at(-1).body, { code: 'A7K9-M2P4' });
  assert.ok(p.button('绑定邮箱'));
});

test('restores the current server identity from a saved session', async t => {
  const p = page(t, 'email', { me: user });
  p.store.setItem('dmrun-locale', 'en');
  p.store.setItem('dmrun-session./play/', 'persisted');
  await p.start();
  assert.deepEqual(p.joined, [['Old Key', 'en', 'persisted']]);
  assert.equal(p.calls.at(-1).bearer, 'Bearer persisted');
});
test('expired session returns to email login without a quick-name fallback', async t => {
  const p = page(t, 'email', { me: Response.json({ error: 'invalid_credentials' }, { status: 401 }), login: { ...user, session_token: 'new' } });
  p.store.setItem('dmrun-locale', 'en');
  p.store.setItem('dmrun-session./play/', 'expired');
  await p.start();
  assert.deepEqual(p.joined, []);
  assert.equal(p.store.getItem('dmrun-session./play/'), null);
  p.input('email', user.email); p.input('password', 'long password');
  await p.submit();
  assert.deepEqual(p.joined, [['Old Key', 'en', 'new']]);
});

const sso = { enabled: true, entry_url: '/feedback/dmrun-sso', login_url: '/feedback/',
  label: '社区反馈中心', label_en: 'Community Feedback' };

test('Feedback callback clears the fragment and signs in through the mounted exchange endpoint', async t => {
  const p = page(t, 'email-verify', { 'sso/exchange': { ...user, session_token: 'feedback-session' } }, false, sso, '#sso-code=one-time');
  p.store.setItem('dmrun-locale', 'en');
  p.store.setItem('dmrun-session./play/', 'older-session');
  await p.start();
  assert.equal(p.location.href, 'https://game.example/play/?autologin=SomeoneElse');
  assert.deepEqual(p.calls.map(c => c.path), ['config', 'sso/exchange']);
  assert.deepEqual(p.calls[1].body, { code: 'one-time' });
  assert.deepEqual(p.joined, [['Old Key', 'en', 'feedback-session']]);
  assert.equal(p.store.getItem('dmrun-session./play/'), 'feedback-session');
});

test('Feedback shows the localized sign-in link and verification error under a subpath', async t => {
  const p = page(t, 'email', {}, false, { ...sso, entry_url: 'auth/sso/feedback' }, '#sso-error=ckey_unverified');
  p.store.setItem('dmrun-locale', 'en');
  await p.start();
  assert.deepEqual(p.joined, []);
  assert.equal(p.location.hash, '');
  const cta = () => p.doc.querySelector('.auth-sso-link');
  const error = () => p.doc.querySelector('[role=alert]');
  assert.equal(cta().href, 'https://game.example/play/auth/sso/feedback');
  assert.equal(cta().textContent, 'Sign in with Community Feedback');
  assert.match(error().textContent, /verify your game ckey/);
  assert.equal(error().querySelector('a').href, 'https://game.example/feedback/');
  p.button('简体中文').click();
  assert.equal(cta().textContent, '使用社区反馈中心账号一键登录');
  assert.match(error().textContent, /绑定并验证游戏 ckey/);
});

test('Feedback exchange failure returns to the login card', async t => {
  const p = page(t, 'email', { 'sso/exchange': Response.json({ error: 'invalid_credentials' }, { status: 401 }) },
    false, sso, '#sso-code=expired');
  p.store.setItem('dmrun-locale', 'en');
  await p.start();
  assert.deepEqual(p.joined, []);
  assert.equal(p.location.hash, '');
  assert.equal(p.store.getItem('dmrun-session./play/'), null);
  assert.match(p.doc.querySelector('[role=alert]').textContent, /expired or was already used/);
  assert.equal(p.doc.querySelector('.auth-sso-link').href, 'https://game.example/feedback/dmrun-sso');
});

test('ignores hub config and renders only Feedback SSO and email/BYOND tabs', async t => {
  const p = page(t, 'email', {
    config: {
      mode: 'email', byond_native_enabled: true, byond_port: 8382, mail_enabled: true, sso,
      hub: { enabled: true, url: 'https://hub.example', server_id: 'srv' },
    },
  });
  p.store.setItem('dmrun-locale', 'en');
  await p.start();
  assert.equal(p.doc.querySelector('.auth-hub'), null);
  assert.equal(p.doc.querySelector('.auth-hub-link'), null);
  assert.equal(p.doc.querySelector('.auth-sso-link').href, 'https://game.example/feedback/dmrun-sso');
  assert.ok(p.button('Sign in'));
  assert.ok(p.button('Register'));
  assert.ok(p.button('BYOND login'));
});

const desktopState = '0123456789abcdef0123456789abcdef';

test('Desktop SSO return with sso-code exchanges token, hands off to loopback, clears sessionStorage, and never launches web game', async t => {
  const p = page(t, 'email-verify', {
    'sso/exchange': { ...user, session_token: 'desktop-token+1/=' },
  }, false, sso, '#sso-code=one-time-desktop', '');
  p.store.setItem('dmrun-locale', 'zh-Hans');
  p.session.setItem('dmrun.desktop_sso', JSON.stringify({
    port: 54321, state: desktopState, action: 'entry', ts: Date.now(),
  }));
  const copied = [];
  Object.defineProperty(p.doc.defaultView.navigator, 'clipboard', {
    configurable: true,
    value: { writeText: async text => { copied.push(text); } },
  });

  await p.start();

  assert.deepEqual(p.joined, [], 'must never call play() during desktop SSO handoff');
  assert.deepEqual(p.calls.map(c => c.path), ['config', 'sso/exchange']);
  assert.deepEqual(p.calls[1].body, { code: 'one-time-desktop' });
  assert.equal(p.session.getItem('dmrun.desktop_sso'), null, 'desktop SSO state cleared after handoff');
  assert.equal(getDesktopSso(), null);

  const expectedCallback = 'http://127.0.0.1:54321/sso-callback'
    + `?state=${desktopState}`
    + `&token=${encodeURIComponent('desktop-token+1/=')}`
    + `&key=${encodeURIComponent('Old Key')}`
    + `&ckey=${encodeURIComponent('oldkey')}`;
  assert.deepEqual(p.navigated, [{ kind: 'replace', url: expectedCallback }]);

  const card = p.doc.querySelector('.auth-desktop-handoff');
  assert.ok(card, 'renders desktop handoff card');
  assert.match(card.textContent, /已登录 DMRun 原生客户端/);
  assert.match(card.textContent, /账号 Old Key 认证成功/);
  assert.equal(card.querySelector('a.auth-sso-link').href, expectedCallback);
  assert.equal(card.querySelector('a.auth-sso-link').textContent, '立即返回原生客户端');
  const webLink = Array.from(card.querySelectorAll('a')).find(a => a.textContent === '仍要在浏览器中游玩');
  assert.ok(webLink);
  assert.equal(webLink.getAttribute('href'), '/play/');

  p.button('复制登录凭证').click();
  await turn();
  assert.deepEqual(copied, ['desktop-token+1/=']);
  assert.ok(p.button('已复制登录凭证'));

  p.button('English').click();
  assert.match(card.textContent, /Signed in to DMRun Native Client/);
  assert.equal(card.querySelector('a.auth-sso-link').textContent, 'Return to Native Client');
  assert.ok(p.button('Session token copied'));
});

test('Desktop SSO return with sso-error=not_logged_in preserves sessionStorage and shows localized return hint without playing', async t => {
  const p = page(t, 'email-verify', {}, false, sso, '#sso-error=not_logged_in', '');
  p.store.setItem('dmrun-locale', 'zh-Hans');
  const stored = { port: 41234, state: desktopState, action: 'entry', ts: Date.now() };
  p.session.setItem('dmrun.desktop_sso', JSON.stringify(stored));

  await p.start();

  assert.deepEqual(p.joined, [], 'must not enter web game on SSO error');
  assert.deepEqual(p.navigated, [], 'must not infinitely redirect back to SSO');
  assert.equal(p.location.hash, '');
  assert.deepEqual(getDesktopSso(), stored, 'desktop SSO request preserved for retry after login');

  const error = p.doc.querySelector('[role=alert]');
  assert.match(error.textContent, /请先登录社区反馈中心/);
  assert.equal(error.querySelector('a').href, 'https://game.example/feedback/');
  assert.match(p.doc.querySelector('.auth-desktop-hint').textContent, /登录完成后将自动返回 DMRun 原生客户端/);

  p.button('English').click();
  assert.match(p.doc.querySelector('.auth-desktop-hint').textContent, /return automatically to the DMRun native client/);
});

test('Desktop SSO fresh arrival validates, strips query params, redirects to entry/login URL, or hands off existing token', async t => {
  const pEntry = page(
    t, 'email-verify', {}, false, sso, '',
    `?desktop_sso_port=51234&desktop_sso_state=${desktopState}&desktop_sso_action=entry&keep=1`,
  );
  await pEntry.start();
  assert.deepEqual(pEntry.joined, []);
  assert.equal(pEntry.location.href, 'https://game.example/play/?keep=1');
  assert.equal(getDesktopSso()?.port, 51234);
  assert.equal(getDesktopSso()?.state, desktopState);
  assert.deepEqual(pEntry.navigated, [{ kind: 'assign', url: '/feedback/dmrun-sso' }]);
  assert.equal(takeDesktopSsoInitialAction(), null, 'subsequent call does not re-trigger initial action');

  const pSaved = page(
    t, 'email-verify', { me: user }, false, sso, '',
    `?desktop_sso_port=51235&desktop_sso_state=${desktopState}&desktop_sso_action=entry`,
  );
  pSaved.store.setItem('dmrun-session./play/', 'existing-token');
  await pSaved.start();
  assert.deepEqual(pSaved.joined, [], 'must hand off existing token to desktop instead of launching web game');
  assert.equal(pSaved.calls.at(-1).path, 'me');
  assert.equal(pSaved.session.getItem('dmrun.desktop_sso'), null);
  assert.equal(pSaved.navigated.length, 1);
  assert.equal(pSaved.navigated[0].kind, 'replace');
  assert.ok(pSaved.navigated[0].url.startsWith(`http://127.0.0.1:51235/sso-callback?state=${desktopState}&token=existing-token&`));

  const pLogin = page(
    t, 'email-verify', { me: user }, false, sso, '',
    `?desktop_sso_port=51236&desktop_sso_state=${desktopState}&desktop_sso_action=login`,
  );
  pLogin.store.setItem('dmrun-session./play/', 'existing-token');
  await pLogin.start();
  assert.deepEqual(pLogin.joined, []);
  assert.deepEqual(pLogin.navigated, [{ kind: 'assign', url: '/feedback/' }]);
  assert.equal(getDesktopSso()?.port, 51236);
});

test('Desktop SSO email login on loginCard hands off to native client instead of launching web game', async t => {
  const p = page(
    t, 'email', { login: { ...user, session_token: 'email-desktop-tok' } }, false, { enabled: false }, '',
    `?desktop_sso_port=52000&desktop_sso_state=${desktopState}&desktop_sso_action=entry`,
  );
  p.store.setItem('dmrun-locale', 'en');
  await p.start();

  assert.deepEqual(p.joined, []);
  assert.deepEqual(p.navigated, []);
  assert.match(p.doc.querySelector('.auth-desktop-hint').textContent, /DMRun native client/);

  p.input('email', user.email);
  p.input('password', 'long password');
  await p.submit();

  assert.deepEqual(p.joined, [], 'Case D must hand off to desktop and never call play()');
  assert.equal(p.session.getItem('dmrun.desktop_sso'), null);
  assert.equal(p.navigated.length, 1);
  assert.equal(p.navigated[0].kind, 'replace');
  assert.ok(p.navigated[0].url.startsWith(`http://127.0.0.1:52000/sso-callback?state=${desktopState}&token=email-desktop-tok&`));
  assert.ok(p.doc.querySelector('.auth-desktop-handoff'));
});

test('Desktop SSO strictly rejects invalid ports, malformed states, expired entries, and unavailable sessionStorage', async t => {
  for (const query of [
    `?desktop_sso_port=80&desktop_sso_state=${desktopState}`,
    `?desktop_sso_port=99999&desktop_sso_state=${desktopState}`,
    `?desktop_sso_port=1024.5&desktop_sso_state=${desktopState}`,
    `?desktop_sso_port=54321&desktop_sso_state=../evil`,
    `?desktop_sso_port=54321&desktop_sso_state=short`,
    `?desktop_sso_port=54321&desktop_sso_state=${'a'.repeat(129)}`,
    `?desktop_sso_port=54321&desktop_sso_state=${desktopState}&desktop_sso_action=bogus`,
  ]) {
    const p = page(t, 'email', {}, false, sso, '', query);
    assert.equal(takeDesktopSsoInitialAction(), null, 'rejects invalid query ' + query);
    assert.equal(p.session.getItem('dmrun.desktop_sso'), null, 'never stores invalid query ' + query);
    assert.equal(getDesktopSso(), null);
  }

  const pExpired = page(t, 'email', {}, false, sso, '', '');
  pExpired.session.setItem('dmrun.desktop_sso', JSON.stringify({
    port: 54321, state: desktopState, action: 'entry', ts: Date.now() - 600_001,
  }));
  assert.equal(getDesktopSso(), null, 'rejects request older than 10 minutes');
  assert.equal(pExpired.session.getItem('dmrun.desktop_sso'), null, 'cleans up expired entry');

  pExpired.session.setItem('dmrun.desktop_sso', '{malformed');
  assert.equal(getDesktopSso(), null, 'rejects malformed JSON');
  assert.equal(pExpired.session.getItem('dmrun.desktop_sso'), null, 'cleans up malformed entry');

  const pBlocked = page(t, 'email', {}, false, sso, '', `?desktop_sso_port=54321&desktop_sso_state=${desktopState}`);
  Object.defineProperty(globalThis, 'sessionStorage', {
    configurable: true,
    get() { throw new DOMException('blocked', 'SecurityError'); },
  });
  assert.equal(takeDesktopSsoInitialAction(), null, 'handles SecurityError gracefully');
  assert.equal(getDesktopSso(), null);
  assert.doesNotThrow(() => clearDesktopSso());
});

test('loadConfig accepts pubkey auth mode without throwing and supports SSO and desktop handoff', async t => {
  const p = page(t, 'pubkey', {}, false, sso, '', '');
  p.store.setItem('dmrun-locale', 'en');
  await p.start();
  assert.deepEqual(p.joined, []);
  assert.equal(p.doc.getElementById('auth-config-error'), null, 'must not treat pubkey mode as invalid auth config');
  assert.equal(p.doc.querySelector('.auth-sso-link').href, 'https://game.example/feedback/dmrun-sso');
  assert.match(p.doc.querySelector('.auth-pubkey-notice').textContent, /keypair sign-in/);
  assert.equal(p.button('Sign in'), undefined, 'hides email tabs in pubkey mode');
  assert.equal(p.button('Register'), undefined);

  const pDesktop = page(t, 'pubkey', {
    'sso/exchange': { ...user, session_token: 'pubkey-sso-tok' },
  }, false, sso, '#sso-code=pubkey-code', '');
  pDesktop.session.setItem('dmrun.desktop_sso', JSON.stringify({
    port: 53000, state: desktopState, action: 'entry', ts: Date.now(),
  }));
  await pDesktop.start();
  assert.deepEqual(pDesktop.joined, []);
  assert.equal(pDesktop.navigated.length, 1);
  assert.equal(pDesktop.navigated[0].kind, 'replace');
  assert.ok(pDesktop.navigated[0].url.startsWith(`http://127.0.0.1:53000/sso-callback?state=${desktopState}&token=pubkey-sso-tok&`));
});

test('passport_hub BYOND One-Click exchanges dmrp1 at /auth/passport/exchange and offers in-game Bind DMRun Account', async t => {
  const makePassport = claims => {
    const payload = Buffer.from(JSON.stringify({
      iss: 'https://dmrun.org',
      sub: 'hub-u1',
      iat: Math.floor(Date.now() / 1000) - 10,
      exp: Math.floor(Date.now() / 1000) + 3600,
      namespace: 'dmrun',
      ...claims,
    }), 'utf8').toString('base64url');
    return `dmrp1.${payload}.sig`;
  };
  const byondPassport = makePassport({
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
  const byondAccount = { key: 'Alice', ckey: 'alice', byond_ckey: 'alice', email: null, email_verified: false };

  let polls = 0;
  const p = page(
    t,
    'email-verify',
    {
      'passport/exchange': { ...byondAccount, session_token: 'passport-sess-1' },
      me: byondAccount,
    },
    false,
    undefined,
    '',
    '',
    {
      passport_hub: { enabled: true, issuer: 'https://dmrun.org', ckey_policy: 'namespace', ckey_suffix: '@dmrun' },
      pollIntervalMs: 15,
      hubFetch: async (url, opts) => {
        if (url === 'https://dmrun.org/api/v1/auth/byond/start') {
          return Response.json({
            ok: true,
            session_id: 'auth-sess-1',
            mode: 'login',
            byond_url: 'byond://auth.dmrun.org:8382',
            expires_in: 300,
          });
        }
        if (url === 'https://dmrun.org/api/v1/auth/byond/poll?session_id=auth-sess-1') {
          polls += 1;
          if (polls === 1) return Response.json({ status: 'pending' });
          return Response.json({ status: 'verified', passport: byondPassport });
        }
        if (url === 'https://dmrun.org/api/v1/auth/send-code') {
          assert.deepEqual(opts.body, { email: 'alice@example.com', purpose: 'bind' });
          return Response.json({ ok: true, expires_in: 900, cooldown: 60 });
        }
        if (url === 'https://dmrun.org/api/v1/auth/byond/bind-dmrun') {
          assert.equal(opts.bearer, `Bearer ${byondPassport}`);
          assert.deepEqual(opts.body, {
            email: 'alice@example.com',
            code: '123456',
            password: 'strongpassword',
            key: 'AliceDM',
          });
          return Response.json({ ok: true, passport: boundPassport });
        }
        return new Response('not found', { status: 404 });
      },
    },
  );
  p.store.setItem('dmrun-locale', 'zh-Hans');
  await p.start();

  const oneClickBtn = p.doc.getElementById('auth-byond-oneclick-btn');
  assert.ok(oneClickBtn, 'must render #auth-byond-oneclick-btn when passport_hub.enabled');
  assert.equal(oneClickBtn.textContent, 'BYOND 一键登录');

  oneClickBtn.click();
  const waitFor = async (pred, timeoutMs = 800) => {
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
      if (pred()) return true;
      await new Promise(r => setTimeout(r, 10));
    }
    return pred();
  };
  assert.equal(await waitFor(() => p.joined.length === 1), true, 'BYOND One-Click poll must exchange passport and enter game');
  assert.deepEqual(p.navigated, [{ kind: 'assign', url: 'byond://auth.dmrun.org:8382' }]);
  assert.deepEqual(p.calls.find(c => c.path === 'passport/exchange')?.body, { passport: byondPassport });
  assert.deepEqual(p.joined, [['Alice', 'zh-Hans', 'passport-sess-1']]);
  assert.ok(p.session.getItem('dmrun.hub_passport./play/'), 'must persist dmrp1 passport in sessionStorage');

  // Open in-game Account dialog -> displays Bind DMRun Account action when !has_dmrun_account.
  p.button('账号').click();
  await turn();
  const bindBtn = p.doc.getElementById('auth-bind-dmrun-btn');
  assert.ok(bindBtn, 'Account dialog must display #auth-bind-dmrun-btn');
  assert.equal(bindBtn.textContent, '绑定 DMRun 账号');
  bindBtn.click();

  const bindForm = p.doc.getElementById('auth-bind-dmrun-form');
  assert.ok(bindForm);
  bindForm.querySelector('input[name="email"]').value = 'alice@example.com';
  p.doc.getElementById('auth-bind-send-code').click();
  await turn();
  assert.ok(p.hubCalls.some(c => c.url.endsWith('/api/v1/auth/send-code') && c.body?.purpose === 'bind'));

  bindForm.querySelector('input[name="code"]').value = '123456';
  bindForm.querySelector('input[name="password"]').value = 'strongpassword';
  bindForm.querySelector('input[name="key"]').value = 'AliceDM';
  bindForm.dispatchEvent(new p.doc.defaultView.Event('submit', { cancelable: true }));
  assert.equal(
    await waitFor(() => Boolean(p.doc.getElementById('auth-dmrun-bound-note'))),
    true,
    'bind-dmrun must update sessionStorage and show bound DMRun account note',
  );
  assert.match(p.doc.getElementById('auth-dmrun-bound-note').textContent, /alice@example\.com/);
  assert.equal(p.doc.getElementById('auth-bind-dmrun-btn'), null);

  // Fallback 8-char code redemption works in pubkey mode too!
  const pFallback = page(
    t,
    'pubkey',
    {
      'passport/exchange': { ...byondAccount, session_token: 'passport-pubkey-sess' },
    },
    false,
    undefined,
    '',
    '',
    {
      passport_hub: { enabled: true, issuer: 'https://dmrun.org' },
      pollIntervalMs: 60_000,
      hubFetch: async (url, opts) => {
        if (url === 'https://dmrun.org/api/v1/auth/byond/start') {
          return Response.json({
            ok: true,
            session_id: 'auth-sess-fb',
            mode: 'login',
            byond_url: 'byond://auth.dmrun.org:8382',
            expires_in: 300,
          });
        }
        if (url === 'https://dmrun.org/api/v1/auth/byond/redeem') {
          assert.deepEqual(opts.body, { code: 'ABCD-9999', mode: 'login' });
          return Response.json({ ok: true, passport: boundPassport });
        }
        return Response.json({ status: 'pending' });
      },
    },
  );
  pFallback.store.setItem('dmrun-locale', 'en');
  await pFallback.start();
  pFallback.doc.getElementById('auth-byond-oneclick-btn').click();
  assert.equal(
    await waitFor(() => Boolean(pFallback.doc.getElementById('auth-byond-fallback-code'))),
    true,
  );
  const addrIn = pFallback.doc.getElementById('auth-byond-addr');
  const copyBtn = pFallback.doc.getElementById('auth-byond-copy');
  assert.ok(addrIn && addrIn.readOnly, 'must render readonly #auth-byond-addr input');
  assert.equal(addrIn.value, 'byond://auth.dmrun.org:8382');
  assert.ok(copyBtn, 'must render #auth-byond-copy button');
  assert.equal(copyBtn.textContent, 'Copy Address');
  assert.match(pFallback.doc.getElementById('auth-byond-fallback-form').textContent, /Ctrl\+O/);
  const copied = [];
  const prevNav = globalThis.navigator;
  Object.defineProperty(globalThis, 'navigator', {
    configurable: true,
    value: { clipboard: { writeText: async (v) => { copied.push(v); } } },
  });
  try {
    copyBtn.click();
    assert.equal(await waitFor(() => copyBtn.textContent === 'Copied'), true);
    assert.equal(copied[0], 'byond://auth.dmrun.org:8382');
  } finally {
    Object.defineProperty(globalThis, 'navigator', { configurable: true, value: prevNav });
  }
  pFallback.doc.getElementById('auth-byond-fallback-code').value = 'ABCD-9999';
  pFallback.doc.getElementById('auth-byond-fallback-form').dispatchEvent(
    new pFallback.doc.defaultView.Event('submit', { cancelable: true }),
  );
  assert.equal(await waitFor(() => pFallback.joined.length === 1), true);
  assert.deepEqual(pFallback.joined, [['Alice', 'en', 'passport-pubkey-sess']]);
});

test('DMRun Hub Web #dmrun_passport handoff auto-exchanges, scrubs hash, and renders Hub sync button on login card', async t => {
  const payload = Buffer.from(JSON.stringify({
    iss: 'https://dmrun.org',
    sub: 'hub-sync-1',
    key: 'Confront',
    ckey: 'confront',
    byond_ckey: 'confront',
    byond_display_key: 'Confront',
    byond_verified: true,
    has_dmrun_account: false,
    exp: Math.floor(Date.now() / 1000) + 3600,
  }), 'utf8').toString('base64url');
  const handoffPassport = `dmrp1.${payload}.sig`;
  const acct = {
    email_verified: false,
    key: 'Confront',
    ckey: 'confront',
    email: null,
    byond_ckey: 'confront',
  };

  // 1. Direct arrival with #dmrun_passport=... auto-exchanges and enters game with zero login screen.
  const p = page(
    t,
    'email-verify',
    {
      'passport/exchange': { ...acct, session_token: 'handoff-sess-1' },
    },
    false,
    undefined,
    `#dmrun_passport=${encodeURIComponent(handoffPassport)}&dmrun_hub=${encodeURIComponent('https://mirror.example.org')}`,
    '',
    {
      passport_hub: { enabled: true, issuer: 'https://dmrun.org' },
    },
  );
  await p.start();
  assert.deepEqual(p.joined, [['Confront', 'en', 'handoff-sess-1']]);
  assert.equal(p.doc.defaultView.location.hash, '', 'passport fragment must be scrubbed from location.hash');
  assert.deepEqual(p.calls.find(c => c.path === 'passport/exchange')?.body, { passport: handoffPassport });
  assert.ok(p.session.getItem('dmrun.hub_passport./play/'), 'handoff must persist hub passport for Bind DMRun button');

  // 2. Without handoff, login card exposes #auth-hub-login-btn redirecting to Hub ?passport_return=...
  const pCard = page(
    t,
    'email-verify',
    {},
    false,
    undefined,
    '',
    '',
    {
      passport_hub: { enabled: true, issuer: 'https://dmrun.org', url: 'https://dmrun.org' },
    },
  );
  await pCard.start();
  const hubBtn = pCard.doc.getElementById('auth-hub-login-btn');
  assert.ok(hubBtn, 'login card must expose #auth-hub-login-btn when passport_hub is enabled');
  hubBtn.click();
  assert.deepEqual(pCard.navigated, [
    { kind: 'assign', url: `https://dmrun.org/?passport_return=${encodeURIComponent('https://game.example/play/')}` },
  ]);
});

test('Unified DMRun Hub email OTP login+auto-register, deferred username, optional password, and password login fallback on /play/', async t => {
  const waitFor = async (pred, timeoutMs = 800) => {
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
      if (pred()) return true;
      await new Promise(r => setTimeout(r, 10));
    }
    return pred();
  };
  const makePassport = (hasPassword) => {
    const payload = Buffer.from(JSON.stringify({
      iss: 'https://dmrun.org',
      sub: 'hub-email-1',
      key: 'Captain@dmrun',
      ckey: 'captain@dmrun',
      email: 'captain@example.com',
      email_verified: true,
      byond_verified: false,
      has_dmrun_account: true,
      has_password: hasPassword,
      exp: Math.floor(Date.now() / 1000) + 3600,
    }), 'utf8').toString('base64url');
    return `dmrp1.${payload}.sig`;
  };
  const hubPassportNoPw = makePassport(false);
  const hubPassportWithPw = makePassport(true);
  const hubAcct = {
    email_verified: true,
    key: 'Captain@dmrun',
    ckey: 'captain@dmrun',
    email: 'captain@example.com',
    byond_ckey: null,
  };

  // 1. Default view when passport_hub is enabled: passwordless email OTP -> needs_username -> complete-profile without password -> set-password in Account dialog.
  const pOtp = page(
    t,
    'email-verify',
    {
      'passport/exchange': { ...hubAcct, session_token: 'hub-otp-sess' },
      me: hubAcct,
    },
    false,
    undefined,
    '',
    '',
    {
      passport_hub: { enabled: true, issuer: 'https://dmrun.org' },
      hubFetch: async (url, opts) => {
        if (url === 'https://dmrun.org/api/v1/auth/send-code') {
          assert.deepEqual(opts.body, { email: 'captain@example.com', purpose: 'otp' });
          return Response.json({ ok: true, cooldown: 60 });
        }
        if (url === 'https://dmrun.org/api/v1/auth/email-otp') {
          assert.deepEqual(opts.body, { email: 'captain@example.com', code: '654321' });
          return Response.json({ ok: true, needs_username: true, setup_token: 'dmrs1.setup.sig', email: 'captain@example.com', has_password: false });
        }
        if (url === 'https://dmrun.org/api/v1/auth/complete-profile') {
          assert.deepEqual(opts.body, { setup_token: 'dmrs1.setup.sig', key: 'Captain' });
          return Response.json({ ok: true, passport: hubPassportNoPw });
        }
        if (url === 'https://dmrun.org/api/v1/auth/set-password') {
          assert.equal(opts.bearer, `Bearer ${hubPassportNoPw}`);
          assert.deepEqual(opts.body, { password: 'optionalpassword99' });
          return Response.json({ ok: true, passport: hubPassportWithPw });
        }
        return Response.json({ error: 'unexpected' }, { status: 404 });
      },
    },
  );
  await pOtp.start();
  assert.equal(pOtp.doc.querySelector('.auth-tabs').hidden, true, 'passport_hub login hides cluttered login/register tabs');
  const otpForm = pOtp.doc.querySelector('form');
  assert.equal(otpForm.querySelector('input[type="password"]'), null, 'default OTP login requires no password');
  otpForm.querySelector('input[name="email"]').value = 'captain@example.com';
  pOtp.doc.getElementById('auth-hub-send-code').click();
  await turn();
  assert.ok(pOtp.hubCalls.some(c => c.url === 'https://dmrun.org/api/v1/auth/send-code'));
  otpForm.querySelector('input[name="code"]').value = '654321';
  otpForm.dispatchEvent(new pOtp.doc.defaultView.Event('submit', { cancelable: true }));
  assert.equal(await waitFor(() => Boolean(pOtp.doc.querySelector('form input[name="key"]'))), true, 'new email transitions inline to deferred username setup');
  const setupForm = pOtp.doc.querySelector('form');
  assert.equal(setupForm.querySelector('input[name="password"]').required, false, 'password during onboarding must be optional');
  setupForm.querySelector('input[name="key"]').value = 'Captain';
  setupForm.dispatchEvent(new pOtp.doc.defaultView.Event('submit', { cancelable: true }));
  assert.equal(await waitFor(() => pOtp.joined.length === 1), true);
  assert.deepEqual(pOtp.joined, [['Captain@dmrun', 'en', 'hub-otp-sess']]);

  // Inside in-game Account dialog, passwordless Hub user can optionally set a password later!
  pOtp.button('Account').click();
  await turn();
  const setPwBtn = pOtp.doc.getElementById('auth-hub-set-password-btn');
  assert.ok(setPwBtn, 'Account dialog must offer optional Set password action for Hub account');
  setPwBtn.click();
  const pwForm = pOtp.doc.getElementById('auth-hub-set-password-form');
  pwForm.querySelector('input[name="password"]').value = 'optionalpassword99';
  pwForm.dispatchEvent(new pOtp.doc.defaultView.Event('submit', { cancelable: true }));
  assert.equal(await waitFor(() => /Password saved/.test(pOtp.doc.getElementById('auth-dialog').textContent)), true);

  // 2. Optional Password Login toggle: authenticates via dmrun.org Hub and exchanges passport.
  const pLogin = page(
    t,
    'email-verify',
    {
      'passport/exchange': { ...hubAcct, session_token: 'hub-pw-sess' },
    },
    false,
    undefined,
    '',
    '',
    {
      passport_hub: { enabled: true, issuer: 'https://dmrun.org' },
      hubFetch: async (url, opts) => {
        if (url === 'https://dmrun.org/api/v1/auth/login') {
          assert.deepEqual(opts.body, { email: 'captain@example.com', password: 'hubpassword123' });
          return Response.json({ ok: true, passport: hubPassportWithPw });
        }
        return Response.json({ error: 'unexpected' }, { status: 404 });
      },
    },
  );
  await pLogin.start();
  pLogin.doc.getElementById('auth-toggle-password-login').click();
  const loginForm = pLogin.doc.querySelector('form');
  loginForm.querySelector('input[name="email"]').value = 'captain@example.com';
  loginForm.querySelector('input[name="password"]').value = 'hubpassword123';
  loginForm.dispatchEvent(new pLogin.doc.defaultView.Event('submit', { cancelable: true }));
  assert.equal(await waitFor(() => pLogin.joined.length === 1), true);
  assert.deepEqual(pLogin.joined, [['Captain@dmrun', 'en', 'hub-pw-sess']]);
  assert.deepEqual(pLogin.calls.find(c => c.path === 'passport/exchange')?.body, { passport: hubPassportWithPw });
});
