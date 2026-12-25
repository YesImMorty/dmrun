import { ContextMenu } from './context-menu.js';

export function skinActionRow(bar: HTMLElement, more: HTMLElement, focusMap: () => void): () => void {
  const row = bar.parentElement!;
  const buttons = () => [...bar.children] as HTMLButtonElement[];
  const menu = new ContextMenu(more, (_id, _proc, index) => {
    const button = buttons()[index];
    // Give the focus back first, the command may open something that takes it
    focusMap();
    button?.click();
  });

  const fit = () => {
    const all = buttons();
    for (const button of all) button.hidden = false;
    // Hiding the button for the measurement would take its focus away
    more.hidden = bar.scrollWidth <= row.clientWidth;
    if (!more.hidden) {
      const end = bar.getBoundingClientRect().right + .5;
      const first = all.findIndex(button => button.getBoundingClientRect().right > end);
      all.forEach((button, i) => { button.hidden = i >= first; });
    }
    if (!menu.root) return;
    if (more.hidden) close();
    else open(Math.max(0, rows().indexOf(document.activeElement as HTMLElement)));
  };

  const open = (focused = 0) => {
    const { left, bottom } = more.getBoundingClientRect();
    menu.show(menu.begin(), left, bottom + 4, [{ id: 0, name: '', verbs: buttons().flatMap((button, holder) => button.hidden ? [{
      name: button.textContent!, proc: '', holder, title: button.title, pressed: button.getAttribute('aria-pressed') === 'true',
    }] : []) }]);
    more.setAttribute('aria-expanded', 'true');
    const items = rows();
    items[Math.min(focused, items.length - 1)]?.focus();
  };

  const close = (refocus = false) => {
    menu.close(refocus);
    more.setAttribute('aria-expanded', 'false');
  };

  const rows = (): HTMLElement[] => [...menu.root?.querySelectorAll('button') ?? []];

  const outside = (event: Event) => {
    if (menu.root && !more.contains(event.target as Node)) menu.outside(event.target);
    if (!menu.root) more.setAttribute('aria-expanded', 'false');
  };

  more.addEventListener('click', () => menu.root ? close(true) : open());
  document.addEventListener('pointerdown', outside, true);
  document.addEventListener('focusin', outside);
  document.addEventListener('keydown', event => {
    if (!menu.root || event.isComposing || event.key !== 'Escape' && event.key !== 'Tab') return;
    close(true);
    if (event.key === 'Tab') return;
    event.preventDefault();
    event.stopPropagation();
  }, true);
  window.addEventListener('blur', () => close(!!menu.root?.contains(document.activeElement)));
  if (typeof ResizeObserver === 'function') new ResizeObserver(fit).observe(row);
  void document.fonts?.ready.then(fit);
  return fit;
}
