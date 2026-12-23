import { serverPath } from './server-path.js';

// Chat HTML can format text and send game links to Topic().
const HTML_NS = 'http://www.w3.org/1999/xhtml';
const ALLOWED_TAGS = new Set(['span', 'b', 'i', 'u', 'div', 'br', 'font', 'big', 'small', 'a', 'hr', 'p', 'h1', 'h2', 'h3', 'img']);
const DROPPED_TAGS = new Set(['script', 'style', 'iframe', 'object', 'embed', 'template', 'noscript']);
const CHAT_CLASSES = new Set(['warning', 'danger', 'userdanger', 'notice', 'info', 'boldannounce', 'purple', 'boxed_message', 'admin',
  'center', 'maptext', 'context', 'subcontext', 'small', 'big', 'italics', 'bold', 'langchat', 'icon', 'dmrun-inline-icon']);
const TEXT_STYLES = new Set(['color', 'font-family', 'font-size', 'font-weight', 'font-style', 'text-align',
  'line-height', 'text-decoration', 'vertical-align', 'letter-spacing', 'text-shadow', '-dm-text-outline']);
const FONT_SIZES = ['x-small', 'small', 'medium', 'large', 'x-large', 'xx-large', 'xxx-large'];
const MAX_HTML = 256 * 1024;

