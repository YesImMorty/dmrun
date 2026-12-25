import { TILE } from './sprites.js';
import type { InputMode } from './shell.js';
import { directionCommand, type ActiveMacro } from './skin.js';

export const KEY_DIR: Record<string, number> = {
  ArrowUp: 1, ArrowDown: 2, ArrowRight: 4, ArrowLeft: 8, KeyW: 1, KeyS: 2, KeyD: 4, KeyA: 8,
};

export type MovementBindings = Readonly<Partial<Record<string, number>>>;

/** Repeat direct movement at the advertised tick interval, independently of drawing. */
export class HeldMovement {
  private keys = new Map<string, number>();
  private readonly bindings: MovementBindings;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private dueAt: number | undefined;

  constructor(
    private readonly send: (dir: number) => void,
    private readonly tickLag: () => number | undefined,
    bindings?: MovementBindings,
    private readonly tickPhase?: () => number | undefined,
  ) {
    this.bindings = bindings ? { ...KEY_DIR, ...bindings } : KEY_DIR;
  }

  press(code: string, dir = Object.hasOwn(this.bindings, code) ? this.bindings[code] : undefined): boolean {
    if (!dir) return false;
    const prevDir = this.direction;
    const wasEmpty = this.keys.size === 0;
    this.keys.set(code, dir);
    if (wasEmpty || this.direction !== prevDir) {
      if (!wasEmpty) {
        clearTimeout(this.timer);
        this.timer = undefined;
        this.dueAt = undefined;
      }
      this.repeat();
    }
    return true;
  }

  has(code: string): boolean { return this.keys.has(code); }
  get active(): boolean { return this.keys.size > 0; }

  get rawDirection(): number {
    let direction = 0;
    for (const held of this.keys.values()) direction |= held;
    return direction;
  }

  get direction(): number {
    return cancelOppositeDirections(this.rawDirection);
  }

  release(code: string): boolean {
    if (!this.keys.delete(code)) return false;
    if (!this.keys.size) this.clear();
    return true;
  }

  clear() {
    this.keys.clear();
    clearTimeout(this.timer);
    this.timer = undefined;
    this.dueAt = undefined;
  }

  private repeat() {
    const dir = this.direction;
    const period = tickPeriod(this.tickLag());
    const now = performance.now();
    const lateBy = Math.max(0, now - (this.dueAt ?? now));
    // Timer rounding should not accumulate. A long stall starts a new interval.
    let delay = lateBy < period / 2 ? period - lateBy : period;
    // Aim between server input cutoffs. Retain an immediate first press and
    // slew later repeats when a fresh clock sample shifts the estimated phase.
    const phase = this.tickPhase?.();
    if (phase !== undefined && now >= phase && now - phase < period * 40) {
      const fraction = ((now + delay - phase) % period) / period;
      const correction = (.5 - fraction) * period;
      const limit = this.dueAt === undefined ? period / 2 : period / 8;
      delay += Math.max(-limit, Math.min(limit, correction));
    }
    this.dueAt = now + delay;
    this.timer = setTimeout(() => this.repeat(), Math.ceil(delay));
    if (dir) this.send(dir);
  }
}

function cancelOppositeDirections(direction: number): number {
  // Opposite keys cancel out, the server rejects a direction holding both.
  if ((direction & 3) === 3) direction &= ~3;
  if ((direction & 12) === 12) direction &= ~12;
  return direction;
}

function tickPeriod(tickLag = 0): number {
  const ms = tickLag * 100;
  return Number.isFinite(ms) && ms > 0 ? Math.min(ms, 0x7fffffff) : 50;
}

const CODE_NAMED: Record<string, string> = {
  Backquote: '`', Minus: '-', Equal: '=', BracketLeft: '[', BracketRight: ']', Backslash: '\\',
  Semicolon: ';', Quote: "'", Comma: ',', Period: '.', Slash: '/',
  NumpadAdd: 'Add', NumpadSubtract: 'Subtract', NumpadMultiply: 'Multiply',
  NumpadDivide: 'Divide', NumpadDecimal: 'Decimal', NumpadEnter: 'Return',
  ArrowUp: 'North', ArrowDown: 'South', ArrowLeft: 'West', ArrowRight: 'East',
  Enter: 'Return', Backspace: 'Back', Escape: 'Escape', Tab: 'Tab', Space: 'Space',
  Delete: 'Delete', Insert: 'Insert', Home: 'Northwest', End: 'Southwest',
  PageUp: 'Northeast', PageDown: 'Southeast',
  ControlLeft: 'Ctrl', ControlRight: 'Ctrl', ShiftLeft: 'Shift', ShiftRight: 'Shift',
  AltLeft: 'Alt', AltRight: 'Alt',
};

