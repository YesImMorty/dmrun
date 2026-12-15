import { $ } from './dom.js';
import { compositionGuard } from './input.js';
import { focusGameControl, text, translatedText } from './shell.js';

interface PanelOptions {
  signal?: AbortSignal;
  focus?: typeof focusGameControl;
}

// The fallback command bar shares a single submit path for the keyboard,
// virtual keyboard and pointer. A game-owned TGUI bar can replace it entirely.
export function bindCommandBar(
  field: HTMLInputElement, submit: (line: string) => boolean, useEscape: (event: KeyboardEvent) => boolean,
  { signal, focus = focusGameControl }: PanelOptions = {},
) {
  const doc = field.ownerDocument;
  const bar = doc.getElementById('cmdbar')!;
  const button = doc.getElementById('cmd-send') as HTMLButtonElement;
  const composing = compositionGuard(field);
  const send = () => {
    if (composing() || field.disabled || field.readOnly || bar.hidden || bar.inert || button.disabled) return;
    const line = field.value.trim();
    if (line && submit(line)) field.value = '';
  };
  field.addEventListener('keydown', event => {
    if (composing(event)) {
      event.stopPropagation();
      return;
    }
    if (event.key === 'Escape') {
      if (!useEscape(event)) event.preventDefault();
      focus('view');
    } else if (event.key === 'Enter' && !event.repeat) {
      event.preventDefault();
      send();
    }
  }, { signal });
  // Touch can end composition on blur between pointerdown and click. The
  // gesture which commits a candidate must never also submit the command.
  let selecting = false;
  button.addEventListener('pointerdown', () => { selecting = composing(); }, { signal });
  button.addEventListener('pointercancel', () => { selecting = false; }, { signal });
  button.addEventListener('mousedown', e => e.preventDefault(), { signal });
  button.addEventListener('click', () => {
    const skip = selecting || composing();
    selecting = false;
    if (skip || bar.hidden || bar.inert) return;
    send();
    focus('cmd');
  }, { signal });
  return composing;
}

const rendered = new WeakMap<HTMLElement, string[]>();
const searchGuards = new WeakMap<HTMLInputElement, ReturnType<typeof compositionGuard>>();

export function showCommands(verbs: string[], box = $('verbs'), select?: (verb: string) => void) {
  const doc = box.ownerDocument;
  const before = rendered.get(box);
  if (box.childElementCount && before?.length === verbs.length && verbs.every((v, i) => before[i] === v)) return;
  rendered.set(box, verbs.slice());
  // Preserve the actual focused input through periodic list changes. Replacing
  // it would discard both the active IME candidate and the selection range.
  const previous = verbs.length >= 9 ? box.querySelector<HTMLInputElement>('.verb-search') : null;
  if (previous) {
    while (previous.nextSibling) previous.nextSibling.remove();
  } else box.replaceChildren();
  if (!verbs.length) return;
  const buttons = verbs.map(verb => {
    const button = doc.createElement('button');
    button.type = 'button';
    button.textContent = verb;
    button.title = verb;
    button.onclick = () => {
      if (button.hidden || !box.contains(button)) return;
      if (select) return select(verb);
      $<HTMLInputElement>('cmd').value = verb + ' ';
      focusGameControl('cmd');
    };
    return button;
  });
  if (verbs.length >= 9) {
    const filter = previous ?? doc.createElement('input');
    if (!previous) {
      filter.type = 'search';
      filter.className = 'verb-search';
      filter.autocomplete = 'off';
      filter.spellcheck = false;
      filter.dataset.i18nLabel = filter.dataset.i18nPlaceholder = 'verbSearch';
      filter.setAttribute('aria-label', text('verbSearch'));
      filter.setAttribute('data-shell-control', '');
      filter.placeholder = text('verbSearch');
      searchGuards.set(filter, compositionGuard(filter));
      box.append(filter);
    }
    const empty = doc.createElement('span');
    translatedText(empty, 'verbEmpty');
    empty.className = 'muted';
    empty.setAttribute('role', 'status');
    const names = verbs.map(v => v.toLowerCase());
    const apply = () => {
      const q = filter.value.trim().toLowerCase();
      let matches = 0;
      buttons.forEach((b, i) => {
        b.hidden = !names[i].includes(q);
        if (!b.hidden) matches++;
      });
      empty.hidden = matches !== 0;
    };
    filter.oninput = () => {
      apply();
      box.scrollTop = 0;
    };
    const composing = searchGuards.get(filter)!;
    filter.onkeydown = e => {
      if (composing(e)) {
        e.stopPropagation();
        return;
      }
      if (e.key === 'Enter' && !e.repeat) {
        e.preventDefault();
        buttons.find(b => !b.hidden)?.click();
      }
      if (e.key === 'Escape' && filter.value) {
        e.preventDefault();
        filter.value = '';
        apply();
        box.scrollTop = 0;
      }
    };
    apply();
    box.append(empty);
  }
  box.append(...buttons);
}

export function bindChatHistory(out: HTMLElement, { signal, focus = focusGameControl }: PanelOptions = {}) {
  const jump = out.ownerDocument.getElementById('jump-latest') as HTMLButtonElement;
  const atEnd = () => out.scrollTop + out.clientHeight >= out.scrollHeight - 4;
  const visible = () => out.style.display !== 'none' && !!out.clientHeight;
  let following = true;
  const update = () => {
    // Hidden panels have zero geometry. Preserve the last visible scroll intent.
    if (visible()) following = atEnd();
    jump.hidden = following || !visible();
  };
  const resize = () => {
    if (following && visible()) out.scrollTop = out.scrollHeight;
    update();
  };
  out.addEventListener('scroll', update, { passive: true, signal });
  if (typeof ResizeObserver === 'function') {
    const observer = new ResizeObserver(resize);
    observer.observe(out);
    signal?.addEventListener('abort', () => observer.disconnect(), { once: true });
  }
  jump.addEventListener('click', () => {
    if (jump.hidden || !visible()) return;
    out.scrollTop = out.scrollHeight;
    update();
    focus('cmd');
  }, { signal });
  let queued = false;
  const flush = () => {
    queued = false;
    if (signal?.aborted) return;
    const shown = visible();
    if (following && shown) out.scrollTop = out.scrollHeight;
    jump.hidden = following || !shown;
  };
  const append = (item: HTMLElement) => {
    out.append(item);
    while (out.childElementCount > 1500) out.children[0].remove();
    if (queued) return;
    queued = true;
    const win = out.ownerDocument.defaultView;
    // A host can deliver its initial history before the first paint.
    if (win?.requestAnimationFrame && out.ownerDocument.readyState !== 'loading') win.requestAnimationFrame(flush);
    else flush();
  };
  return Object.assign(append, { resize });
}