function isColor(value: string): boolean {
  return /^(?:#[a-f\d]{3,8}|[a-z]+|(?:rgba?|hsla?|hwb|oklch|oklab|lch|lab)\([\d.+%,eE /-]+\))$/i.test(value);
}

const DIMENSION = /^(?:auto|0|\d{1,4}(?:\.\d{1,3})?(?:px|pt|em|rem|%))$/i;
const FONT_FAMILY = /^(?:[\p{L}\p{N}_ .,-]|"[\p{L}\p{N}_ .,-]+"|'[\p{L}\p{N}_ .,-]+')+$/u;
const SHADOW_LENGTH = /^(?:-?(?:\d{1,3}(?:\.\d+)?|\.\d+)px|0)$/i;
const splitCssList = (value: string) => value.split(/,(?![^(]*\))/);

function isTextShadow(value: string): boolean {
  if (value === 'none') return true;
  const shadows = splitCssList(value);
  return shadows.length <= 8 && shadows.every(shadow => {
    const tokens = shadow.trim().match(/\S+\([^()]*\)|\S+/g) ?? [];
    const lengths = tokens.filter(token => SHADOW_LENGTH.test(token));
    const colors = tokens.filter(token => isColor(token));
    return (lengths.length === 2 || (lengths.length === 3 && !lengths[2].startsWith('-')))
      && colors.length <= 1 && lengths.length + colors.length === tokens.length;
  });
}

/** BYOND's authored outline becomes a centered thin glyph stroke. */
export function outlineStyle(value: string): string {
  const outline = /^(\d{1,3}(?:\.\d{1,3})?)px\s+(.+)$/.exec(value.trim());
  return outline && isColor(outline[2])
    ? `-webkit-text-stroke: ${outline[1]}px ${outline[2]}; paint-order: stroke fill`
    : '';
}

function splitStyleDeclarations(style: string): string[] {
  const decls: string[] = [];
  let start = 0;
  let quote = '';
  for (let i = 0; i < style.length; i++) {
    const ch = style[i];
    if (quote) {
      if (ch === quote) quote = '';
    } else if (ch === '"' || ch === "'") {
      quote = ch;
    } else if (ch === ';') {
      decls.push(style.slice(start, i));
      start = i + 1;
    }
  }
  if (start < style.length) decls.push(style.slice(start));
  return decls;
}

/** Expand a CSS `font:` shorthand value into individual `property: value` pairs,
 * also recovering a trailing property glued directly after a closing quote
 * (e.g. TG's status display marquee `font:12pt 'TinyUnicode'text-align:right`). */
function expandFontShorthandValue(val: string): Array<[string, string]> | null {
  let pos = 0;
  let styleVal = '';
  let weightVal = '';
  let sizeVal = '';
  let lhVal = '';
  while (pos < val.length) {
    while (pos < val.length && /\s/.test(val[pos])) pos++;
    if (pos >= val.length || val[pos] === "'" || val[pos] === '"') break;
    const tokStart = pos;
    while (pos < val.length && !/\s/.test(val[pos])) pos++;
    const tok = val.slice(tokStart, pos);
    const low = tok.toLowerCase();
    if (low === 'italic' || low === 'oblique') { styleVal = low; continue; }
    if (low === 'bold' || low === 'bolder' || low === 'lighter' || /^[1-9]00$/.test(low)) { weightVal = low; continue; }
    if (low === 'normal' || low === 'small-caps') continue;
    const slash = tok.indexOf('/');
    const szPart = slash >= 0 ? tok.slice(0, slash) : tok;
    const lhPart = slash >= 0 ? tok.slice(slash + 1) : '';
    if (/^(?:\d+(?:\.\d+)?|\.\d+)(?:px|pt|em|rem|%)$/i.test(szPart)) {
      if (slash >= 0 && !/^(?:normal|(?:\d+(?:\.\d+)?|\.\d+)(?:px|pt|em|rem|%)?)$/i.test(lhPart)) {
        return null;
      }
      sizeVal = szPart;
      if (lhPart) lhVal = lhPart;
      break;
    }
    pos = tokStart;
    break;
  }
  if (!sizeVal) return null;
  const out: Array<[string, string]> = [];
  if (styleVal) out.push(['font-style', styleVal]);
  if (weightVal) out.push(['font-weight', weightVal]);
  out.push(['font-size', sizeVal]);
  if (lhVal) out.push(['line-height', lhVal]);

  const rest = val.slice(pos).trim();
  if (rest) {
    const glued = /^((?:(?:"[^"]*"|'[^']*'|[^,:;]+)(?:\s*,\s*(?:"[^"]*"|'[^']*'|[^,:;]+))*?))\s*([a-z][a-z-]*)\s*:\s*([^;]+)$/i.exec(rest);
    if (glued && /['"]\s*$/.test(glued[1])) {
      out.push(['font-family', glued[1].trim()]);
      out.push([glued[2].trim().toLowerCase(), glued[3].trim()]);
    } else {
      out.push(['font-family', rest]);
    }
  }
  return out;
}

/** Reduce a style attribute to literal text styling. */
export function safeStyle(style: string, image = false): string {
  if (style.length > MAX_HTML) return '';
  const declarations: string[] = [];
  const pushSafe = (property: string, value: string) => {
    if (!value || /[<>\u0000-\u001f\u007f{}\\]|\/\*/.test(value)) return;
    if (image && (property === 'width' || property === 'height')) {
      if (DIMENSION.test(value)) declarations.push(`${property}: ${value}`);
      return;
    }
    if (!TEXT_STYLES.has(property) || (image && property !== 'vertical-align')) return;
    if (property === '-dm-text-outline') {
      const css = outlineStyle(value);
      if (css) declarations.push(css);
    } else {
      const safe = property === 'color' ? isColor(value)
        : property === 'font-family' ? FONT_FAMILY.test(value)
        : property === 'text-shadow' ? isTextShadow(value)
        : /^[\w .+%#,-]+$/.test(value);
      if (safe) declarations.push(`${property}: ${value}`);
    }
  };
  for (const declaration of splitStyleDeclarations(style)) {
    const colon = declaration.indexOf(':');
    if (colon < 0) continue;
    const property = declaration.slice(0, colon).trim().toLowerCase();
    const value = declaration.slice(colon + 1).trim();
    if (/[<>\u0000-\u001f\u007f{}\\]|\/\*/.test(value)) continue;
    if (!image && property === 'font') {
      const expanded = expandFontShorthandValue(value);
      if (expanded) {
        for (const [prop, val] of expanded) pushSafe(prop, val);
      }
      continue;
    }
    pushSafe(property, value);
  }
  return declarations.join('; ');
}

function topicHref(value: string): string | undefined {
  const href = value.trim();
  if (/[\u0000-\u001f\u007f]/.test(href)) return;
  if (href.startsWith('?')) return href;
  if (/^byond:\/\/\?/i.test(href)) return 'byond://' + href.slice('byond://'.length);
}

/** Game cache aliases are scoped to the current browser session. */
export function cacheResourceUrl(scope: string, path: string): string {
  return serverPath(`/cache/${encodeURIComponent(scope)}/${path}`);
}

function safeImageSource(value: string, cacheScope?: string): string | undefined {
  const src = value.trim();
  if (src.startsWith('data:')) {
    const match = /^data:image\/(png|gif);base64,([A-Za-z0-9+/]+={0,2})$/.exec(src);
    if (!match || src.length > 192 * 1024 || match[2].length % 4) return;
    const magic = atob(match[2].slice(0, 12));
    if (match[1] === 'png' ? magic.startsWith('\x89PNG\r\n\x1a\n') : /^GIF8[79]a/.test(magic)) return src;
    return;
  }
  // SPLURT's local asset transport emits bare content-hashed image aliases.
  const path = /^asset\.[a-f\d]{32}\.(?:png|gif)$/i.test(src) ? `browse/${src}` : src;
  const match = /^(\/?rsc\/|browse\/)([^?#]+)(\?[^#]*)?$/.exec(path);
  if (!match || path.length > 4096 || /[\\\s\u0000-\u001f\u007f<>"']/.test(path)) return;
  try {
    if (!/\.(?:dmi|png|gif|jpe?g|bmp|webp|avif)$/i.test(decodeURIComponent(match[2]))) return;
    if (match[2].split('/').some(part => {
      const decoded = decodeURIComponent(part);
      return !decoded || decoded === '.' || decoded === '..' || /[/\\\u0000-\u001f\u007f]/.test(decoded);
    })) return;
  } catch { return; }
  if (match[1] === 'browse/') return cacheScope ? cacheResourceUrl(cacheScope, match[2] + (match[3] ?? '')) : path;
  return serverPath(path.startsWith('/') ? path : '/' + path);
}

/** Legacy sizes are 1 to 7, a signed value is relative to the default of 3. */
function fontSize(value: string): string | undefined {
  const match = /^\s*([+-]?)(\d{1,2})\s*$/.exec(value);
  if (!match) return;
  const level = match[1] ? 3 + Number(match[1] + match[2]) : Number(match[2]);
  return FONT_SIZES[Math.max(1, Math.min(7, level)) - 1];
}

export interface SanitizeOptions {
  allowStyle?: boolean;
  classes?: ReadonlySet<string>;
  cacheScope?: string;
}

export function sanitize(html: string, onTopic: (href: string) => void, options: boolean | SanitizeOptions = false): DocumentFragment {
  const { allowStyle, classes: skinClasses, cacheScope } = typeof options === 'boolean' ? { allowStyle: options } : options;
  const out = document.createDocumentFragment();
  if (html.length > MAX_HTML) return out;
  // Template contents are inert, including resource URLs on elements we discard.
  const template = document.createElement('template');
  template.innerHTML = html;
  const pending: { next: ChildNode | null; dst: Node }[] = [{ next: template.content.firstChild, dst: out }];
  while (pending.length) {
    const branch = pending[pending.length - 1];
    const node = branch.next;
    if (!node) {
      pending.pop();
      continue;
    }
    branch.next = node.nextSibling;
    if (node.nodeType === Node.TEXT_NODE) {
      branch.dst.appendChild(document.createTextNode(node.textContent ?? ''));
      continue;
    }
    if (node.nodeType !== Node.ELEMENT_NODE) continue;
    const el = node as Element;
    const tag = el.localName;
    if (el.namespaceURI !== HTML_NS || DROPPED_TAGS.has(tag)) continue;

    let dst = branch.dst;
    if (ALLOWED_TAGS.has(tag)) {
      const src = tag === 'img' ? safeImageSource(el.getAttribute('src') ?? '', cacheScope) : undefined;
      if (tag === 'img' && !src) continue;
      const copy = document.createElement(tag === 'font' ? 'span' : tag);
      const classes = (el.getAttribute('class') ?? '').split(/\s+/).filter(cls => CHAT_CLASSES.has(cls) || skinClasses?.has(cls) || (tag === 'img' && /^icon-[\w-]+$/.test(cls)));
      if (classes.length) copy.className = classes.join(' ');
      const style = allowStyle ? safeStyle(el.getAttribute('style') ?? '', tag === 'img') : '';
      if (style) copy.setAttribute('style', style);
      const face = allowStyle && tag === 'font' ? el.getAttribute('face') : null;
      if (face && !copy.style.fontFamily && FONT_FAMILY.test(face)) {
        // Legacy markup uses literal family names. CSS requires quotes around
        // names with tokens such as the "12px" in Fusion Pixel's family.
        const family = face.split(',').map(name => {
          const value = name.trim();
          return /[ '"]/.test(value) && !/^(['"]).*\1$/.test(value) ? JSON.stringify(value) : value;
        }).join(', ');
        copy.style.fontFamily = family;
      }
      const size = allowStyle && tag === 'font' ? fontSize(el.getAttribute('size') ?? '') : undefined;
      if (size && !copy.style.fontSize) copy.style.fontSize = size;
      const color = el.getAttribute('color')?.trim();
      if (tag !== 'img' && color && isColor(color)) copy.style.color = color;
      if (allowStyle && tag !== 'img') {
        const valign = el.getAttribute('valign')?.trim().toLowerCase();
        if (valign === 'top' || valign === 'middle' || valign === 'bottom' || valign === 'center') {
          copy.setAttribute('valign', valign);
          if (!copy.style.verticalAlign) copy.style.verticalAlign = valign === 'center' ? 'middle' : valign;
        }
        const align = el.getAttribute('align')?.trim().toLowerCase();
        if (align === 'left' || align === 'center' || align === 'right' || align === 'justify') {
          if (!copy.style.textAlign) copy.style.textAlign = align;
        }
      }
      if (src) {
        copy.setAttribute('alt', el.getAttribute('alt') ?? '');
        for (const dimension of ['width', 'height']) {
          const value = el.getAttribute(dimension);
          if (value && /^\d{1,4}$/.test(value) && Number(value) <= 2048) copy.setAttribute(dimension, value);
        }
        copy.addEventListener('error', () => { copy.style.display = 'none'; }, { once: true });
        copy.setAttribute('src', src);
      }
      if (tag === 'a') {
        const href = topicHref(el.getAttribute('href') ?? '');
        if (href) {
          copy.setAttribute('href', '#');
          copy.addEventListener('click', event => {
            event.preventDefault();
            onTopic(href);
          });
        }
      }
      dst.appendChild(copy);
      dst = copy;
    }
    if (el.firstChild) pending.push({ next: el.firstChild, dst });
  }
  return out;
}
