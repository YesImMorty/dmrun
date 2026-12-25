import type { ContextItem } from './protocol.js';

type ContextVerb = Omit<ContextItem['verbs'][number], 'cat'> & { cat?: string; title?: string; pressed?: boolean };
type MenuItem = Pick<ContextItem, 'id' | 'name'> & { verbs: ContextVerb[] };

interface CategoryGroup {
  cat: string;
  label: string;
  verbs: ContextVerb[];
}

interface CategoryFolder {
  name: string;
  groups: CategoryGroup[];
}

interface PanelBox {
  left: number;
  top: number;
  right: number;
  bottom: number;
  width: number;
  height: number;
}

const FALLBACK_PANEL_WIDTH = 160;
const PANEL_PAD_Y = 4;

const clamp = (value: number, min: number, max: number) => Math.max(min, Math.min(value, max));

function measurePanel(panel: HTMLElement): PanelBox {
  const rect = typeof panel.getBoundingClientRect === 'function' ? panel.getBoundingClientRect() : null;
  if (rect && (rect.width > 0 || rect.height > 0)) {
    return {
      left: rect.left,
      top: rect.top,
      right: rect.right,
      bottom: rect.bottom,
      width: rect.width,
      height: rect.height,
    };
  }
  const left = parseFloat(panel.style.left) || 0;
  const top = parseFloat(panel.style.top) || 0;
  const width = panel.offsetWidth || FALLBACK_PANEL_WIDTH;
  const height = panel.offsetHeight || 0;
  return { left, top, right: left + width, bottom: top + height, width, height };
}

function buildCategoryFolders(verbs: ContextVerb[]): CategoryFolder[] {
  const byPrefix = new Map<string, Map<string, ContextVerb[]>>();
  for (const verb of verbs) {
    const cat = verb.cat ? verb.cat.trim() : '';
    if (!cat) continue;
    const dot = cat.indexOf('.');
    const prefix = dot > 0 ? cat.slice(0, dot) : cat;
    let groups = byPrefix.get(prefix);
    if (!groups) {
      groups = new Map();
      byPrefix.set(prefix, groups);
    }
    let list = groups.get(cat);
    if (!list) {
      list = [];
      groups.set(cat, list);
    }
    list.push(verb);
  }

  const folders: CategoryFolder[] = [];
  for (const [prefix, groupMap] of byPrefix) {
    const entries = [...groupMap.entries()];
    if (entries.length === 1) {
      const [cat, list] = entries[0];
      folders.push({
        name: cat,
        groups: [{ cat, label: cat, verbs: list }],
      });
    } else {
      const groups: CategoryGroup[] = entries.map(([cat, list]) => {
        const suffix = cat.startsWith(prefix + '.') ? cat.slice(prefix.length + 1) : '';
        return { cat, label: suffix || cat, verbs: list };
      });
      folders.push({ name: prefix, groups });
    }
  }
  return folders;
}

/** A pending request is dismissed by the same gestures as an open popup. */
export class ContextMenu {
  private panels: HTMLElement[] = [];
  private panelDirs: (1 | -1)[] = [];
  private openButtons: (HTMLButtonElement | undefined)[] = [];
  private request = 0;
  private pending = false;

  constructor(private readonly map: HTMLElement,
    private readonly invoke: (id: number, proc: string, holder: number) => void,
    private readonly focusOnInvoke = true) {}

  get root(): HTMLElement | undefined { return this.panels[0]; }

  begin() {
    this.close();
    this.pending = true;
    return this.request;
  }

  close(focus = false) {
    this.request++;
    this.pending = false;
    this.closeFrom(0);
    if (focus) this.map.focus({ preventScroll: true });
  }

  outside(target: EventTarget | null) {
    if (this.pending) {
      this.close();
      return;
    }
    if (this.panels.length && !this.panels.some(panel => panel.contains(target as Node))) {
      this.close();
    }
  }

  escape() {
    if (!this.pending && !this.panels.length) return false;
    this.close(true);
    return true;
  }

  show(request: number, x: number, y: number, items: MenuItem[]) {
    if (!this.pending || request !== this.request) return;
    this.pending = false;
    if (!items.length) return;
    this.closeFrom(0);

    const root = this.createPanel(0);
    this.panelDirs[0] = 1;
    if (items.length === 1) {
      this.populateItemVerbs(root, 0, items[0]);
    } else {
      for (const item of items) {
        this.addBranchButton(root, 0, item.name, (sub) => {
          this.populateItemVerbs(sub, 1, item);
        });
      }
    }
    this.placeRoot(root, x, y);
    root.querySelector('button')?.focus();
  }