const KEY_NAMED: Record<string, string> = {
  ArrowUp: 'North', ArrowDown: 'South', ArrowLeft: 'West', ArrowRight: 'East', Enter: 'Return',
  Backspace: 'Back', Escape: 'Escape', Tab: 'Tab', ' ': 'Space', Delete: 'Delete', Insert: 'Insert',
  Home: 'Northwest', End: 'Southwest', PageUp: 'Northeast', PageDown: 'Southeast', Control: 'Ctrl',
  Shift: 'Shift', Alt: 'Alt',
};

// BYOND key names for macros. Physical `e.code` takes priority for letters, digits,
// numpad, and punctuation so active CJK IMEs (e.g. `；` with `Semicolon`) still match.
export function byondKeyName(e: Pick<KeyboardEvent, 'code' | 'key'>): string {
  const code = e.code || '';
  if (code) {
    if (/^Key[A-Z]$/.test(code)) return code.slice(3);
    if (/^Digit\d$/.test(code)) return code.slice(5);
    if (/^Numpad\d$/.test(code)) return `Numpad${code.slice(6)}`;
    if (/^F\d+$/.test(code)) return code;
    if (Object.hasOwn(CODE_NAMED, code)) return CODE_NAMED[code];
  }
  const key = e.key || '';
  if (Object.hasOwn(KEY_NAMED, key)) return KEY_NAMED[key];
  if (/^F\d+$/.test(key)) return key;
  return key.length === 1 ? key.toUpperCase() : key;
}

type Macro = ActiveMacro;
type MacroMatch = [command: string, key: string];

export function isCompositionKey(e: Pick<KeyboardEvent, 'isComposing' | 'keyCode'>): boolean {
  return e.isComposing || e.keyCode === 229;
}

export function isFunctionKeyCode(code: string | undefined, key = ''): boolean {
  return /^F(?:[1-9]|1[0-2])$/.test(code || key);
}

const BLOCKED_CTRL_CODES = new Set([
  'KeyB', 'KeyD', 'KeyE', 'KeyF', 'KeyG', 'KeyH', 'KeyJ', 'KeyK', 'KeyL', 'KeyN', 'KeyO', 'KeyP', 'KeyR', 'KeyS', 'KeyT', 'KeyU', 'KeyW',
  'Equal', 'Minus', 'Digit0', 'NumpadAdd', 'NumpadSubtract', 'Numpad0',
]);
const BLOCKED_NON_EDITABLE_CTRL_CODES = new Set([
  'KeyA', 'KeyQ', 'KeyV', 'KeyX', 'KeyY', 'KeyZ',
]);
const BLOCKED_BROWSER_CODES = new Set([
  'BrowserBack', 'BrowserForward', 'BrowserRefresh', 'BrowserSearch',
]);

/** Browser shortcuts that must never trigger Find/Reload/Print/Save/Bookmark/Back/Zoom inside the client. */
export function isBlockedBrowserShortcut(
  e: Pick<KeyboardEvent, 'code' | 'key' | 'ctrlKey' | 'metaKey' | 'altKey'>,
): boolean {
  const code = e.code || '';
  const key = e.key || '';
  if (isFunctionKeyCode(code, key)) return true;
  if (BLOCKED_BROWSER_CODES.has(code) || BLOCKED_BROWSER_CODES.has(key)) return true;
  if (e.altKey && !e.ctrlKey && !e.metaKey &&
      (code === 'ArrowLeft' || code === 'ArrowRight' || key === 'ArrowLeft' || key === 'ArrowRight')) {
    return true;
  }
  if ((e.ctrlKey || e.metaKey) && !e.altKey) {
    if (BLOCKED_CTRL_CODES.has(code)) return true;
    if (!code && key.length === 1 && 'bdefghjklnoprstuw=+-0'.includes(key.toLowerCase())) return true;
  }
  return false;
}

/** Editing shortcuts (like Ctrl+A Select All) that should stay active in text inputs,
 *  but must not trigger browser-wide selection/actions when focus is on the game or chrome. */
