// Zero-dependency, XSS-safe Markdown-to-DOM renderer for DMRun release notes & changelogs.
// Uses strictly createElement + textContent (zero innerHTML) with https?/mailto link validation.

const SAFE_URL_RE = /^(?:https?:\/\/|mailto:)/i;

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
