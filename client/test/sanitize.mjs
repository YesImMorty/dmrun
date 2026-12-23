import assert from 'node:assert/strict';
import { JSDOM } from 'jsdom';
import { safeStyle, sanitize } from '../dist/sanitize.js';

const { window } = new JSDOM('');
Object.assign(globalThis, { document: window.document, Node: window.Node });
const topics = [];
const render = (html, styles = false) => {
  const node = document.createElement('div');
  node.append(sanitize(html, href => topics.push(href), styles));
  return node;
};

const content = render(`
  <FoNt COLOR=" &#35;0f0 " class="notice docked" title="ignored">ok</FoNt>
  <unknown><b>bold</b></unknown><script>ignored</script><style>ignored</style>
  <iframe src="https://invalid.example/"></iframe><img src=" &#x64;ata:,ignored " alt="hidden">
  <svg><a href="?foreign=1"><text>ignored</text></a></svg>
  <a href=" &#x3f;src=1&amp;action=ok " target="_blank" onclick="ignored">first</a>
  <A HREF=" &#x42;YOND://?src=2&amp;action=ok">second</A>
  <a href=" &#x6a;avascript:void(0)">blocked</a>
  <a href="&#x6a;ava&#x9;script:void(0)">blocked</a>
  <a href="https://example.invalid/">blocked</a>
  <a href="byond://example.invalid:1234">blocked</a>
  <a href="?one=1&#10;two=2">blocked</a>
`);
const font = content.querySelector('span');
assert.equal(font.className, 'notice');
assert.equal(font.style.color, 'rgb(0, 255, 0)');
assert.equal(font.hasAttribute('title'), false);
assert.equal(content.querySelector('b').textContent, 'bold');
assert.equal(content.querySelector('script, style, iframe, img, svg, [src], [onclick], [target]'), null);
assert.ok(!content.textContent.includes('ignored'));
const links = [...content.querySelectorAll('a')];
assert.deepEqual(links.map(a => a.getAttribute('href')), ['#', '#', null, null, null, null, null]);
for (const [index, link] of links.entries()) {
  const click = new window.MouseEvent('click', { cancelable: true });
  link.dispatchEvent(click);
  assert.equal(click.defaultPrevented, index < 2);
}
assert.deepEqual(topics, ['?src=1&action=ok', 'byond://?src=2&action=ok']);

const css = ' COLOR : rgb(1 2 3 / .5); FONT-family: "Noto Sans", serif; line-height: 1.1; ' +
  'font-family: URL (example); font-size: var(--s); color: red/*comment*/; ' +
  'position: absolute; text-decoration: url(example); font-weight: expression (1); ' +
  'font-family: url\\28 example; color: ; -dm-text-outline: 2px #123';
assert.equal(safeStyle(css),
  'color: rgb(1 2 3 / .5); font-family: "Noto Sans", serif; line-height: 1.1; ' +
  '-webkit-text-stroke: 2px #123; paint-order: stroke fill');
const styled = '<span style=" &#67;OLOR:blue; font-family: u&#x72;l&#40;example&#41;; FONT-WEIGHT: bold">text</span>';
assert.equal(render(styled).firstChild.hasAttribute('style'), false);
assert.equal(render(styled, true).firstChild.getAttribute('style'), 'color: blue; font-weight: bold');
const legacyPixel = '<font face="Fusion Pixel 12px Mono zh_hans, monospace">像素提示</font>';
assert.equal(render(legacyPixel, true).firstChild.style.fontFamily, '"Fusion Pixel 12px Mono zh_hans", monospace');
assert.equal(render(legacyPixel).firstChild.hasAttribute('style'), false);

const fontSize = (size, attributes = '') => render(`<font size="${size}"${attributes}>x</font>`, true).firstChild.style.fontSize;
assert.deepEqual(['1', '2', '3', '4', '5', '6', '7'].map(size => fontSize(size)),
  ['x-small', 'small', 'medium', 'large', 'x-large', 'xx-large', 'xxx-large']);
assert.deepEqual([' +1 ', '-1', '+0', '+9', '-9', '0', '12'].map(size => fontSize(size)),
  ['large', 'small', 'medium', 'xxx-large', 'x-small', 'x-small', 'xxx-large']);