export function isBlockedNonEditableShortcut(
  e: Pick<KeyboardEvent, 'code' | 'key' | 'ctrlKey' | 'metaKey' | 'altKey'>,
): boolean {
  if (!(e.ctrlKey || e.metaKey) || e.altKey) return false;
  const code = e.code || '';
  if (BLOCKED_NON_EDITABLE_CTRL_CODES.has(code)) return true;
  const key = e.key || '';
  return !code && key.length === 1 && 'aqvxyz'.includes(key.toLowerCase());
}

/** Track composition even when a browser omits isComposing from the commit key. */
export function compositionGuard(control: HTMLElement): (event?: KeyboardEvent) => boolean {
  let composing = false;
  control.addEventListener('compositionstart', () => { composing = true; });
  control.addEventListener('compositionend', () => { composing = false; });
  control.addEventListener('blur', () => { composing = false; });
  return event => composing || !!event && isCompositionKey(event);
}

type MacroKey = Pick<KeyboardEvent, 'code' | 'key' | 'ctrlKey' | 'altKey' | 'shiftKey' | 'isComposing' | 'keyCode'>;

// The most specific macro: "Ctrl+W", then "W", then "Any" (with "+UP" on release).
export function macroCommand(
  macros: ReadonlyMap<string, Macro>,
  e: MacroKey,
  up: boolean,
  any = true,
  allowComposition = false,
): MacroMatch | null {
  const match = findMacro(macros, e, up, any, allowComposition);
  return match && [match.command, match.key];
}

function findMacro(
  macros: ReadonlyMap<string, Macro>,
  e: MacroKey,
  up: boolean,
  any: boolean,
  allowComposition: boolean,
): { command: string; key: string; repeat?: boolean } | null {
  if (!allowComposition && isCompositionKey(e)) return null;
  const key = byondKeyName(e);
  if (!key || key === 'Process' || key === 'Unidentified' || key === 'Dead') return null;
  const mods = `${e.altKey && key !== 'Alt' ? 'Alt+' : ''}${e.ctrlKey && key !== 'Ctrl' ? 'Ctrl+' : ''}${e.shiftKey && key !== 'Shift' ? 'Shift+' : ''}`;
  const suffix = up ? '+UP' : '';
  const names = new Set([`${mods}${key}${suffix}`, `${key}${suffix}`]);
  if (any) names.add(`ANY${suffix}`);
  for (const name of names) {
    const m = macros.get(name.toUpperCase());
    if (m) return { command: m.command, key, repeat: m.repeat };
  }
  return null;
}

const chatFocus = '#cmd, #chat-pane iframe';
const editableFocus = 'input, textarea, select, [contenteditable]:not([contenteditable="false"])';
const windowFocus = 'iframe, .win, .modal, [data-shell-control], input, textarea, select, button, summary, [contenteditable]:not([contenteditable="false"])';
const blockingWindow = '.modal, dialog[open], #player-settings[open], #dm-settings-overlay.open:not(.dm-settings-floating), #dm-settings-overlay.open.dm-settings-focused, .map-context';

function isMapOnlyPopup(el: Element | null): boolean {
  return !!el?.closest?.('.win[data-map-only="1"]') && !el.closest(editableFocus) && !el.closest('iframe');
}

function controlMode(target: EventTarget | null): 'chat' | 'window' | undefined {
  const el = target as Element | null;
  if (el?.closest?.(chatFocus)) return 'chat';
  if (isMapOnlyPopup(el)) return undefined;
  if (el?.closest?.(windowFocus)) return 'window';
}

interface GameInputOptions {
  stage: HTMLElement;
  macros: ReadonlyMap<string, Macro>;
  move: (dir: number) => void;
  tickLag: () => number | undefined;
  tickPhase?: () => number | undefined;
  runMacro: (command: string, key: string) => void;
  bindings?: MovementBindings; // Overrides by physical code, with 0 disabling a default.
  onMode?: (mode: InputMode) => void;
  onWalk?: (active: boolean) => void;
  shortcut?: (event: KeyboardEvent) => boolean;
}

/** Own the keys that started on the map, including the release macro chosen at keydown. */
export class GameInput {
  private readonly listeners = new AbortController();
  private readonly doc: Document;
  private readonly heldMovement: HeldMovement;
  private heldMacros = new Map<string, MacroMatch | null>();
  private readonly macroRepeats = new Map<string, ReturnType<typeof setTimeout>>();
  private mode: InputMode | undefined;
  private composing = false;
  // The physical keys, a focused game panel and the on-screen hold share one Alt.
  private readonly altSources = new Set<string>();
  private walkFrame?: HTMLIFrameElement;
  private lastMovementDirection = 0;
  movementRevision = 0;

