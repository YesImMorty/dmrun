import type { ContextItem } from './protocol.js';

/** A pending request is dismissed by the same gestures as an open popup. */
export class ContextMenu {
  private element?: HTMLElement;
  private request = 0;
  private pending = false;

  constructor(private readonly map: HTMLElement,
    private readonly invoke: (id: number, proc: string, holder: number) => void) {}

  begin() {
    this.close();
    this.pending = true;
    return this.request;
  }

  close(focus = false) {
    this.request++;
    this.pending = false;
    this.element?.remove();
    this.element = undefined;
    if (focus) this.map.focus({ preventScroll: true });
  }

  outside(target: EventTarget | null) {
    if (this.pending || (this.element && !this.element.contains(target as Node))) this.close();
  }

  escape() {
    if (!this.pending && !this.element) return false;
    this.close(true);
    return true;
  }

  show(request: number, x: number, y: number, items: ContextItem[]) {
    if (!this.pending || request !== this.request) return;
    this.pending = false;
    if (!items.length) return;
    const menu = this.element = document.createElement('div');
    menu.className = 'map-context';
    menu.setAttribute('data-shell-control', '');
    menu.setAttribute('role', 'group');
    document.body.append(menu);
    const button = (name: string, action: () => void) => {
      const b = document.createElement('button');
      b.type = 'button';
      b.textContent = name;
      b.addEventListener('click', action);
      menu.append(b);
      return b;
    };
    const place = () => {
      menu.style.left = Math.max(0, Math.min(x, innerWidth - menu.offsetWidth)) + 'px';
      menu.style.top = Math.max(0, Math.min(y, innerHeight - menu.offsetHeight)) + 'px';
      menu.querySelector('button')?.focus();
    };
    const verbs = (item: ContextItem) => {
      menu.replaceChildren();
      if (items.length > 1) button('‹ ' + item.name, objects);
      let category = '';
      for (const v of item.verbs) {
        if (v.cat && category !== v.cat) {
          const heading = document.createElement('div');
          heading.className = 'map-context-category';
          heading.textContent = v.cat;
          menu.append(heading);
        }
        category = v.cat;
        button(v.name, () => { this.close(true); this.invoke(item.id, v.proc, v.holder); });
      }
      place();
    };
    const objects = () => {
      menu.replaceChildren();
      for (const item of items) button(item.name + ' ›', () => verbs(item));
      place();
    };
    if (items.length === 1) verbs(items[0]);
    else objects();
  }
}
