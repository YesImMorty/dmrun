import { serverPath } from './server-path.js';
import { parseParams, type MapControl } from './skin.js';
import { fitWindowBounds, type WindowBounds } from './window-manager.js';

// Also used by the iframe to predict the host's next bounds before it
// receives the layout acknowledgement.
export function browserGeometry(props: Record<string, string>): Partial<WindowBounds> {
  const out: Partial<WindowBounds> = {};
  if (props.pos) {
    const [x, y] = props.pos.split(',').map(Number);
    if (Number.isFinite(x) && Number.isFinite(y) && Math.abs(x) <= 20000 && Math.abs(y) <= 20000) {
      Object.assign(out, { x, y });
    }
  }
  if (props.size) {
    const [width, height] = props.size.split('x').map(Number);
    if (Number.isFinite(width) && width > 0 && width <= 10000) out.width = width;
    if (Number.isFinite(height) && height > 0 && height <= 10000) out.height = height;
  }
  return out;
}

/** Keep utility geometry out of the floating window manager's viewport fitting. */
export function hiddenBrowserGeometry(props: Record<string, string>, width: number, height: number, frameless: boolean): boolean {
  const [w, h] = (props.size ?? '').toLowerCase().split('x').map(Number);
  if (w >= 0 && w <= 1 && h >= 0 && h <= 1) return true;
  if (!frameless || !props.pos) return false;
  const [x, y] = props.pos.split(',').map(Number);
  return x >= width || y >= height || (w > 0 && x + w <= 0) || (h > 0 && y + h <= 0);
}

/** Derive a canonical local-cache image retry URL by normalizing malformed secondary `?`
 * delimiters (e.g. `tgui-core/Image.js` appending `?attempt=N` onto `?state=...&frame=1`)
 * and stripping `attempt` and `__dmrun_retry` query parameters. */
export function normalizeCacheImageUrl(rawUrl: string): string | null {
  try {
    const hashIdx = rawUrl.indexOf('#');
    const beforeHash = hashIdx >= 0 ? rawUrl.slice(0, hashIdx) : rawUrl;
    const hash = hashIdx >= 0 ? rawUrl.slice(hashIdx) : '';
    const qIdx = beforeHash.indexOf('?');
    const fixed = qIdx >= 0
      ? beforeHash.slice(0, qIdx + 1) + beforeHash.slice(qIdx + 1).replace(/\?/g, '&') + hash
      : rawUrl;
    const url = new URL(fixed);
    url.searchParams.delete('attempt');
    url.searchParams.delete('__dmrun_retry');
    return url.href;
  } catch {
    return null;
  }
}