  get walking(): boolean { return this.heldMovement.active; }

  get movementDirection(): number {
    let direction = this.heldMovement.rawDirection;
    for (const code of this.heldMacros.keys()) {
      if (this.heldMovement.has(code)) continue;
      direction |= this.options.bindings?.[code] ?? KEY_DIR[code] ?? 0;
    }
    direction = cancelOppositeDirections(direction);
    return direction && (direction & (direction - 1)) === 0 ? direction : 0;
  }

  get directionHeld(): boolean {
    if (this.walking) return true;
    for (const code of this.heldMacros.keys()) {
      const dir = this.options.bindings?.[code] ?? KEY_DIR[code];
      if (dir) return true;
    }
    return false;
  }

  constructor(private readonly options: GameInputOptions) {
    const { stage, tickLag, bindings } = options;
    this.doc = stage.ownerDocument;
    const win = this.doc.defaultView;
    const { signal } = this.listeners;
    const capture = { capture: true, signal };
    this.heldMovement = new HeldMovement(dir => {
      // A delayed timer can run before the browser delivers a focus or dialog event.
      const mode = this.refresh();
      if ((mode === 'map' || mode === 'macros') && !this.composing) options.move(dir);
    }, () => {
      // A game with key macros controls speed itself. Only slow the fallback
      // direct-move timer, and never add extra move packets to game macros.
      const lag = tickLag();
      return this.altSources.size ? 2 * (lag || .5) : lag;
    }, bindings, options.tickPhase);
    win?.addEventListener('keydown', e => {
      this.keyDown(e);
      this.recordDirection();
    }, { signal });
    win?.addEventListener('keyup', e => {
      this.keyUp(e);
      this.recordDirection();
    }, capture);
    win?.addEventListener('blur', () => {
      this.composing = false;
      this.updateFocus(this.doc.activeElement, false);
    }, { signal });
    win?.addEventListener('focus', () => this.refresh(), { signal });
    this.doc.addEventListener('visibilitychange', () => {
      if (this.doc.hidden) this.composing = false;
      this.refresh();
    }, { signal });
    this.doc.addEventListener('focusin', e => this.updateFocus(e.target as Element), capture);
    this.doc.addEventListener('focusout', e => {
      this.composing = false;
      this.updateFocus(e.relatedTarget as Element | null);
    }, capture);
    this.doc.addEventListener('compositionstart', e => {
      const target = (e.composedPath?.()[0] ?? e.target) as Element | null;
      if (!target?.closest?.(editableFocus) && !target?.closest?.(chatFocus)) return;
      this.composing = true;
      this.releaseAll();
    }, capture);
    this.doc.addEventListener('compositionend', () => { this.composing = false; }, capture);
    this.doc.addEventListener('toggle', e => {
      if ((e.target as Element | null)?.matches('dialog, #player-settings')) this.refresh();
    }, capture);
    this.refresh();
  }

  get gameMode(): 'map' | 'macros' {
    const { macros } = this.options;
    return macros.has('ANY') || macros.has('ANY+UP') ? 'macros' : 'map';
  }

  /** Call after changing macros or opening/closing a game-owned modal. */
  refresh(): InputMode {
    return this.updateFocus(this.doc.activeElement);
  }

  dispose() {
    this.listeners.abort();
    this.refresh();
  }

  private updateFocus(active: Element | null, focused = this.doc.hasFocus()): InputMode {
    const blocked = this.listeners.signal.aborted || this.doc.hidden || !!this.doc.querySelector(blockingWindow);
    if (this.walkFrame && (blocked || !focused || active !== this.walkFrame)) this.setFrameWalk(this.walkFrame, false);
    if (blocked) {
      this.composing = false;
      return this.setMode('window');
    }
    while (active?.shadowRoot?.activeElement) active = active.shadowRoot.activeElement;
    const inEditable = !!active?.closest?.(editableFocus) || !!active?.closest?.(chatFocus);
    if (!focused || !inEditable || (active && active.isConnected === false)) {
      this.composing = false;
    }
    const control = controlMode(active);
    const bodyFocused = active === null || active === this.doc.body || active === this.doc.documentElement;
    const onMap = focused && (bodyFocused || this.options.stage.contains(active) || isMapOnlyPopup(active));
    return this.setMode(control ?? (onMap ? this.gameMode : 'window'));
  }

