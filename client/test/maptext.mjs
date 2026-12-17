import assert from 'node:assert/strict';
import { test } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadFonts, MaptextLayer, maptextDomPosition, maptextRasterPosition, maptextRasterScale, maptextRevision, maptextStyle, maptextSurfaceNodes, setMaptextCss, skinFontFaces, tooltipFontFaces } from '../dist/maptext.js';
import { sanitize } from '../dist/sanitize.js';
import { screenPositions } from '../dist/view.js';

function mockGlobals(t, values) {
  for (const [name, value] of Object.entries(values)) {
    const original = Object.getOwnPropertyDescriptor(globalThis, name);
    Object.defineProperty(globalThis, name, { configurable: true, writable: true, value });
    t.after(() => {
      if (original) Object.defineProperty(globalThis, name, original);
      else delete globalThis[name];
    });
  }
}

function fixture(t, overrides = {}, authoredCss = '') {
  const { window } = new JSDOM('<div id="maptext"></div>');
  const { document } = window;
  t.after(() => window.close());
  const style = {
    backgroundImage: 'none', borderTopStyle: 'none', borderBottomStyle: 'none', borderRightStyle: 'none',
    borderLeftStyle: 'none', transform: 'none', display: 'inline', position: 'static', opacity: '1',
    textShadow: 'none', whiteSpace: 'normal', fontSize: '8px', fontStyle: 'normal',
    fontFamily: '"Grand9K Pixel", "Microsoft YaHei UI", "Noto Sans CJK SC", monospace', fontWeight: '400',
    getPropertyValue: name => ({ '-webkit-text-stroke-width': '1px', '-webkit-text-stroke-color': 'black' }[name] ?? ''),
    ...overrides,
  };
  if (authoredCss) {
    const sheet = document.createElement('style');
    sheet.textContent = authoredCss;
    document.head.append(sheet);
  }
  mockGlobals(t, {
    document, getComputedStyle: element => {
      const css = authoredCss ? window.getComputedStyle(element) : element.style;
      return { ...style, textAlign: css.textAlign, verticalAlign: css.verticalAlign,
        fontFamily: css.fontFamily || style.fontFamily };
    }, NodeFilter: window.NodeFilter,
    Node: window.Node, XMLSerializer: window.XMLSerializer,
  });
  const box = { left: 0, top: 0, width: 0, height: 0 };
  t.mock.method(window.Element.prototype, 'getBoundingClientRect', function () {
    return { ...box, width: parseFloat(this.style.width), height: parseFloat(this.style.height) };
  });
  t.mock.method(document, 'createRange', () => {
    let root;
    return {
      selectNodeContents: node => { root = node.parentElement.closest('.mt'); },
      setStart() {}, setEnd() {},
      getClientRects: () => {
        const space = parseFloat(root.style.height) - 8;
        const top = { start: 0, center: space / 2, end: space }[root.style.alignContent];
        const left = root.style.textAlign === 'center' ? (parseFloat(root.style.width) - 20) / 2 : 0;
        return [{ ...box, left, top, width: 20, height: 8 }];
      },
    };
  });
  t.mock.method(window.HTMLCanvasElement.prototype, 'getContext', function () {
    const canvas = this;
    canvas.draws = [];
    return {
      globalAlpha: 1, scale: (x, y) => { canvas.scale = [x, y]; },
      measureText: () => ({ fontBoundingBoxAscent: 6, fontBoundingBoxDescent: 2 }),
      fillText(text, x, y) {
        canvas.text = text;
        canvas.baseline = y;
        canvas.draws.push(['text', text, x, y, this.font]);
      },
      strokeText: (...args) => { canvas.draws.push(['stroke', ...args]); },
      getImageData: () => ({ data: new Uint8ClampedArray(4) }),
      putImageData() {}, drawImage: (...args) => { canvas.draws.push(['image', ...args]); },
    };
  });
  const root = document.getElementById('maptext');
  const layer = new MaptextLayer(root, html => {
    const template = document.createElement('template');
    template.innerHTML = html;
    return template.content;
  });
  return { layer, root, window };
}

