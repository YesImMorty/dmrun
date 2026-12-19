import assert from 'node:assert/strict';
import { test } from 'node:test';
import { JSDOM, VirtualConsole } from 'jsdom';
import { throwGlide } from '../dist/movement-glide.js';
import { prepareDocument } from '../dist/browse.js';
import { ParticleEmitter } from '../dist/particles.js';

function createPreparedDom(html, winSpec, { gen = 1, box, browserIds } = {}) {
  const posted = [];
  const vc = new VirtualConsole();
  const errs = [];
  vc.on('jsdomError', (err) => errs.push(err));
  const geom = box ?? { x: 0, y: 0, width: 400, height: 300, vw: 1280, vh: 720, top: 0, requestedWidth: 400, requestedHeight: 300 };
  const winStub = winSpec ? {
    box: { getBoundingClientRect: () => ({ left: geom.x, top: geom.y, width: geom.width, height: geom.height }) },
    frame: { getBoundingClientRect: () => ({ width: geom.width, height: geom.height }) },
    ...winSpec,
  } : undefined;
  const prepared = prepareDocument(html, winStub, gen, 'tgui-test', geom, browserIds);
  const rafQueue = new Map();
  let nextRafId = 1;
  const dom = new JSDOM(prepared, {
    runScripts: 'dangerously',
    virtualConsole: vc,
    beforeParse(w) {
      w.postMessage = (data) => posted.push(data);
      w.requestAnimationFrame = (cb) => {
        const id = nextRafId++;
        rafQueue.set(id, cb);
        return id;
      };
      w.cancelAnimationFrame = (id) => {
        rafQueue.delete(id);
      };
    },
  });
  const flushRaf = () => {
    const entries = [...rafQueue.entries()];
    rafQueue.clear();
    for (const [, cb] of entries) cb(0);
  };
  const close = () => {
    rafQueue.clear();
    try { dom.window.dispatchEvent(new dom.window.Event('pagehide')); } catch {}
    dom.window.close();
  };
  return { dom, w: dom.window, doc: dom.window.document, posted, errs, prepared, flushRaf, close };
}

test('throwGlide interpolates multi-tile throws smoothly across 2..8 tiles', () => {
  const g1 = throwGlide(undefined, -3, 0, 80, 50, 1000, 100);
  assert.equal(g1.ox, -96);
  assert.equal(g1.oy, 0);
  assert.ok(g1.ms >= 100 && g1.ms <= 125);
  const g2 = throwGlide(g1, -3, 0, 80, 50, 1050, 101);
  assert.ok(g2.ox < -96 && g2.ox >= -256);
});

test('prepareDocument for TGUI keeps dropdown scroll containment and scrollbar click guard', () => {
  const html = prepareDocument('<html><head></head><body><div>tgui</div></body></html>', undefined, 1, 'tgui-test');
  assert.ok(html.includes('overscroll-behavior:contain'));
  assert.ok(html.includes('@supports not (width: calc(200px / 12px * 1em))'));
  assert.ok(html.includes('--dropdown-menu-max-height:16.667em'));
  assert.ok(html.includes("classList.contains('Dropdown__menu')"));
  assert.ok(html.includes("classList.contains('Dropdown__menu--wrapper')"));
});