  private setMode(mode: InputMode): InputMode {
    if (mode !== this.mode) {
      this.mode = mode;
      this.releaseAll();
      if (this.mode === mode) this.options.onMode?.(mode);
    }
    return this.mode;
  }

  private recordDirection() {
    const direction = this.movementDirection;
    if (direction === this.lastMovementDirection) return;
    this.lastMovementDirection = direction;
    this.movementRevision++;
  }

  toggleWalk() {
    const mode = this.refresh();
    if (this.composing || (mode !== 'map' && mode !== 'macros')) return;
    this.setAlt('screen', !this.altSources.has('screen'));
  }

  /** Only the currently focused TGUI document can hold its own modifier.
   * A late release from a previous window must not cancel a new press. */
  setFrameWalk(frame: HTMLIFrameElement, active: boolean) {
    if (active) {
      this.refresh();
      if (this.composing || this.listeners.signal.aborted || this.doc.hidden || !this.doc.hasFocus() ||
          this.doc.activeElement !== frame || this.doc.querySelector(blockingWindow)) return;
      this.walkFrame = frame;
    } else {
      if (frame !== this.walkFrame) return;
      this.walkFrame = undefined;
    }
    this.setAlt('frame', active);
  }

  private setAlt(source: string, active: boolean, event?: KeyboardEvent) {
    const wasDown = this.altSources.size > 0;
    if (active) this.altSources.add(source);
    else this.altSources.delete(source);
    if (wasDown === !!this.altSources.size) return;
    this.options.onWalk?.(active);
    if (active) {
      const key = event ?? { code: 'AltLeft', key: 'Alt', altKey: true, ctrlKey: false, shiftKey: false, isComposing: false, keyCode: 0 };
      const down = macroCommand(this.options.macros, key, false, true, true);
      const up = macroCommand(this.options.macros, key, true, true, true);
      this.heldMacros.set('Alt', up);
      if (down) this.options.runMacro(...down);
    } else {
      const up = this.heldMacros.get('Alt');
      this.heldMacros.delete('Alt');
      if (up) this.options.runMacro(...up);
    }
  }

  /** Forget old-round bindings without running their key-up commands. */
  resetRound() {
    this.heldMacros.clear();
    this.releaseAll();
  }

  private releaseAll() {
    this.heldMovement.clear();
    for (const code of this.macroRepeats.keys()) this.stopRepeat(code);
    this.walkFrame = undefined;
    if (this.altSources.size) {
      this.altSources.clear();
      this.options.onWalk?.(false);
    }
    const held = this.heldMacros;
    if (held.size) this.heldMacros = new Map();
    this.recordDirection();
    for (const up of held.values()) if (up) this.options.runMacro(...up);
  }

