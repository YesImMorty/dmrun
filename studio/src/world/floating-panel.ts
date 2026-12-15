import { el, host } from "../tools-host";

const INTERACTIVE_SELECTOR = "button, input, select, textarea, a, [role='button'], [data-no-drag]";
const EDGE_PAD = 6;

interface SavedPanelPos {
  leftRatio?: number;
  topRatio?: number;
  x?: number;
  y?: number;
}

export interface FloatingPanelHandle {
  reset: () => void;
  clamp: () => void;
}

function loadSavedPos(storageKey: string): SavedPanelPos | null {
  try {
    const raw = localStorage.getItem(storageKey);
    if (!raw) return null;
    const parsed = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object") return null;
    return parsed as SavedPanelPos;
  } catch {
    return null;
  }
}

export function createDragGrip(): HTMLElement {
  const s = host.services.svg;
  const icon = s(
    "svg",
    {
      viewBox: "0 0 10 14",
      width: "10",
      height: "14",
      fill: "currentColor",
      "aria-hidden": "true",
    },
    s("circle", { cx: "3", cy: "3", r: "1.15" }),
    s("circle", { cx: "7", cy: "3", r: "1.15" }),
    s("circle", { cx: "3", cy: "7", r: "1.15" }),
    s("circle", { cx: "7", cy: "7", r: "1.15" }),
    s("circle", { cx: "3", cy: "11", r: "1.15" }),
    s("circle", { cx: "7", cy: "11", r: "1.15" }),
  );
  return el("span", "wb-drag-grip", icon);
}

