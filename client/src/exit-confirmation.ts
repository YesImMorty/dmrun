// Chromium gates the native prompt on trusted, sticky user activation, which
// also reaches the top-level document when the player interacts in a panel.
function confirmGameExit(event: BeforeUnloadEvent): void {
  event.preventDefault();
  event.returnValue = ' ';
}

export function protectGameExit(active: boolean): void {
  const win = typeof window === 'undefined' ? undefined : window;
  if (!win || win.top !== win) return;
  if (active) win.addEventListener?.('beforeunload', confirmGameExit);
  else win.removeEventListener?.('beforeunload', confirmGameExit);
}

export function reloadGamePage(): void {
  protectGameExit(false);
  if (typeof location !== 'undefined') location?.reload?.();
}