test('SPLURT TOP,LEFT screentips align at the bottom of the 480px box in both render paths', t => {
  const { layer, root } = fixture(t);
  const [left, bottom] = screenPositions('TOP,LEFT', 15, 15)[0];
  assert.deepEqual([left, bottom], [0, 448]);
  const html = "<span class='context' style='text-align: center; color: white'>Airlock</span>";
  const box = { mx: 0, my: 10, w: 480, h: 480 };
  const [x, y] = maptextDomPosition(left, bottom, 480, box);
  assert.deepEqual([x, y], [0, -458]);
  layer.update([{ key: 'tip', html, x, y, w: box.w, h: box.h, alpha: 1 }]);
  const item = root.querySelector('.mt');
  assert.equal(item.style.textAlign, 'center');
  assert.equal(item.style.alignContent, 'end');
  const raster = layer.raster({ ...box, html });
  const [, rasterBottom] = maptextRasterPosition(left, bottom, box, raster);
  const baseline = 480 - (rasterBottom + raster.height) + raster.canvas.baseline;
  assert.equal(baseline, 20);

  const worldText = { ...box, mx: -16, my: 2, w: 64, h: 16 };
  const rune = layer.raster({ ...worldText, html: '<span>Speech</span>' });
  const [, runeBottom] = maptextRasterPosition(32, 32, worldText, rune);
  assert.equal(runeBottom + rune.height - rune.canvas.baseline, 36);
  for (const [align, expected] of [['top', 'start'], ['middle', 'center'], ['bottom', 'end']]) {
    layer.update([{ key: 'tip', html: `<span style="vertical-align:${align}">Airlock</span>`, x, y, w: 480, h: 480, alpha: 1 }]);
    assert.equal(item.style.alignContent, expected);
  }
});

test('Latin and CJK use HiDPI texels while layout, overflow bounds, and styling stay logical', t => {
  const { layer } = fixture(t);
  const examples = ['中文测试 无法挣脱', 'Examine: Outer Window'];
  for (const [display, scale] of [[1, 2], [1.5, 2], [2.5, 3], [4, 4], [5, 4]]) {
    layer.setDisplayScale(display);
    assert.equal(maptextRasterScale(display), scale);
    for (const text of examples) {
      const raster = layer.raster({ html: `<span>${text}</span>`, w: 100, h: 30 });
      assert.deepEqual([raster.x, raster.y, raster.width, raster.height], [-1, -1, 102, 32]);
      assert.deepEqual([raster.canvas.width, raster.canvas.height], [102 * scale, 32 * scale]);
      assert.deepEqual(raster.canvas.scale, [scale, scale]);
      assert.equal(raster.canvas.text, text);
    }
  }
});

test('a change of raster density or box size changes the raster key, and zooming back reuses it', t => {
  const { layer } = fixture(t);
  const request = { html: '你好 Hello', w: 52.25, h: 12.5 };
  const raster = layer.raster(request);
  assert.deepEqual([raster.width, raster.height], [54.25, 14.5]);
  assert.deepEqual([raster.canvas.width, raster.canvas.height], [109, 29]);
  layer.setDisplayScale(1.5);
  assert.equal(layer.raster(request), raster);
  layer.setDisplayScale(2.5);
  const zoomed = layer.raster(request);
  assert.notEqual(zoomed, raster);
  assert.equal(zoomed.canvas.height, 44);
  assert.notEqual(layer.raster({ ...request, w: 52.5 }), zoomed);
  layer.setDisplayScale(1);
  assert.equal(layer.raster(request), raster);
  const tinted = layer.raster({ ...request, colors: ['#ff0000'] });
  assert.notEqual(tinted.canvas, raster.canvas);
  assert.deepEqual([tinted.width, tinted.height, tinted.canvas.width, tinted.canvas.height], [54.25, 14.5, 109, 29]);
});