export function makeFloatingPanelDraggable(
  panel: HTMLElement,
  handle: HTMLElement,
  container: HTMLElement,
  storageKey: string,
  signal: AbortSignal,
  defaultReset?: () => void,
): FloatingPanelHandle {
  handle.classList.add("wb-drag-handle");

  let customPos = false;
  let curLeft = 0;
  let curTop = 0;
  let pendingRestore: SavedPanelPos | null = loadSavedPos(storageKey);

  let dragging = false;
  let moved = false;
  let activePointerId = -1;
  let startClientX = 0;
  let startClientY = 0;
  let startLeft = 0;
  let startTop = 0;

  const applyClamped = (rawX: number, rawY: number): boolean => {
    const cw = container.clientWidth;
    const ch = container.clientHeight;
    const pw = panel.offsetWidth;
    const ph = panel.offsetHeight;
    if (cw <= 0 || ch <= 0 || pw <= 0 || ph <= 0) return false;

    const maxLeft = Math.max(EDGE_PAD, cw - pw - EDGE_PAD);
    const maxTop = Math.max(EDGE_PAD, ch - ph - EDGE_PAD);
    curLeft = Math.max(EDGE_PAD, Math.min(maxLeft, Math.round(rawX)));
    curTop = Math.max(EDGE_PAD, Math.min(maxTop, Math.round(rawY)));

    panel.style.left = `${curLeft}px`;
    panel.style.top = `${curTop}px`;
    panel.style.right = "auto";
    panel.style.bottom = "auto";
    panel.style.transform = "none";
    panel.classList.add("is-custom-pos");
    customPos = true;
    return true;
  };

  const savePos = (): void => {
    const cw = container.clientWidth;
    const ch = container.clientHeight;
    const pw = panel.offsetWidth;
    const ph = panel.offsetHeight;
    const maxLeft = Math.max(EDGE_PAD, cw - pw - EDGE_PAD);
    const maxTop = Math.max(EDGE_PAD, ch - ph - EDGE_PAD);
    const leftRatio = maxLeft > EDGE_PAD ? (curLeft - EDGE_PAD) / (maxLeft - EDGE_PAD) : 0;
    const topRatio = maxTop > EDGE_PAD ? (curTop - EDGE_PAD) / (maxTop - EDGE_PAD) : 0;
    const payload: SavedPanelPos = {
      leftRatio: Number(Math.max(0, Math.min(1, leftRatio)).toFixed(4)),
      topRatio: Number(Math.max(0, Math.min(1, topRatio)).toFixed(4)),
      x: curLeft,
      y: curTop,
    };
    try {
      localStorage.setItem(storageKey, JSON.stringify(payload));
    } catch {
      // Ignore storage quota errors
    }
  };

  const tryRestore = (): void => {
    if (!pendingRestore) return;
    const cw = container.clientWidth;
    const ch = container.clientHeight;
    const pw = panel.offsetWidth;
    const ph = panel.offsetHeight;
    if (cw <= 0 || ch <= 0 || pw <= 0 || ph <= 0) return;

    const maxLeft = Math.max(EDGE_PAD, cw - pw - EDGE_PAD);
    const maxTop = Math.max(EDGE_PAD, ch - ph - EDGE_PAD);

    let x: number | null = null;
    let y: number | null = null;
    if (typeof pendingRestore.leftRatio === "number" && Number.isFinite(pendingRestore.leftRatio)) {
      const r = Math.max(0, Math.min(1, pendingRestore.leftRatio));
      x = EDGE_PAD + r * Math.max(0, maxLeft - EDGE_PAD);
    } else if (typeof pendingRestore.x === "number" && Number.isFinite(pendingRestore.x)) {
      x = pendingRestore.x;
    }

    if (typeof pendingRestore.topRatio === "number" && Number.isFinite(pendingRestore.topRatio)) {
      const r = Math.max(0, Math.min(1, pendingRestore.topRatio));
      y = EDGE_PAD + r * Math.max(0, maxTop - EDGE_PAD);
    } else if (typeof pendingRestore.y === "number" && Number.isFinite(pendingRestore.y)) {
      y = pendingRestore.y;
    }

    if (x === null || y === null) {
      pendingRestore = null;
      return;
    }

    if (applyClamped(x, y)) {
      pendingRestore = null;
    }
  };

  const clamp = (): void => {
    if (pendingRestore) {
      tryRestore();
      return;
    }
    if (!customPos) return;
    applyClamped(curLeft, curTop);
  };

  const reset = (): void => {
    customPos = false;
    pendingRestore = null;
    panel.style.left = "";
    panel.style.top = "";
    panel.style.right = "";
    panel.style.bottom = "";
    panel.style.transform = "";
    panel.classList.remove("is-custom-pos", "is-dragging");
    handle.classList.remove("is-dragging");
    try {
      localStorage.removeItem(storageKey);
    } catch {
      // Ignore storage errors
    }
    defaultReset?.();
  };

  handle.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    const target = e.target as HTMLElement | null;
    if (target?.closest(INTERACTIVE_SELECTOR)) return;

    const cRect = container.getBoundingClientRect();
    const pRect = panel.getBoundingClientRect();
    if (cRect.width <= 0 || cRect.height <= 0) return;

    dragging = true;
    moved = false;
    activePointerId = e.pointerId;
    startClientX = e.clientX;
    startClientY = e.clientY;
    startLeft = pRect.left - cRect.left;
    startTop = pRect.top - cRect.top;

    try {
      handle.setPointerCapture(e.pointerId);
    } catch {
      // Ignore synthetic events without active pointer
    }
    handle.classList.add("is-dragging");
    panel.classList.add("is-dragging");
    e.preventDefault();
  }, { signal });

  handle.addEventListener("pointermove", (e) => {
    if (!dragging || e.pointerId !== activePointerId) return;
    const dx = e.clientX - startClientX;
    const dy = e.clientY - startClientY;
    if (!moved && Math.hypot(dx, dy) < 2) return;
    moved = true;
    pendingRestore = null;
    applyClamped(startLeft + dx, startTop + dy);
  }, { signal });

  const endDrag = (e: PointerEvent) => {
    if (!dragging || e.pointerId !== activePointerId) return;
    const didMove = moved;
    dragging = false;
    moved = false;
    activePointerId = -1;
    handle.classList.remove("is-dragging");
    panel.classList.remove("is-dragging");
    if (handle.hasPointerCapture?.(e.pointerId)) {
      try {
        handle.releasePointerCapture(e.pointerId);
      } catch {
        // Ignore release errors
      }
    }
    if (didMove) savePos();
  };

  handle.addEventListener("pointerup", endDrag, { signal });
  handle.addEventListener("pointercancel", endDrag, { signal });

  handle.addEventListener("dblclick", (e) => {
    const target = e.target as HTMLElement | null;
    if (target?.closest(INTERACTIVE_SELECTOR)) return;
    e.preventDefault();
    reset();
  }, { signal });

  const ro = new ResizeObserver(() => clamp());
  ro.observe(container);
  ro.observe(panel);
  window.addEventListener("resize", clamp, { signal });

  const rafId = requestAnimationFrame(() => clamp());
  signal.addEventListener("abort", () => {
    cancelAnimationFrame(rafId);
    ro.disconnect();
  }, { once: true });

  return { reset, clamp };
}