test('Dropdown/Floating wheel containment, trigger forwarding, and scrollbar click guard work on floating and docked frames', () => {
  for (const frameSpec of [{ selfManaged: true }, { selfManaged: false, docked: 'stat' }]) {
    const { w, doc, errs, close } = createPreparedDom(`
      <html><head></head><body>
        <div id="tgui-root">
          <div class="Dropdown__control"><span id="trigger-label">Pick one</span></div>
          <div class="Dropdown__input-wrapper"><input id="trigger-input" type="text" /></div>
          <div id="wrapper" class="Floating Dropdown__menu--wrapper" data-transition="open">
            <div id="menu" class="Dropdown__menu" style="overflow-y:auto">
              <div id="entry" class="Dropdown__menu--entry">Option 1</div>
            </div>
          </div>
          <div id="popover" class="Floating">
            <div id="popover-inner">Static popover</div>
          </div>
        </div>
      </body></html>
    `, frameSpec);
    try {
      const styleText = Array.from(doc.querySelectorAll('style')).map((s) => s.textContent || '').join('\n');
      assert.ok(styleText.includes('@supports not (width: calc(200px / 12px * 1em))'));
      assert.ok(styleText.includes('overscroll-behavior:contain'));
      assert.ok(styleText.includes('max-height:min(var(--dropdown-menu-max-height,16.667em),calc(100vh - 48px))'));

      const wrapper = doc.getElementById('wrapper');
      const menu = doc.getElementById('menu');
      const entry = doc.getElementById('entry');
      const triggerLabel = doc.getElementById('trigger-label');
      const triggerInput = doc.getElementById('trigger-input');
      const popoverInner = doc.getElementById('popover-inner');

      Object.defineProperty(menu, 'scrollHeight', { configurable: true, value: 400 });
      Object.defineProperty(menu, 'clientHeight', { configurable: true, value: 200 });

      // Mid-scroll inside .Floating scrollable menu allows native wheel scrolling.
      menu.scrollTop = 50;
      const midDown = new w.WheelEvent('wheel', { bubbles: true, cancelable: true, deltaY: 40 });
      entry.dispatchEvent(midDown);
      assert.equal(midDown.defaultPrevented, false);

      const midUp = new w.WheelEvent('wheel', { bubbles: true, cancelable: true, deltaY: -40 });
      entry.dispatchEvent(midUp);
      assert.equal(midUp.defaultPrevented, false);

      // At top/bottom bounds inside .Floating, wheel is prevented so it never chains to ancestor scroll.
      menu.scrollTop = 0;
      const topUp = new w.WheelEvent('wheel', { bubbles: true, cancelable: true, deltaY: -40 });
      entry.dispatchEvent(topUp);
      assert.equal(topUp.defaultPrevented, true);

      menu.scrollTop = 200;
      const bottomDown = new w.WheelEvent('wheel', { bubbles: true, cancelable: true, deltaY: 40 });
      entry.dispatchEvent(bottomDown);
      assert.equal(bottomDown.defaultPrevented, true);

      // Non-scrollable .Floating popover always blocks wheel chaining.
      const staticWheel = new w.WheelEvent('wheel', { bubbles: true, cancelable: true, deltaY: 60 });
      popoverInner.dispatchEvent(staticWheel);
      assert.equal(staticWheel.defaultPrevented, true);

      // Wheel over open Dropdown trigger forwards into the open .Dropdown__menu and prevents page scroll.
      menu.scrollTop = 0;
      const trigWheel = new w.WheelEvent('wheel', { bubbles: true, cancelable: true, deltaY: 48, deltaMode: 0 });
      triggerLabel.dispatchEvent(trigWheel);
      assert.equal(trigWheel.defaultPrevented, true);
      assert.equal(menu.scrollTop, 48);

      // Line-mode wheel normalizes deltaMode === 1 by * 24px on .Dropdown__input-wrapper.
      const trigLineWheel = new w.WheelEvent('wheel', { bubbles: true, cancelable: true, deltaY: 2, deltaMode: 1 });
      triggerInput.dispatchEvent(trigLineWheel);
      assert.equal(trigLineWheel.defaultPrevented, true);
      assert.equal(menu.scrollTop, 96);

      // When dropdown is closed, wheel over trigger does NOT scroll the closed menu or block page scroll.
      wrapper.setAttribute('data-transition', 'closed');
      const closedWheel = new w.WheelEvent('wheel', { bubbles: true, cancelable: true, deltaY: 48 });
      triggerLabel.dispatchEvent(closedWheel);
      assert.equal(closedWheel.defaultPrevented, false);
      assert.equal(menu.scrollTop, 96);

      // Scrollbar/wrapper clicks stop propagation before Floating's close handler; entry clicks still bubble.
      let wrapperClicks = 0;
      wrapper.parentElement.addEventListener('click', () => { wrapperClicks++; });
      menu.dispatchEvent(new w.MouseEvent('click', { bubbles: true, cancelable: true }));
      wrapper.dispatchEvent(new w.MouseEvent('click', { bubbles: true, cancelable: true }));
      assert.equal(wrapperClicks, 0);
      entry.dispatchEvent(new w.MouseEvent('click', { bubbles: true, cancelable: true }));
      assert.equal(wrapperClicks, 1);

      assert.deepEqual(errs, []);
    } finally {
      close();
    }
  }
});