  private closeFrom(depth: number) {
    while (this.panels.length > depth) {
      this.panels.pop()?.remove();
    }
    this.panelDirs.length = Math.min(this.panelDirs.length, depth);
    const clearStart = Math.max(0, depth - 1);
    for (let i = clearStart; i < this.openButtons.length; i++) {
      const btn = this.openButtons[i];
      if (btn) {
        btn.classList.remove('is-open');
        btn.setAttribute('aria-expanded', 'false');
      }
    }
    this.openButtons.length = Math.min(this.openButtons.length, clearStart);
  }

  private createPanel(depth: number): HTMLElement {
    const panel = document.createElement('div');
    panel.className = depth === 0 ? 'map-context' : 'map-context map-context-sub';
    panel.setAttribute('data-shell-control', '');
    panel.setAttribute('role', 'group');
    panel.style.left = '0px';
    panel.style.top = '0px';
    panel.addEventListener('mousedown', (e) => {
      const target = e.target as { closest?: (selector: string) => Element | null } | null;
      if (!target?.closest?.('button')) e.preventDefault();
    });
    panel.addEventListener('keydown', (e) => this.moveFocus(depth, e as KeyboardEvent));
    if (depth > 0) {
      panel.style.zIndex = String(10000 + depth);
      panel.addEventListener('keydown', (e) => {
        if ((e as KeyboardEvent).key === 'ArrowLeft') {
          e.preventDefault();
          e.stopPropagation();
          const parentBtn = this.openButtons[depth - 1];
          this.closeFrom(depth);
          parentBtn?.focus();
        }
      });
    }
    document.body.append(panel);
    this.panels[depth] = panel;
    return panel;
  }

  private placeRoot(panel: HTMLElement, x: number, y: number) {
    const box = measurePanel(panel);
    const left = clamp(x, 0, Math.max(0, innerWidth - box.width));
    const top = clamp(y, 0, Math.max(0, innerHeight - box.height));
    panel.style.left = Math.round(left) + 'px';
    panel.style.top = Math.round(top) + 'px';
  }

  private placeSub(panel: HTMLElement, depth: number, parent: HTMLElement, anchorRow: HTMLElement) {
    const pBox = measurePanel(parent);
    const sBox = measurePanel(panel);
    const parentDir = this.panelDirs[depth - 1] ?? 1;
    let dir: 1 | -1;
    let rawLeft: number;
    if (parentDir < 0) {
      if (pBox.left - sBox.width >= 0) {
        dir = -1;
        rawLeft = pBox.left - sBox.width;
      } else if (pBox.right + sBox.width <= innerWidth) {
        dir = 1;
        rawLeft = pBox.right;
      } else {
        dir = -1;
        rawLeft = pBox.left - sBox.width;
      }
    } else if (pBox.right + sBox.width <= innerWidth) {
      dir = 1;
      rawLeft = pBox.right;
    } else {
      dir = -1;
      rawLeft = pBox.left - sBox.width;
    }
    this.panelDirs[depth] = dir;
    const left = clamp(rawLeft, 0, Math.max(0, innerWidth - sBox.width));

    let rawTop = pBox.top;
    if (typeof anchorRow.getBoundingClientRect === 'function') {
      const rr = anchorRow.getBoundingClientRect();
      if (
        (rr.width > 0 || rr.height > 0) &&
        rr.left >= pBox.left - 1 &&
        rr.left <= pBox.right + 1 &&
        rr.top >= pBox.top - 1 &&
        rr.top <= pBox.bottom + 1
      ) {
        rawTop = rr.top - PANEL_PAD_Y;
      }
    }
    const top = clamp(rawTop, 0, Math.max(0, innerHeight - sBox.height));
    panel.style.left = Math.round(left) + 'px';
    panel.style.top = Math.round(top) + 'px';
  }

