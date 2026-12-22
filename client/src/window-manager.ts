export interface WindowBounds {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface WindowViewport {
  width: number;
  height: number;
  top?: number;
}

export type ResizeEdge = 'n' | 's' | 'e' | 'w' | 'ne' | 'nw' | 'sw' | 'se';

const TITLEBAR_HEIGHT = 36;
const MIN_CHROME_WIDTH = 124;
const TITLEBAR_GRIP = 96;
const SNAP_DISTANCE = 12;
const DEFAULT_MIN_SIZE = { width: 160, height: 96 };
const clamp = (n: number, min: number, max: number) => Math.min(max, Math.max(min, n));

/** Fit normally sized windows, and keep an oversized window's titlebar reachable. */
export function clampBounds(rect: WindowBounds, viewport: WindowViewport, titlebarHeight = TITLEBAR_HEIGHT): WindowBounds {
  const width = Math.max(0, viewport.width), height = Math.max(0, viewport.height);
  const grip = Math.min(TITLEBAR_GRIP, rect.width, width);
  const bar = Math.min(titlebarHeight, rect.height, height);
  return {
    ...rect,
    x: rect.width <= width ? clamp(rect.x, 0, width - rect.width) : clamp(rect.x, grip - rect.width, width - grip),
    y: clamp(rect.y, 0, height - (rect.height <= height ? rect.height : bar)),
  };
}

/** The displayed box fits the viewport. Its requested dimensions can be restored when space returns. */
export function fitWindowBounds(rect: WindowBounds, viewport: WindowViewport): WindowBounds {
  const clamp = (n: number, min: number, max: number) => Math.min(max, Math.max(min, n));
  const width = Math.min(Math.max(0, rect.width), Math.max(0, viewport.width));
  const top = clamp(viewport.top ?? 0, 0, Math.max(0, viewport.height));
  const availableHeight = Math.max(0, viewport.height - top);
  const height = Math.min(Math.max(0, rect.height), availableHeight);
  return { x: clamp(rect.x, 0, viewport.width - width), y: clamp(rect.y, top, viewport.height - height), width, height };
}

function snap(value: number, min: number, max: number, distance: number): number {
  const edge = Math.abs(value - min) <= Math.abs(value - max) ? min : max;
  return Math.abs(value - edge) <= distance ? edge : value;
}

export function snapBounds(rect: WindowBounds, viewport: WindowViewport, distance = SNAP_DISTANCE): WindowBounds {
  return clampBounds({
    ...rect,
    x: snap(rect.x, 0, viewport.width - rect.width, distance),
    y: snap(rect.y, 0, viewport.height - rect.height, distance),
  }, viewport);
}

/** Apply a pointer delta while keeping the ungrabbed edges fixed. */
export function resizeBounds(
  rect: WindowBounds, edge: ResizeEdge, dx: number, dy: number, minimum: WindowViewport = DEFAULT_MIN_SIZE,
): WindowBounds {
  let { x, y, width, height } = rect;
  if (edge.includes('w')) {
    dx = Math.min(dx, width - minimum.width);
    x += dx;
    width -= dx;
  }
  if (edge.includes('n')) {
    dy = Math.min(dy, height - minimum.height);
    y += dy;
    height -= dy;
  }
  if (edge.includes('e')) width = Math.max(minimum.width, width + dx);
  if (edge.includes('s')) height = Math.max(minimum.height, height + dy);
  return { x, y, width, height };
}

/** Bottom-to-top order with id at the front of the visible stack. */
export function raiseWindow(stack: readonly string[], id: string): string[] {
  return [...stack.filter((entry) => entry !== id), id];
}

export interface FloatingWindowOptions {
  box?: HTMLElement;
  titlebar?: HTMLElement;
  canResize?: boolean;
  canMinimize?: boolean;
  /** TGUI handles its own chrome and geometry. It can still join the focus stack. */
  selfManaged?: boolean;
  fitViewport?: boolean;
  minSize?: WindowViewport;
  visible?: boolean;
  /** Bounds are outer CSS pixels. Use this to size an iframe and post its new box. */
  applyBounds?: (bounds: WindowBounds) => void;
  onMinimizedChange?: (minimized: boolean, hadFocus: boolean) => void;
  onUserResize?: () => void;
}

interface FloatingWindow {
  options: FloatingWindowOptions;
  bounds: WindowBounds;
  preferredBounds: WindowBounds;
  visible: boolean;
  minimized: boolean;
  savedVisibility: string;
  savedZIndex: string;
  savedTouchAction: string;
  listeners: AbortController;
  resizeListeners?: AbortController;
  handles: HTMLElement[];
}

const handleStyles: Record<ResizeEdge, Partial<CSSStyleDeclaration>> = {
  n: { inset: '0 10px auto 10px', height: '6px' },
  s: { inset: 'auto 10px 0 10px', height: '6px' },
  e: { inset: '10px 0 10px auto', width: '6px' },
  w: { inset: '10px auto 10px 0', width: '6px' },
  ne: { inset: '0 0 auto auto', width: '12px', height: '12px' },
  nw: { inset: '0 auto auto 0', width: '12px', height: '12px' },
  sw: { inset: 'auto auto 0 0', width: '12px', height: '12px' },
  se: { inset: 'auto 0 0 auto', width: '14px', height: '14px' },
};

export class FloatingWindowManager {
  private windows = new Map<string, FloatingWindow>();
  private stack: string[] = [];
  private drag?: { id: string; stop: () => void };

  constructor(
    private viewport: WindowViewport,
    private baseZIndex = 10,
    private onFrontChanged?: (id: string | undefined) => void,
  ) {}

  get activeId(): string | undefined { return this.stack.at(-1); }
  get visibleIds(): readonly string[] { return [...this.stack]; }
  get viewportTop(): number { return this.viewport.top ?? 0; }
  isInert(id: string): boolean { return !!this.windows.get(id)?.options.box?.inert; }

  register(id: string, bounds: WindowBounds, options: FloatingWindowOptions = {}): void {
    this.unregister(id);
    const entry: FloatingWindow = {
      options: { ...options }, bounds: { ...bounds }, preferredBounds: { ...bounds },
      visible: options.visible ?? true, minimized: false,
      savedVisibility: '', savedZIndex: options.box?.style.zIndex ?? '',
      savedTouchAction: options.titlebar?.style.touchAction ?? '',
      listeners: new AbortController(), handles: [],
    };
    this.windows.set(id, entry);
    const { box, titlebar, selfManaged } = options;
    if (box) {
      box.addEventListener('pointerdown', () => this.focus(id), { capture: true, signal: entry.listeners.signal });
      box.addEventListener('focusin', () => this.focus(id), { signal: entry.listeners.signal });
    }
    if (!selfManaged) {
      if (titlebar) this.bindPointer(id, entry, titlebar, entry.listeners.signal);
      this.setCanResize(id, options.canResize ?? true);
    }
    this.setBounds(id, bounds);
    this.focus(id);
  }

  unregister(id: string): void {
    const entry = this.windows.get(id);
    if (!entry) return;
    if (this.drag?.id === id) this.drag.stop();
    entry.listeners.abort();
    entry.resizeListeners?.abort();
    for (const handle of entry.handles) handle.remove();
    const { box, titlebar, selfManaged } = entry.options;
    if (box) {
      if (entry.minimized) box.style.visibility = entry.savedVisibility;
      box.style.zIndex = entry.savedZIndex;
    }
    if (titlebar && !selfManaged) titlebar.style.touchAction = entry.savedTouchAction;
    this.windows.delete(id);
    this.removeFromStack(id);
  }

  focus(id: string): void { this.bringToFront(id); }

  bringToFront(id: string): void {
    const entry = this.windows.get(id);
    if (!entry?.visible || entry.minimized || this.activeId === id) return;
    this.stack = raiseWindow(this.stack, id);
    this.syncStack();
  }

  getZIndex(id: string): number | undefined {
    const i = this.stack.indexOf(id);
    return i < 0 ? undefined : this.baseZIndex + i;
  }

  /** Track game-driven show/hide. The caller owns the window's display style. */
  setVisible(id: string, visible: boolean): void {
    const entry = this.windows.get(id);
    if (!entry || entry.visible === visible) return;
    entry.visible = visible;
    if (visible) this.focus(id);
    else {
      if (this.drag?.id === id) this.drag.stop();
      this.removeFromStack(id);
    }
  }

  private removeFromStack(id: string) {
    this.stack = this.stack.filter((entry) => entry !== id);
    this.syncStack();
  }

  private syncStack() {
    this.stack.forEach((id, index) => {
      const box = this.windows.get(id)?.options.box;
      if (box) box.style.zIndex = String(this.baseZIndex + index);
    });
    this.onFrontChanged?.(this.activeId);
  }

  getBounds(id: string): WindowBounds | undefined {
    const bounds = this.windows.get(id)?.bounds;
    return bounds && { ...bounds };
  }

  getPreferredBounds(id: string): WindowBounds | undefined {
    const bounds = this.windows.get(id)?.preferredBounds;
    return bounds && { ...bounds };
  }

  clampPosition(id: string, x: number, y: number): { x: number; y: number } {
    const entry = this.windows.get(id);
    if (!entry) return { x: Math.round(x), y: Math.round(y) };
    const candidate: WindowBounds = {
      x,
      y,
      width: entry.options.titlebar ? Math.max(MIN_CHROME_WIDTH, entry.preferredBounds.width) : entry.preferredBounds.width,
      height: entry.preferredBounds.height,
    };
    const fitted = entry.options.fitViewport
      ? fitWindowBounds(candidate, this.viewport)
      : entry.options.selfManaged
        ? candidate
        : clampBounds(candidate, this.viewport);
    return { x: Math.round(fitted.x), y: Math.round(fitted.y) };
  }

  setBounds(id: string, bounds: WindowBounds): void {
    const entry = this.windows.get(id);
    if (!entry) return;
    const previous = entry.preferredBounds;
    entry.preferredBounds = {
      x: Number.isFinite(bounds.x) ? bounds.x : previous.x,
      y: Number.isFinite(bounds.y) ? bounds.y : previous.y,
      width: Number.isFinite(bounds.width) ? Math.max(0, bounds.width) : previous.width,
      height: Number.isFinite(bounds.height) ? Math.max(0, bounds.height) : previous.height,
    };
    this.applyBounds(entry);
  }

  private applyBounds(entry: FloatingWindow) {
    const { box, selfManaged, fitViewport, applyBounds } = entry.options;
    if (fitViewport) entry.bounds = fitWindowBounds({
      ...entry.preferredBounds,
      width: entry.options.titlebar ? Math.max(MIN_CHROME_WIDTH, entry.preferredBounds.width) : entry.preferredBounds.width,
    }, this.viewport);
    else if (selfManaged) {
      entry.bounds = { ...entry.preferredBounds };
      return;
    } else entry.bounds = clampBounds(entry.preferredBounds, this.viewport);
    const { x, y, width, height } = entry.bounds;
    if (applyBounds) applyBounds({ ...entry.bounds });
    else if (box) Object.assign(box.style, {
      left: x + 'px', top: y + 'px', width: width + 'px', height: height + 'px',
    });
  }

  setViewport(viewport: WindowViewport): void {
    if (this.viewport.width === viewport.width && this.viewport.height === viewport.height &&
        this.viewport.top === viewport.top) return;
    this.drag?.stop();
    this.viewport = viewport;
    for (const [id, entry] of this.windows) {
      if (entry.options.fitViewport) this.applyBounds(entry);
      else if (!entry.options.selfManaged) this.setBounds(id, entry.bounds);
    }
  }

  recenter(id: string, area = { x: 0, y: 0, ...this.viewport }): void {
    const entry = this.windows.get(id);
    if (!entry) return;
    const { width, height } = entry.bounds;
    this.setBounds(id, {
      ...entry.preferredBounds,
      x: Math.round(area.x + (area.width - width) / 2),
      y: Math.round(area.y + (area.height - height) / 2),
    });
  }

  move(id: string, x: number, y: number): void {
    const entry = this.windows.get(id);
    if (!entry || entry.options.selfManaged || entry.minimized) return;
    const viewport = this.viewport;
    const top = entry.options.fitViewport ? viewport.top ?? 0 : 0;
    const moved = snapBounds({ ...entry.bounds, x, y: y - top }, { width: viewport.width, height: viewport.height - top });
    this.setBounds(id, { ...entry.preferredBounds, x: moved.x, y: moved.y + top });
  }

  resize(id: string, edge: ResizeEdge, dx: number, dy: number, start = this.getBounds(id)): void {
    const entry = this.windows.get(id);
    if (!entry || !entry.options.canResize || entry.options.selfManaged || entry.minimized || !start) return;
    // Snap just the grabbed edge, leaving the opposite edge in place.
    if (edge.includes('w')) dx = snap(start.x + dx, 0, 0, SNAP_DISTANCE) - start.x;
    const top = entry.options.fitViewport ? this.viewport.top ?? 0 : 0;
    if (edge.includes('n')) dy = snap(start.y + dy, top, top, SNAP_DISTANCE) - start.y;
    if (edge.includes('e')) {
      const right = start.x + start.width;
      dx = snap(right + dx, this.viewport.width, this.viewport.width, SNAP_DISTANCE) - right;
    }
    if (edge.includes('s')) {
      const bottom = start.y + start.height;
      dy = snap(bottom + dy, this.viewport.height, this.viewport.height, SNAP_DISTANCE) - bottom;
    }
    let minimum = entry.options.minSize ?? DEFAULT_MIN_SIZE;
    if (entry.options.fitViewport) {
      minimum = { width: Math.min(minimum.width, this.viewport.width), height: Math.min(minimum.height, this.viewport.height - top) };
      if (edge.includes('w')) dx = Math.max(-start.x, dx);
      if (edge.includes('n')) dy = Math.max(top - start.y, dy);
      if (edge.includes('e')) dx = Math.min(this.viewport.width - start.x - start.width, dx);
      if (edge.includes('s')) dy = Math.min(this.viewport.height - start.y - start.height, dy);
    }
    const next = resizeBounds(start, edge, dx, dy, minimum);
    this.setBounds(id, {
      ...next,
      width: next.width !== entry.bounds.width && (edge.includes('e') || edge.includes('w')) ? next.width : entry.preferredBounds.width,
      height: next.height !== entry.bounds.height && (edge.includes('n') || edge.includes('s')) ? next.height : entry.preferredBounds.height,
    });
  }

  setCanResize(id: string, canResize: boolean): void {
    const entry = this.windows.get(id);
    if (!entry || entry.options.selfManaged) return;
    if (entry.options.canResize === canResize && (!canResize || entry.resizeListeners)) return;
    entry.options.canResize = canResize;
    entry.resizeListeners?.abort();
    for (const handle of entry.handles) handle.remove();
    entry.handles = [];
    const box = entry.options.box;
    if (!box || !canResize) return;
    const controller = new AbortController();
    entry.resizeListeners = controller;
    for (const edge of Object.keys(handleStyles) as ResizeEdge[]) {
      const handle = box.ownerDocument.createElement('div');
      handle.dataset.resizeEdge = edge;
      Object.assign(handle.style, {
        position: 'absolute', zIndex: '3', cursor: edge + '-resize', ...handleStyles[edge],
      });
      handle.setAttribute('aria-hidden', 'true');
      box.append(handle);
      entry.handles.push(handle);
      this.bindPointer(id, entry, handle, controller.signal, edge);
    }
  }

  private bindPointer(id: string, entry: FloatingWindow, target: HTMLElement, signal: AbortSignal, edge?: ResizeEdge) {
    let drag: { pointer: number; x: number; y: number; bounds: WindowBounds } | undefined;
    const body = target.ownerDocument.body;
    const host = target.ownerDocument.defaultView;
    const stop = () => {
      if (!drag) return;
      const { pointer } = drag;
      drag = undefined;
      this.drag = undefined;
      body?.classList.remove('floating-drag');
      host?.removeEventListener('blur', stop);
      if (target.hasPointerCapture?.(pointer)) target.releasePointerCapture(pointer);
    };
    target.style.touchAction = 'none';
    target.addEventListener('pointerdown', (event) => {
      if (this.drag || !entry.visible || entry.minimized || event.button !== 0 ||
          (event.target as Element | null)?.closest('button, input, a')) return;
      target.setPointerCapture(event.pointerId);
      drag = { pointer: event.pointerId, x: event.clientX, y: event.clientY, bounds: entry.bounds };
      this.drag = { id, stop };
      body?.classList.add('floating-drag');
      host?.addEventListener('blur', stop);
      this.focus(id);
      entry.options.box?.focus?.({ preventScroll: true });
      event.preventDefault();
    }, { signal });
    target.addEventListener('pointermove', (event) => {
      if (!drag || drag.pointer !== event.pointerId) return;
      const dx = event.clientX - drag.x, dy = event.clientY - drag.y;
      if (edge) {
        entry.options.onUserResize?.();
        this.resize(id, edge, dx, dy, drag.bounds);
      } else {
        this.move(id, drag.bounds.x + dx, drag.bounds.y + dy);
      }
    }, { signal });
    for (const type of ['pointerup', 'pointercancel', 'lostpointercapture'] as const) {
      target.addEventListener(type, (event) => { if (drag?.pointer === event.pointerId) stop(); }, { signal });
    }
    signal.addEventListener('abort', stop, { once: true });
  }

  setCanMinimize(id: string, canMinimize: boolean) {
    const entry = this.windows.get(id);
    if (entry) entry.options.canMinimize = canMinimize;
  }

  setMinSize(id: string, minSize: WindowViewport) {
    const entry = this.windows.get(id);
    if (entry) entry.options.minSize = { ...minSize };
  }

  isMinimized(id: string): boolean { return this.windows.get(id)?.minimized ?? false; }

  canMinimize(id: string, fromToolbar = false): boolean {
    const entry = this.windows.get(id);
    return !!entry?.visible && !entry.minimized && entry.options.canMinimize !== false
      && (!entry.options.selfManaged || fromToolbar);
  }

  /** Hide in place, keeping the iframe in the document. */
  minimize(id: string, fromToolbar = false): boolean {
    if (!this.canMinimize(id, fromToolbar)) return false;
    const entry = this.windows.get(id)!;
    if (this.drag?.id === id) this.drag.stop();
    entry.minimized = true;
    const { box, onMinimizedChange } = entry.options;
    const hadFocus = !!box && box.contains(box.ownerDocument.activeElement);
    if (box) {
      entry.savedVisibility = box.style.visibility;
      box.style.visibility = 'hidden';
    }
    this.removeFromStack(id);
    onMinimizedChange?.(true, hadFocus);
    return true;
  }

  restore(id: string): boolean {
    const entry = this.windows.get(id);
    if (!entry?.minimized) return false;
    const { box, onMinimizedChange } = entry.options;
    entry.minimized = false;
    if (box) box.style.visibility = entry.savedVisibility;
    this.focus(id);
    onMinimizedChange?.(false, false);
    return true;
  }
}