test('raster cache evicts the least recently used entry at the entry and byte limits', t => {
  const { layer } = fixture(t);
  const query = id => ({ html: String(id), w: 30, h: 10 });
  const first = layer.raster(query(0)), second = layer.raster(query(1));
  for (let i = 2; i < 256; i++) layer.raster(query(i));
  assert.equal(layer.raster(query(0)), first);
  layer.raster(query(256));
  assert.equal(layer.raster(query(0)), first);
  assert.notEqual(layer.raster(query(1)), second);

  layer.setDisplayScale(4);
  // Simulate full-box ink so tight-cropping preserves the 2000x2000 surface to exercise byte-limit eviction.
  const fullRange = t.mock.method(document, 'createRange', () => ({
    selectNodeContents() {},
    setStart() {}, setEnd() {},
    getClientRects: () => [{ left: 0, top: 0, width: 498, height: 498 }],
  }));
  const large = id => ({ html: String(id), w: 498, h: 498 });
  const a = layer.raster(large('a')), b = layer.raster(large('b'));
  assert.deepEqual([a.canvas.width, a.canvas.height], [2000, 2000]);
  assert.equal(layer.raster(large('a')), a);
  layer.raster(large('c'));
  assert.equal(layer.raster(large('a')), a);
  assert.notEqual(layer.raster(large('b')), b);
  fullRange.mock.restore();

  const colored = id => ({ ...query(id), colors: ['#ff0000'] });
  const color = layer.raster(colored(0)), old = layer.raster(colored(1));
  for (let i = 2; i < 128; i++) layer.raster(colored(i));
  assert.equal(layer.raster(colored(0)), color);
  layer.raster(colored(128));
  assert.notEqual(layer.raster(colored(1)), old);
});

test('sparse full-viewport screentip tight-crops to ink bounds while preserving raster alignment', t => {
  const { layer } = fixture(t);
  layer.setDisplayScale(2);
  const box = { mx: 0, my: 10, w: 672, h: 480 };
  const raster = layer.raster({ ...box, html: "<span class='context' style='text-align: center; color: white'>墙</span>" });
  assert.ok(raster.canvas.width * raster.canvas.height < 1348 * 964 * 0.05,
    `expected tight crop well below 5% of 1348x964, got ${raster.canvas.width}x${raster.canvas.height}`);
  const [, rasterBottom] = maptextRasterPosition(0, 448, box, raster);
  const baseline = 480 - (rasterBottom + raster.height) + raster.canvas.baseline;
  assert.equal(baseline, 20);
});

test('rich XHTML fallback decodes at the requested density even across a zoom change', async t => {
  const { layer } = fixture(t);
  const blobs = [], decodes = [];
  t.mock.method(URL, 'createObjectURL', blob => { blobs.push(blob); return 'blob:maptext-fixture'; });
  t.mock.method(URL, 'revokeObjectURL', () => {});
  mockGlobals(t, { Image: class {
    decode() { return new Promise(resolve => decodes.push(resolve)); }
  } });
  const request = { html: '<ul><li>中文 Hello</li></ul>', w: 100, h: 30 };
  const revision = maptextRevision();
  assert.equal(layer.raster(request), null);
  assert.equal(layer.raster(request), null);
  layer.setDisplayScale(4);
  assert.equal(layer.raster(request), null);
  assert.equal(decodes.length, 2);
  assert.match(await blobs[0].text(), /width="204" height="64" viewBox="0 0 102 32"/);
  assert.match(await blobs[1].text(), /width="408" height="128" viewBox="0 0 102 32"/);
  assert.match(await blobs[1].text(), /中文 Hello/);
  assert.match(await blobs[1].text(), /align-content:end/);
  decodes[0]();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(layer.raster(request), null);
  decodes[1]();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(maptextRevision(), revision + 2);
  assert.equal(layer.raster(request).canvas.width, 408);
  layer.setDisplayScale(2);
  assert.equal(layer.raster(request).canvas.width, 204);
});