test('Per-window TGUI zoom supports Ctrl+Wheel and Ctrl+/Ctrl-/Ctrl+0 via documentElement.style.zoom only', () => {
  const { w, doc, errs, close } = createPreparedDom('<html><head></head><body><div id="content">hi</div></body></html>', {
    selfManaged: true,
  }, { browserIds: ['tgui-window-1'] });
  try {
    const content = doc.getElementById('content');

    // Ctrl+Wheel up zooms to 1.1 on documentElement (never body) and shows badge.
    const wheelIn = new w.WheelEvent('wheel', { bubbles: true, cancelable: true, ctrlKey: true, deltaY: -120 });
    content.dispatchEvent(wheelIn);
    assert.equal(wheelIn.defaultPrevented, true);
    assert.equal(doc.documentElement.style.zoom, '1.1');
    assert.equal(doc.body.style.zoom || '', '');
    const badge = doc.querySelector('[data-dmrun-zoom-badge]');
    assert.ok(badge);
    assert.equal(badge.textContent, '110%');

    // Ctrl+Wheel down returns to 1.0 (clears zoom property).
    const wheelOut = new w.WheelEvent('wheel', { bubbles: true, cancelable: true, ctrlKey: true, deltaY: 120 });
    content.dispatchEvent(wheelOut);
    assert.equal(wheelOut.defaultPrevented, true);
    assert.equal(doc.documentElement.style.zoom, '');
    assert.equal(badge.textContent, '100%');

    // Keyboard shortcuts: Ctrl+=, Ctrl+NumpadAdd, Ctrl+-, Ctrl+0.
    const plusEv = new w.KeyboardEvent('keydown', { bubbles: true, cancelable: true, ctrlKey: true, code: 'Equal', key: '=' });
    content.dispatchEvent(plusEv);
    assert.equal(plusEv.defaultPrevented, true);
    assert.equal(doc.documentElement.style.zoom, '1.1');

    const numAddEv = new w.KeyboardEvent('keydown', { bubbles: true, cancelable: true, ctrlKey: true, code: 'NumpadAdd', key: '+' });
    content.dispatchEvent(numAddEv);
    assert.equal(numAddEv.defaultPrevented, true);
    assert.equal(doc.documentElement.style.zoom, '1.2');

    const minusEv = new w.KeyboardEvent('keydown', { bubbles: true, cancelable: true, ctrlKey: true, code: 'Minus', key: '-' });
    content.dispatchEvent(minusEv);
    assert.equal(minusEv.defaultPrevented, true);
    assert.equal(doc.documentElement.style.zoom, '1.1');

    const resetEv = new w.KeyboardEvent('keydown', { bubbles: true, cancelable: true, ctrlKey: true, code: 'Digit0', key: '0' });
    content.dispatchEvent(resetEv);
    assert.equal(resetEv.defaultPrevented, true);
    assert.equal(doc.documentElement.style.zoom, '');

    // Clamping bounds: 2.0 max and 0.5 min.
    for (let i = 0; i < 15; i++) {
      content.dispatchEvent(new w.WheelEvent('wheel', { bubbles: true, cancelable: true, ctrlKey: true, deltaY: -120 }));
    }
    assert.equal(doc.documentElement.style.zoom, '2');
    assert.equal(badge.textContent, '200%');

    for (let i = 0; i < 20; i++) {
      content.dispatchEvent(new w.WheelEvent('wheel', { bubbles: true, cancelable: true, ctrlKey: true, deltaY: 120 }));
    }
    assert.equal(doc.documentElement.style.zoom, '0.5');
    assert.equal(badge.textContent, '50%');

    // Document-level handlers that already call preventDefault() are respected (bubble-phase).
    const blockOnce = (ev) => ev.preventDefault();
    doc.addEventListener('wheel', blockOnce, { once: true });
    content.dispatchEvent(new w.WheelEvent('wheel', { bubbles: true, cancelable: true, ctrlKey: true, deltaY: -120 }));
    assert.equal(doc.documentElement.style.zoom, '0.5');

    // Non-zoomable frames (docked chat / overlay) block browser zoom without changing documentElement.style.zoom.
    for (const nonZoomable of [{ selfManaged: false, docked: 'chat' }, { selfManaged: true, overlay: { id: 'lobby' } }]) {
      const nz = createPreparedDom('<html><head></head><body><div id="c">x</div></body></html>', nonZoomable);
      try {
        const el = nz.doc.getElementById('c');
        const evW = new nz.w.WheelEvent('wheel', { bubbles: true, cancelable: true, ctrlKey: true, deltaY: -120 });
        el.dispatchEvent(evW);
        assert.equal(evW.defaultPrevented, true);
        assert.equal(nz.doc.documentElement.style.zoom || '', '');

        const evK = new nz.w.KeyboardEvent('keydown', { bubbles: true, cancelable: true, ctrlKey: true, code: 'Equal', key: '=' });
        el.dispatchEvent(evK);
        assert.equal(evK.defaultPrevented, true);
        assert.equal(nz.doc.documentElement.style.zoom || '', '');
      } finally {
        nz.close();
      }
    }

    assert.deepEqual(errs, []);
  } finally {
    close();
  }
});