  private openSub(
    parent: HTMLElement,
    depth: number,
    anchorBtn: HTMLButtonElement,
    populate: (sub: HTMLElement) => void,
    focusChild = false,
  ) {
    if (this.openButtons[depth] === anchorBtn && this.panels[depth + 1]) {
      if (focusChild) this.panels[depth + 1].querySelector('button')?.focus();
      return;
    }
    this.closeFrom(depth + 1);
    anchorBtn.classList.add('is-open');
    anchorBtn.setAttribute('aria-expanded', 'true');
    this.openButtons[depth] = anchorBtn;

    const sub = this.createPanel(depth + 1);
    populate(sub);
    this.placeSub(sub, depth + 1, parent, anchorBtn);
    if (focusChild) sub.querySelector('button')?.focus();
  }

  private addBranchButton(
    parent: HTMLElement,
    depth: number,
    label: string,
    populate: (sub: HTMLElement) => void,
  ): HTMLButtonElement {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'map-context-branch';
    btn.setAttribute('aria-haspopup', 'true');
    btn.setAttribute('aria-expanded', 'false');

    const text = document.createElement('span');
    text.className = 'map-context-label';
    text.textContent = label;
    const arrow = document.createElement('span');
    arrow.className = 'map-context-arrow';
    arrow.setAttribute('aria-hidden', 'true');
    arrow.textContent = '›';
    btn.append(text, arrow);

    btn.addEventListener('mouseenter', () => this.openSub(parent, depth, btn, populate, false));
    btn.addEventListener('click', (e) => this.openSub(parent, depth, btn, populate, (e as MouseEvent).detail === 0));
    btn.addEventListener('keydown', (e) => {
      if ((e as KeyboardEvent).key === 'ArrowRight') {
        e.preventDefault();
        e.stopPropagation();
        this.openSub(parent, depth, btn, populate, true);
      }
    });
    parent.append(btn);
    return btn;
  }

  private addVerbButton(panel: HTMLElement, depth: number, itemId: number, verb: ContextVerb): HTMLButtonElement {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.textContent = verb.name;
    if (verb.title) btn.title = verb.title;
    if (verb.pressed) btn.setAttribute('aria-pressed', 'true');
    btn.addEventListener('mouseenter', () => this.closeFrom(depth + 1));
    btn.addEventListener('click', () => {
      this.close(this.focusOnInvoke);
      this.invoke(itemId, verb.proc, verb.holder);
    });
    panel.append(btn);
    return btn;
  }

  private populateItemVerbs(panel: HTMLElement, depth: number, item: MenuItem) {
    const direct: ContextVerb[] = [];
    const categorized: ContextVerb[] = [];
    for (const verb of item.verbs) {
      if (verb.cat && verb.cat.trim()) categorized.push(verb);
      else direct.push(verb);
    }

    // Single/tiny-item fast path: avoid wrapping 1-2 categorized verbs in an extra submenu.
    if (direct.length === 0 && item.verbs.length <= 2) {
      for (const verb of item.verbs) {
        this.addVerbButton(panel, depth, item.id, verb);
      }
      return;
    }

    for (const verb of direct) {
      this.addVerbButton(panel, depth, item.id, verb);
    }

    const folders = buildCategoryFolders(categorized);
    if (direct.length > 0 && folders.length > 0) {
      const sep = document.createElement('div');
      sep.className = 'map-context-sep';
      sep.setAttribute('role', 'separator');
      panel.append(sep);
    }

    for (const folder of folders) {
      this.addBranchButton(panel, depth, folder.name, (sub) => {
        this.populateFolder(sub, depth + 1, item.id, folder);
      });
    }
  }

  private populateFolder(panel: HTMLElement, depth: number, itemId: number, folder: CategoryFolder) {
    const showHeadings = folder.groups.length > 1;
    for (const group of folder.groups) {
      if (showHeadings) {
        const heading = document.createElement('div');
        heading.className = 'map-context-category';
        heading.textContent = group.label;
        panel.append(heading);
      }
      for (const verb of group.verbs) {
        this.addVerbButton(panel, depth, itemId, verb);
      }
    }
  }

  private moveFocus(depth: number, event: KeyboardEvent) {
    const buttons = [...(event.currentTarget as HTMLElement).querySelectorAll('button')];
    const at = buttons.indexOf(event.target as HTMLButtonElement);
    const next = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: -1 }[event.key];
    if (next === undefined || !buttons.length) return;
    event.preventDefault();
    event.stopPropagation();
    this.closeFrom(depth + 1);
    buttons.at(next % buttons.length)!.focus();
  }
}
