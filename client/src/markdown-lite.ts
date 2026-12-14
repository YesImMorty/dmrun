// Zero-dependency, XSS-safe Markdown-to-DOM renderer for DMRun release notes & changelogs.
// Uses strictly createElement + textContent (zero innerHTML) with https?/mailto link validation.

const SAFE_URL_RE = /^(?:https?:\/\/|mailto:)/i;
const HR_LINE_RE = /^(?:---+|\*\*\*+|___+)$/;
const HEADING_LINE_RE = /^(#{1,4})\s+(.+?)\s*#*$/;
const EN_LANG_HEADING_RE = /^(?:english|en(?:-us|-gb)?)$/i;
const ZH_LANG_HEADING_RE = /^(?:简体中文|繁體中文|繁体中文|中文|chinese|zh(?:-hans|-hant|-cn|-tw)?)$/i;
const CJK_CHAR_RE = /[\u3400-\u9fff]/g;
const LATIN_CHAR_RE = /[A-Za-z]/g;

type ReleaseNoteLang = 'en' | 'zh' | 'neutral';

function trimHrAndBlankLines(lines: string[]): string[] {
  let start = 0;
  let end = lines.length;
  while (start < end && (!lines[start].trim() || HR_LINE_RE.test(lines[start].trim()))) {
    start += 1;
  }
  while (end > start && (!lines[end - 1].trim() || HR_LINE_RE.test(lines[end - 1].trim()))) {
    end -= 1;
  }
  return lines.slice(start, end);
}

function detectLanguageHeading(rawHeadingText: string): 'en' | 'zh' | null {
  const cleaned = rawHeadingText
    .replace(/[*_`~]/g, '')
    .replace(/[:：]/g, '')
    .trim();
  if (EN_LANG_HEADING_RE.test(cleaned)) return 'en';
  if (ZH_LANG_HEADING_RE.test(cleaned)) return 'zh';
  return null;
}

function classifyChunkLanguage(text: string): ReleaseNoteLang {
  const stripped = text
    .replace(/```[\s\S]*?```/g, ' ')
    .replace(/`[^`\n]+`/g, ' ')
    .replace(/https?:\/\/\S+/gi, ' ');
  const cjk = (stripped.match(CJK_CHAR_RE) ?? []).length;
  const latin = (stripped.match(LATIN_CHAR_RE) ?? []).length;
  const total = cjk + latin;
  if (total === 0) return 'neutral';
  if (cjk >= 6 && cjk / total >= 0.15) return 'zh';
  if (latin >= 16 && (cjk === 0 || cjk / total < 0.03)) return 'en';
  return 'neutral';
}

/**
 * Select the locale-appropriate section from bilingual (English + Chinese) release notes.
 *
 * - Chinese locales (`zh-Hans`, `zh-Hant`, `zh*`) receive the Chinese section.
 * - All other locales (`en`, `ja`, `ko`, `ru`, ...) receive the English section.
 * - Supports both explicit language headings (e.g. `### English` / `### 简体中文`) and
 *   `---`-separated bilingual blocks without explicit headings (e.g. v0.1.21).
 * - Returns the original Markdown untouched when the notes are monolingual or cannot be
 *   split unambiguously.
 */
export function selectLocalizedReleaseNotes(markdown: string, locale?: string | null): string {
  const normalized = (markdown ?? '').replace(/\r\n?/g, '\n').trim();
  if (!normalized) return '';

  const target: 'en' | 'zh' = /^zh(?:[-_]|$)/i.test((locale ?? '').trim()) ? 'zh' : 'en';
  const lines = normalized.split('\n');

  // Pass 1: Explicit language headings outside fenced code blocks.
  interface HeadingHit {
    lineIdx: number;
    level: number;
    lang: 'en' | 'zh' | null;
  }
  const headings: HeadingHit[] = [];
  let inFence = false;
  for (let i = 0; i < lines.length; i += 1) {
    const trimmed = lines[i].trim();
    if (trimmed.startsWith('```') || trimmed.startsWith('~~~')) {
      inFence = !inFence;
      continue;
    }
    if (inFence) continue;
    const m = trimmed.match(HEADING_LINE_RE);
    if (m) {
      headings.push({
        lineIdx: i,
        level: m[1].length,
        lang: detectLanguageHeading(m[2]),
      });
    }
  }

  // Find a heading level that defines both English and Chinese sections.
  const levelsByLang = new Map<number, Set<'en' | 'zh'>>();
  for (const h of headings) {
    if (!h.lang) continue;
    let set = levelsByLang.get(h.level);
    if (!set) {
      set = new Set();
      levelsByLang.set(h.level, set);
    }
    set.add(h.lang);
  }
  let splitLevel: number | null = null;
  for (const [level, langs] of levelsByLang.entries()) {
    if (langs.has('en') && langs.has('zh')) {
      if (splitLevel === null || level < splitLevel) {
        splitLevel = level;
      }
    }
  }

  if (splitLevel !== null) {
    const langHeadings = headings.filter((h) => h.level === splitLevel && h.lang !== null);
    const firstLangLine = langHeadings[0].lineIdx;
    const preamble = trimHrAndBlankLines(lines.slice(0, firstLangLine));

    const parts: string[] = [];
    if (preamble.length > 0) {
      parts.push(preamble.join('\n'));
    }

    let lastLangEnd = firstLangLine;
    for (let idx = 0; idx < langHeadings.length; idx += 1) {
      const cur = langHeadings[idx];
      let end = lines.length;
      for (const h of headings) {
        if (h.lineIdx > cur.lineIdx && h.level <= splitLevel) {
          end = h.lineIdx;
          break;
        }
      }
      if (end > lastLangEnd) lastLangEnd = end;
      if (cur.lang === target) {
        const body = trimHrAndBlankLines(lines.slice(cur.lineIdx + 1, end));
        if (body.length > 0) {
          parts.push(body.join('\n'));
        }
      }
    }

    if (lastLangEnd < lines.length) {
      const tail = trimHrAndBlankLines(lines.slice(lastLangEnd));
      if (tail.length > 0) {
        parts.push(tail.join('\n'));
      }
    }

    const joined = parts.join('\n\n').trim();
    if (joined) return joined;
  }

  // Pass 2: Horizontal-rule separated bilingual sections (e.g. English --- Chinese).
  const chunks: string[][] = [[]];
  inFence = false;
  for (const line of lines) {
    const trimmed = line.trim();
    if (trimmed.startsWith('```') || trimmed.startsWith('~~~')) {
      inFence = !inFence;
      chunks[chunks.length - 1].push(line);
      continue;
    }
    if (!inFence && HR_LINE_RE.test(trimmed)) {
      chunks.push([]);
      continue;
    }
    chunks[chunks.length - 1].push(line);
  }

  if (chunks.length >= 2) {
    const classified = chunks
      .map((c) => trimHrAndBlankLines(c).join('\n').trim())
      .filter((text) => text.length > 0)
      .map((text) => ({ text, lang: classifyChunkLanguage(text) }));
    const hasEn = classified.some((c) => c.lang === 'en');
    const hasZh = classified.some((c) => c.lang === 'zh');
    if (hasEn && hasZh) {
      const selected = classified
        .filter((c) => c.lang === 'neutral' || c.lang === target)
        .map((c) => c.text)
        .join('\n\n')
        .trim();
      if (selected) return selected;
    }
  }

  return normalized;
}

function appendInline(doc: Document, parent: Node, text: string): void {
  // Match inline code, bold, italic, or markdown links in a single left-to-right scan.
  const tokenRe = /`([^`\n]+)`|\*\*([^*\n]+)\*\*|__([^_\n]+)__|\*([^*\n]+)\*|\[([^\]\n]+)\]\(([^)\s]+)\)/g;
  let last = 0;
  let m: RegExpExecArray | null;
  while ((m = tokenRe.exec(text)) !== null) {
    if (m.index > last) {
      parent.appendChild(doc.createTextNode(text.slice(last, m.index)));
    }
    if (m[1] !== undefined) {
      const code = doc.createElement('code');
      code.textContent = m[1];
      parent.appendChild(code);
    } else if (m[2] !== undefined || m[3] !== undefined) {
      const strong = doc.createElement('strong');
      appendInline(doc, strong, m[2] ?? m[3]);
      parent.appendChild(strong);
    } else if (m[4] !== undefined) {
      const em = doc.createElement('em');
      appendInline(doc, em, m[4]);
      parent.appendChild(em);
    } else if (m[5] !== undefined && m[6] !== undefined) {
      const href = m[6].trim();
      if (SAFE_URL_RE.test(href)) {
        const a = doc.createElement('a');
        a.href = href;
        a.target = '_blank';
        a.rel = 'noopener noreferrer';
        a.textContent = m[5];
        parent.appendChild(a);
      } else {
        parent.appendChild(doc.createTextNode(m[5]));
      }
    }
    last = m.index + m[0].length;
  }
  if (last < text.length) {
    parent.appendChild(doc.createTextNode(text.slice(last)));
  }
}

/**
 * Render Markdown text cleanly into `container` as structured, theme-styled DOM nodes.
 */
export function renderMarkdownInto(doc: Document, container: HTMLElement, markdown: string): void {
  container.replaceChildren();
  const normalized = (markdown ?? '').replace(/\r\n?/g, '\n').trim();
  if (!normalized) return;

  const lines = normalized.split('\n');
  let i = 0;
  while (i < lines.length) {
    const raw = lines[i];
    const line = raw.trim();
    if (!line) {
      i += 1;
      continue;
    }

    // Fenced code block ```
    if (line.startsWith('```')) {
      i += 1;
      const codeLines: string[] = [];
      while (i < lines.length && !lines[i].trim().startsWith('```')) {
        codeLines.push(lines[i]);
        i += 1;
      }
      if (i < lines.length) i += 1;
      const pre = doc.createElement('pre');
      pre.className = 'dm-md-pre';
      const code = doc.createElement('code');
      code.textContent = codeLines.join('\n');
      pre.appendChild(code);
      container.appendChild(pre);
      continue;
    }

    // Horizontal rule
    if (/^(?:---+|\*\*\*+|___+)$/.test(line)) {
      const hr = doc.createElement('hr');
      hr.className = 'dm-md-hr';
      container.appendChild(hr);
      i += 1;
      continue;
    }

    // Headings (# to ####)
    const heading = line.match(/^(#{1,4})\s+(.+)$/);
    if (heading) {
      const level = Math.min(4, Math.max(1, heading[1].length));
      const tag = level === 1 ? 'h3' : level === 2 ? 'h4' : level === 3 ? 'h5' : 'h6';
      const h = doc.createElement(tag);
      h.className = `dm-md-h dm-md-h${level}`;
      appendInline(doc, h, heading[2].trim());
      container.appendChild(h);
      i += 1;
      continue;
    }

    // Blockquote (> ...)
    if (line.startsWith('>')) {
      const bq = doc.createElement('blockquote');
      bq.className = 'dm-md-quote';
      const qLines: string[] = [];
      while (i < lines.length && lines[i].trim().startsWith('>')) {
        qLines.push(lines[i].trim().replace(/^>\s?/, ''));
        i += 1;
      }
      appendInline(doc, bq, qLines.join(' '));
      container.appendChild(bq);
      continue;
    }

    // Unordered list (- / * / +)
    if (/^[-*+]\s+/.test(line)) {
      const ul = doc.createElement('ul');
      ul.className = 'dm-md-list';
      while (i < lines.length) {
        const cur = lines[i].trim();
        const item = cur.match(/^[-*+]\s+(.+)$/);
        if (!item) break;
        const li = doc.createElement('li');
        appendInline(doc, li, item[1]);
        ul.appendChild(li);
        i += 1;
      }
      container.appendChild(ul);
      continue;
    }

    // Ordered list (1. ...)
    if (/^\d+\.\s+/.test(line)) {
      const ol = doc.createElement('ol');
      ol.className = 'dm-md-list dm-md-ol';
      while (i < lines.length) {
        const cur = lines[i].trim();
        const item = cur.match(/^\d+\.\s+(.+)$/);
        if (!item) break;
        const li = doc.createElement('li');
        appendInline(doc, li, item[1]);
        ol.appendChild(li);
        i += 1;
      }
      container.appendChild(ol);
      continue;
    }

    // Paragraph (coalesce contiguous plain text lines)
    const paraLines: string[] = [];
    while (i < lines.length) {
      const cur = lines[i].trim();
      if (
        !cur ||
        cur.startsWith('```') ||
        cur.startsWith('>') ||
        /^#{1,4}\s+/.test(cur) ||
        /^[-*+]\s+/.test(cur) ||
        /^\d+\.\s+/.test(cur) ||
        /^(?:---+|\*\*\*+|___+)$/.test(cur)
      ) {
        break;
      }
      paraLines.push(cur);
      i += 1;
    }
    const p = doc.createElement('p');
    p.className = 'dm-md-p';
    appendInline(doc, p, paraLines.join(' '));
    container.appendChild(p);
  }
}
