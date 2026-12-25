export const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

/** Keep native control behavior and isolate its keys from the game's window listeners. */
export function guardShellInput(doc: Document, focusMap = () => doc.getElementById('view')?.focus({ preventScroll: true })) {
  const gameKeys = new Set<string>();
  const shellKeys = new Set<string>();
  const fromShell = (event: KeyboardEvent) => event.composedPath().some(
    (target) => target instanceof Element && target.hasAttribute('data-shell-control'),
  );
  const composing = (event: KeyboardEvent) => event.isComposing || event.keyCode === 229;
  const isEditable = (event: KeyboardEvent) => event.composedPath().some(
    (target) => target instanceof Element && typeof target.matches === 'function' &&
      target.matches('input, textarea, select, [contenteditable]:not([contenteditable="false"])'),
  );
  // Allow physical-code hotkeys on the non-editable map stage even when CJK IME is active
  // (keyCode 229 / isComposing), while keeping IME fully isolated inside editable controls.
  const blockIme = (event: KeyboardEvent) => composing(event) && (isEditable(event) || !event.code);
  // The command input handles Enter on the target, before document bubbling.
  doc.getElementById('cmd')?.addEventListener('keydown', (event) => {
    if (!composing(event)) return;
    if (!gameKeys.has(event.code)) shellKeys.add(event.code);
    event.stopImmediatePropagation();
  }, { capture: true });
  const blockingSelector = '.modal, dialog[open], #player-settings[open], #dm-settings-overlay.open:not(.dm-settings-floating), #dm-settings-overlay.open.dm-settings-focused, .dm-modal-back.open, #gtb-locale-menu:not([hidden]), .map-context';
  doc.addEventListener('keydown', (event) => {
    if (fromShell(event) || blockIme(event)) {
      if (event.key === 'Escape' && !composing(event) && !event.defaultPrevented &&
          (event.target as Element | null)?.closest?.('#game') &&
          !doc.querySelector(blockingSelector)) {
        focusMap();
        shellKeys.delete(event.code);
        gameKeys.add(event.code);
        return;
      }
      if (/^F(?:[1-9]|1[0-2])$/.test(event.code || event.key) && !composing(event) && !event.defaultPrevented &&
          (event.target as Element | null)?.closest?.('#game') &&
          !doc.querySelector(blockingSelector)) {
        shellKeys.delete(event.code);
        gameKeys.add(event.code);
        return;
      }
      if (!gameKeys.has(event.code)) shellKeys.add(event.code);
      event.stopPropagation();
    } else if (shellKeys.has(event.code) && event.repeat) {
      event.stopPropagation();
    } else {
      shellKeys.delete(event.code);
      gameKeys.add(event.code);
    }
  });
  doc.addEventListener('keypress', (event) => {
    if (fromShell(event) || blockIme(event)) event.stopPropagation();
  });
  doc.addEventListener('keyup', (event) => {
    // A key pressed on the map can be released over a control after focus moves.
    if (gameKeys.delete(event.code)) return;
    if (shellKeys.delete(event.code) || fromShell(event) || blockIme(event)) event.stopPropagation();
  });
  doc.defaultView?.addEventListener('blur', () => {
    gameKeys.clear();
    shellKeys.clear();
  });
}