for (const size of ['', 'big', '20px', '3em', '+', '--1', '1;color:red', '1e3', '100']) assert.equal(fontSize(size), '', size);
assert.equal(fontSize('5', ' style="font-size: 10px"'), '10px');
const sized = render('<font size="5" color="red" face="Arial">x</font>', true).firstChild;
assert.deepEqual([sized.style.fontSize, sized.style.color, sized.style.fontFamily], ['x-large', 'red', 'Arial']);
assert.equal(render('<font size="5">x</font>').firstChild.hasAttribute('style'), false);
assert.equal(render('<span size="5">x</span>', true).firstChild.hasAttribute('style'), false);

const png = 'data:image/png;base64,iVBORw0KGgo=';
const gif = 'data:image/gif;base64,R0lGODlhAQABAAAAACw=';
const hash = 'asset.0123456789abcdef0123456789abcdef.png';
const options = { allowStyle: true, classes: new Set(['fusion12', 'spess']), cacheScope: 'session' };
const inline = render(`
  <span class="center context fusion12 spess external"
    style="font-family: 'Fusion Pixel 12px Mono zh_hans', Pixellari; text-align:center; text-shadow: #345 0 1px .5px">
    <img class="icon" src="/rsc/language/png.png" width="12" height="13" style="width:1em; vertical-align:middle" onerror="ignored" srcset="https://tracker.invalid/x">
    <img class="dmrun-inline-icon" src="rsc/inline.png" height="oops">Say
    <img src="browse/current.png"><img src="${hash}"><img src="${png}"><img src="${gif}">
    <img src="//host/external.png"><img src="https://host/external.png"><img src="javascript:test">
    <img src="/rsc/%2e%2e/payload.png"><img src="/rsc/%2fpayload.png"><img src="browse/embedded.svg">
    <img src="data:image/svg+xml;base64,PHN2Zz4="><img src="data:image/png;base64,R0lGODlh">
    <img src="${png.slice(0, -1) + 'A'.repeat(192 * 1024) + '='}">
  </span>`, options);
const speech = inline.querySelector('span');
assert.equal(speech.className, 'center context fusion12 spess');
assert.match(speech.style.fontFamily, /Fusion Pixel 12px Mono zh_hans/);
assert.match(speech.getAttribute('style'), /text-shadow: #345 0 1px .5px/);
const images = [...speech.querySelectorAll('img')];
assert.deepEqual(images.map(img => img.getAttribute('src')), [
  '/rsc/language/png.png', '/rsc/inline.png', '/cache/session/current.png', '/cache/session/' + hash, png, gif,
]);
assert.equal(images[0].style.verticalAlign, 'middle');
assert.equal(images[0].style.width, '1em');
assert.equal(images[0].getAttribute('width'), '12');
assert.equal(images[0].hasAttribute('onerror'), false);
assert.equal(images[0].hasAttribute('srcset'), false);
assert.equal(images[1].hasAttribute('height'), false);
assert.match(images[1].nextSibling.textContent, /^Say/);
assert.equal(safeStyle('text-shadow:0 0 url(https://host/)'), '');

// CSS font: shorthand expansion (MeasureText & #out), including TG's missing-semicolon marquee quirk.
assert.equal(
  safeStyle("font: 12pt 'TinyUnicode'"),
  "font-size: 12pt; font-family: 'TinyUnicode'",
);
assert.equal(
  safeStyle('font: italic bold 10pt/1.4 "Noto Sans", sans-serif'),
  'font-style: italic; font-weight: bold; font-size: 10pt; line-height: 1.4; font-family: "Noto Sans", sans-serif',
);
assert.equal(
  safeStyle("font:12pt 'TinyUnicode'text-align:right; color:#ffaa00"),
  "font-size: 12pt; font-family: 'TinyUnicode'; text-align: right; color: #ffaa00",
);
assert.equal(
  safeStyle("font:12pt 'TinyUnicode'position:absolute"),
  "font-size: 12pt; font-family: 'TinyUnicode'",
);
assert.equal(safeStyle('font: 12pt url(https://evil.invalid/)'), 'font-size: 12pt');
assert.equal(safeStyle("font: 12pt/url(x) 'TinyUnicode'"), '');
assert.equal(safeStyle("font: 12pt 'TinyUnicode'", true), '');
const marquee = render('<span style="font:12pt \'TinyUnicode\'text-align:right">RED ALERT</span>', true).firstChild;
assert.equal(marquee.getAttribute('style'), "font-size: 12pt; font-family: 'TinyUnicode'; text-align: right");

const depth = 500;
assert.equal(render('<span>'.repeat(depth) + 'deep' + '</span>'.repeat(depth)).textContent, 'deep');
assert.equal(render('x'.repeat(256 * 1024 + 1)).textContent, '');
console.log('sanitizer allowlists, entities, and malformed input OK');