test('Zoomed TGUI frames clamp drag zones and submaps to unzoomed window.innerWidth/innerHeight instead of shrunk clientWidth/clientHeight', () => {
  const { w, doc, posted, errs, flushRaf, close } = createPreparedDom(`
    <html><head></head><body>
      <div class="TitleBar">
        <div class="TitleBar__dragZone"></div>
        <div class="TitleBar__title">Character Setup</div>
      </div>
      <div id="preview-wrap"><div style="min-height: 22px"></div></div>
    </body></html>
  `, { selfManaged: true }, {
    gen: 42,
    box: { x: 100, y: 80, width: 400, height: 300, vw: 1280, vh: 720, top: 0, requestedWidth: 400, requestedHeight: 300 },
    browserIds: ['tgui-window-zoom'],
  });
  try {
    const dragZone = doc.querySelector('.TitleBar__dragZone');
    const titleEl = doc.querySelector('.TitleBar__title');
    const previewWrap = doc.getElementById('preview-wrap');

    // Simulate zoom=1.5 where documentElement.clientWidth/clientHeight shrink by 1/1.5
    // while getBoundingClientRect() and window.innerWidth/innerHeight stay in unzoomed viewport pixels.
    Object.defineProperty(doc.documentElement, 'clientWidth', { configurable: true, value: 267 });
    Object.defineProperty(doc.documentElement, 'clientHeight', { configurable: true, value: 200 });
    dragZone.getBoundingClientRect = () => ({ left: 0, top: 0, right: 400, bottom: 32, width: 400, height: 32 });
    titleEl.getBoundingClientRect = () => ({ left: 45, top: 6, right: 350, bottom: 26, width: 305, height: 20 });
    doc.elementFromPoint = () => dragZone;
    previewWrap.getBoundingClientRect = () => ({ left: 20, top: 40, right: 340, bottom: 280, width: 320, height: 240 });

    // Register submap at (20, 40) and flush initial rAF so `entry.el` binds to `previewWrap`.
    w.cef_to_byond('byond://winset?id=preview_map;type=map;pos=20,40;size=320x240');
    flushRaf();
    // Move placeholder right edge past shrunk clientWidth (267) and bottom past shrunk clientHeight (200),
    // still fully inside unzoomed window.innerWidth (400) x window.innerHeight (300), then zoom to reschedule both trackers.
    previewWrap.getBoundingClientRect = () => ({ left: 30, top: 40, right: 350, bottom: 280, width: 320, height: 240 });
    doc.body.dispatchEvent(new w.WheelEvent('wheel', { bubbles: true, cancelable: true, ctrlKey: true, deltaY: -120 }));
    flushRaf();

    const dragZones = posted.filter((m) => m && 'dmrunDragZone' in m);
    assert.ok(dragZones.length > 0, 'expected dmrunDragZone report');
    assert.deepEqual(JSON.parse(JSON.stringify(dragZones[dragZones.length - 1].dmrunDragZone)), { x: 45, y: 0, width: 305, height: 32 });

    const submaps = posted.filter((m) => m && m.dmrunSubmap);
    assert.ok(submaps.length > 0, 'expected dmrunSubmap report');
    const lastSub = submaps[submaps.length - 1].dmrunSubmap;
    assert.equal(lastSub.visible, true);
    assert.equal(lastSub.clip, null, 'submap inside window.innerWidth/innerHeight must not be clipped by zoomed clientWidth/clientHeight');
    assert.deepEqual(errs, []);
  } finally {
    close();
  }
});

test('ParticleEmitter maxLive scales spawning proportionately so weather stays bounded', () => {
  const e = new ParticleEmitter({ id: 1, count: 8000, spawning: 200, lifespan: 300 }, 0);
  e.maxLive = 1000;
  for (let i = 1; i <= 60; i++) e.advance(i * 50);
  assert.ok(e.particles.length <= 1000, `expected <= 1000 particles, got ${e.particles.length}`);
  assert.ok(e.particles.length > 0, 'expected particles to spawn');
});