  private keyDown(e: KeyboardEvent) {
    const mode = this.refresh();
    const target = (e.composedPath()[0] ?? e.target) as Element | null;
    const blocked = this.doc.hidden || !!this.doc.querySelector(blockingWindow);
    const inEditable = !!target?.closest?.(editableFocus) || !!target?.closest?.(chatFocus);
    const onMap = (mode === 'map' || mode === 'macros') && !controlMode(target);
    if (onMap && !inEditable && this.composing) this.composing = false;
    // Keep composition-key suppression strictly for editable controls (and active
    // compositionstart sessions). On the non-editable map stage (#stage/#view or
    // map-only popups), CJK IMEs often send keyCode=229/isComposing with physical e.code.
    if (!onMap && isCompositionKey(e)) { this.releaseAll(); return; }
    if (e.defaultPrevented || this.composing) return;
    const isFKey = isFunctionKeyCode(e.code, e.key);
    const isBlockedShortcut = isBlockedBrowserShortcut(e) || (!inEditable && isBlockedNonEditableShortcut(e));
    const inSidebarOrChat = !!target?.closest?.('#cmd, #side, #stat-pane, #chat-pane');
    const allowFKeyMacro = isFKey && !blocked && (onMap || inSidebarOrChat);
    const shellEscape = e.key === 'Escape' && !blocked &&
      !target?.closest?.('.win, iframe') && (target === this.doc.body || !!target?.closest?.('#game'));
    if (!onMap && !allowFKeyMacro && !shellEscape) {
      if ((!inEditable && isBlockedShortcut) || (!blocked && inSidebarOrChat && (isFKey || isBlockedShortcut))) {
        e.preventDefault();
      }
      return;
    }
    const code = e.code || `key:${e.key}`;
    const isShiftOrCtrl = code === 'ShiftLeft' || code === 'ShiftRight' ||
      code === 'ControlLeft' || code === 'ControlRight' ||
      e.key === 'Shift' || e.key === 'Control';
    if (this.heldMacros.has(code) || this.heldMovement.has(code)) {
      if (!isShiftOrCtrl) e.preventDefault();
      return;
    }
    const keyName = byondKeyName(e);
    const altGraph = e.getModifierState?.('AltGraph') || e.key === 'AltGraph';
    const walkChord = onMap && (e.altKey || this.altSources.size > 0) && !e.metaKey && !e.ctrlKey &&
      !altGraph && /^Key[WASD]$/.test(code);
    if (e.repeat || (e.key === 'Dead' && !walkChord) || !keyName || keyName === 'Unidentified' || keyName === 'Process' || keyName === 'Dead') {
      if (isBlockedShortcut) e.preventDefault();
      return;
    }
    if (onMap && keyName === 'Alt' && !altGraph) {
      e.preventDefault();
      this.setAlt(code, true, e);
      return;
    }
    // The physical Alt key may have gone down in a panel that lost focus.
    // Recover it from a direction chord, then release on either physical Alt.
    if (walkChord && e.altKey && !this.altSources.size) this.setAlt('inherited', true);
    if (onMap && this.options.shortcut?.(e)) {
      e.preventDefault();
      return;
    }
    const { macros } = this.options;
    // Read the physical code even when Option/Alt produces a layout-specific
    // symbol or dead key. Snapshot the resolved release before running a macro.
    const key = this.altSources.size && !e.altKey
      ? { code: e.code, key: e.key, altKey: true, ctrlKey: e.ctrlKey, shiftKey: e.shiftKey, isComposing: e.isComposing, keyCode: e.keyCode }
      : e;
    const down = findMacro(macros, key, false, onMap || allowFKeyMacro, onMap);
    const up = macroCommand(macros, key, true, onMap || allowFKeyMacro, onMap);
    if (down || up) {
      this.heldMacros.set(code, up);
      if (!isShiftOrCtrl && keyName !== 'Shift' && keyName !== 'Ctrl') e.preventDefault();
      if (down) this.pressMacro(code, down);
    } else if (mode === 'map' && onMap && !e.ctrlKey && !e.metaKey && !altGraph &&
               (!e.altKey || walkChord) && this.heldMovement.press(code)) {
      e.preventDefault();
    } else if (isBlockedShortcut) {
      e.preventDefault();
    }
  }

  private pressMacro(code: string, { command, key, repeat }: { command: string; key: string; repeat?: boolean }) {
    const dir = repeat ? directionCommand(command) : 0;
    if (dir) {
      this.heldMovement.press(code, dir);
      return;
    }
    if (repeat) this.startRepeat(code, command, key);
    this.options.runMacro(command, key);
  }

  private startRepeat(code: string, command: string, key: string) {
    this.macroRepeats.set(code, setTimeout(() => {
      const mode = this.refresh();
      if (!this.macroRepeats.has(code) || (mode !== 'map' && mode !== 'macros') || this.composing) {
        this.stopRepeat(code);
        return;
      }
      this.startRepeat(code, command, key);
      this.options.runMacro(command, key);
    }, tickPeriod(this.options.tickLag())));
  }

  private stopRepeat(code: string) {
    clearTimeout(this.macroRepeats.get(code));
    this.macroRepeats.delete(code);
  }

  private keyUp(e: KeyboardEvent) {
    this.refresh();
    const code = e.code || `key:${e.key}`;
    if (e.key === 'Alt' || code === 'AltLeft' || code === 'AltRight') this.setAlt('inherited', false);
    if (this.altSources.has(code)) this.setAlt(code, false);
    this.heldMovement.release(code);
    this.stopRepeat(code);
    const up = this.heldMacros.get(code);
    this.heldMacros.delete(code);
    if (up) this.options.runMacro(...up);
  }
}

export function mouseButton(e: MouseEvent): 'left' | 'right' | 'middle' {
  return e.button === 1 ? 'middle' : e.button === 2 ? 'right' : 'left';
}

export function screenLoc(mx: number, my: number): string {
  return `${Math.floor(mx / TILE) + 1}:${Math.floor(mx % TILE) + 1},${Math.floor(my / TILE) + 1}:${Math.floor(my % TILE) + 1}`;
}