/** After validating the frame and generation, use this on either bridge route. */
export function isDockedBrowserReadyMessage(message: { dmrunCall?: unknown; dmrunTopic?: unknown }): boolean {
  const href = typeof message.dmrunCall === 'string' ? message.dmrunCall.replace(/^byond:\/\//i, '') : message.dmrunTopic;
  if (typeof href !== 'string' || !href.startsWith('?')) return false;
  const p = parseParams(href.slice(1));
  return (p.tgui === '1' && p.type === 'ready') ||
    (p.action === 'ehjax' && p.type === 'datum' && p.datum === 'chatOutput' && p.proc === 'doneLoading');
}

// Serialized into the frame as well as used on inline HTML scripts. Rewrite
// the navigation target, so the JS engine still parses the entire RHS (which
// can be a variable, a multiline expression, or a template literal).
export function rewriteBrowseNavigation(source: string): string {
  const comments = /\/\*[\s\S]*?\*\/|\/\/[^\r\n]*/;
  const strings = /"(?:\\[\s\S]|[^"\\])*"|'(?:\\[\s\S]|[^'\\])*'|`(?:\\[\s\S]|[^`\\])*`/;
  const regexLiterals = /(?:^|[=(,:;!?{\[])\s*\/(?![/*])(?:\\[^\r\n]|\[(?:\\[^\r\n]|[^\]\\\r\n])*\]|[^/[\\\r\n])+\/[a-z]*/;
  const target = /(?<![\w$.])((window\s*\.\s*)?location)(?=\s*(?:=(?!=|>)|\.\s*(?:href\s*=(?!=)|(?:assign|replace)\s*\()))/;
  const tokens = new RegExp([comments, strings, regexLiterals, target].map((part) => part.source).join('|'), 'g');
  return source.replace(tokens, (token: string, locationTarget: string | undefined, qualifier: string | undefined, offset: number) => {
    if (!locationTarget) return token;
    const before = source.slice(0, offset).trimEnd();
    if (before.endsWith('.') || (!qualifier && /\b(?:let|const|var)$/.test(before))) return token;
    const suffix = source.slice(offset + token.length).trimStart();
    // Keep assignment expressions' return values and native Location reads.
    return 'window.__dmrunLocation' + (suffix.startsWith('=') ? '.href' : '');
  });
}

function installCookieFallback() {
  let owner: object | null = document;
  let native: PropertyDescriptor | undefined;
  while (owner && !native) {
    native = Object.getOwnPropertyDescriptor(owner, 'cookie');
    owner = Object.getPrototypeOf(owner);
  }
  if (!native?.get || !native.set) return;
  const read = native.get.bind(document), write = native.set.bind(document);
  let blocked = false;
  // Each opaque document gets its own jar, independent of HTTP cookies and
  // the parent page. Keep native behavior where the browser permits it.
  const cookies = new Map<string, { value: string; expires: number }>();
  Object.defineProperty(document, 'cookie', {
    configurable: true,
    get() {
      if (!blocked) {
        try { return read(); } catch (error) {
          if ((error as Error).name !== 'SecurityError') throw error;
          blocked = true;
        }
      }
      for (const [name, cookie] of cookies) {
        if (cookie.expires <= Date.now()) cookies.delete(name);
      }
      return Array.from(cookies, ([name, cookie]) => name + '=' + cookie.value).join('; ');
    },
    set(raw: string) {
      if (!blocked) {
        try { write(raw); return; } catch (error) {
          if ((error as Error).name !== 'SecurityError') throw error;
          blocked = true;
        }
      }
      const [pair, ...attributes] = String(raw).split(';');
      const equals = pair.indexOf('=');
      const name = pair.slice(0, equals).trim(), value = pair.slice(equals + 1).trim();
      if (equals < 1 || !name || /[\s\x00-\x1f\x7f]/.test(name) || /[\x00-\x1f\x7f]/.test(value)) return;
      let expires = Infinity, maxAge: number | undefined;
      for (const attribute of attributes) {
        const [key, val = ''] = attribute.trim().split('=');
        if (key.toLowerCase() === 'max-age' && /^-?\d+$/.test(val)) maxAge = Number(val);
        if (key.toLowerCase() === 'expires' && Number.isFinite(Date.parse(val))) expires = Date.parse(val);
      }
      if (maxAge !== undefined) expires = Date.now() + maxAge * 1000;
      if (expires <= Date.now()) cookies.delete(name);
      else cookies.set(name, { value, expires });
    },
  });
}

function resolveOutputCallback(root: object, path: unknown) {
  if (typeof path !== 'string') return;
  const parts = path.split('.');
  if (parts.some((part) => !part || part === '__proto__' || part === 'constructor' || part === 'prototype')) return;
  let receiver = root;
  for (const key of parts.slice(0, -1)) {
    const next: unknown = Reflect.get(receiver, key);
    if (next === null || (typeof next !== 'object' && typeof next !== 'function')) return;
    receiver = next;
  }
  const callback: unknown = Reflect.get(receiver, parts[parts.length - 1]);
  if (typeof callback === 'function') return { receiver, callback };
}

function normalizeTguiChatMessage(message: string): string {
  if (!message.includes('"chat/message"') || !message.includes('sequence')) return message;
  let packet: { type?: unknown; payload?: unknown } | null;
  try { packet = JSON.parse(message); }
  catch { return message; }
  if (packet?.type !== 'chat/message' || typeof packet.payload !== 'string') return message;
  // Some tgui versions interpolate the unset first chat sequence as empty
  // text and increment it to 1 for the next message.
  const payload = packet.payload.replace(/^(\{\s*"sequence"\s*:\s*)(?=,\s*"content"\s*:)/, prefix => prefix + '0');
  return payload === packet.payload ? message : JSON.stringify({ ...packet, payload });
}

// Injected into every browse() window. BYOND's embedded browser turns
// byond:// navigations into calls to the game; here they go to the parent page:
// links become Topic() calls, `cef_to_byond` (what tgui's helpers use when
// present) carries Topic/winset/winget calls, and output(x, "win:func")
// calls func with the decoded params, like BYOND does.
const COOKIE_FALLBACK = installCookieFallback.toString();
const RESOLVE_OUTPUT = resolveOutputCallback.toString();
const REWRITE_NAVIGATION = rewriteBrowseNavigation.toString();
export const BRIDGE = `<script>
(${COOKIE_FALLBACK})();
// Legacy game scripts use unload for teardown. Chromium blocks unload in
// browse frames, so register the same listeners for pagehide instead.
(function () {
  function withPageHide(method) {
    return function (type, ...args) {
      return method.call(this, type === 'unload' ? 'pagehide' : type, ...args);
    };
  }
  var target = EventTarget.prototype;
  for (var method of ['addEventListener', 'removeEventListener']) {
    if (window[method] !== target[method]) window[method] = withPageHide(window[method]);
    target[method] = withPageHide(target[method]);
  }
})();
var dmrunResolveOutput = ${RESOLVE_OUTPUT};
var dmrunNormalizeTguiChat = ${normalizeTguiChatMessage.toString()};
if (window.__dmrunUtility) (function () {
  // Offscreen utility controls still run scripts and receive output, but
  // their inputs cannot receive focus in the shell's inert window.
  var focus = HTMLElement.prototype.focus;
  var hidden = true;
  HTMLElement.prototype.focus = function (...args) {
    if (!hidden) return focus.apply(this, args);
  };
  window.addEventListener('message', function (e) {
    if (e.source === parent && e.data?.generation === window.__dmrunDocument
        && typeof e.data.dmrunUtility === 'boolean') hidden = e.data.dmrunUtility;
  });
})();
if (window.__dmrunDockedChat) (function () {
  var input = null, reported, mo = null;
  function report(next) {
    if (reported === next) return;
    reported = next;
    parent.postMessage({ dmrunCommandInput: reported, generation: window.__dmrunDocument }, '*');
  }
  function matchInput(node) {
    if (!node || node.nodeType !== 1) return null;
    if (typeof node.matches === 'function' && node.matches('input.CommandBar__input')) return node;
    if (node.childElementCount > 0 && typeof node.querySelector === 'function') {
      return node.querySelector('input.CommandBar__input');
    }
    return null;
  }
  function observeForMount() {
    if (!mo) return;
    mo.disconnect();
    mo.observe(document, { childList: true, subtree: true });
  }
  function observeAttachedInput(el) {
    if (!mo) return;
    mo.disconnect();
    // Watch only the direct ancestor chain (no subtree) so rapid chat appends
    // in sibling log containers never trigger MutationObserver callbacks.
    for (var cur = el.parentElement; cur; cur = cur.parentElement) {
      mo.observe(cur, { childList: true });
    }
  }
  function onMutations(records) {
    if (input) {
      if (input.isConnected) return;
      input = null;
      report(false);
      observeForMount();
    }
    for (var i = 0; i < records.length; i++) {
      var added = records[i].addedNodes;
      for (var j = 0; j < added.length; j++) {
        var found = matchInput(added[j]);
        if (found) {
          input = found;
          report(true);
          observeAttachedInput(input);
          return;
        }
      }
    }
  }
  input = typeof document.querySelector === 'function' ? document.querySelector('input.CommandBar__input') : null;
  report(!!input);
  if (typeof MutationObserver === 'function') {
    mo = new MutationObserver(onMutations);
    if (input && input.isConnected) observeAttachedInput(input);
    else observeForMount();
  }
})();
// A browse document has a scoped HTTP base, but srcdoc exposes an opaque
// location.href. Games also use that explicit href as a URL constructor base.
if (location.href === 'about:srcdoc') {
  window.URL = new Proxy(URL, {
    construct: function (target, args, newTarget) {
      if (args[1] === 'about:srcdoc') args[1] = document.baseURI;
      return Reflect.construct(target, args, newTarget);
    }
  });
}
var dmrunGeometryRequest = function () {};
var dmrunSubMapTracker = (function () {
  var tracked = new Map();
  var ro = null, mo = null, rafId = 0, watching = false, settleTimers = [];
  function clearSettleTimers() {
    if (typeof clearTimeout === 'function') {
      for (var i = 0; i < settleTimers.length; i++) clearTimeout(settleTimers[i]);
    }
    settleTimers.length = 0;
  }
  function scheduleSettle(delayMs) {
    if (typeof setTimeout !== 'function') return;
    var timer = setTimeout(function () {
      var idx = settleTimers.indexOf(timer);
      if (idx >= 0) settleTimers.splice(idx, 1);
      schedule();
    }, delayMs);
    settleTimers.push(timer);
  }
  function isByondUiMarker(el) {
    if (!el || el.tagName !== 'DIV') return false;
    var first = el.firstElementChild;
    return el.children.length === 1 && first && first.tagName === 'DIV' &&
      first.style && first.style.minHeight === '22px';
  }
  function domDepth(el) {
    var d = 0;
    for (var cur = el; cur && cur.parentElement; cur = cur.parentElement) d++;
    return d;
  }
  function findPlaceholder(px, py, sw, sh, selfId) {
    if (!document.body || typeof document.querySelectorAll !== 'function') return null;
    var claimed = new Set();
    for (var [tid, entry] of tracked) {
      if (tid !== selfId && entry.el && entry.el.isConnected) claimed.add(entry.el);
    }
    var dpr = window.devicePixelRatio || 1;
    var best = null, bestMarker = false, bestErr = Infinity, bestDepth = -1;
    var candidates = new Set();
    for (var markerEl of document.querySelectorAll('div[style*="min-height"], div[class*="ByondUi"]')) {
      if (isByondUiMarker(markerEl.parentElement)) candidates.add(markerEl.parentElement);
      else candidates.add(markerEl);
    }
    if (document.elementsFromPoint) {
      for (var hit of document.elementsFromPoint((px + sw / 2) / dpr, (py + sh / 2) / dpr)) {
        for (var node = hit; node; node = node.parentElement) if (node.tagName === 'DIV') candidates.add(node);
      }
    }
    var divs = Array.from(candidates);
    for (var i = 0; i < divs.length; i++) {
      var el = divs[i];
      if (claimed.has(el)) continue;
      var r = el.getBoundingClientRect();
      var err = Math.abs(r.left * dpr - px) + Math.abs(r.top * dpr - py) +
        Math.abs((r.right - r.left) * dpr - sw) + Math.abs((r.bottom - r.top) * dpr - sh);
      if (err > 4) continue;
      var marker = isByondUiMarker(el);
      var depth = domDepth(el);
      if (!best || (marker && !bestMarker) ||
          (marker === bestMarker && (err + 0.25 < bestErr || (Math.abs(err - bestErr) <= 0.25 && depth > bestDepth)))) {
        best = el; bestMarker = marker; bestErr = err; bestDepth = depth;
      }
    }
    if (best) return best;
    if (sw <= 1 && sh <= 1 && Math.abs(px) <= 1 && Math.abs(py) <= 1) {
      for (var j = 0; j < divs.length; j++) {
        if (!claimed.has(divs[j]) && isByondUiMarker(divs[j])) return divs[j];
      }
    }
    return null;
  }
  function computeVisibleClip(el, r, ancestors) {
    var vw = (Number.isFinite(window.innerWidth) && window.innerWidth > 0 ? window.innerWidth : 0) ||
      (document.documentElement && document.documentElement.clientWidth) || 0;
    var vh = (Number.isFinite(window.innerHeight) && window.innerHeight > 0 ? window.innerHeight : 0) ||
      (document.documentElement && document.documentElement.clientHeight) || 0;
    var vl = vw > 0 ? Math.max(0, r.left) : r.left;
    var vt = vh > 0 ? Math.max(0, r.top) : r.top;
    var vr = vw > 0 ? Math.min(vw, r.right) : r.right;
    var vb = vh > 0 ? Math.min(vh, r.bottom) : r.bottom;
    if (typeof getComputedStyle === 'function') {
      var clipRe = /^(?:hidden|clip|scroll|auto)$/;
      for (var cur = el.parentElement; cur && cur !== document.documentElement; cur = cur.parentElement) {
        var cached = ancestors.get(cur);
        if (!cached) ancestors.set(cur, cached = { style: getComputedStyle(cur) });
        var cs = cached.style;
        var ox = cs.overflowX || cs.overflow || '';
        var oy = cs.overflowY || cs.overflow || '';
        if (clipRe.test(ox) || clipRe.test(oy)) {
          var cr = cached.rect || (cached.rect = cur.getBoundingClientRect());
          if (clipRe.test(ox)) {
            vl = Math.max(vl, cr.left);
            vr = Math.min(vr, cr.right);
          }
          if (clipRe.test(oy)) {
            vt = Math.max(vt, cr.top);
            vb = Math.min(vb, cr.bottom);
          }
        }
      }
    }
    var visible = r.width > 0.5 && r.height > 0.5 && vr - vl > 0.5 && vb - vt > 0.5;
    var ct = Math.max(0, vt - r.top);
    var cr2 = Math.max(0, r.right - vr);
    var cb = Math.max(0, r.bottom - vb);
    var cl = Math.max(0, vl - r.left);
    var hasClip = ct > 0.5 || cr2 > 0.5 || cb > 0.5 || cl > 0.5;
    return { visible: visible, clip: hasClip ? [ct, cr2, cb, cl] : null };
  }
  function observeTrackedHost(el) {
    if (!el || !ro) return;
    try { ro.observe(el); } catch (_) {}
    if (el.parentElement && el.parentElement !== document.body && el.parentElement !== document.documentElement) {
      try { ro.observe(el.parentElement); } catch (_) {}
    }
  }
  function syncAll() {
    rafId = 0;
    if (!tracked.size) return;
    var ancestors = new Map();
    for (var [id, entry] of tracked) {
      if (!entry.el || !entry.el.isConnected) {
        entry.el = findPlaceholder(entry.initPos[0], entry.initPos[1], entry.initSize[0], entry.initSize[1], id);
        observeTrackedHost(entry.el);
      }
      if (!entry.el || !entry.el.isConnected) continue;
      var r = entry.el.getBoundingClientRect();
      var dpr = window.devicePixelRatio || 1;
      var x = r.left * dpr, y = r.top * dpr;
      var w = (r.right - r.left) * dpr, h = (r.bottom - r.top) * dpr;
      var vis = computeVisibleClip(entry.el, r, ancestors);
      var clip = vis.clip ? vis.clip.map(function (v) { return Math.round(v * dpr); }) : null;
      var key = Math.round(x) + ',' + Math.round(y) + '|' + Math.round(w) + 'x' + Math.round(h) + '|' +
        (vis.visible ? '1' : '0') + '|' + (clip ? clip.join(',') : '');
      if (key === entry.lastKey) continue;
      entry.lastKey = key;
      parent.postMessage({
        dmrunSubmap: {
          id: entry.rawId,
          pos: [x, y],
          size: [w, h],
          visible: vis.visible,
          clip: clip,
        },
        generation: window.__dmrunDocument,
      }, '*');
    }
  }
  function schedule() {
    if (!tracked.size || rafId) return;
    if (typeof requestAnimationFrame === 'function') rafId = requestAnimationFrame(syncAll);
    else rafId = setTimeout(syncAll, 0);
  }
  function onPageHide() {
    tracked.clear();
    stopWatching();
  }
  function startWatching() {
    if (watching) return;
    watching = true;
    if (typeof ResizeObserver === 'function') {
      ro = new ResizeObserver(schedule);
      if (document.documentElement) ro.observe(document.documentElement);
      if (document.body) ro.observe(document.body);
    }
    if (typeof MutationObserver === 'function' && (document.body || document.documentElement)) {
      mo = new MutationObserver(schedule);
      mo.observe(document.body || document.documentElement, { childList: true, subtree: true });
    }
    document.addEventListener('scroll', schedule, true);
    window.addEventListener('resize', schedule);
    window.addEventListener('pagehide', onPageHide);
    document.addEventListener('load', schedule, true);
    if (document.fonts && document.fonts.ready && typeof document.fonts.ready.then === 'function') {
      document.fonts.ready.then(schedule);
    }
  }
  function stopWatching() {
    if (!watching) return;
    watching = false;
    clearSettleTimers();
    if (rafId) {
      if (typeof cancelAnimationFrame === 'function') cancelAnimationFrame(rafId);
      else clearTimeout(rafId);
      rafId = 0;
    }
    if (ro) { ro.disconnect(); ro = null; }
    if (mo) { mo.disconnect(); mo = null; }
    document.removeEventListener('scroll', schedule, true);
    window.removeEventListener('resize', schedule);
    window.removeEventListener('pagehide', onPageHide);
    document.removeEventListener('load', schedule, true);
  }
  return {
    onWinset: function (url) {
      if (!url.startsWith('byond://winset?')) return;
      var p = new URLSearchParams(url.slice(15).replace(/;/g, '&'));
      var rawId = p.get('id') || '';
      var id = rawId.toLowerCase();
      if (!id) return;
      var par = p.get('parent');
      if (par !== null && (par === '' || par === 'null' || par === 'none')) {
        tracked.delete(id);
        if (!tracked.size) stopWatching();
        return;
      }
      var isMap = (p.get('type') || '').toLowerCase() === 'map' || tracked.has(id);
      if (!isMap) {
        if (tracked.size && (p.get('is-visible') === 'true' || p.get('size') || p.get('pos'))) {
          schedule();
          scheduleSettle(60);
        }
        return;
      }
      var posParts = (p.get('pos') || '').split(',').map(Number);
      var sizeParts = (p.get('size') || '').split('x').map(Number);
      if (posParts.length < 2 || sizeParts.length < 2 ||
          !Number.isFinite(posParts[0]) || !Number.isFinite(posParts[1]) ||
          !Number.isFinite(sizeParts[0]) || !Number.isFinite(sizeParts[1])) return;
      var el = null; // Resolve once per animation frame after layout settles.
      var initKey = Math.round(posParts[0]) + ',' + Math.round(posParts[1]) + '|' +
        Math.round(sizeParts[0]) + 'x' + Math.round(sizeParts[1]) + '|1|';
      var existing = tracked.get(id);
      var entry = {
        rawId: rawId,
        el: el || (existing && existing.el && existing.el.isConnected ? existing.el : null),
        initPos: [posParts[0], posParts[1]],
        initSize: [sizeParts[0], sizeParts[1]],
        lastKey: initKey,
      };
      tracked.set(id, entry);
      startWatching();
      observeTrackedHost(entry.el);
      schedule();
      scheduleSettle(50);
      scheduleSettle(200);
    },
    schedule: schedule,
  };
})();
window.cef_to_byond = function (url) {
  url = String(url);
  if (dmrunShouldSuppressDragWinset(url)) return;
  var seq = dmrunGeometryRequest(url);
  parent.postMessage({ dmrunCall: url, generation: window.__dmrunDocument, ...(seq && { geometrySequence: seq }) }, '*');
  dmrunSubMapTracker.onWinset(url);
  // A title screen can announce that its callbacks exist while its media
  // frame is still loading. Wait for the script queue before releasing output.
  if (window.__dmrunTitle && /^byond:\\/\\/\\?/i.test(url) && /[?;&]titleReady=(?:1|true)(?:[;&]|$)/i.test(url)) {
    dmrunDocumentReady();
  }
};
if (window.__dmrunOverlay) window.addEventListener('keydown', function (e) {
  if (e.key !== 'Escape' || e.repeat || e.isComposing || e.keyCode === 229 || e.ctrlKey || e.altKey || e.shiftKey || e.metaKey) return;
  if (e.target && e.target.closest && e.target.closest('input, textarea, select, [contenteditable], dialog[open]')) return;
  queueMicrotask(function () {
    if (!e.defaultPrevented) parent.postMessage({ dmrunEscape: true, generation: window.__dmrunDocument }, '*');
  });
});
// The embedded WebView2 API and the legacy URL API use the same skin controls.
(function () {
  var next = 0, waiting = new Map();
  function wireProperty(name) { return name.replace(/[A-Z]/g, function (c) { return '-' + c.toLowerCase(); }); }
  function call(proc, params) {
    var query = Object.entries(params).map(function (entry) {
      return encodeURIComponent(entry[0]) + '=' + encodeURIComponent(entry[1]);
    }).join('&');
    window.cef_to_byond('byond://' + proc + '?' + query);
  }
  window.BYOND = {
    winset: function (id, props) {
      var targetId = typeof id === 'string' ? id : '';
      var map = (id && typeof id === 'object' && props === undefined) ? id : props;
      var params = { id: targetId };
      if (map && typeof map === 'object') {
        for (var [name, value] of Object.entries(map)) params[wireProperty(name)] = value;
      }
      call('winset', params);
      return Promise.resolve();
    },
    winget: function (id, props) {
      var list = Array.isArray(props) ? props : (props != null ? [props] : []);
      var keys = list.map(wireProperty).join(',');
      var name = 'BYOND.winget:' + (++next);
      return new Promise(function (resolve) {
        waiting.set(name, resolve);
        call('winget', { id: id || '', property: keys, callback: name });
      });
    },
    command: function (command) {
      call('winset', { command: command });
      return Promise.resolve();
    }
  };
  window.addEventListener('message', function (e) {
    if (e.source !== parent || !e.data || e.data.generation !== window.__dmrunDocument) return;
    var reply = e.data.dmrunCallback, resolve = reply && waiting.get(reply.name);
    if (resolve) { waiting.delete(reply.name); resolve(dmrunGeometryReply(e.data)); }
  });
})();
function dmrunFrameFocus() {
  parent.postMessage({ dmrunFocus: true, generation: window.__dmrunDocument }, '*');
}
document.addEventListener('pointerdown', dmrunFrameFocus, true);
window.addEventListener('focus', dmrunFrameFocus);
// TGUI handles its own chrome through winset. Keep its mouse events in the
// frame if the pointer moves faster than the parent can apply that geometry.
var dmrunGesture = false;
var dmrunAfterGesture = [];
var dmrunCommittedBox = window.__dmrunBox || { x: 0, y: 0, vw: 1280, vh: 720 };
var dmrunDragKind = '';
var dmrunResizeBox = null;
var dmrunInFlight = false;
var dmrunInFlightSeq = 0;
var dmrunInFlightTimer = 0;
var dmrunParentDragging = false;
var dmrunDragRequested = false;
var dmrunOnParentDragEnd = null;
var dmrunNativeScreenXDesc = typeof MouseEvent === 'function' && MouseEvent.prototype
  ? Object.getOwnPropertyDescriptor(MouseEvent.prototype, 'screenX') : null;
var dmrunNativeScreenYDesc = typeof MouseEvent === 'function' && MouseEvent.prototype
  ? Object.getOwnPropertyDescriptor(MouseEvent.prototype, 'screenY') : null;
function dmrunReadNativeScreen(e) {
  if (!e) return null;
  var x = NaN, y = NaN;
  try {
    if (dmrunNativeScreenXDesc && typeof dmrunNativeScreenXDesc.get === 'function') {
      x = dmrunNativeScreenXDesc.get.call(e);
    }
  } catch (_) {}
  try {
    if (dmrunNativeScreenYDesc && typeof dmrunNativeScreenYDesc.get === 'function') {
      y = dmrunNativeScreenYDesc.get.call(e);
    }
  } catch (_) {}
  if (!Number.isFinite(x) && typeof e.screenX === 'number') x = e.screenX;
  if (!Number.isFinite(y) && typeof e.screenY === 'number') y = e.screenY;
  return Number.isFinite(x) && Number.isFinite(y) ? { x: x, y: y } : null;
}
function dmrunShouldSuppressDragWinset(url) {
  if ((!dmrunParentDragging && !dmrunDragRequested) || !Array.isArray(window.__dmrunBrowserIds)) return false;
  if (!url.startsWith('byond://winset?')) return false;
  var p = new URLSearchParams(url.slice(15).replace(/;/g, '&'));
  var id = (p.get('id') || '').toLowerCase();
  if (!window.__dmrunBrowserIds.includes(id)) return false;
  var sawPos = false;
  for (var entry of p.entries()) {
    if (entry[0] === 'id') continue;
    if (entry[0] === 'pos') { sawPos = true; continue; }
    return false;
  }
  return sawPos;
}
function dmrunClearInFlight() {
  dmrunInFlight = false;
  if (dmrunInFlightTimer) {
    if (typeof clearTimeout === 'function') clearTimeout(dmrunInFlightTimer);
    dmrunInFlightTimer = 0;
  }
}
function dmrunIsHiddenFocusSink(el) {
  if (!el || !el.isConnected || el.tagName !== 'DIV' || el.tabIndex !== -1) return false;
  if (el.textContent) return false;
  if (typeof el.getBoundingClientRect !== 'function') return false;
  var rect = el.getBoundingClientRect();
  return rect.width === 0 && rect.height === 0;
}
if (!window.__dmrunUtility) (function () {
  var styleHost = document.head || document.documentElement;
  if (styleHost && typeof styleHost.appendChild === 'function' && typeof document.createElement === 'function') {
    var style = document.createElement('style');
    style.textContent =
      '@supports not (width: calc(200px / 12px * 1em)){:root{--dropdown-menu-max-height:16.667em !important;--dropdown-entry-line-height:1.333em !important;}}' +
      '.Floating,.Dropdown__menu,.Dropdown__menu--wrapper,.MenuBar__menu,.Floating .Section__content{overscroll-behavior:contain;}' +
      'html .Dropdown__menu{max-height:min(var(--dropdown-menu-max-height,16.667em),calc(100vh - 48px));}' +
      '.ImageButton__image img{display:block;}';
    styleHost.appendChild(style);
  }
  // Clicking/dragging a Dropdown__menu scrollbar or wrapper padding lands
  // outside any entry, which would bubble into Floating's closeAfterInteract onClick.
  document.addEventListener('click', function (e) {
    var target = e.target;
    if (typeof Element === 'function' && target instanceof Element &&
        (target.classList.contains('Dropdown__menu') || target.classList.contains('Dropdown__menu--wrapper')) &&
        !(typeof target.closest === 'function' && target.closest('.Dropdown__menu--entry'))) {
      e.stopPropagation();
    }
  }, true);
  function wheelDeltaPx(delta, mode, pageSize) {
    if (!delta) return 0;
    if (mode === 1) return delta * 24;
    if (mode === 2) return delta * (pageSize || 400);
    return delta;
  }
  function findOpenDropdownMenu() {
    var roots = [];
    var tguiRoot = typeof document.getElementById === 'function' ? document.getElementById('tgui-root') : null;
    if (tguiRoot) roots.push(tguiRoot);
    roots.push(document);
    for (var r = 0; r < roots.length; r++) {
      var root = roots[r];
      if (!root) continue;
      if (typeof root.querySelector === 'function') {
        var explicit = root.querySelector('.Floating.Dropdown__menu--wrapper[data-transition="open"] .Dropdown__menu, .Floating.Dropdown__menu[data-transition="open"]');
        if (explicit) return explicit;
      }
      if (typeof root.querySelectorAll === 'function') {
        var menus = root.querySelectorAll('.Floating .Dropdown__menu, .Floating.Dropdown__menu');
        for (var i = menus.length - 1; i >= 0; i--) {
          var cand = menus[i];
          var wrap = typeof cand.closest === 'function' ? (cand.closest('.Floating') || cand) : cand;
          if (cand.hidden || wrap.hidden) continue;
          if (wrap.getAttribute && wrap.getAttribute('data-transition') === 'closed') continue;
          if (typeof getComputedStyle === 'function') {
            var csW = getComputedStyle(wrap);
            if (csW && (csW.display === 'none' || csW.visibility === 'hidden' || csW.opacity === '0')) continue;
            if (cand !== wrap) {
              var csC = getComputedStyle(cand);
              if (csC && (csC.display === 'none' || csC.visibility === 'hidden' || csC.opacity === '0')) continue;
            }
          }
          return cand;
        }
      }
    }
    return null;
  }
  // Keep wheel scrolling inside Floating popovers / Dropdown menus from chaining
  // to ancestor scroll containers (which triggers @floating-ui ancestorScroll dismiss),
  // and forward wheels over an open Dropdown trigger into its open menu.
  document.addEventListener('wheel', function (e) {
    if (e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey) return;
    var rawTarget = e.target;
    var target = rawTarget && typeof rawTarget.closest === 'function'
      ? rawTarget
      : (rawTarget && rawTarget.parentElement) || null;
    if (!target || typeof target.closest !== 'function') return;
    var dy = wheelDeltaPx(e.deltaY, e.deltaMode, window.innerHeight || (document.documentElement && document.documentElement.clientHeight));
    var dx = wheelDeltaPx(e.deltaX, e.deltaMode, window.innerWidth || (document.documentElement && document.documentElement.clientWidth));
    if (!dy && !dx) return;
    var floating = target.closest('.Floating');
    if (floating) {
      var canScroll = false;
      var scrollableRe = /^(?:auto|scroll|overlay)$/;
      for (var cur = target; cur; cur = cur.parentElement) {
        if (typeof getComputedStyle === 'function') {
          var cs = getComputedStyle(cur);
          var oy = cs ? (cs.overflowY || cs.overflow || '') : '';
          var ox = cs ? (cs.overflowX || cs.overflow || '') : '';
          if (dy && scrollableRe.test(oy) && cur.scrollHeight > cur.clientHeight + 1) {
            if ((dy < 0 && cur.scrollTop > 0) || (dy > 0 && cur.scrollTop + cur.clientHeight < cur.scrollHeight - 1)) {
              canScroll = true;
              break;
            }
          }
          if (dx && scrollableRe.test(ox) && cur.scrollWidth > cur.clientWidth + 1) {
            if ((dx < 0 && cur.scrollLeft > 0) || (dx > 0 && cur.scrollLeft + cur.clientWidth < cur.scrollWidth - 1)) {
              canScroll = true;
              break;
            }
          }
        }
        if (cur === floating) break;
      }
      if (!canScroll && typeof e.preventDefault === 'function') e.preventDefault();
      return;
    }
    var trigger = target.closest('.Dropdown__control, .Dropdown__input-wrapper');
    if (trigger) {
      var menu = findOpenDropdownMenu();
      if (menu) {
        if (dy) {
          var nextTop = (menu.scrollTop || 0) + dy;
          var maxScroll = (menu.scrollHeight || 0) - (menu.clientHeight || 0);
          menu.scrollTop = maxScroll > 0 ? Math.max(0, Math.min(maxScroll, nextTop)) : Math.max(0, nextTop);
        }
        if (typeof e.preventDefault === 'function') e.preventDefault();
      }
    }
  }, { passive: false });
})();
if (window.__dmrunTgui) (function () {
  // Capture programmatic .focus() targets (e.g. KeyComboModal's 0x0 focusRef
  // div focused while the pooled TGUI window is still hidden), restore focus
  // when the host reveals the window, and protect hidden focus sinks from
  // non-focusable background or disabled-button clicks.
  var dmrunLastFocusTarget = null;
  var dmrunNativeFocus = typeof HTMLElement === 'function' && HTMLElement.prototype && typeof HTMLElement.prototype.focus === 'function'
    ? HTMLElement.prototype.focus : null;
  if (dmrunNativeFocus) {
    HTMLElement.prototype.focus = function () {
      if (this instanceof HTMLElement && this !== document.body && this !== document.documentElement) {
        dmrunLastFocusTarget = this;
      }
      return dmrunNativeFocus.apply(this, arguments);
    };
  }
  function dmrunRestoreTargetFocus() {
    var target = dmrunLastFocusTarget && dmrunLastFocusTarget.isConnected
      ? dmrunLastFocusTarget
      : (typeof document.querySelector === 'function' ? document.querySelector('[autofocus]') : null);
    if (target && dmrunNativeFocus) {
      try { dmrunNativeFocus.call(target, { preventScroll: true }); } catch (_) {}
    }
  }
  window.addEventListener('message', function (e) {
    if (e.source !== parent || !e.data || e.data.generation !== window.__dmrunDocument || e.data.dmrunRestoreFocus !== true) return;
    var prevTarget = dmrunLastFocusTarget;
    dmrunRestoreTargetFocus();
    if (typeof requestAnimationFrame === 'function') {
      requestAnimationFrame(function () {
        var active = document.activeElement;
        if (!active || active === document.body || active === document.documentElement ||
            (dmrunLastFocusTarget && dmrunLastFocusTarget !== prevTarget && active !== dmrunLastFocusTarget)) {
          dmrunRestoreTargetFocus();
        }
      });
    }
  });
  window.addEventListener('message', function (e) {
    if (e.source !== parent || !e.data || e.data.dmrunBlur !== true) return;
    if (e.data.generation !== undefined && e.data.generation !== window.__dmrunDocument) return;
    var active = document.activeElement;
    if (active && active !== document.body && active !== document.documentElement && typeof active.blur === 'function') {
      try { active.blur(); } catch (_) {}
    }
  });
  document.addEventListener('click', function (e) {
    if (!dmrunNativeFocus || !dmrunIsHiddenFocusSink(dmrunLastFocusTarget)) return;
    if (document.activeElement && document.activeElement !== document.body && document.activeElement !== document.documentElement) return;
    var sel = typeof window.getSelection === 'function' ? window.getSelection() : null;
    if (sel && !sel.isCollapsed) return;
    var target = e.target;
    var el = target && typeof target.closest === 'function' ? target : (target && target.parentElement) || null;
    if (el && typeof el.closest === 'function' &&
        el.closest('input, textarea, select, button:not(:disabled), a[href], [tabindex]:not([tabindex="-1"]), [contenteditable]')) {
      return;
    }
    try { dmrunNativeFocus.call(dmrunLastFocusTarget, { preventScroll: true }); } catch (_) {}
  });
  var pointer = null;
  var handle = null;
  var last = null;
  var sawButtons = false;
  var dragStartClientX = 0;
  var dragStartClientY = 0;
  var lastSentDx = NaN;
  var lastSentDy = NaN;
  var hasDragStartClient = false;
  var dragRequested = false;
  function resetDragTracking() {
    lastSentDx = NaN;
    lastSentDy = NaN;
  }
  function scheduleGestureClear() {
    if (dmrunGesture) setTimeout(function () {
      if (pointer !== null || dmrunParentDragging) return;
      dmrunGesture = false;
      for (var resume of dmrunAfterGesture.splice(0)) resume();
    }, 0);
  }
  function forwardParentDragMove(e) {
    if (!dmrunParentDragging || !hasDragStartClient) return;
    var cx = typeof e.clientX === 'number' && Number.isFinite(e.clientX) ? e.clientX : NaN;
    var cy = typeof e.clientY === 'number' && Number.isFinite(e.clientY) ? e.clientY : NaN;
    if (!Number.isFinite(cx) || !Number.isFinite(cy)) return;
    // The parent keeps the iframe stationary during iframe-originated drags
    // (showing a GPU-accelerated ghost preview until pointerup), so iframe-local
    // clientX/Y delta relative to dragStartClientX/Y is exact on every platform
    // (Linux Wayland, X11, WebKitGTK, HiDPI, zoom) with zero feedback loop.
    var dx = Math.round(cx - dragStartClientX);
    var dy = Math.round(cy - dragStartClientY);
    if (dx === lastSentDx && dy === lastSentDy) return;
    lastSentDx = dx;
    lastSentDy = dy;
    parent.postMessage({
      dmrunDragMove: { dx: dx, dy: dy },
      generation: window.__dmrunDocument,
    }, '*');
  }
  function requestParentDrag(e) {
    if (dragRequested || dmrunParentDragging || dmrunDragKind !== 'move' || pointer === null || !hasDragStartClient) return;
    var cx = typeof e.clientX === 'number' && Number.isFinite(e.clientX) ? e.clientX : dragStartClientX;
    var cy = typeof e.clientY === 'number' && Number.isFinite(e.clientY) ? e.clientY : dragStartClientY;
    lastSentDx = Math.round(cx - dragStartClientX);
    lastSentDy = Math.round(cy - dragStartClientY);
    dragRequested = true;
    dmrunDragRequested = true;
    parent.postMessage({
      dmrunDragStart: {
        offsetX: dragStartClientX,
        offsetY: dragStartClientY,
        clientX: cx,
        clientY: cy,
      },
      generation: window.__dmrunDocument,
    }, '*');
  }
  window.addEventListener('message', function (e) {
    if (e.source !== parent || !e.data || e.data.generation !== window.__dmrunDocument) return;
    if (e.data.dmrunDragActive === true && dragRequested && pointer !== null && dmrunDragKind === 'move') {
      dmrunParentDragging = true;
      dmrunClearInFlight();
    }
  });
  dmrunOnParentDragEnd = function (end) {
    var wasDragging = dmrunParentDragging || (dragRequested && pointer !== null);
    var captured = pointer;
    var prevHandle = handle;
    dmrunParentDragging = false;
    dragRequested = false;
    dmrunDragRequested = false;
    hasDragStartClient = false;
    resetDragTracking();
    pointer = null;
    dmrunDragKind = '';
    dmrunResizeBox = null;
    dmrunClearInFlight();
    handle = last = null;
    if (captured !== null && prevHandle && typeof prevHandle.hasPointerCapture === 'function' &&
        prevHandle.hasPointerCapture(captured)) {
      prevHandle.releasePointerCapture(captured);
    }
    if (wasDragging) {
      var ox = typeof end.offsetX === 'number' && Number.isFinite(end.offsetX) ? end.offsetX : dragStartClientX;
      var oy = typeof end.offsetY === 'number' && Number.isFinite(end.offsetY) ? end.offsetY : dragStartClientY;
      var sx = typeof end.x === 'number' && Number.isFinite(end.x)
        ? Math.round(end.x + ox) : Math.round(dmrunCommittedBox.x + ox);
      var sy = typeof end.y === 'number' && Number.isFinite(end.y)
        ? Math.round(end.y + oy) : Math.round(dmrunCommittedBox.y + oy);
      var ev = new MouseEvent('mouseup', {
        bubbles: true,
        screenX: sx,
        screenY: sy,
        clientX: ox,
        clientY: oy,
      });
      ev.__dmrunUseCommittedScreen = true;
      document.dispatchEvent(ev);
      scheduleGestureClear();
    } else if (end && end.fromParentStrip && typeof document.querySelector === 'function') {
      var dz = document.querySelector('.TitleBar__dragZone');
      if (dz && typeof dz.dispatchEvent === 'function') {
        var pox = typeof end.offsetX === 'number' && Number.isFinite(end.offsetX) ? end.offsetX : 16;
        var poy = typeof end.offsetY === 'number' && Number.isFinite(end.offsetY) ? end.offsetY : 16;
        var psx = typeof end.x === 'number' && Number.isFinite(end.x)
          ? Math.round(end.x + pox) : Math.round(dmrunCommittedBox.x + pox);
        var psy = typeof end.y === 'number' && Number.isFinite(end.y)
          ? Math.round(end.y + poy) : Math.round(dmrunCommittedBox.y + poy);
        dmrunGesture = !!window.__dmrunBrowserIds;
        var downEv = new MouseEvent('mousedown', {
          bubbles: true,
          cancelable: true,
          button: 0,
          buttons: 1,
          screenX: psx,
          screenY: psy,
          clientX: pox,
          clientY: poy,
        });
        downEv.__dmrunUseCommittedScreen = true;
        dz.dispatchEvent(downEv);
        var upEv = new MouseEvent('mouseup', {
          bubbles: true,
          cancelable: true,
          button: 0,
          buttons: 0,
          screenX: psx,
          screenY: psy,
          clientX: pox,
          clientY: poy,
        });
        upEv.__dmrunUseCommittedScreen = true;
        document.dispatchEvent(upEv);
        scheduleGestureClear();
      }
    }
  };
  var nativePopoutDragArmed = null;
  function extractTguiResizeDir(el) {
    if (!el || typeof el.className !== 'string') return '';
    var m = el.className.match(/Window__resizeHandle__(nw|ne|sw|se|n|s|e|w)\b/i);
    return m ? m[1].toLowerCase() : '';
  }
  document.addEventListener('pointerdown', function (e) {
    if (window.__dmrunPopout) {
      if (!window.__dmrunNativePopout || e.button !== 0 || e.pointerType !== 'mouse') return;
      var popTarget = e.target;
      var resizeEl = popTarget && popTarget.closest ? popTarget.closest('[class*="Window__resizeHandle__"]') : null;
      if (resizeEl) {
        var dir = extractTguiResizeDir(resizeEl) || 'se';
        e.preventDefault();
        if (typeof e.stopImmediatePropagation === 'function') e.stopImmediatePropagation();
        parent.postMessage({ dmrunNativePopoutResize: dir, generation: window.__dmrunDocument }, '*');
        return;
      }
      var onPopDragZone = !!(popTarget && popTarget.closest && popTarget.closest('.TitleBar__dragZone'));
      var onPopAltDrag = !!e.altKey && !!(popTarget && popTarget.closest && popTarget.closest('.Window__content'));
      if (!onPopDragZone && !onPopAltDrag) return;
      if (!onPopAltDrag && typeof Element === 'function' && popTarget instanceof Element &&
          popTarget.closest('button, input, a, select, textarea, [role="button"], .TitleBar__buttons, .TitleBar__close, .TitleBar__clickable, .TitleBar__statusIcon')) return;
      nativePopoutDragArmed = { pointerId: e.pointerId, x: e.clientX, y: e.clientY };
      return;
    }
    if (pointer !== null || dmrunParentDragging || e.button !== 0 || e.pointerType !== 'mouse') return;
    var target = e.target;
    var onResize = !!target.closest?.('[class*="Window__resizeHandle__"]');
    var onDragZone = onResize || !!target.closest?.('.TitleBar__dragZone, .TguiSay__drag') ||
      (Array.isArray(window.__dmrunBrowserIds) && window.__dmrunBrowserIds.includes('tgui_say') && !!target.closest?.('.window'));
    var onAltDrag = !!e.altKey && !!target.closest?.('.Window__content');
    if (!onDragZone && !onAltDrag) return;
    if (!onResize && !onAltDrag && typeof Element === 'function' && target instanceof Element &&
        target.closest('button, input, a, select, textarea')) return;
    handle = target;
    handle.setPointerCapture(e.pointerId);
    last = e;
    pointer = e.pointerId;
    sawButtons = typeof e.buttons === 'number' && (e.buttons & 1) !== 0;
    hasDragStartClient = typeof e.clientX === 'number' && Number.isFinite(e.clientX) &&
      typeof e.clientY === 'number' && Number.isFinite(e.clientY);
    dragStartClientX = hasDragStartClient ? e.clientX : 0;
    dragStartClientY = hasDragStartClient ? e.clientY : 0;
    resetDragTracking();
    dragRequested = false;
    dmrunDragRequested = false;
    dmrunParentDragging = false;
    dmrunGesture = !!window.__dmrunBrowserIds;
    dmrunDragKind = onResize ? 'resize' : 'move';
    dmrunResizeBox = onResize ? { ...dmrunCommittedBox } : null;
    dmrunClearInFlight();
  }, true);
  document.addEventListener('mousedown', function (e) {
    if (!window.__dmrunNativePopout || e.button !== 0) return;
    var t = e.target;
    if (t && t.closest && t.closest('[class*="Window__resizeHandle__"]')) {
      e.preventDefault();
      if (typeof e.stopImmediatePropagation === 'function') e.stopImmediatePropagation();
      return;
    }
    var onAltDrag = !!e.altKey && !!(t && t.closest && t.closest('.Window__content'));
    var onDragZone = !!(t && t.closest && t.closest('.TitleBar__dragZone')) &&
        !(typeof Element === 'function' && t instanceof Element &&
          t.closest('button, input, a, select, textarea, [role="button"], .TitleBar__buttons, .TitleBar__close, .TitleBar__clickable, .TitleBar__statusIcon'));
    if (onDragZone || onAltDrag) {
      // Prevent TGUI's JS drag loop from spamming winset(pos) while the OS natively drags the window.
      if (typeof e.stopImmediatePropagation === 'function') e.stopImmediatePropagation();
    }
  }, true);
  document.addEventListener('pointermove', function (e) {
    if (nativePopoutDragArmed && e.pointerId === nativePopoutDragArmed.pointerId) {
      if (typeof e.buttons === 'number' && (e.buttons & 1) === 0) {
        nativePopoutDragArmed = null;
        return;
      }
      if (Math.hypot(e.clientX - nativePopoutDragArmed.x, e.clientY - nativePopoutDragArmed.y) >= 4) {
        nativePopoutDragArmed = null;
        parent.postMessage({ dmrunNativePopoutDrag: true, generation: window.__dmrunDocument }, '*');
      }
      return;
    }
    if (pointer !== e.pointerId) return;
    if (dmrunParentDragging || dragRequested) {
      if (sawButtons && typeof e.buttons === 'number' && (e.buttons & 1) === 0) {
        if (dmrunParentDragging) {
          parent.postMessage({ dmrunDragCancel: { notify: true }, generation: window.__dmrunDocument }, '*');
        } else {
          finished(e);
        }
        return;
      }
      if (typeof e.stopImmediatePropagation === 'function') e.stopImmediatePropagation();
      last = e;
      forwardParentDragMove(e);
      return;
    }
    if (sawButtons && typeof e.buttons === 'number' && (e.buttons & 1) === 0) { finished(e); return; }
    last = e;
    if (dmrunDragKind === 'move' && !dragRequested && hasDragStartClient &&
        typeof e.clientX === 'number' && Number.isFinite(e.clientX) &&
        typeof e.clientY === 'number' && Number.isFinite(e.clientY) &&
        Math.hypot(e.clientX - dragStartClientX, e.clientY - dragStartClientY) >= 3) {
      requestParentDrag(e);
    }
  }, true);
  function onPointerLeave(e) {
    if (dmrunParentDragging || pointer === null || dmrunDragKind !== 'move' || dragRequested || !hasDragStartClient) return;
    if (e.pointerId !== undefined && e.pointerId !== pointer) return;
    if (typeof e.buttons !== 'number' || (e.buttons & 1) === 0) return;
    requestParentDrag(e);
  }
  document.addEventListener('pointerleave', onPointerLeave);
  window.addEventListener('pointerleave', onPointerLeave);
  document.addEventListener('mousemove', function (e) {
    if (dmrunParentDragging || dragRequested) {
      if (typeof e.stopImmediatePropagation === 'function') e.stopImmediatePropagation();
      if (dmrunParentDragging && e.isTrusted && sawButtons && typeof e.buttons === 'number' && (e.buttons & 1) === 0) {
        parent.postMessage({ dmrunDragCancel: { notify: true }, generation: window.__dmrunDocument }, '*');
      }
      return;
    }
    if (pointer !== null && sawButtons && typeof e.buttons === 'number' && (e.buttons & 1) === 0) {
      finished({ type: 'blur' });
      return;
    }
    if (pointer !== null && e.isTrusted && dmrunDragKind === 'move' && dmrunInFlight &&
        typeof e.stopImmediatePropagation === 'function') {
      e.stopImmediatePropagation();
    }
  }, true);
  document.addEventListener('mouseup', function (e) {
    if (dmrunParentDragging && !e.__dmrunUseCommittedScreen &&
        typeof e.stopImmediatePropagation === 'function') {
      e.stopImmediatePropagation();
    }
  }, true);
  function finished(e) {
    if (nativePopoutDragArmed && (e.type === 'blur' || e.type === 'pointercancel' || e.pointerId === undefined || e.pointerId === nativePopoutDragArmed.pointerId)) {
      nativePopoutDragArmed = null;
    }
    if (dmrunParentDragging) {
      if (e.type === 'pointerup' && (e.pointerId === undefined || e.pointerId === pointer)) {
        var cancelPayload = { notify: true };
        if (hasDragStartClient && typeof e.clientX === 'number' && Number.isFinite(e.clientX) &&
            typeof e.clientY === 'number' && Number.isFinite(e.clientY)) {
          cancelPayload.dx = Math.round(e.clientX - dragStartClientX);
          cancelPayload.dy = Math.round(e.clientY - dragStartClientY);
        }
        parent.postMessage({ dmrunDragCancel: cancelPayload, generation: window.__dmrunDocument }, '*');
      }
      return;
    }
    if (pointer === null || (e.type !== 'blur' && e.type !== 'mousemove' && pointer !== e.pointerId)) return;
    if (dragRequested) {
      parent.postMessage({ dmrunDragCancel: { notify: false }, generation: window.__dmrunDocument }, '*');
    }
    var cancelled = e.type !== 'pointerup';
    var captured = pointer;
    pointer = null;
    dragRequested = false;
    dmrunDragRequested = false;
    hasDragStartClient = false;
    resetDragTracking();
    dmrunDragKind = '';
    dmrunResizeBox = null;
    dmrunClearInFlight();
    if (handle && typeof handle.hasPointerCapture === 'function' && handle.hasPointerCapture(captured)) {
      handle.releasePointerCapture(captured);
    }
    if (cancelled && last) document.dispatchEvent(new MouseEvent('mouseup', {
      bubbles: true, screenX: last.screenX, screenY: last.screenY, clientX: last.clientX, clientY: last.clientY
    }));
    handle = last = null;
    // The compatibility mouseup follows pointerup. Let TGUI flush its last
    // bounds and write its saved geometry before resuming storage reads.
    scheduleGestureClear();
  }
  document.addEventListener('pointerup', finished, true);
  document.addEventListener('pointercancel', finished, true);
  window.addEventListener('blur', finished);
  document.addEventListener('visibilitychange', function () {
    if (document.hidden) finished({ type: 'blur' });
  });
})();
// Report the unobstructed TGUI titlebar text span to the parent host so it can
// mount a parent-owned transparent drag strip for live, zero-feedback-loop dragging.
var dmrunDragZoneTracker = (function () {
  var isTguiSay = Array.isArray(window.__dmrunBrowserIds) && window.__dmrunBrowserIds.includes('tgui_say');
  if (!window.__dmrunTgui || !window.__dmrunBrowserIds || window.__dmrunPopout || isTguiSay || typeof document.querySelector !== 'function') {
    return { schedule: function () {}, sync: function () {} };
  }
  var lastKey = '__init__';
  var pending = false;
  var BLOCK_SELECTOR = 'button, input, a, select, textarea, [role="button"], .TitleBar__buttons, .TitleBar__close, .TitleBar__statusIcon, .Modal, .Dropdown__menu, [class*="Window__resizeHandle__"]';
  var RIGHT_CTRL_SELECTOR = '.TitleBar__close, .TitleBar__buttons, .TitleBar__minimize, .TitleBar__KitchenSink, .TitleBar__clickable, [class*="TitleBar__"] button';
  function measure() {
    var titleEl = document.querySelector('.TitleBar__title');
    if (!titleEl || typeof titleEl.closest !== 'function' || typeof titleEl.getBoundingClientRect !== 'function') return null;
    var titleBar = titleEl.closest('.TitleBar');
    var dragZone = titleBar && typeof titleBar.querySelector === 'function' ? titleBar.querySelector('.TitleBar__dragZone') : null;
    if (!dragZone || typeof dragZone.getBoundingClientRect !== 'function') return null;
    if (typeof titleEl.querySelector === 'function' && titleEl.querySelector('button, input, a, select, textarea, [role="button"]')) return null;
    var tRect = titleEl.getBoundingClientRect();
    var dRect = dragZone.getBoundingClientRect();
    var maxW = (Number.isFinite(window.innerWidth) && window.innerWidth > 0 ? window.innerWidth : 0) ||
      (document.documentElement && document.documentElement.clientWidth) || dRect.right;
    var maxH = (Number.isFinite(window.innerHeight) && window.innerHeight > 0 ? window.innerHeight : 0) ||
      (document.documentElement && document.documentElement.clientHeight) || dRect.bottom;
    var left = Math.max(0, Math.max(dRect.left, tRect.left));
    var right = Math.min(maxW > 0 ? maxW : dRect.right, Math.min(dRect.right, tRect.right));
    var top = Math.max(0, dRect.top);
    var bottom = Math.min(maxH > 0 ? maxH : dRect.bottom, dRect.bottom);
    var x = Math.ceil(left);
    var y = Math.ceil(top);
    var w = Math.floor(right) - x;
    var h = Math.floor(bottom) - y;
    if (!Number.isFinite(w) || !Number.isFinite(h) || w < 24 || h < 14) return null;
    if (typeof document.elementFromPoint === 'function' &&
        document.querySelector('.Modal, .Dropdown__menu')) {
      var midX = x + w * 0.5;
      var midY = y + h * 0.5;
      var pts = [
        [x + 4, midY],
        [x + w * 0.25, midY],
        [midX, midY],
        [x + w * 0.75, midY],
        [x + w - 4, midY],
        [midX, y + 3],
        [midX, y + h - 3],
      ];
      for (var i = 0; i < pts.length; i++) {
        var hit = document.elementFromPoint(pts[i][0], pts[i][1]);
        if (!hit) return null;
        if (hit !== dragZone && !dragZone.contains(hit) && hit !== titleEl && !titleEl.contains(hit)) return null;
        if (typeof hit.closest === 'function' && hit.closest(BLOCK_SELECTOR)) return null;
      }
    }
    var rightInset;
    var pillTop;
    if (titleBar && typeof titleBar.getBoundingClientRect === 'function') {
      var tbRect = titleBar.getBoundingClientRect();
      if (Number.isFinite(tbRect.left) && Number.isFinite(tbRect.right) && tbRect.width > 0) {
        // When TGUI applies CSS zoom on document.body (e.g. zoom: 80% at 125% DPI),
        // tbRect.right is narrower than the unzoomed iframe viewport (maxW), while
        // the parent .win-popout-pill positions from the right edge of .win (maxW).
        var hostRight = (Number.isFinite(maxW) && maxW > 0 && maxW >= tbRect.right) ? maxW : tbRect.right;
        var halfX = tbRect.left + tbRect.width * 0.5;
        var minLeft = Infinity;
        if (typeof titleBar.querySelectorAll === 'function') {
          var ctrls = titleBar.querySelectorAll(RIGHT_CTRL_SELECTOR);
          for (var c = 0; c < ctrls.length; c++) {
            var ctrl = ctrls[c];
            if (!ctrl || ctrl.hidden || ctrl === dragZone || ctrl === titleEl ||
                (typeof ctrl.contains === 'function' && ctrl.contains(titleEl)) ||
                typeof ctrl.getBoundingClientRect !== 'function') continue;
            if (typeof getComputedStyle === 'function') {
              var ccs = getComputedStyle(ctrl);
              if (ccs && (ccs.display === 'none' || ccs.visibility === 'hidden')) continue;
            }
            var cr = ctrl.getBoundingClientRect();
            if (!Number.isFinite(cr.left) || !Number.isFinite(cr.width) || cr.width <= 0 || cr.height <= 0) continue;
            if (cr.left >= halfX && cr.left < minLeft) minLeft = cr.left;
          }
        }
        if (Number.isFinite(minLeft)) {
          rightInset = Math.max(0, Math.ceil(hostRight - minLeft));
        } else {
          rightInset = Math.max(0, Math.ceil(hostRight - dRect.right));
        }
        if (Number.isFinite(tbRect.top) && Number.isFinite(tbRect.height) && tbRect.height > 0) {
          pillTop = Math.max(1, Math.round(tbRect.top + (tbRect.height - 24) * 0.5));
        }
      }
    }
    var result = { x: x, y: y, width: w, height: h };
    if (rightInset !== undefined) result.rightInset = rightInset;
    if (pillTop !== undefined) result.pillTop = pillTop;
    return result;
  }
  var observedTitleBar = null;
  var rootMo = null;
  var titleMo = null;
  var resizeObs = null;
  function attachRootObserver() {
    if (typeof MutationObserver !== 'function' || !document.documentElement) return;
    try {
      if (!rootMo) rootMo = new MutationObserver(schedule);
      rootMo.disconnect();
      rootMo.observe(document.documentElement, { childList: true, subtree: true });
    } catch (_) {}
  }
  function attachTitleBar(titleBar) {
    if (observedTitleBar === titleBar) return;
    observedTitleBar = titleBar;
    if (titleMo) { try { titleMo.disconnect(); } catch (_) {} }
    if (resizeObs) { try { resizeObs.disconnect(); } catch (_) {} }
    if (!titleBar) {
      attachRootObserver();
      return;
    }
    if (rootMo) { try { rootMo.disconnect(); } catch (_) {} }
    if (typeof MutationObserver === 'function') {
      try {
        if (!titleMo) titleMo = new MutationObserver(schedule);
        titleMo.observe(titleBar, { childList: true, subtree: true, attributes: true, attributeFilter: ['class', 'style', 'hidden'] });
        if (titleBar.parentElement && titleBar.parentElement !== document.body) titleMo.observe(titleBar.parentElement, { childList: true });
        if (document.body) titleMo.observe(document.body, { childList: true, attributes: true, attributeFilter: ['style'] });
      } catch (_) {}
    }
    if (typeof ResizeObserver === 'function') {
      try {
        if (!resizeObs) resizeObs = new ResizeObserver(schedule);
        resizeObs.observe(titleBar);
      } catch (_) {}
    }
  }
  function sync() {
    pending = false;
    var zone = null;
    try {
      var titleEl = document.querySelector('.TitleBar__title');
      var titleBar = titleEl && typeof titleEl.closest === 'function' ? titleEl.closest('.TitleBar') : null;
      if (titleBar !== observedTitleBar || (observedTitleBar && observedTitleBar.isConnected === false)) {
        attachTitleBar(titleBar && titleBar.isConnected !== false ? titleBar : null);
      }
      zone = measure();
    } catch (_) { zone = null; }
    var key = zone
      ? (zone.x + ',' + zone.y + ',' + zone.width + ',' + zone.height + ',' +
        (zone.rightInset !== undefined ? zone.rightInset : '') + ',' +
        (zone.pillTop !== undefined ? zone.pillTop : ''))
      : 'null';
    if (key === lastKey) return;
    lastKey = key;
    parent.postMessage({ dmrunDragZone: zone, generation: window.__dmrunDocument }, '*');
  }
  function schedule() {
    if (pending) return;
    pending = true;
    if (typeof requestAnimationFrame === 'function') {
      requestAnimationFrame(sync);
    } else if (typeof setTimeout === 'function') {
      setTimeout(sync, 16);
    } else {
      sync();
    }
  }
  attachRootObserver();
  window.addEventListener('resize', schedule);
  document.addEventListener('DOMContentLoaded', schedule);
  window.addEventListener('load', schedule);
  if (typeof setTimeout === 'function') setTimeout(schedule, 50);
  return { schedule: schedule, sync: sync };
})();
// BYOND windows live on the screen; ours live in the page. tgui centers,
// drags and clamps windows with screen coordinates, so the "screen" is the
// page viewport and the window's screen position is its place in the page.
// Window sizes are CSS pixels (no devicePixelRatio scaling).
var dmrunGeometryReply = function (data) { return data.dmrunCallback.value; };
(function () {
  var box = window.__dmrunBox || { x: 0, y: 0, vw: 1280, vh: 720 };
  dmrunCommittedBox = box;
  var sequence = 0, revision = 0;
  var fit = ${fitWindowBounds.toString()};
  var parseGeometry = ${browserGeometry.toString()};
  var fitLocally = window.__dmrunTgui && window.__dmrunBrowserIds;
  var sampledBox;
  var sampledReads = new Map();
  if (fitLocally) {
    dmrunGeometryRequest = function (url) {
      var reading = url.startsWith('byond://winget?');
      if (!reading && !url.startsWith('byond://winset?')) return;
      var p = new URLSearchParams(url.slice(15).replace(/;/g, '&'));
      var id = (p.get('id') || '').toLowerCase();
      if (!window.__dmrunBrowserIds.includes(id)) return;
      if (reading) {
        // Keep TGUI screenOffset at [0, 0] regardless of frame/async timing
        // so setupDrag never introduces a phantom window-position jump.
        if (p.get('property') === 'pos' && p.has('callback')) {
          var currentBox = sampledBox || box;
          sampledReads.set(p.get('callback'), { x: Math.round(currentBox.x), y: Math.round(currentBox.y) });
        }
        return;
      }
      var change = parseGeometry({ pos: p.get('pos'), size: p.get('size') });
      if (!Object.keys(change).length) return;
      var prevX = Math.round(box.x), prevY = Math.round(box.y);
      var requested = { x: box.x, y: box.y, width: box.requestedWidth, height: box.requestedHeight, ...change };
      var fitted = fit(requested, { width: box.vw, height: box.vh, top: box.top });
      box = { ...box, ...fitted, requestedWidth: requested.width, requestedHeight: requested.height };
      var nextSeq = ++sequence;
      if (dmrunDragKind === 'move' && (Math.round(box.x) !== prevX || Math.round(box.y) !== prevY)) {
        dmrunInFlight = true;
        dmrunInFlightSeq = nextSeq;
        if (dmrunInFlightTimer && typeof clearTimeout === 'function') clearTimeout(dmrunInFlightTimer);
        dmrunInFlightTimer = typeof setTimeout === 'function' ? setTimeout(function () {
          if (dmrunInFlight && dmrunInFlightSeq === nextSeq) dmrunClearInFlight();
        }, 120) : 0;
      }
      return nextSeq;
    };
    dmrunGeometryReply = function (data) {
      var value = data.dmrunCallback.value;
      var name = data.dmrunCallback.name;
      if (sampledReads.has(name)) {
        var pos = sampledReads.get(name);
        sampledReads.delete(name);
        return { ...value, pos };
      }
      if (typeof data.geometrySequence !== 'number' || data.geometrySequence >= sequence) return value;
      // A later local move may already have overtaken this reply.
      return {
        ...value,
        ...(value.pos && { pos: { x: Math.round(box.x), y: Math.round(box.y) } }),
        ...(value.size && { size: { x: Math.round(box.width), y: Math.round(box.height) } })
      };
    };
  }
  window.addEventListener('message', function (e) {
    if (e.source !== parent || e.data?.generation !== window.__dmrunDocument) return;
    if (e.data.dmrunSyncSubmaps) {
      dmrunSubMapTracker.schedule();
      dmrunDragZoneTracker.schedule();
      return;
    }
    if (e.data.dmrunDragEnd) {
      if (typeof e.data.geometryRevision === 'number' && e.data.geometryRevision > revision) {
        revision = e.data.geometryRevision;
      }
      if (typeof e.data.geometrySequence === 'number' && e.data.geometrySequence > sequence) {
        sequence = e.data.geometrySequence;
      }
      if (e.data.dmrunBox) box = e.data.dmrunBox;
      dmrunCommittedBox = e.data.dmrunBoxCommitted || box;
      if (typeof dmrunOnParentDragEnd === 'function') dmrunOnParentDragEnd(e.data.dmrunDragEnd);
      dmrunSubMapTracker.schedule();
      dmrunDragZoneTracker.schedule();
      return;
    }
    if (e.data.dmrunBoxCommitted) {
      if (typeof e.data.geometrySequence !== 'number' || e.data.geometrySequence >= sequence) {
        dmrunCommittedBox = e.data.dmrunBoxCommitted;
      }
      if (dmrunInFlight && typeof e.data.geometrySequence === 'number' && e.data.geometrySequence >= dmrunInFlightSeq) {
        dmrunClearInFlight();
      }
      dmrunSubMapTracker.schedule();
      dmrunDragZoneTracker.schedule();
      return;
    }
    if (!e.data.dmrunBox) return;
    if (dmrunGesture && e.data.geometrySequence <= sequence) return;
    if (e.data.geometrySequence < sequence || e.data.geometryRevision <= revision) return;
    revision = e.data.geometryRevision;
    box = e.data.dmrunBox;
    if (!dmrunGesture) dmrunCommittedBox = box;
    dmrunSubMapTracker.schedule();
    dmrunDragZoneTracker.schedule();
  });
  function getter(target, name, read) {
    try { Object.defineProperty(target, name, { get: read, configurable: true }); } catch (_) {}
  }
  if (fitLocally && typeof MouseEvent === 'function' && MouseEvent.prototype) {
    var nativeScreenX = dmrunNativeScreenXDesc;
    var nativeScreenY = dmrunNativeScreenYDesc;
    getter(MouseEvent.prototype, 'screenX', function () {
      if ((this?.isTrusted || this?.__dmrunUseCommittedScreen) &&
          typeof this.clientX === 'number' && Number.isFinite(this.clientX)) {
        var origin = dmrunDragKind === 'resize' && dmrunResizeBox ? dmrunResizeBox : dmrunCommittedBox;
        return Math.round(origin.x + this.clientX);
      }
      return nativeScreenX && typeof nativeScreenX.get === 'function' ? nativeScreenX.get.call(this) : 0;
    });
    getter(MouseEvent.prototype, 'screenY', function () {
      if ((this?.isTrusted || this?.__dmrunUseCommittedScreen) &&
          typeof this.clientY === 'number' && Number.isFinite(this.clientY)) {
        var origin = dmrunDragKind === 'resize' && dmrunResizeBox ? dmrunResizeBox : dmrunCommittedBox;
        return Math.round(origin.y + this.clientY);
      }
      return nativeScreenY && typeof nativeScreenY.get === 'function' ? nativeScreenY.get.call(this) : 0;
    });
  }
  getter(window, 'screenLeft', function () {
    if (fitLocally && !dmrunGesture) {
      if (!sampledBox) queueMicrotask(function () { sampledBox = undefined; });
      sampledBox = box;
    }
    return Math.round(box.x);
  });
  getter(window, 'screenX', function () { return Math.round(box.x); });
  getter(window, 'screenTop', function () { return Math.round(box.y); });
  getter(window, 'screenY', function () { return Math.round(box.y); });
  if (fitLocally) {
    getter(window, 'innerWidth', function () { return Math.round(box.width); });
    getter(window, 'innerHeight', function () { return Math.round(box.height); });
  }
  getter(window, 'devicePixelRatio', function () { return 1; });
  getter(screen, 'availTop', function () { return box.top || 0; });
  getter(screen, 'availWidth', function () { return box.vw; });
  getter(screen, 'width', function () { return box.vw; });
  getter(screen, 'availHeight', function () { return Math.max(0, box.vh - (box.top || 0)); });
  getter(screen, 'height', function () { return box.vh; });
})();
// Window console output and errors show up in the page's console (debugging).
['log', 'warn', 'error'].forEach(function (k) {
  var orig = console[k];
  console[k] = function () {
    try {
      parent.postMessage({ dmrunLog: { level: k, text: Array.prototype.map.call(arguments, function (a) {
        if (a instanceof Error) return a.stack || String(a);
        try { return typeof a === 'string' ? a : JSON.stringify(a); } catch (_) { return String(a); }
      }).join(' ').slice(0, 2000) } }, '*');
    } catch (_) {}
    return orig.apply(console, arguments);
  };
});
var dmrunExecutingScript = '';
function dmrunReportError(message, filename, lineno, colno, error, scriptUrl) {
  var stack = error && typeof error.stack === 'string' ? error.stack : '';
  var stackUrl = (stack.match(/https?:\\/\\/[^\\s)]+/) || [''])[0].replace(/:\\d+:\\d+$/, '');
  var source = filename || scriptUrl || stackUrl;
  var text = String(message) + (source ? ' @' + source + ':' + lineno + ':' + colno : '') + (stack ? '\\n' + stack : '');
  parent.postMessage({ dmrunLog: {
    level: 'error', text: text, message: String(message), filename: filename,
    lineno: lineno, colno: colno, stack: stack, scriptUrl: scriptUrl || source
  }, generation: window.__dmrunDocument }, '*');
}
window.addEventListener('error', function (e) {
  var target = e.target;
  if (target && target.tagName === 'SCRIPT') {
    dmrunReportError('Failed to load script', '', 0, 0, null, target.src);
  } else if (typeof e.message === 'string') {
    dmrunReportError(e.message, e.filename, e.lineno, e.colno, e.error, dmrunExecutingScript);
  }
}, true);
window.addEventListener('unhandledrejection', function (e) {
  var r = e.reason;
  dmrunReportError('unhandled rejection: ' + String(r && r.message || r),
    r && (r.fileName || r.sourceURL) || '', r && r.lineNumber || 0, r && r.columnNumber || 0, r);
});
// Rewrite navigation in external classic scripts. Queue deferred loads
// separately so later ordinary scripts and native deferred scripts can
// initialize their dependencies first.
var dmrunScripts = Promise.resolve();
var dmrunDocumentReady;
var dmrunEnqueueOrInvokeOutput;
var dmrunFlushOutputQueue;
(function () {
  var rewrite = ${REWRITE_NAVIGATION};
  var deferred = [];
  var deferredFlushed = false;
  var readyPending = false;
  var readySent = false;
  var pendingScripts = 0;
  var domReady = document.readyState === 'interactive' || document.readyState === 'complete';
  var loadFired = document.readyState === 'complete';
  var pageLoaded = loadFired;
  var outputQueue = [];
  var flushingOutput = false;
  var MAX_OUTPUT_QUEUE = 512;

  function isValidOutputPath(path) {
    if (typeof path !== 'string' || !path) return false;
    var parts = path.split('.');
    for (var i = 0; i < parts.length; i++) {
      var part = parts[i];
      if (!part || part === '__proto__' || part === 'constructor' || part === 'prototype') return false;
    }
    return true;
  }

  function invokeOutput(o) {
    var resolved = dmrunResolveOutput(window, o.func);
    if (!resolved) return false;
    if (o.func === 'update') {
      var t = /%22type%22%3a%22([^%]+)%22/i.exec(o.text);
      if (t) { var k = decodeURIComponent(t[1]); window.__dmrunSeen[k] = (window.__dmrunSeen[k] || 0) + 1;
        if (window.__dmrunSeen[k] <= 2) console.log('update ' + k); }
    }
    var args = (o.single ? [String(o.text)] : String(o.text).split('&')).map(function (p) {
      try { return decodeURIComponent(o.single ? p : p.replace(/\\+/g, ' ')); } catch (_) { return p; }
    });
    if (o.func === 'update') args[0] = dmrunNormalizeTguiChat(args[0]);
    Reflect.apply(resolved.callback, resolved.receiver, args);
    return true;
  }

  function pushOutput(o) {
    if (outputQueue.length >= MAX_OUTPUT_QUEUE) {
      outputQueue.shift();
    }
    outputQueue.push(o);
  }

  function isPageLoading() {
    var rs = document.readyState;
    if (rs === 'interactive' || rs === 'complete') domReady = true;
    if (rs === 'complete') loadFired = true;
    if (pendingScripts > 0) return true;
    if (!deferredFlushed && deferred.length > 0) return true;
    if (rs === 'loading' && !document.body) return true;
    if (loadFired && deferredFlushed) pageLoaded = true;
    return false;
  }

  dmrunFlushOutputQueue = function (finalFlush) {
    if (flushingOutput || !outputQueue.length) return;
    if (!finalFlush && isPageLoading()) return;
    flushingOutput = true;
    try {
      while (outputQueue.length && (finalFlush || !isPageLoading())) {
        var batch = outputQueue.splice(0);
        var deferRest = false;
        for (var i = 0; i < batch.length; i++) {
          var item = batch[i];
          if (deferRest) {
            pushOutput(item);
            continue;
          }
          var handled = false;
          try {
            handled = invokeOutput(item);
          } catch (err) {
            handled = true;
            dmrunReportError(err && err.message || String(err), '', 0, 0, err);
          }
          if (!handled && !finalFlush && !pageLoaded && document.readyState !== undefined) {
            deferRest = true;
            pushOutput(item);
          }
        }
        if (deferRest) break;
      }
    } finally {
      flushingOutput = false;
    }
  };

  dmrunEnqueueOrInvokeOutput = function (o) {
    if (!o || !isValidOutputPath(o.func)) return;
    if (flushingOutput || isPageLoading() || outputQueue.length > 0) {
      pushOutput(o);
      if (!flushingOutput && !isPageLoading()) dmrunFlushOutputQueue(pageLoaded);
      return;
    }
    if (!invokeOutput(o) && !pageLoaded && document.readyState !== undefined) {
      pushOutput(o);
    }
  };

  dmrunDocumentReady = function () {
    if (readySent) {
      if (loadFired && pendingScripts === 0) {
        pageLoaded = true;
        dmrunFlushOutputQueue(true);
      }
      return;
    }
    if (!deferredFlushed) {
      readyPending = true;
      return;
    }
    var current = dmrunScripts;
    current.then(function () {
      if (dmrunScripts !== current) return dmrunDocumentReady();
      if (loadFired) pageLoaded = true;
      dmrunFlushOutputQueue(pageLoaded);
      if (readySent) return;
      readySent = true;
      parent.postMessage({ dmrunDocumentLoaded: window.__dmrunDocument }, '*');
    });
  };
  window.__dmrunFlushDeferred = function () {
    domReady = true;
    if (!deferredFlushed) {
      deferredFlushed = true;
      for (var load of deferred.splice(0)) load();
    }
    if (pendingScripts === 0) {
      dmrunFlushOutputQueue(pageLoaded);
    }
    if (readyPending) {
      readyPending = false;
      dmrunDocumentReady();
    }
  };
  if (document.readyState === 'interactive' || document.readyState === 'complete') {
    Promise.resolve().then(window.__dmrunFlushDeferred);
  } else {
    document.addEventListener('DOMContentLoaded', window.__dmrunFlushDeferred, { once: true });
  }
  window.addEventListener('load', function () {
    domReady = true;
    loadFired = true;
    window.__dmrunFlushDeferred();
    if (pendingScripts === 0) {
      pageLoaded = true;
      dmrunFlushOutputQueue(true);
    }
    dmrunDocumentReady();
  }, { once: true });
  window.__dmrunLoadScript = function (src, charset, defer) {
    var url = new URL(src, document.baseURI).href;
    if (defer && !deferredFlushed) {
      deferred.push(function () { window.__dmrunLoadScript(url, charset); });
      return;
    }
    pendingScripts++;
    dmrunScripts = dmrunScripts.then(async function () {
      var source;
      try {
        var response = await fetch(url, { credentials: 'omit' });
        if (!response.ok) throw new Error('HTTP ' + response.status);
        source = await response.text();
      } catch (error) {
        dmrunReportError('Could not read script for navigation rewriting: ' + error.message, '', 0, 0, error, url);
      }
      var script = document.createElement('script');
      if (charset) script.charset = charset;
      if (source !== undefined) {
        script.text = rewrite(source) + '\\n//# sourceURL=' + url;
        dmrunExecutingScript = url;
        try { document.head.append(script); }
        finally { dmrunExecutingScript = ''; script.remove(); }
      } else {
        // A CDN may allow ordinary classic scripts but deny CORS reads.
        await new Promise(function (resolve) {
          script.onload = script.onerror = resolve;
          script.src = url;
          document.head.append(script);
        });
      }
    }).catch(function (error) {
      dmrunReportError(error.message || String(error), '', 0, 0, error, url);
    }).then(function () {
      pendingScripts = Math.max(0, pendingScripts - 1);
      if (pendingScripts === 0) {
        if (loadFired) pageLoaded = true;
        dmrunFlushOutputQueue(pageLoaded);
      }
    });
  };
})();
// A game can open a window before publishing its images via browse_rsc().
// Give a failed local image a bounded chance to arrive without reloading the
// window or rerunning its scripts.
(function () {
  var retries = new WeakMap();
  var normalizeRetryUrl = ${normalizeCacheImageUrl.toString()};
  document.addEventListener('error', function (e) {
    var img = e.target;
    if (!(img instanceof HTMLImageElement) || !img.src || img.srcset ||
        (img.parentElement && img.parentElement.tagName === 'PICTURE')) return;
    var canonical = normalizeRetryUrl(img.src);
    if (!canonical) return;
    var url, base;
    try { url = new URL(canonical); base = new URL(document.baseURI); } catch (_) { return; }
    if (url.origin !== base.origin || !/\\/cache(?:\\/|$)/.test(base.pathname) ||
        !url.pathname.startsWith(base.pathname)) return;
    var previous = retries.get(img);
    var attempt = previous && previous.canonical === canonical ? previous.attempt + 1 : 1;
    if (attempt > 6) return;
    if (previous && previous.timer && typeof clearTimeout === 'function') clearTimeout(previous.timer);
    url.searchParams.set('__dmrun_retry', String(attempt));
    var nextHref = url.href;
    var entry = { canonical: canonical, attempt: attempt, timer: 0 };
    retries.set(img, entry);
    entry.timer = setTimeout(function () {
      entry.timer = 0;
      if (img.isConnected && !img.naturalWidth && normalizeRetryUrl(img.src) === canonical) img.src = nextHref;
    }, 150 * Math.pow(2, attempt - 1));
  }, true);
})();
// Count update() calls per message type (debugging).
window.__dmrunSeen = {};
// BYOND's per-server browser storage, kept by the parent page (this frame has
// an opaque origin and no storage of its own).
(function () {
  var seq = 0, waiting = {};
  var ask = function (op, key, value) {
    var id = ++seq;
    var send = function () {
      parent.postMessage({ dmrunStorage: { id: id, op: op, key: key, value: value }, generation: window.__dmrunDocument }, '*');
    };
    return new Promise(function (resolve) {
      waiting[id] = function (reply) {
        if (op === 'get' && dmrunGesture) dmrunAfterGesture.push(send);
        else { delete waiting[id]; resolve(reply); }
      };
      if (op === 'get' && dmrunGesture) dmrunAfterGesture.push(send);
      else send();
    });
  };
  window.addEventListener('message', function (e) {
    var r = e.source === parent && e.data?.generation === window.__dmrunDocument && e.data.dmrunStorageReply;
    if (r && waiting[r.id]) waiting[r.id](r.value);
  });
  window.hubStorage = {
    getItem: function (k) { return ask('get', k); },
    setItem: function (k, v) { return ask('set', k, String(v)); },
    removeItem: function (k) { return ask('remove', k); },
    clear: function () { return ask('clear'); },
  };
  // Session-scoped domainStorage fallback when the host/WebView does not
  // provide one (e.g. opaque srcdoc frames), kept independent of hubStorage
  // and localStorage so existing fallbacks keep working.
  var hasDomainStorage = false;
  try { hasDomainStorage = !!window.domainStorage; } catch (_) {}
  if (!hasDomainStorage) {
    var domainStore = new Map();
    var domainStorageFallback = {
      get length() { return domainStore.size; },
      key: function (index) {
        var i = Number(index);
        if (!Number.isInteger(i) || i < 0 || i >= domainStore.size) return Promise.resolve(null);
        var idx = 0;
        for (var k of domainStore.keys()) {
          if (idx++ === i) return Promise.resolve(k);
        }
        return Promise.resolve(null);
      },
      getItem: function (k) {
        var key = String(k);
        return Promise.resolve(domainStore.has(key) ? domainStore.get(key) : null);
      },
      setItem: function (k, v) {
        domainStore.set(String(k), String(v));
        return Promise.resolve();
      },
      removeItem: function (k) {
        domainStore.delete(String(k));
        return Promise.resolve();
      },
      clear: function () {
        domainStore.clear();
        return Promise.resolve();
      },
    };
    try {
      Object.defineProperty(window, 'domainStorage', {
        configurable: true,
        enumerable: true,
        writable: true,
        value: domainStorageFallback,
      });
    } catch (_) {
      window.domainStorage = domainStorageFallback;
    }
  }
  // Bridge local /dmrun-storage-iframe requests straight to window.hubStorage so
  // modern TGUI's iframe storage initializes instantly without external CDNs or
  // the red "Chat storage problem" fallback warning.
  window.addEventListener('message', function (e) {
    var d = e.data;
    if (!d || typeof d !== 'object' || !d.__dmrunStorageReq || !e.source || e.source === window || e.source === parent) return;
    // Consume bridge requests before TGUI's IFrameIndexedDbBackend listeners run
    // (defense-in-depth even if an older cached /dmrun-storage-iframe sends 'key').
    if (typeof e.stopImmediatePropagation === 'function') e.stopImmediatePropagation();
    var op = d.op || d.type;
    var key = typeof d.storageKey === 'string' ? d.storageKey : d.key;
    var hasVal = Object.prototype.hasOwnProperty.call(d, 'storageValue');
    var val = hasVal ? d.storageValue : d.value;
    var reply = function (replyVal) {
      try { e.source.postMessage({ __dmrunStorageReply: true, id: d.id, value: replyVal }, '*'); } catch (_) {}
    };
    try {
      if (op === 'get' && typeof key === 'string') {
        Promise.resolve(window.hubStorage.getItem(key)).then(function (raw) {
          if (typeof raw !== 'string') { reply(undefined); return; }
          try { reply(JSON.parse(raw)); } catch (_) { reply(undefined); }
        }, function () { reply(undefined); });
      } else if (op === 'set' && typeof key === 'string') {
        if (key !== 'byondstorage-migrated') {
          if (val === undefined) window.hubStorage.removeItem(key);
          else window.hubStorage.setItem(key, JSON.stringify(val));
        }
      } else if (op === 'remove' && typeof key === 'string') {
        window.hubStorage.removeItem(key);
      } else if (op === 'clear') {
        window.hubStorage.clear();
      }
    } catch (_) {
      if (op === 'get') reply(undefined);
    }
  });
})();
// A BYOND browser can issue a one-way Topic using a query-only XHR as well as
// an anchor. Scoped cache reads can precede the first publication.
(function () {
  var topics = new WeakMap(), cacheReads = new WeakSet();
  var proto = XMLHttpRequest.prototype, open = proto.open, send = proto.send;
  var status = Object.getOwnPropertyDescriptor(proto, 'status');
  function cacheMiss(request) { return cacheReads.has(request) && status.get.call(request) === 204; }
  function exposeCacheMiss(property, missing) {
    var descriptor = Object.getOwnPropertyDescriptor(proto, property);
    Object.defineProperty(proto, property, {
      configurable: descriptor.configurable, enumerable: descriptor.enumerable,
      get: function () { return cacheMiss(this) ? missing : descriptor.get.call(this); }
    });
  }
  exposeCacheMiss('status', 404);
  exposeCacheMiss('statusText', 'Not Found');
  proto.open = function (method, url) {
    var args = Array.prototype.slice.call(arguments);
    var href = String(url).replace(/^byond:\\/\\//i, '');
    topics.delete(this);
    cacheReads.delete(this);
    if (String(method).toUpperCase() === 'GET' && /^\\?(?:action|src|tgui|asset_cache_preload_data)=/i.test(href)) {
      topics.set(this, href);
      args[1] = 'data:text/plain,';
    } else if (String(method).toUpperCase() === 'GET') {
      try {
        var base = new URL(document.baseURI), file = new URL(String(url), base);
        if (/\\/cache\\/[^/]+\\/$/.test(base.pathname) && file.origin === base.origin &&
            file.pathname.startsWith(base.pathname) && file.pathname !== base.pathname) {
          cacheReads.add(this);
          file.search += (file.search ? '&' : '?') + '__dmrun_cache_xhr=1';
          args[1] = file.href;
        }
      } catch (_) {} // Let native XHR handle invalid URLs.
    }
    return open.apply(this, args);
  };
  proto.send = function () {
    var href = topics.get(this);
    var result = send.apply(this, arguments);
    if (href) {
      topics.delete(this);
      parent.postMessage({ dmrunTopic: href, generation: window.__dmrunDocument }, '*');
    }
    return result;
  };
})();
function bridgeUrl(url) {
  var u = String(url).trim();
  if (/^byond:\\/\\//i.test(u)) return 'byond://' + u.slice(8);
  return u.startsWith('?') ? u : '';
}
function forwardByondUrl(url) {
  var u = bridgeUrl(url);
  if (u.indexOf('byond://') === 0) {
    window.cef_to_byond(u);
    return true;
  }
  if (u.indexOf('?') === 0) {
    parent.postMessage({ dmrunTopic: u, generation: window.__dmrunDocument }, '*');
    return true;
  }
  return false;
}
window.__dmrunLocation = {
  set href(url) { if (!forwardByondUrl(url)) location.href = url; },
  assign: function (url) { if (!forwardByondUrl(url)) location.assign(url); },
  replace: function (url) { if (!forwardByondUrl(url)) location.replace(url); }
};
(function () {
  var origOpen = window.open;
  window.open = function (url) {
    if (url !== undefined && forwardByondUrl(url)) return null;
    return origOpen ? origOpen.apply(window, arguments) : null;
  };
  if (window.navigation && typeof window.navigation.addEventListener === 'function') {
    window.navigation.addEventListener('navigate', function (e) {
      var dest = e && e.destination && e.destination.url ? String(e.destination.url) : '';
      var route = bridgeUrl(dest);
      if (!route && dest) {
        var target = new URL(dest, document.baseURI);
        var base = new URL(document.baseURI);
        if ((target.origin === base.origin && target.pathname === base.pathname || target.href.startsWith('about:srcdoc?')) &&
            /^\\?(?:action|src|tgui|asset_cache_preload_data)=/i.test(target.search)) route = target.search;
      }
      if (route && e.cancelable) {
        e.preventDefault();
        forwardByondUrl(route);
      }
    });
  }
  function wrapRunByond() {
    var fn = window.runByond;
    if (typeof fn !== 'function' || fn.__dmrunWrapped) return;
    var wrapped = function (uri) {
      if (uri !== undefined && forwardByondUrl(uri)) return;
      return fn.apply(this, arguments);
    };
    wrapped.__dmrunWrapped = true;
    window.runByond = wrapped;
  }
  document.addEventListener('DOMContentLoaded', wrapRunByond);
  window.addEventListener('load', wrapRunByond);
})();
function byondFormAction(form, submitter) {
  if (!form || typeof form.getAttribute !== 'function') return '';
  var override = submitter && submitter.getAttribute('formaction');
  return bridgeUrl(override ?? form.getAttribute('action') ?? '');
}
function forwardByondForm(form, submitter) {
  var action = byondFormAction(form, submitter);
  if (!action) return false;
  var params = new URLSearchParams();
  var formKeys = new Set();
  if (typeof FormData !== 'undefined') {
    var data = submitter ? new FormData(form, submitter) : new FormData(form);
    data.forEach(function (val, key) {
      if (typeof val === 'string') {
        params.append(key, val);
        formKeys.add(key);
      }
    });
  }
  var extra = params.toString();
  var hashIdx = action.indexOf('#');
  var hash = hashIdx >= 0 ? action.slice(hashIdx) : '';
  var baseAction = hashIdx >= 0 ? action.slice(0, hashIdx) : action;
  var qIdx = baseAction.indexOf('?');
  if (qIdx >= 0 && formKeys.size > 0) {
    var parts = baseAction.slice(qIdx + 1).split(/[&;]/);
    var kept = [];
    var stripped = false;
    for (var i = 0; i < parts.length; i++) {
      var part = parts[i];
      if (!part) continue;
      var eq = part.indexOf('=');
      var rawKey = eq < 0 ? part : part.slice(0, eq);
      var key = rawKey;
      try { key = decodeURIComponent(rawKey.split('+').join(' ')); } catch (_) {}
      if (formKeys.has(key)) {
        stripped = true;
        continue;
      }
      kept.push(part);
    }
    if (stripped) baseAction = baseAction.slice(0, qIdx + 1) + kept.join('&');
  }
  var sep = baseAction.indexOf('?') < 0 ? '?' : (baseAction.slice(-1) === '?' || baseAction.slice(-1) === '&' || baseAction.slice(-1) === ';' ? '' : '&');
  return forwardByondUrl((extra ? baseAction + sep + extra : baseAction) + hash);
}
// Sandboxed forms can be blocked before the browser fires a submit event.
// Handle BYOND submit buttons and requestSubmit without enabling native forms.
var dmrunSyntheticSubmits = new WeakSet();
function requestByondSubmit(form, submitter) {
  if (!byondFormAction(form, submitter)) return false;
  if (form.noValidate || (submitter && submitter.formNoValidate) || form.reportValidity()) {
    var event = new SubmitEvent('submit', { bubbles: true, cancelable: true, submitter: submitter });
    dmrunSyntheticSubmits.add(event);
    if (form.dispatchEvent(event)) forwardByondForm(form, submitter);
  }
  return true;
}
function isSubmitControl(control) {
  return !!control && (control.type === 'submit' || control.type === 'image');
}
window.addEventListener('submit', function (e) {
  if (!e.defaultPrevented && !dmrunSyntheticSubmits.has(e) && forwardByondForm(e.target, e.submitter)) e.preventDefault();
});
window.addEventListener('click', function (e) {
  if (e.defaultPrevented) return;
  var control = e.target.closest && e.target.closest('button, input');
  if (isSubmitControl(control) && !control.matches(':disabled') && requestByondSubmit(control.form, control)) e.preventDefault();
});
// With no submit button, Enter in a single text field submits the form.
window.addEventListener('keydown', function (e) {
  if (e.defaultPrevented || e.isComposing || e.key !== 'Enter') return;
  var field = e.target, form = field.form;
  if (field.tagName !== 'INPUT' || !form || !byondFormAction(form)) return;
  var implicit = /^(?:text|search|tel|url|email|password|date|month|week|time|datetime-local|number)$/;
  var controls = Array.from(form.elements);
  if (implicit.test(field.type) && !controls.some(isSubmitControl) &&
      controls.filter(function (item) { return item.tagName === 'INPUT' && implicit.test(item.type); }).length === 1 &&
      requestByondSubmit(form)) e.preventDefault();
});
// Bubble-phase browser shortcut shield & F1-F12 hotkey forwarding. Must stay
// bubble-phase so document-level TGUI hotkeys.js / React handlers run first
// with defaultPrevented === false.
(function () {
  var fKeyRe = /^F(?:[1-9]|1[0-2])$/;
  var browserNavCodes = { BrowserBack: 1, BrowserForward: 1, BrowserRefresh: 1, BrowserSearch: 1 };
  var blockedCtrlCodes = {
    KeyB: 1, KeyD: 1, KeyE: 1, KeyF: 1, KeyG: 1, KeyH: 1, KeyJ: 1, KeyK: 1, KeyL: 1, KeyN: 1, KeyO: 1, KeyP: 1,
    KeyR: 1, KeyS: 1, KeyT: 1, KeyU: 1, KeyW: 1,
    Equal: 1, Minus: 1, Digit0: 1, NumpadAdd: 1, NumpadSubtract: 1, Numpad0: 1
  };
  var nonEditableCtrlCodes = {
    KeyA: 1, KeyQ: 1, KeyV: 1, KeyX: 1, KeyY: 1, KeyZ: 1
  };
  var forwarded = new Set();
  function fKeyCode(e) {
    var code = e.code || '';
    if (fKeyRe.test(code)) return code;
    var key = e.key || '';
    return fKeyRe.test(key) ? key : '';
  }
  function isEditableEl(el) {
    if (!el || !el.tagName) return false;
    var tag = String(el.tagName).toUpperCase();
    if (tag === 'INPUT' || tag === 'TEXTAREA') return true;
    if (el.isContentEditable) return true;
    return !!(el.closest && el.closest('input, textarea, [contenteditable]:not([contenteditable="false"])'));
  }
  function isEditableEvent(e) {
    return isEditableEl(e.target) || isEditableEl(document.activeElement);
  }
  // TGUI sends the direction keys itself, but hotkeys.js deliberately drops
  // modifier-only events. Pass just the missing Alt state to the owner. Never
  // send a second direction or intercept a shortcut consumed by the panel.
  if (window.__dmrunTgui && !window.__dmrunUtility) {
    var heldAlt = new Set();
    var walking = false;
    var composing = false;
    function setWalk(active) {
      if (!active) heldAlt.clear();
      if (walking === active) return;
      walking = active;
      parent.postMessage({ dmrunWalk: active, generation: window.__dmrunDocument }, '*');
    }
    // Releasing Alt alone must not stop a still-held direction. A focus
    // boundary instead ends both, even when the input swallows keyup.
    var mayHaveDirections = false;
    var pressedDirections = new Set();
    function endMovement() {
      pressedDirections.clear();
      if (mayHaveDirections) {
        mayHaveDirections = false;
        parent.postMessage({ dmrunReleaseDirections: true, generation: window.__dmrunDocument }, '*');
      }
      setWalk(false);
    }
    function walkControl(el) {
      return isEditableEl(el) || dmrunIsHiddenFocusSink(el) || !!el?.closest?.('select, [role="textbox"], [role="combobox"], [aria-modal="true"], dialog[open]');
    }
    function canWalk(e, direction) {
      // A CJK IME can report Process/229 for physical WASD on the panel body
      // without composing. Never infer Alt from a bare 229 or an editor.
      return !e.defaultPrevented && !composing && !e.isComposing &&
        (e.keyCode !== 229 || (direction && e.key === 'Process')) &&
        !e.ctrlKey && !e.metaKey && e.key !== 'AltGraph' && !e.getModifierState?.('AltGraph') &&
        !walkControl(e.target) && !walkControl(document.activeElement);
    }
    window.addEventListener('keydown', function (e) {
      if (e.key !== 'Alt' || e.repeat || !canWalk(e)) return;
      heldAlt.add(e.code || e.key);
      setWalk(true);
      e.preventDefault();
    });
    // Focus may have moved between the map and this frame with Alt held.
    // Queue the modifier before TGUI's document listener sends KeyDown.
    window.addEventListener('keydown', function (e) {
      if (!/^Key[WASD]$/.test(e.code)) return;
      if (canWalk(e, true)) {
        // On focus change or reboot the OS may continue auto-repeat, but
        // the new TGUI document has no record of the original keydown.
        if (e.repeat && !pressedDirections.has(e.code)) {
          e.preventDefault();
          return;
        }
        pressedDirections.add(e.code);
        if (e.altKey && !walking) setWalk(true);
      }
      mayHaveDirections = true;
    }, true);
    window.addEventListener('keyup', function (e) {
      pressedDirections.delete(e.code);
      if (e.key !== 'Alt' && e.code !== 'AltLeft' && e.code !== 'AltRight') return;
      heldAlt.delete(e.code || e.key);
      if (!heldAlt.size) setWalk(false);
    }, true);
    document.addEventListener('focusin', function (e) {
      if (walkControl(e.target)) endMovement();
      else composing = false;
    }, true);
    document.addEventListener('focusout', function () { composing = false; }, true);
    document.addEventListener('compositionstart', function () { composing = true; endMovement(); }, true);
    document.addEventListener('compositionend', function () { composing = false; }, true);
    document.addEventListener('visibilitychange', function () { if (document.hidden) endMovement(); });
    window.addEventListener('blur', function () { composing = false; endMovement(); });
    window.addEventListener('pagehide', function () { endMovement(); });
    window.addEventListener('message', function (e) {
      if (e.source !== parent || !e.data || e.data.dmrunBlur !== true) return;
      if (e.data.generation !== undefined && e.data.generation !== window.__dmrunDocument) return;
      composing = false;
      endMovement();
    });
  }
  function isBlockedShortcut(e, fCode) {
    if (fCode) return true;
    var code = e.code || '', key = e.key || '';
    if (browserNavCodes[code] || browserNavCodes[key]) return true;
    if (e.altKey && !e.ctrlKey && !e.metaKey && (code === 'ArrowLeft' || code === 'ArrowRight' || key === 'ArrowLeft' || key === 'ArrowRight')) return true;
    if ((e.ctrlKey || e.metaKey) && !e.altKey) {
      if (blockedCtrlCodes[code]) return true;
      if (!code && key.length === 1 && 'bdefghjklnoprstuw=+-0'.indexOf(key.toLowerCase()) >= 0) return true;
      if (!isEditableEvent(e)) {
        if (nonEditableCtrlCodes[code]) return true;
        if (!code && key.length === 1 && 'aqvxyz'.indexOf(key.toLowerCase()) >= 0) return true;
      }
    }
    return false;
  }
  function isTextInputFocused(e) {
    var el = document.activeElement || e.target;
    if (!el || !el.tagName) return false;
    var tag = String(el.tagName).toUpperCase();
    return tag === 'INPUT' || tag === 'TEXTAREA';
  }
  function shouldForwardFKey(e, fCode) {
    if (!fCode) return false;
    if (!window.__dmrunTgui) return true;
    if (fCode === 'F5') return true;
    return isTextInputFocused(e);
  }
  var dmrunZoomable = !window.__dmrunUtility && !window.__dmrunOverlay && !window.__dmrunDockedChat;
  var dmrunZoom = 1;
  var dmrunZoomBadge = null;
  var dmrunZoomTimer = 0;
  function showZoomBadge() {
    if (!document.body || typeof document.createElement !== 'function') return;
    if (!dmrunZoomBadge || !dmrunZoomBadge.isConnected) {
      dmrunZoomBadge = document.createElement('div');
      dmrunZoomBadge.setAttribute('data-dmrun-zoom-badge', '1');
      dmrunZoomBadge.style.cssText =
        'position:fixed;top:8px;right:8px;pointer-events:none;z-index:2147483647;' +
        'padding:3px 8px;border-radius:4px;background:rgba(15,18,25,0.86);color:#e6edf3;' +
        'border:1px solid rgba(255,255,255,0.16);font:600 12px/1.3 system-ui,-apple-system,sans-serif;' +
        'box-shadow:0 2px 8px rgba(0,0,0,0.35);transition:opacity 180ms ease;opacity:0;';
      document.body.appendChild(dmrunZoomBadge);
    }
    dmrunZoomBadge.textContent = Math.round(dmrunZoom * 100) + '%';
    dmrunZoomBadge.style.opacity = '1';
    if (dmrunZoomTimer && typeof clearTimeout === 'function') clearTimeout(dmrunZoomTimer);
    if (typeof setTimeout === 'function') {
      dmrunZoomTimer = setTimeout(function () {
        dmrunZoomTimer = 0;
        if (dmrunZoomBadge) dmrunZoomBadge.style.opacity = '0';
      }, 900);
    }
  }
  function setZoom(next) {
    if (!dmrunZoomable || !document.documentElement) return;
    var clamped = Math.round(Math.min(2, Math.max(0.5, next)) * 100) / 100;
    var changed = clamped !== dmrunZoom;
    dmrunZoom = clamped;
    document.documentElement.style.zoom = dmrunZoom === 1 ? '' : String(dmrunZoom);
    showZoomBadge();
    if (changed) {
      if (typeof dmrunSubMapTracker === 'object' && dmrunSubMapTracker && typeof dmrunSubMapTracker.schedule === 'function') {
        dmrunSubMapTracker.schedule();
      }
      if (typeof dmrunDragZoneTracker === 'object' && dmrunDragZoneTracker && typeof dmrunDragZoneTracker.schedule === 'function') {
        dmrunDragZoneTracker.schedule();
      }
    }
  }
  function adjustZoom(delta) {
    setZoom(dmrunZoom + delta);
  }
  window.addEventListener('wheel', function (e) {
    if (e.defaultPrevented || !(e.ctrlKey || e.metaKey) || e.altKey) return;
    if (!dmrunZoomable) {
      if (typeof e.preventDefault === 'function') e.preventDefault();
      return;
    }
    if (e.deltaY) {
      if (typeof e.preventDefault === 'function') e.preventDefault();
      adjustZoom(e.deltaY < 0 ? 0.1 : -0.1);
    }
  }, { passive: false });
  window.addEventListener('keydown', function (e) {
    var wasPrevented = !!e.defaultPrevented;
    var fCode = fKeyCode(e);
    if (!e.isComposing && e.keyCode !== 229 && isBlockedShortcut(e, fCode)) {
      if (typeof e.preventDefault === 'function') e.preventDefault();
    }
    if (dmrunZoomable && !wasPrevented && !e.isComposing && e.keyCode !== 229 && (e.ctrlKey || e.metaKey) && !e.altKey) {
      var zCode = e.code || '', zKey = e.key || '';
      if (zCode === 'Equal' || zCode === 'NumpadAdd' || zKey === '+' || zKey === '=') {
        if (typeof e.preventDefault === 'function') e.preventDefault();
        adjustZoom(0.1);
      } else if (zCode === 'Minus' || zCode === 'NumpadSubtract' || zKey === '-' || zKey === '_') {
        if (typeof e.preventDefault === 'function') e.preventDefault();
        adjustZoom(-0.1);
      } else if (zCode === 'Digit0' || zCode === 'Numpad0' || zKey === '0') {
        if (typeof e.preventDefault === 'function') e.preventDefault();
        setZoom(1);
      }
    }
    if (!wasPrevented && !e.isComposing && e.keyCode !== 229 && shouldForwardFKey(e, fCode)) {
      forwarded.add(fCode);
      parent.postMessage({
        dmrunHotkey: {
          kind: 'down',
          code: fCode,
          key: e.key || fCode,
          shift: !!e.shiftKey,
          ctrl: !!e.ctrlKey,
          alt: !!e.altKey,
          repeat: !!e.repeat,
        },
        generation: window.__dmrunDocument,
      }, '*');
    }
  });
  window.addEventListener('keyup', function (e) {
    var fCode = fKeyCode(e);
    if (!fCode || e.isComposing || e.keyCode === 229) return;
    if (forwarded.delete(fCode)) {
      parent.postMessage({
        dmrunHotkey: {
          kind: 'up',
          code: fCode,
          key: e.key || fCode,
          shift: !!e.shiftKey,
          ctrl: !!e.ctrlKey,
          alt: !!e.altKey,
          repeat: false,
        },
        generation: window.__dmrunDocument,
      }, '*');
    }
  });
  window.addEventListener('blur', function () {
    if (!forwarded.size) return;
    forwarded.forEach(function (fCode) {
      parent.postMessage({
        dmrunHotkey: {
          kind: 'up',
          code: fCode,
          key: fCode,
          shift: false,
          ctrl: false,
          alt: false,
          repeat: false,
        },
        generation: window.__dmrunDocument,
      }, '*');
    });
    forwarded.clear();
  });
  document.addEventListener('contextmenu', function (e) {
    if (e.defaultPrevented) return;
    var target = e.target;
    var el = target && typeof target.closest === 'function' ? target : (target && target.parentElement) || null;
    if (el && typeof el.closest === 'function' && el.closest('input, textarea, [contenteditable]')) return;
    var sel = typeof window.getSelection === 'function' ? window.getSelection() : null;
    if (sel && String(sel.toString()).length > 0) return;
    if (typeof e.preventDefault === 'function') e.preventDefault();
  });
  document.addEventListener('dragover', function (e) {
    if (typeof e.preventDefault === 'function') e.preventDefault();
  });
  document.addEventListener('drop', function (e) {
    if (typeof e.preventDefault === 'function') e.preventDefault();
  });
  document.addEventListener('auxclick', function (e) {
    if ((e.button === 3 || e.button === 4) && typeof e.preventDefault === 'function') e.preventDefault();
  });
})();
if (typeof HTMLFormElement !== 'undefined') {
  var dmrunNativeSubmit = HTMLFormElement.prototype.submit;
  var dmrunNativeRequestSubmit = HTMLFormElement.prototype.requestSubmit;
  HTMLFormElement.prototype.submit = function () {
    if (!forwardByondForm(this)) return dmrunNativeSubmit.call(this);
  };
  if (typeof dmrunNativeRequestSubmit === 'function') {
    HTMLFormElement.prototype.requestSubmit = function (submitter) {
      var valid = !submitter || (isSubmitControl(submitter) && submitter.form === this);
      if (!valid || !requestByondSubmit(this, submitter)) return dmrunNativeRequestSubmit.apply(this, arguments);
    };
  }
}
document.addEventListener('click', function (e) {
  var a = e.target.closest && e.target.closest('a');
  if (!a) return;
  var h = a.getAttribute('href') || '';
  if (forwardByondUrl(h)) {
    e.preventDefault();
  } else if (h.indexOf('#') === 0) {
    // In-page links ("#" on tg's statpanel verbs): with the <base> below they
    // would navigate the whole window to the resource cache.
    e.preventDefault();
    var target = h.length > 1 && document.getElementById(decodeURIComponent(h.slice(1)));
    if (target) target.scrollIntoView();
  }
}, true);
window.addEventListener('message', function (e) {
  if (e.source !== parent) return;
  var o = e.data && e.data.dmrunOutput;
  if (o && e.data.generation === window.__dmrunDocument) {
    dmrunEnqueueOrInvokeOutput(o);
  }
  // Debugging from the page's devtools: frame.contentWindow.postMessage({ dmrunEval: 'expr' }).
  if (e.data && typeof e.data.dmrunEval === 'string') {
    try { console.log('eval: ' + String((0, eval)(e.data.dmrunEval))); } catch (err) { console.error(err); }
  }
  var c = e.data && e.data.generation === window.__dmrunDocument && e.data.dmrunCallback;
  if (c) {
    var m = /^Byond\\.__callbacks__\\[(\\d+)\\]$/.exec(c.name);
    if (m) {
      var callback = window.Byond && Byond.__callbacks__ && Byond.__callbacks__[+m[1]];
      if (typeof callback === 'function') callback(dmrunGeometryReply(e.data));
    } else {
      var named = dmrunResolveOutput(window, c.name);
      if (named) Reflect.apply(named.callback, named.receiver, [dmrunGeometryReply(e.data)]);
    }
  }
});
<\/script>`;

/** A map control inside a browser window: a canvas laid over that window at `pos`. */
export interface SubMap {
  parent: string;
  canvas: HTMLCanvasElement;
  pos: [number, number];
  size: [number, number];
  clip?: [number, number, number, number];
  hidden?: boolean;
  background?: string;
}

export interface SubMapSyncPayload {
  id: string;
  pos: [number, number];
  size: [number, number];
  visible?: boolean;
  clip?: [number, number, number, number] | null;
}

export function isSubMapSyncPayload(value: unknown): value is SubMapSyncPayload {
  if (!value || typeof value !== 'object') return false;
  const v = value as Partial<SubMapSyncPayload>;
  return typeof v.id === 'string' && v.id.length > 0 &&
    Array.isArray(v.pos) && v.pos.length >= 2 && Number.isFinite(v.pos[0]) && Number.isFinite(v.pos[1]) &&
    Array.isArray(v.size) && v.size.length >= 2 && Number.isFinite(v.size[0]) && Number.isFinite(v.size[1]);
}

/** TGUI retains ownership of its winset direction commands. This message
 * can only hold or release Alt, never supply a key name or a command. */
export function isIframeWalkMessage(value: unknown, generation?: number): value is { dmrunWalk: boolean; generation: number } {
  if (!value || typeof value !== 'object' || Array.isArray(value) || generation === undefined) return false;
  const msg = value as Record<string, unknown>;
  return Object.keys(msg).length === 2 && msg.generation === generation && typeof msg.dmrunWalk === 'boolean';
}

/** The TGUI protocol puts movement verbs on winset instead of the map input
 * path. Scope an outstanding down to one FrameState (one document generation).
 * A new document must never inherit a hold, including on the same iframe. */
export class TguiDirections {
  private held = new WeakMap<object, Map<string, string>>();
  constructor(
    private readonly macros: ReadonlyMap<string, { command: string }>,
    private readonly send: (command: string) => void,
  ) {}

  private supportsMovement() {
    const args = ' [[*]] [[map.mouse-pos]] [[map.size]]';
    return this.macros.get('ANY')?.command === 'KeyDown' + args &&
      this.macros.get('ANY+UP')?.command === 'KeyUp' + args;
  }

  /** Preserve arbitrary commands, other bindings and nonzero map arguments. */
  accept(owner: object, command: string, focused: boolean): boolean {
    const match = /^Key(Down|Up) ("[WASD]"|[WASD]) 0 0 0 0$/.exec(command);
    if (!match || !this.supportsMovement()) return true;
    const key = match[2].replace(/"/g, '');
    let keys = this.held.get(owner);
    // A late input-focus/blur KeyUp is redundant after forced cleanup.
    if (match[1] === 'Up') return keys?.delete(key) ?? false;
    if (!focused || keys?.has(key)) return false;
    if (!keys) this.held.set(owner, keys = new Map());
    keys.set(key, 'KeyUp ' + match[2] + ' 0 0 0 0');
    return true;
  }

  release(owner?: object): void {
    if (!owner) return;
    const keys = this.held.get(owner);
    if (!keys) return;
    this.held.delete(owner);
    if (this.supportsMovement()) for (const command of keys.values()) this.send(command);
  }

  reset(): void {
    this.held = new WeakMap();
  }
}

export interface IframeHotkeyPayload {
  kind: 'down' | 'up';
  code: string;
  key: string;
  shift: boolean;
  ctrl: boolean;
  alt: boolean;
  repeat: boolean;
}

export function isIframeHotkeyPayload(value: unknown): value is IframeHotkeyPayload {
  if (!value || typeof value !== 'object') return false;
  const v = value as Partial<IframeHotkeyPayload>;
  return (v.kind === 'down' || v.kind === 'up') &&
    typeof v.code === 'string' && /^F(?:[1-9]|1[0-2])$/.test(v.code) &&
    typeof v.key === 'string';
}

export interface IframeDragStartPayload {
  offsetX: number;
  offsetY: number;
  clientX: number;
  clientY: number;
}

export function isIframeDragStartPayload(value: unknown): value is IframeDragStartPayload {
  if (!value || typeof value !== 'object') return false;
  const v = value as Partial<IframeDragStartPayload>;
  return typeof v.offsetX === 'number' && Number.isFinite(v.offsetX) &&
    typeof v.offsetY === 'number' && Number.isFinite(v.offsetY) &&
    typeof v.clientX === 'number' && Number.isFinite(v.clientX) &&
    typeof v.clientY === 'number' && Number.isFinite(v.clientY);
}

export interface IframeDragMovePayload {
  dx?: number;
  dy?: number;
  clientX?: number;
  clientY?: number;
  seq?: number;
}

export function isIframeDragMovePayload(value: unknown): value is IframeDragMovePayload {
  if (!value || typeof value !== 'object') return false;
  const v = value as Partial<IframeDragMovePayload>;
  const hasDelta = typeof v.dx === 'number' && Number.isFinite(v.dx) &&
    typeof v.dy === 'number' && Number.isFinite(v.dy);
  const hasClient = typeof v.clientX === 'number' && Number.isFinite(v.clientX) &&
    typeof v.clientY === 'number' && Number.isFinite(v.clientY) &&
    (v.seq === undefined || (typeof v.seq === 'number' && Number.isFinite(v.seq)));
  return hasDelta || hasClient;
}

export interface DragZoneRect {
  x: number;
  y: number;
  width: number;
  height: number;
  rightInset?: number;
  pillTop?: number;
}

export function isDragZonePayload(value: unknown): value is DragZoneRect | null {
  if (value === null) return true;
  if (!value || typeof value !== 'object') return false;
  const v = value as Partial<DragZoneRect>;
  return typeof v.x === 'number' && Number.isFinite(v.x) &&
    typeof v.y === 'number' && Number.isFinite(v.y) &&
    typeof v.width === 'number' && Number.isFinite(v.width) && v.width >= 16 &&
    typeof v.height === 'number' && Number.isFinite(v.height) && v.height >= 12 &&
    (v.rightInset === undefined || (typeof v.rightInset === 'number' && Number.isFinite(v.rightInset) && v.rightInset >= 0)) &&
    (v.pillTop === undefined || (typeof v.pillTop === 'number' && Number.isFinite(v.pillTop) && v.pillTop >= 0));
}

export interface IframeMoveDragHandle {
  readonly windowId: string;
  moveByDelta: (dx: number, dy: number) => void;
  moveByIframeClient: (clientX: number, clientY: number, seq?: number) => void;
  stop: (notifyFrame?: boolean) => void;
}

export interface IframeMoveDragOptions {
  doc: Document;
  win: Window;
  windowId: string;
  box?: HTMLElement;
  frame?: HTMLIFrameElement;
  generation?: number;
  chromeHeight: number;
  startX?: number;
  startY?: number;
  width?: number;
  height?: number;
  viewportTop?: number;
  clamp?: (x: number, y: number) => { x: number; y: number };
  payload: IframeDragStartPayload;
  onMove: (x: number, y: number) => void;
  onEnd: (notifyFrame: boolean, offsetX: number, offsetY: number) => void;
}

export interface ParentWindowDragOptions {
  doc: Document;
  win: Window;
  windowId: string;
  strip: HTMLElement;
  pointerEvent: PointerEvent;
  startX: number;
  startY: number;
  onMove: (x: number, y: number) => void;
  onEnd: (moved: boolean, offsetX: number, offsetY: number) => void;
}

/**
 * Live parent-document drag for a TGUI window via its parent-owned transparent
 * titlebar drag strip. Coordinates stay exclusively in parent viewport CSS
 * pixels, giving 60/120/165Hz live movement with zero iframe feedback loop.
 */
export function startParentWindowDrag(options: ParentWindowDragOptions): IframeMoveDragHandle {
  const { doc, win, windowId, strip, pointerEvent, startX, startY, onMove, onEnd } = options;
  const pointerId = pointerEvent.pointerId;
  const startPointerX = pointerEvent.clientX;
  const startPointerY = pointerEvent.clientY;
  const offsetX = Math.round(startPointerX - startX);
  const offsetY = Math.round(startPointerY - startY);

  let active = true;
  let moved = false;
  let rafId: number | null = null;
  let pendingTarget: { x: number; y: number } | null = null;
  let shield: HTMLDivElement | null = null;
  let captured = false;

  if (typeof strip.setPointerCapture === 'function') {
    try {
      strip.setPointerCapture(pointerId);
      captured = true;
    } catch {
      // Synthetic pointer events in unit tests may not have an active pointerId.
    }
  }
  doc.body?.classList.add('floating-drag');

  const mountShield = () => {
    if (shield) return;
    shield = doc.createElement('div');
    shield.className = 'dmrun-drag-shield';
    shield.dataset.dmrunDragShield = windowId;
    Object.assign(shield.style, {
      position: 'fixed',
      inset: '0',
      zIndex: '2147483647',
      cursor: 'grabbing',
      userSelect: 'none',
      touchAction: 'none',
      background: 'transparent',
    });
    (doc.body || doc.documentElement).append(shield);
  };

  const flushMove = () => {
    rafId = null;
    if (!active || !pendingTarget) return;
    const next = pendingTarget;
    pendingTarget = null;
    onMove(next.x, next.y);
  };

  const scheduleFlush = () => {
    if (!active) return;
    if (typeof win.requestAnimationFrame === 'function') {
      if (rafId !== null) return;
      rafId = win.requestAnimationFrame(flushMove);
    } else {
      flushMove();
    }
  };

  const stop = (notify = true) => {
    if (!active) return;
    active = false;
    if (rafId !== null && typeof win.cancelAnimationFrame === 'function') {
      win.cancelAnimationFrame(rafId);
    }
    rafId = null;
    const finalPending = pendingTarget;
    pendingTarget = null;
    if (notify && moved && finalPending) {
      onMove(finalPending.x, finalPending.y);
    }
    strip.removeEventListener('pointermove', onPointerMove);
    strip.removeEventListener('pointerup', onPointerUp);
    strip.removeEventListener('pointercancel', onPointerUp);
    win.removeEventListener('pointermove', onPointerMove);
    win.removeEventListener('pointerup', onPointerUp);
    win.removeEventListener('pointercancel', onPointerUp);
    win.removeEventListener('blur', onBlur);
    doc.removeEventListener('visibilitychange', onVisibilityChange);
    if (captured && typeof strip.hasPointerCapture === 'function' && typeof strip.releasePointerCapture === 'function') {
      try {
        if (strip.hasPointerCapture(pointerId)) strip.releasePointerCapture(pointerId);
      } catch { /* ignore */ }
    }
    captured = false;
    shield?.remove();
    shield = null;
    doc.body?.classList.remove('floating-drag');
    onEnd(notify && moved, offsetX, offsetY);
  };

  let lastEvent: Event | null = null;
  const onPointerMove = (e: Event) => {
    if (!active || e === lastEvent) return;
    lastEvent = e;
    const pe = e as PointerEvent;
    if (typeof pe.pointerId === 'number' && pe.pointerId !== pointerId) return;
    if (typeof pe.buttons === 'number' && (pe.buttons & 1) === 0) {
      stop(true);
      return;
    }
    if (typeof pe.clientX !== 'number' || !Number.isFinite(pe.clientX) ||
        typeof pe.clientY !== 'number' || !Number.isFinite(pe.clientY)) return;
    const dx = pe.clientX - startPointerX;
    const dy = pe.clientY - startPointerY;
    if (!moved) {
      if (Math.hypot(dx, dy) < 2) return;
      moved = true;
      mountShield();
    }
    if (typeof pe.preventDefault === 'function') pe.preventDefault();
    pendingTarget = { x: Math.round(startX + dx), y: Math.round(startY + dy) };
    scheduleFlush();
  };

  const onPointerUp = (e: Event) => {
    if (!active || e === lastEvent) return;
    lastEvent = e;
    const pe = e as PointerEvent;
    if (typeof pe.pointerId === 'number' && pe.pointerId !== pointerId) return;
    if (moved && typeof pe.clientX === 'number' && Number.isFinite(pe.clientX) &&
        typeof pe.clientY === 'number' && Number.isFinite(pe.clientY)) {
      pendingTarget = {
        x: Math.round(startX + (pe.clientX - startPointerX)),
        y: Math.round(startY + (pe.clientY - startPointerY)),
      };
    }
    if (typeof e.preventDefault === 'function') e.preventDefault();
    stop(true);
  };

  const onBlur = () => stop(true);
  const onVisibilityChange = () => {
    if (doc.hidden) stop(true);
  };

  strip.addEventListener('pointermove', onPointerMove);
  strip.addEventListener('pointerup', onPointerUp);
  strip.addEventListener('pointercancel', onPointerUp);
  win.addEventListener('pointermove', onPointerMove);
  win.addEventListener('pointerup', onPointerUp);
  win.addEventListener('pointercancel', onPointerUp);
  win.addEventListener('blur', onBlur);
  doc.addEventListener('visibilitychange', onVisibilityChange);

  return {
    windowId,
    moveByDelta() {},
    moveByIframeClient() {},
    stop,
  };
}

/**
 * Fallback drag controller for iframe-originated moves (`Alt+drag`, `tgui_say`,
 * obscured titlebars, custom handles). Keeps the sandboxed iframe stationary
 * during the gesture so iframe-local `clientX - offsetX` never enters a
 * compositor-lag feedback loop on Linux Wayland/X11/WebKitGTK, renders a
 * GPU-accelerated translucent ghost preview on the parent page, and commits
 * the final window position once on release.
 */
export function startIframeMoveDrag(options: IframeMoveDragOptions): IframeMoveDragHandle {
  const { doc, win, windowId, box, frame, chromeHeight, payload, onMove, onEnd } = options;
  const startX = typeof options.startX === 'number' && Number.isFinite(options.startX) ? options.startX : 0;
  const startY = typeof options.startY === 'number' && Number.isFinite(options.startY) ? options.startY : 0;
  const { offsetX, offsetY } = payload;
  const ghostW = typeof options.width === 'number' && Number.isFinite(options.width) && options.width > 0
    ? options.width : (box?.offsetWidth || frame?.offsetWidth || 320);
  const ghostH = typeof options.height === 'number' && Number.isFinite(options.height) && options.height > 0
    ? options.height : (box?.offsetHeight || frame?.offsetHeight || 200);
  const viewportTop = typeof options.viewportTop === 'number' && Number.isFinite(options.viewportTop)
    ? options.viewportTop : 0;

  const clampTarget = (x: number, y: number): { x: number; y: number } => {
    if (options.clamp) return options.clamp(x, y);
    if (typeof win.innerWidth === 'number' && win.innerWidth > 0 &&
        typeof win.innerHeight === 'number' && win.innerHeight > 0 &&
        ghostW > 0 && ghostH > 0) {
      const fitted = fitWindowBounds(
        { x, y, width: ghostW, height: ghostH },
        { width: win.innerWidth, height: win.innerHeight, top: viewportTop },
      );
      return { x: Math.round(fitted.x), y: Math.round(fitted.y) };
    }
    return { x: Math.round(x), y: Math.round(y) };
  };

  const initial = clampTarget(
    Math.round(startX + (payload.clientX - offsetX)),
    Math.round(startY + (payload.clientY - offsetY)),
  );
  let currentX = initial.x;
  let currentY = initial.y;
  let hasMoved = currentX !== startX || currentY !== startY;

  const shield = doc.createElement('div');
  shield.className = 'dmrun-drag-shield';
  shield.dataset.dmrunDragShield = windowId;
  Object.assign(shield.style, {
    position: 'fixed',
    inset: '0',
    zIndex: '2147483647',
    cursor: 'grabbing',
    userSelect: 'none',
    touchAction: 'none',
    background: 'transparent',
  });

  const ghost = doc.createElement('div');
  ghost.className = 'dmrun-drag-ghost';
  ghost.dataset.dmrunDragGhost = windowId;
  Object.assign(ghost.style, {
    position: 'fixed',
    left: '0',
    top: '0',
    width: `${Math.round(ghostW)}px`,
    height: `${Math.round(ghostH)}px`,
    zIndex: '2147483646',
    pointerEvents: 'none',
    boxSizing: 'border-box',
    border: '2px solid rgba(120, 190, 255, 0.85)',
    background: 'rgba(30, 52, 82, 0.22)',
    borderRadius: '6px',
    boxShadow: '0 12px 32px rgba(0, 0, 0, 0.42)',
    willChange: 'transform',
    transform: `translate3d(${currentX}px, ${currentY}px, 0)`,
  });

  const host = doc.body || doc.documentElement;
  host.append(ghost, shield);
  box?.classList.add('dmrun-drag-source');

  let active = true;
  let capturedPointerId: number | null = null;
  let lastEvent: Event | null = null;
  let rafId: number | null = null;
  let pendingTarget: { x: number; y: number } | null = null;

  const applyGhost = (target: { x: number; y: number }) => {
    const clamped = clampTarget(target.x, target.y);
    currentX = clamped.x;
    currentY = clamped.y;
    hasMoved = true;
    ghost.style.transform = `translate3d(${currentX}px, ${currentY}px, 0)`;
  };

  const flushMove = () => {
    rafId = null;
    if (!active || !pendingTarget) return;
    const next = pendingTarget;
    pendingTarget = null;
    applyGhost(next);
  };

  const scheduleFlush = () => {
    if (!active) return;
    if (typeof win.requestAnimationFrame === 'function') {
      if (rafId !== null) return;
      rafId = win.requestAnimationFrame(flushMove);
    } else {
      flushMove();
    }
  };

  const stop = (notifyFrame = true) => {
    if (!active) return;
    active = false;
    if (rafId !== null && typeof win.cancelAnimationFrame === 'function') {
      win.cancelAnimationFrame(rafId);
    }
    rafId = null;
    const finalPending = pendingTarget;
    pendingTarget = null;
    if (notifyFrame && finalPending) {
      applyGhost(finalPending);
    }
    shield.removeEventListener('pointermove', onPointerMove);
    shield.removeEventListener('pointerup', onPointerUp);
    shield.removeEventListener('pointercancel', onPointerUp);
    win.removeEventListener('pointermove', onPointerMove);
    win.removeEventListener('pointerup', onPointerUp);
    win.removeEventListener('pointercancel', onPointerUp);
    win.removeEventListener('blur', onBlur);
    doc.removeEventListener('visibilitychange', onVisibilityChange);
    if (capturedPointerId !== null && typeof shield.hasPointerCapture === 'function' &&
        typeof shield.releasePointerCapture === 'function') {
      try {
        if (shield.hasPointerCapture(capturedPointerId)) shield.releasePointerCapture(capturedPointerId);
      } catch {
        // Ignore capture release failures on detached nodes or synthetic pointers.
      }
    }
    capturedPointerId = null;
    box?.classList.remove('dmrun-drag-source');
    ghost.remove();
    shield.remove();
    if (notifyFrame && (hasMoved || currentX !== startX || currentY !== startY)) {
      onMove(currentX, currentY);
    }
    onEnd(notifyFrame, offsetX, offsetY);
  };

  const onPointerMove = (e: Event) => {
    if (!active || e === lastEvent) return;
    lastEvent = e;
    const pe = e as PointerEvent;
    if (capturedPointerId !== null && typeof pe.pointerId === 'number' && pe.pointerId !== capturedPointerId) return;
    if (typeof pe.buttons === 'number' && (pe.buttons & 1) === 0) {
      stop(true);
      return;
    }
    if (capturedPointerId === null && typeof pe.pointerId === 'number' &&
        typeof shield.setPointerCapture === 'function') {
      try {
        shield.setPointerCapture(pe.pointerId);
        capturedPointerId = pe.pointerId;
      } catch {
        // Synthetic events or browsers without capture on non-down pointermove.
      }
    }
    if (typeof pe.clientX !== 'number' || !Number.isFinite(pe.clientX) ||
        typeof pe.clientY !== 'number' || !Number.isFinite(pe.clientY)) return;
    if (typeof pe.preventDefault === 'function') pe.preventDefault();
    pendingTarget = {
      x: Math.round(pe.clientX - offsetX),
      y: Math.round(pe.clientY - offsetY - chromeHeight),
    };
    scheduleFlush();
  };

  const onPointerUp = (e: Event) => {
    if (!active || e === lastEvent) return;
    lastEvent = e;
    const pe = e as PointerEvent;
    if (capturedPointerId !== null && typeof pe.pointerId === 'number' && pe.pointerId !== capturedPointerId) return;
    if (typeof e.preventDefault === 'function') e.preventDefault();
    stop(true);
  };

  const onBlur = () => stop(true);
  const onVisibilityChange = () => {
    if (doc.hidden) stop(true);
  };

  shield.addEventListener('pointermove', onPointerMove);
  shield.addEventListener('pointerup', onPointerUp);
  shield.addEventListener('pointercancel', onPointerUp);
  win.addEventListener('pointermove', onPointerMove);
  win.addEventListener('pointerup', onPointerUp);
  win.addEventListener('pointercancel', onPointerUp);
  win.addEventListener('blur', onBlur);
  doc.addEventListener('visibilitychange', onVisibilityChange);

  const moveByDelta = (dx: number, dy: number) => {
    if (!active || !Number.isFinite(dx) || !Number.isFinite(dy)) return;
    pendingTarget = { x: Math.round(startX + dx), y: Math.round(startY + dy) };
    scheduleFlush();
  };

  const moveByIframeClient = (clientX: number, clientY: number) => {
    if (!active || !Number.isFinite(clientX) || !Number.isFinite(clientY)) return;
    moveByDelta(clientX - offsetX, clientY - offsetY);
  };

  return { windowId, moveByDelta, moveByIframeClient, stop };
}

export interface Win {
  id?: string;
  box: HTMLDivElement;
  frame: HTMLIFrameElement;
  dragStrip?: HTMLDivElement;
  selfManaged?: boolean;
  /** Command to run when the player closes it (winset on-close). */
  onClose?: string;
  /** Docked in the side panel (a skin browser control), not floating. */
  docked?: 'stat' | 'chat';
  /** Drawn by its own page (titlebar=0); hiding keeps it loaded for reuse. */
  keep?: boolean;
  /** The game asked to focus it while it was hidden. */
  wantFocus?: boolean;
  /** It has a position (centered on open, or set by the game). */
  placed?: boolean;
  /** A skin browser control laid over the map (tg's lobby menu, escape menu). */
  overlay?: MapControl;
  /** A hidden control that runs its game script without taking input. */
  utility?: boolean;
  chrome?: { width: number; height: number };
}

/** Keep floating browser documents and pointer labels on CSS-pixel origins. */
export function floatingPosition(x: number, y: number): { left: string; top: string } {
  return { left: `${Math.round(x)}px`, top: `${Math.round(y)}px` };
}

/** Where a window sits in the page, as its document sees "the screen". */
export function windowBox(w: Win, bounds?: WindowBounds, preferred = bounds, top = 0) {
  const rect = bounds ? { left: bounds.x, top: bounds.y } : w.box.getBoundingClientRect();
  const frame = bounds ?? (w.overlay ? w.box.getBoundingClientRect() : w.frame.getBoundingClientRect());
  const width = frame.width - (bounds ? w.chrome?.width ?? 0 : 0);
  const height = frame.height - (bounds ? w.chrome?.height ?? 0 : 0);
  return {
    x: Math.round(rect.left), y: Math.round(rect.top), width: Math.round(Math.max(0, width)),
    height: Math.round(Math.max(0, height)), vw: innerWidth, vh: innerHeight, top,
    requestedWidth: preferred?.width ?? width, requestedHeight: preferred?.height ?? height,
  };
}

/**
 * Create a fresh `<iframe>` copying persistent host attributes and dimensions
 * from an existing window frame before swapping it into the DOM on reload.
 *
 * In Chromium / WebView2, rewriting `srcdoc` on an existing sandboxed
 * opaque-origin `<iframe>` while a prior `about:srcdoc` navigation is still
 * in-flight (for example when TG/SPLURT's `refresh_tgui` and
 * `stat_panel.initialize()` send two `browse()` packets back-to-back during
 * initial startup flush or reconnect) can commit the superseded document and
 * silently drop the newer navigation, leaving the frame stuck on a stale
 * generation forever. Swapping in a fresh `<iframe>` destroys the superseded
 * browsing context immediately so its in-flight navigation cannot clobber the
 * new document.
 */
export function createReplacementFrame(
  doc: Document,
  oldFrame: HTMLIFrameElement,
  onFocus?: () => void,
): HTMLIFrameElement {
  const frame = doc.createElement('iframe');
  const allow = oldFrame.getAttribute('allow') || oldFrame.allow;
  if (allow) {
    frame.setAttribute('allow', allow);
    frame.allow = allow;
  }
  for (const attr of ['aria-label', 'title']) {
    const value = oldFrame.getAttribute(attr);
    if (value !== null) frame.setAttribute(attr, value);
  }
  if (oldFrame.className) frame.className = oldFrame.className;
  if (oldFrame.style.width) frame.style.width = oldFrame.style.width;
  if (oldFrame.style.height) frame.style.height = oldFrame.style.height;
  frame.tabIndex = oldFrame.tabIndex;
  if (onFocus) frame.addEventListener('focus', onFocus);
  return frame;
}

/** Strip accidental leading single-line DM `// ...` macro comments before `<html`/`<!doctype`. */
export function stripLeadingMacroComment(html: string): string {
  return html.replace(/^\s*\/\/[^\r\n]*(?:\r?\n)+(?=\s*(?:<!doctype\b|<html\b))/i, '');
}

function decodeBasicEntities(text: string): string {
  return text
    .replace(/&lt;/g, '<')
    .replace(/&gt;/g, '>')
    .replace(/&quot;/g, '"')
    .replace(/&#39;/g, "'")
    .replace(/&amp;/g, '&');
}

function extractHtmlTitle(html: string): string | undefined {
  const titleMatch = /<title\b[^>]*>([\s\S]*?)<\/title\s*>/i.exec(html);
  const title = titleMatch?.[1] ? decodeBasicEntities(titleMatch[1]).trim() : '';
  return title || undefined;
}

/**
 * Detect single-iframe external wrapper documents (e.g. TG's `WIKI_PAGE_IFRAME` and
 * `space_law_book.dm`) so they load cleanly in a properly sandboxed frame instead of
 * failing or rendering raw macro comments inside an opaque `srcdoc` iframe.
 */
export function extractExternalIframe(
  html: string,
  upgradeHttpOnHttps = false,
): { url: string; title?: string } | null {
  if (!/<iframe\b/i.test(html)) return null;
  const cleaned = stripLeadingMacroComment(html);
  const iframes = [...cleaned.matchAll(/<iframe\b([^>]*)>/gi)];
  if (iframes.length !== 1) return null;
  const srcMatch = /\bsrc\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))/i.exec(iframes[0][1] ?? '');
  const rawUrl = (srcMatch?.[1] ?? srcMatch?.[2] ?? srcMatch?.[3] ?? '').replace(/&amp;/gi, '&').trim();
  if (!/^https?:\/\//i.test(rawUrl)) return null;
  try {
    const parsed = new URL(rawUrl);
    if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') return null;
    if (upgradeHttpOnHttps && parsed.protocol === 'http:') {
      parsed.protocol = 'https:';
    }
    const stripped = cleaned
      .replace(/<!--[\s\S]*?-->/g, '')
      .replace(/<(?:style|script)\b[^>]*>[\s\S]*?<\/\s*(?:style|script)\s*>/gi, '')
      .replace(/<head\b[^>]*>[\s\S]*?<\/\s*head\s*>/gi, '')
      .replace(/<iframe\b[\s\S]*?(?:\/>|<\/iframe\s*>)/gi, '')
      .replace(/<\/?(?:html|body|p|div|span)\b[^>]*>/gi, '')
      .trim();
    if (stripped.length > 400) return null;
    const title = extractHtmlTitle(cleaned);
    return { url: parsed.href, ...(title ? { title } : {}) };
  } catch {
    return null;
  }
}

/**
 * Detect lightweight external-URL redirect shims sent via `browse()` (such as
 * `<body onLoad="parent.location='https://...'">`, `window.location.replace(...)`,
 * or `<meta http-equiv="refresh" content="0;url=https://...">`), which fail inside
 * opaque sandboxed `srcdoc` iframes and should open directly in an external browser.
 */
export function extractExternalRedirect(html: string): { url: string; title?: string } | null {
  const cleaned = stripLeadingMacroComment(html);
  if (/<(?:iframe|form|input|textarea|select)\b/i.test(cleaned)) return null;

  let rawUrl = '';
  const metaMatch = /<meta\b[^>]*http-equiv\s*=\s*(?:"refresh"|'refresh'|refresh)[^>]*content\s*=\s*(?:"([^"]*)"|'([^']*)')/i.exec(cleaned)
    ?? /<meta\b[^>]*content\s*=\s*(?:"([^"]*)"|'([^']*)')[^>]*http-equiv\s*=\s*(?:"refresh"|'refresh'|refresh)/i.exec(cleaned);
  if (metaMatch) {
    const content = metaMatch[1] ?? metaMatch[2] ?? '';
    const urlPart = /\burl\s*=\s*['"]?([^'";\s>]+)/i.exec(content);
    if (urlPart?.[1]) rawUrl = urlPart[1];
  }
  if (!rawUrl) {
    const locAssign = /\b(?:parent|top|window)\.location(?:\.href)?\s*=\s*(?:"(https?:\/\/[^"]+)"|'(https?:\/\/[^']+)')/i.exec(cleaned)
      ?? /\b(?:(?:parent|top|window)\.)?location\.replace\(\s*(?:"(https?:\/\/[^"]+)"|'(https?:\/\/[^']+)')\s*\)/i.exec(cleaned);
    if (locAssign) {
      rawUrl = locAssign[1] ?? locAssign[2] ?? '';
    }
  }
  rawUrl = decodeBasicEntities(rawUrl).trim();
  if (!/^https?:\/\//i.test(rawUrl)) return null;
  try {
    const parsed = new URL(rawUrl);
    if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') return null;
    const stripped = cleaned
      .replace(/<!--[\s\S]*?-->/g, '')
      .replace(/<(?:style|script)\b[^>]*>[\s\S]*?<\/\s*(?:style|script)\s*>/gi, '')
      .replace(/<head\b[^>]*>[\s\S]*?<\/\s*head\s*>/gi, '')
      .replace(/<[^>]+>/g, ' ')
      .replace(/\s+/g, ' ')
      .trim();
    if (stripped.length > 240) return null;
    const title = extractHtmlTitle(cleaned);
    return { url: parsed.href, ...(title ? { title } : {}) };
  } catch {
    return null;
  }
}

/** Make a browse() document load inside our sandboxed iframe. */
export function prepareDocument(
  html: string, w?: Win, generation = 0, cacheScope = '', geometry?: ReturnType<typeof windowBox>, browserIds?: string[], tooltipCss?: string, popout = false, nativePopout = false,
): string {
  html = stripLeadingMacroComment(html);
  // Relative URLs (browse_rsc'd assets) resolve against the server's cache.
  const origin = typeof location !== 'undefined' ? location.origin : 'http://127.0.0.1';
  const ids = JSON.stringify(browserIds ?? null).replace(/</g, '\\u003c');
  const title = /(?:^|\.)(?:nova_)?title_browser$/i.test(w?.id ?? '');
  const box = w ? `<script>
window.__dmrunTitle=${title};
window.__dmrunBox=${JSON.stringify(geometry ?? windowBox(w))};
window.__dmrunTgui=${!!w.selfManaged};
window.__dmrunOverlay=${!!w.overlay};
window.__dmrunUtility=${!!w.utility};
window.__dmrunPopout=${!!popout};
window.__dmrunNativePopout=${!!(popout && nativePopout)};
window.__dmrunBrowserIds=${ids};
window.__dmrunDockedChat=${w.docked === 'chat'};
</script>` : '';
  const cachePath = serverPath(cacheScope ? `/cache/${encodeURIComponent(cacheScope)}/` : '/cache/');
  const tooltip = tooltipCss === undefined ? '' : `<style id="dmrun-tooltip-fonts">${tooltipCss}</style><script>
addEventListener('message', function(e) {
  if (e.source === parent && e.data?.generation === window.__dmrunDocument && typeof e.data.dmrunTooltipFonts === 'string') {
    document.getElementById('dmrun-tooltip-fonts').textContent = e.data.dmrunTooltipFonts;
  }
});
</script>`;
  const head = `<base href="${origin}${cachePath}"><style>html{-webkit-font-smoothing:antialiased}</style><script>window.__dmrunDocument=${generation}</script>${box}${tooltip}${BRIDGE}`;
  html = rewriteBrowseScripts(html, origin + cachePath, title);
  // tgui's helpers only talk to the game when served from BYOND's local
  // web server; our bridge stands in for it.
  html = html.replace('location.hostname==="127.0.0.1"', 'true');
  // tgui prefers iframe storage (Byond.storageCdn) and displays a red
  // "Chat storage problem" warning when storageCdn is blank or unreachable.
  // Point it at our lightweight local /dmrun-storage-iframe shim, which replies
  // "ready" immediately and delegates all reads/writes to window.hubStorage.
  const rawStorageCdnPath = serverPath('/dmrun-storage-iframe');
  const storageCdn = /^https?:\/\//i.test(rawStorageCdnPath)
    ? `${rawStorageCdnPath}?v=2`
    : /^https?:\/\//i.test(origin)
      ? `${origin}${rawStorageCdnPath}?v=2`
      : '';
  html = html.replace(/(<meta id="tgui:storagecdn" content=")[^"]*"/, `$1${storageCdn}"`);
  return /<head\b[^>]*>/i.test(html) ? html.replace(/<head\b[^>]*>/i, (m) => m + head) : head + html;
}

function rewriteBrowseScripts(html: string, base: string, title: boolean): string {
  const scripts = /<!--[\s\S]*?-->|<(style|textarea|title)\b[^>]*>[\s\S]*?<\/\1\s*>|<script\b((?:[^"'<>]|"[^"]*"|'[^']*')*)>([\s\S]*?)<\/script\s*>/gi;
  return html.replace(scripts, (full, _raw, attrs: string | undefined, body: string | undefined) => {
    if (attrs === undefined) return full;
    const attributes = new Map<string, string>();
    for (const [, name, double, single, bare] of attrs.matchAll(/(?:^|\s)([^\s="'<>/]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+)))?/g)) {
      const key = name.toLowerCase();
      if (!attributes.has(key)) attributes.set(key, double ?? single ?? bare ?? '');
    }
    const type = (attributes.get('type') ?? '').trim().toLowerCase();
    const classic = !type || /^(?:text|application)\/(?:java|ecma)script$/.test(type);
    if (!classic && type !== 'module') return full;
    const src = attributes.get('src');
    if (!src) return '<script' + attrs + '>' + rewriteBrowseNavigation(body ?? '') + '</script>';
    let url: URL;
    try {
      url = new URL(src.replace(/&amp;/gi, '&'), base);
    } catch {
      return full;
    }
    const localCache = url.origin === new URL(base).origin && url.pathname.startsWith(serverPath('/cache/'));
    const deferred = attributes.has('defer') && !attributes.has('async') && !attributes.has('nomodule');
    // Title screens can publish scripts under a content hash. Only extend
    // the rewrite to their own cached, deferred classic scripts.
    if (classic && !attributes.has('integrity') && /^https?:$/.test(url.protocol) &&
        ((title && localCache && deferred) ||
         /\/(?:browserOutput|errorHandler|tooltip)(?:[.-][\da-f]{6,})?\.js$/i.test(url.pathname))) {
      const args = JSON.stringify([url.href, attributes.get('charset') ?? '']).slice(1, -1).replace(/</g, '\\u003c');
      return '<script>window.__dmrunLoadScript(' + args + (deferred ? ',true' : '') + ')</script>';
    }
    return localCache && !attributes.has('crossorigin')
      ? '<script crossorigin="anonymous"' + attrs + '>' + body + '</script>'
      : full;
  });
}