test('HiDPI follows text through groups, relays and filters without promoting input-only world plates', () => {
  const nodes = new Map([
    ['group', { sources: [] }], ['runechat', { sources: ['group'] }],
    ['world', { sources: ['light'] }], ['light', { sources: [] }],
    ['hud', { sources: ['runechat', 'world'] }], ['mask consumer', { sources: ['hud'] }],
  ]);
  assert.deepEqual([...maptextSurfaceNodes(nodes, new Set(['group']))], ['group', 'runechat', 'hud', 'mask consumer']);
});

test('inline speech waits for the icon, then draws it and the adjacent text without an implicit outline', async t => {
  const { layer, window } = fixture(t, { getPropertyValue: () => '' });
  let finish;
  const ready = new Promise(resolve => { finish = resolve; });
  let loaded = false;
  for (const [name, get] of Object.entries({ complete: () => loaded, naturalWidth: () => loaded ? 12 : 0 })) {
    const original = Object.getOwnPropertyDescriptor(window.HTMLImageElement.prototype, name);
    Object.defineProperty(window.HTMLImageElement.prototype, name, { configurable: true, get });
    t.after(() => Object.defineProperty(window.HTMLImageElement.prototype, name, original));
  }
  window.HTMLImageElement.prototype.decode = () => ready;
  const request = { html: '<span><img src="/rsc/language.png" style="width:12px;height:12px">Say</span>', w: 100, h: 30 };
  const revision = maptextRevision();
  assert.equal(layer.raster(request), null);
  assert.equal(layer.rasterFailed(request), false);
  loaded = true;
  finish();
  await new Promise(resolve => setImmediate(resolve));
  const raster = layer.raster(request);
  assert.equal(maptextRevision(), revision + 1);
  assert.equal(raster.canvas.width, 200);
  assert.deepEqual(raster.canvas.draws.map(([kind]) => kind), ['image', 'text']);
  assert.deepEqual(raster.canvas.draws[0].slice(2), [0, 0, 12, 12]);
  assert.equal(raster.canvas.text, 'Say');
});

test('a 480px TOP,LEFT screentip keeps its authored CJK font and top-center placement with an inline icon', async t => {
  const classes = new Set();
  const css = maptextStyle('.context { text-align: center; font-family: "Fusion Pixel Fixture", serif; }', '#maptext', classes);
  const { root, window } = fixture(t, {}, css + '\n.dmrun-inline-icon { vertical-align: middle; }');
  const layer = new MaptextLayer(root, html => sanitize(html, () => {}, { allowStyle: true, classes }));
  setMaptextCss(css);
  t.after(() => setMaptextCss(''));
  window.HTMLImageElement.prototype.decode = async function () {
    Object.defineProperties(this, { complete: { value: true }, naturalWidth: { value: 12 }, naturalHeight: { value: 12 } });
  };
  const imagePng = 'data:image/png;base64,iVBORw0KGgo=';
  t.mock.method(window.HTMLCanvasElement.prototype, 'toDataURL', () => imagePng);
  const faces = skinFontFaces(`
    /* @font-face {font-family: ignored;src:url(no.woff2)} */
    @font-face {font-family: "Fusion Pixel Fixture"; src: url("fonts/pixel.otf") format("opentype");}
    @font-face {font-family: Other; src: url(/rsc/fonts/other.woff2);}
    @font-face {font-family: External; src: url(https://example.org/font.otf);}
  `);
  assert.deepEqual(faces, [{ family: 'Fusion Pixel Fixture', file: 'fonts/pixel.otf' }, { family: 'Other', file: 'fonts/other.woff2' }]);
  const fonts = [], blobs = [];
  Object.defineProperty(document, 'fonts', { value: { add: face => fonts.push(face.family) } });
  mockGlobals(t, {
    FontFace: class {
      constructor(family) { this.family = family; }
      async load() { return this; }
    },
    fetch: async path => ({ ok: true, arrayBuffer: async () => {
      const data = new ArrayBuffer(path.endsWith('pixel.otf') ? 512 * 1024 : 40);
      new Uint8Array(data).set(Buffer.from(path.endsWith('pixel.otf') ? 'OTTO' : 'wOF2'));
      return data;
    } }),
    Image: class { async decode() {} },
  });
  t.mock.method(URL, 'createObjectURL', blob => { blobs.push(blob); return 'blob:rich-font-fixture'; });
  t.mock.method(URL, 'revokeObjectURL', () => {});
  await Promise.all(faces.map(({ family, file }) => loadFonts([file], path => '/rsc/' + path, undefined, family)));
  assert.deepEqual(fonts.sort(), ['Fusion Pixel Fixture', 'Other']);
  const [left, bottom] = screenPositions('TOP,LEFT', 15, 15)[0];
  const box = { mx: 0, my: 10, w: 480, h: 480 };
  const [x, y] = maptextDomPosition(left, bottom, 480, box);
  const tip = (text, extra = '') => `<span class="context"><img class="dmrun-inline-icon" src="/rsc/language.png" style="width:12px;height:12px">${text}</span>${extra}`;
  const request = { ...box, html: tip('中文') };
  layer.update([{ key: 'tip', ...request, x, y, alpha: 1 }]);
  const item = root.querySelector('.mt'), label = item.querySelector('.context');
  assert.ok(label);
  assert.equal(window.getComputedStyle(label).fontFamily, '"Fusion Pixel Fixture", serif');
  assert.equal(window.getComputedStyle(label.querySelector('img')).verticalAlign, 'middle');
  assert.equal(item.style.textAlign, 'center');
  assert.equal(item.style.alignContent, 'end');
  assert.equal(parseFloat(item.style.top) + parseFloat(item.style.height), 22);

  layer.update([{ key: 'status', ...box, html: '<div style="text-align:center" valign="top">ALERT</div>', x, y, alpha: 1 }]);
  const statusEl = root.querySelector('.mt');
  assert.equal(statusEl.style.alignContent, 'start');
  assert.equal(statusEl.style.textAlign, 'center');
  layer.update([{ key: 'tip', ...request, x, y, alpha: 1 }]);

  assert.equal(layer.raster(request), null);
  await new Promise(resolve => setImmediate(resolve));
  const simple = layer.raster(request);
  assert.equal(simple.canvas.text, '中文');
  assert.equal(blobs.length, 0);
  const [, , glyphX, glyphY, font] = simple.canvas.draws.find(([kind]) => kind === 'text');
  const [rasterLeft, rasterBottom] = maptextRasterPosition(left, bottom, box, simple);
  assert.equal(rasterLeft + glyphX + 10, 240);
  assert.equal(480 - rasterBottom - simple.height + glyphY, 20);
  assert.match(font, /"Fusion Pixel Fixture", serif$/);
  assert.ok(simple.canvas.draws.some(([kind]) => kind === 'image'));
  for (const text of ['中文', 'Say']) {
    const rich = { ...box, html: tip(text, '<hr>') };
    assert.equal(layer.raster(rich), null);
    await new Promise(resolve => setImmediate(resolve));
    assert.ok(layer.raster(rich));
    const svg = await blobs.at(-1).text();
    assert.match(svg, /width:480px;height:480px;align-content:end;text-align:center/);
    assert.match(svg, /#maptext \.context \{ text-align: center; font-family: &quot;Fusion Pixel Fixture&quot;, serif; \}/);
    assert.match(svg, /class="context"/);
    assert.match(svg, /@font-face\{font-family:&quot;Fusion Pixel Fixture&quot;;src:url\(data:font\/otf;base64,/);
    assert.ok(svg.length > 512 * 1024);
    assert.doesNotMatch(svg, /font\/woff2|\/rsc\/language.png/);
    assert.ok(svg.includes(`src="${imagePng}"`));
  }
});

test('an arbitrary skin TTF invalidates fallback rasters on arrival and uses integer texels at fractional zoom', async t => {
  const css = '#maptext .center { font-family: "Game Dot", "TinyUnicode", sans-serif; }';
  const { layer, root } = fixture(t, {}, css);
  const fonts = [], requests = [];
  const ready = Promise.withResolvers();
  const second = Promise.withResolvers();
  Object.defineProperty(document, 'fonts', { value: { add: face => fonts.push(face.family) } });
  mockGlobals(t, {
    FontFace: class {
      constructor(family) { this.family = family; }
      async load() { return this; }
    },
    fetch: async url => {
      requests.push(url);
      return url.endsWith('dot.ttf') ? ready.promise : second.promise;
    },
  });
  const request = { html: '<span class="center">中 A</span>', w: 50.25, h: 20.5 };
  const tinted = { ...request, colors: ['#a7bc90'] };
  layer.setDisplayScale(1.4);
  const original = layer.raster(request);
  const originalTint = layer.raster(tinted);
  assert.equal(original.pixelated, false);
  assert.deepEqual(original.canvas.scale, [105 / 52.25, 2]);

  const revisions = [];
  const before = maptextRevision();
  const notify = () => revisions.push(maptextRevision());
  const url = path => '/play/rsc/fonts/' + path;
  const fontsReady = Promise.all([
    loadFonts(['dot.ttf'], url, notify, ['Game Dot', 'Fixture Bitmap Mono']),
    loadFonts(['fusion.ttf'], url, notify, 'Fusion Pixel 8px Mono zh_hans'),
  ]);
  const reply = { ok: true, arrayBuffer: async () => new ArrayBuffer(32) };
  ready.resolve(reply);
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(revisions, [before + 1], 'redraw signal arrives before other fonts settle');
  assert.deepEqual(new Set(fonts), new Set(['Game Dot', 'Fixture Bitmap Mono']));
  assert.notEqual(layer.raster(tinted), originalTint);
  const newRaster = layer.raster(request);
  assert.notEqual(newRaster, original);
  assert.equal(newRaster.pixelated, true);

  for (const [zoom, density] of [[0.65, 1], [1.4, 1], [1.6, 2], [2.4, 2], [2.6, 3], [4.8, 4]]) {
    layer.setDisplayScale(zoom);
    const raster = layer.raster(request);
    assert.equal(maptextRasterScale(zoom, true), density);
    assert.deepEqual(raster.canvas.scale, [density, density]);
    const [, , x, y, font] = raster.canvas.draws.find(([kind]) => kind === 'text');
    assert.equal(x * density, Math.round(x * density));
    assert.equal(y * density, Math.round(y * density));
    assert.match(font, /"Game Dot", "TinyUnicode", sans-serif$/);
  }
  layer.update([{ key: 'speech', ...request, x: 5, y: 10, alpha: 1 }], true);
  assert.ok(root.querySelector('.mt canvas'), 'legacy maptext also presents the crisp raster');

  second.resolve(reply);
  await fontsReady;
  assert.deepEqual(revisions, [before + 1, before + 2]);
  assert.ok(fonts.includes('Fusion Pixel 8px'));
  assert.ok(fonts.includes('Fusion Pixel 8px Mono zh_hans'));
  assert.deepEqual(requests, ['/play/rsc/fonts/dot.ttf', '/play/rsc/fonts/fusion.ttf']);
  assert.match(tooltipFontFaces('https://example.test'),
    /font-family:"Fixture Bitmap Mono";src:url\("https:\/\/example\.test\/play\/rsc\/fonts\/dot\.ttf"\)/);
});
