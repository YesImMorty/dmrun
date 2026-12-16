import { studioPath } from "../paths.ts";
import { blankState, demoImage } from "../demo-atelier";
import {
  action,
  api,
  btn,
  buildAtelierImageUrl,
  el,
  field,
  form,
  grid,
  input,
  modal,
  mono,
  numeric,
  panel,
  row,
  select,
  stack,
  t,
  toast,
  toggle,
} from "../tools-host";
import type { Context } from "../context";
import {
  bresenhamLine,
  dirOrderForCount,
  dmiAnimationSequence,
  dmiSlotIndex,
  floodFillRGBA,
  type RGBA,
  UndoStack,
} from "../pixel-core";
import { type Cell, readCell, repack, writeCell } from "../sheet";
import type { Sheet } from "../types";

function canvas(w: number, h: number) {
  const c = el("canvas");
  c.width = w;
  c.height = h;
  c.getContext("2d")!.imageSmoothingEnabled = false;
  return c;
}
function paintSurface(c: HTMLCanvasElement, pixels: Cell) {
  const ctx = c.getContext("2d")!, image = ctx.createImageData(pixels.width, pixels.height);
  image.data.set(pixels.data);
  ctx.putImageData(image, 0, 0);
}
function rgba(hex: string): RGBA {
  const byte = (i: number) => parseInt(hex.slice(i, i + 2), 16);
  return [byte(1), byte(3), byte(5), 255];
}
function hex(data: Uint8ClampedArray, i: number, n = 3) {
  return "#" + Array.from(data.subarray(i, i + n), (v) => v.toString(16).padStart(2, "0")).join("");
}
const palette = [
  "#f59e0b",
  "#fcd594",
  "#e7ebef",
  "#64748b",
  "#243347",
  "#0b1018",
  "#14b8a6",
  "#79e4cc",
  "#4d91cb",
  "#e45b73",
];
type Snapshot = { state: number; dir: number; frame: number; cell: Cell; sheet?: Sheet };
interface Document {
  sheet: Sheet;
  pixels: Cell;
  history: UndoStack<Snapshot>;
  state: number;
  dir: number;
  frame: number;
  dirty: boolean;
}
const drafts = new Map<string, Document>();
export function createDmi(open: (path: string) => Promise<void>, signal: AbortSignal) {
  const path = input("icons/new.dmi"),
    name = input("idle"),
    w = numeric(32, 1, 512),
    h = numeric(32, 1, 512),
    dirs = select(["1", "4", "8"]),
    frames = numeric(1, 1, 128);
  path.required =
    w.required =
    h.required =
    frames.required =
      true;
  path.pattern = ".+\\.[dD][mM][iI]";
  const d = modal(
    "newDmi",
    form("create", [
      field("path", path),
      field("stateName", name),
      grid(field("width", w), field("height", h), field("dirs", dirs), field("frames", frames)),
    ], async () => {
      if (
        w.valueAsNumber * h.valueAsNumber * Number(dirs.value) * frames.valueAsNumber > 16_777_216
      ) throw Error(t("invalid"));
      const target = studioPath(path.value);
      const files = await api.request<{ path: string }[]>("atelier/dmi/tree", {
        query: { q: target, limit: 500 },
        wrap: "files",
        signal,
      });
      if (files.some((f) => studioPath(f.path).toLowerCase() === target.toLowerCase())) {
        throw Error(t("duplicate"));
      }
      await api.request("atelier/dmi/create", {
        method: "POST",
        signal,
        body: {
          path: target,
          width: w.valueAsNumber,
          height: h.valueAsNumber,
          initial_state: name.value,
          dirs: Number(dirs.value),
          frames: frames.valueAsNumber,
        },
      });
      d.close();
      await open(target);
    }),
  );
}
async function loadDoc(path: string, signal: AbortSignal): Promise<Document> {
  const sheet = await api.request<Sheet>("atelier/dmi/meta", {
    query: { path },
    signal,
    wrap: "meta",
  });
  const image = new Image();
  image.src = api.demo ? demoImage(path) : buildAtelierImageUrl(path, api.token);
  await image.decode();
  signal.throwIfAborted();
  const c = canvas(image.naturalWidth, image.naturalHeight), ctx = c.getContext("2d")!;
  ctx.drawImage(image, 0, 0);
  return {
    sheet,
    pixels: ctx.getImageData(0, 0, c.width, c.height),
    history: new UndoStack(),
    state: 0,
    frame: 0,
    dir: 0,
    dirty: false,
  };
}
export async function dmiEditor(
  ctx: Context,
  root: HTMLElement,
  path: string,
  signal: AbortSignal,
) {
  const key = (api.demo ? "demo:" : "live:") + path;
  const doc = drafts.get(key) ?? await loadDoc(path, signal);
  signal.throwIfAborted();
  const { width: w, height: h } = doc.sheet;
  const active = () => doc.sheet.states[doc.state];
  const slot = (frame = doc.frame) =>
    dmiSlotIndex(active().first_slot, active().dirs, doc.dir, frame);
  const get = (frame = doc.frame) => readCell(doc.sheet, doc.pixels, slot(frame));
  const changed = () => {
    doc.dirty = true;
    drafts.set(key, doc);
    title.textContent = path + " *";
  };
  const title = mono(path),
    stateList = row(),
    toolbar = row(),
    controls = stack(),
    strip = el("div", "frames");
  const c = canvas(w, h),
    layer = el("div", "pixel-layers"),
    board = el("div", "pixel-board"),
    preview = canvas(w, h),
    overlay = canvas(w, h),
    gridLayer = el("div", "pixel-grid");
  const readout = mono("—"),
    player = stack(),
    options = stack(),
    toolButtons = new Map<string, HTMLButtonElement>();
  const color = input(palette[0], "color"), zoom = numeric(8, 1, 24);
  zoom.type = "range";
  zoom.setAttribute("aria-label", t("zoom"));
  const scale = mono("8×"), state = () => active();
  let tool = "pencil",
    mirror = false,
    onion = false,
    showGrid = true,
    playing = true,
    playIndex = 0,
    timer = 0,
    completedLoops = 0;
  let stroke: { id: number; x: number; y: number; cell: Cell } | undefined;
  c.tabIndex = 0;
  c.setAttribute("aria-label", t("editor"));
  preview.setAttribute("aria-label", t("animation"));
  function mark(full = false): Snapshot {
    return {
      state: doc.state,
      dir: doc.dir,
      frame: doc.frame,
      cell: full
        ? {
          ...doc.pixels,
          width: doc.pixels.width,
          height: doc.pixels.height,
          data: doc.pixels.data.slice(),
        }
        : get(),
      sheet: full ? structuredClone(doc.sheet) : undefined,
    };
  }
  function remember(full = false) {
    doc.history.push(mark(full));
    changed();
  }
  function history(redo: boolean) {
    const target = redo ? doc.history.redoTarget : doc.history.undoTarget;
    if (!target) return;
    // Capture the inverse from the same cell, even if the user has since selected another frame.
    if (!target.sheet) {
      doc.state = target.state;
      doc.frame = target.frame;
      doc.dir = target.dir;
    }
    const inverse = mark(Boolean(target.sheet)),
      restored = (redo ? doc.history.redo(inverse) : doc.history.undo(inverse))!;
    doc.state = restored.state;
    doc.frame = restored.frame;
    doc.dir = restored.dir;
    if (restored.sheet) {
      doc.sheet = restored.sheet;
      doc.pixels = restored.cell;
    } else writeCell(doc.sheet, doc.pixels, slot(), restored.cell);
    changed();
    refresh();
  }
  function choose(toolKey: string) {
    tool = toolKey;
    for (const [k, b] of toolButtons) {
      b.classList.toggle("selected", k === tool);
      b.setAttribute("aria-pressed", String(k === tool));
    }
  }
  for (const k of ["pencil", "eraser", "fill", "dropper"]) {
    const b = btn(k, () => choose(k));
    toolbar.append(b);
    toolButtons.set(k, b);
  }
  const mirrorToggle = toggle("mirror", false, (v) => {
    mirror = v;
  });
  choose(tool);
  toolbar.append(mirrorToggle, btn("undo", () => history(false)), btn("redo", () => history(true)));
  function sizing() {
    const z = Number(zoom.value);
    layer.style.width = w * z + "px";
    layer.style.height = h * z + "px";
    gridLayer.style.backgroundSize = z + "px " + z + "px";
    gridLayer.hidden = !showGrid || z < 3;
    scale.textContent = z + "×";
  }
  zoom.oninput = sizing;
  let alpha = 255;
  color.oninput = () => {
    alpha = 255;
  };
  layer.append(overlay, c, gridLayer);
  board.append(layer);
  function redraw(activeOnly = false) {
    paintSurface(c, get());
    overlay.hidden = !onion || state().frames < 2;
    if (!overlay.hidden) {
      paintSurface(overlay, get((doc.frame + state().frames - 1) % state().frames));
    }
    if (activeOnly) {
      const thumb = strip.children[doc.frame]?.querySelector("canvas");
      if (thumb) paintSurface(thumb, get());
    } else {for (const [index, thumb] of Array.from(strip.querySelectorAll("canvas")).entries()) {
        paintSurface(thumb, get(index));
      }}
    if (!playing) paintSurface(preview, get());
  }
  function animate() {
    clearTimeout(timer);
    if (signal.aborted) return;
    if (!playing) {
      paintSurface(preview, get());
      return;
    }
    const seq = dmiAnimationSequence(state().frames, state().delays, state().rewind);
    const next = seq[playIndex % seq.length];
    paintSurface(preview, get(next.frame));
    timer = window.setTimeout(() => {
      playIndex = (playIndex + 1) % seq.length;
      if (!playIndex && ++completedLoops >= state().loop_count && state().loop_count > 0) {
        playing = false;
        playButton.textContent = t("play");
        return;
      }
      animate();
    }, next.ms);
  }
  const playButton = btn("stopPlay", () => {
    playing = !playing;
    completedLoops = 0;
    playButton.textContent = t(playing ? "stopPlay" : "play");
    animate();
  });
  signal.addEventListener("abort", () => clearTimeout(timer), { once: true });
  function reshape(states: Sheet["states"], remove?: { state: number; frame: number }) {
    remember(true);
    Object.assign(doc, repack(doc.sheet, doc.pixels, states, remove));
    doc.dir = Math.min(doc.dir, state().dirs - 1);
    doc.frame = Math.min(doc.frame, state().frames - 1);
    refresh();
  }
  function newState() {
    const name = input(), dirs = select(["1", "4", "8"]);
    const d = modal(
      "newState",
      form("add", [field("stateName", name), field("dirs", dirs)], () => {
        if (doc.sheet.states.some((s) => s.name === name.value)) throw Error(t("duplicate"));
        reshape([...doc.sheet.states, blankState(name.value, Number(dirs.value))]);
        doc.state = doc.sheet.states.length - 1;
        doc.dir = doc.frame = 0;
        refresh();
        d.close();
      }),
    );
  }
  function refresh() {
    stateList.replaceChildren(
      ...doc.sheet.states.map((s, i) => {
        const label = (s.name || t("blankState")) + " · " + s.dirs + "×" + s.frames;
        const b = action(label, () => {
          doc.state = i;
          doc.frame = doc.dir = 0;
          refresh();
        }, i === doc.state ? "selected" : "");
        b.title = label;
        return b;
      }),
      btn("newState", newState),
    );
    const dirs = select(["1", "4", "8"], String(state().dirs)),
      delay = numeric(state().delays[doc.frame] ?? 1, .01);
    delay.step = "any";
    dirs.onchange = () => {
      const states = structuredClone(doc.sheet.states);
      states[doc.state].dirs = Number(dirs.value);
      reshape(states);
    };
    delay.onchange = () => {
      if (!delay.value || !delay.reportValidity()) return;
      remember(true);
      state().delays[doc.frame] = delay.valueAsNumber;
      animate();
    };
    const arrows: Record<number, string> = {
      1: "↑",
      2: "↓",
      4: "→",
      8: "←",
      5: "↗",
      6: "↘",
      9: "↖",
      10: "↙",
    };
    controls.replaceChildren(
      field("dirs", dirs),
      row(
        ...dirOrderForCount(state().dirs).map((dir, i) =>
          action(arrows[dir] + " " + dir, () => {
            doc.dir = i;
            refresh();
          }, i === doc.dir ? "selected" : "")
        ),
      ),
    );
    strip.replaceChildren(...Array.from({ length: state().frames }, (_, i) => {
      const b = action("", () => {
          doc.frame = i;
          refresh();
        }, i === doc.frame ? "selected" : ""),
        thumb = canvas(w, h);
      b.title = t("frame", { n: i + 1 });
      b.setAttribute("aria-label", b.title);
      b.append(thumb, mono(i + 1));
      return b;
    }));
    const remove = btn("delFrame", () => {
      const states = structuredClone(doc.sheet.states), s = states[doc.state];
      s.frames--;
      s.delays.splice(doc.frame, 1);
      reshape(states, { state: doc.state, frame: doc.frame });
    });
    remove.disabled = state().frames === 1;
    options.replaceChildren(
      field("delay", delay),
      toggle("rewind", state().rewind, (v) => {
        remember(true);
        state().rewind = v;
        playIndex = 0;
        animate();
      }),
      row(
        btn("addFrame", () => {
          const states = structuredClone(doc.sheet.states);
          states[doc.state].frames++;
          states[doc.state].delays.push(1);
          reshape(states);
        }),
        remove,
      ),
    );
    playIndex = doc.frame;
    completedLoops = 0;
    redraw();
    animate();
    sizing();
  }
  function point(e: PointerEvent) {
    const r = c.getBoundingClientRect();
    return {
      x: Math.min(w - 1, Math.max(0, Math.floor((e.clientX - r.left) * w / r.width))),
      y: Math.min(h - 1, Math.max(0, Math.floor((e.clientY - r.top) * h / r.height))),
    };
  }
  function read(cell: Cell, x: number, y: number) {
    readout.textContent = "(" + x + ", " + y + ")  " +
      hex(cell.data, (y * w + x) * 4, 4).toUpperCase();
  }
  function strokeTo(x: number, y: number) {
    if (!stroke) return;
    const { cell } = stroke,
      [r, g, b] = rgba(color.value),
      tint: RGBA = tool === "eraser" ? [0, 0, 0, 0] : [r, g, b, alpha];
    if (tool === "fill") {
      floodFillRGBA(cell.data, w, h, x, y, tint);
      if (mirror) floodFillRGBA(cell.data, w, h, w - 1 - x, y, tint);
    } else {for (const [px, py] of bresenhamLine(stroke.x, stroke.y, x, y)) {
        cell.data.set(tint, (py * w + px) * 4);
        if (mirror) cell.data.set(tint, (py * w + w - 1 - px) * 4);
      }}
    stroke.x = x;
    stroke.y = y;
    writeCell(doc.sheet, doc.pixels, slot(), cell);
    redraw(true);
    read(cell, x, y);
  }
  c.onpointerdown = (e) => {
    if (e.button !== 0 || stroke) return;
    const { x, y } = point(e), cell = get();
    c.focus();
    read(cell, x, y);
    if (tool === "dropper") {
      color.value = hex(cell.data, (y * w + x) * 4);
      alpha = cell.data[(y * w + x) * 4 + 3];
      return;
    }
    remember();
    c.setPointerCapture(e.pointerId);
    stroke = { id: e.pointerId, x, y, cell };
    strokeTo(x, y);
  };
  c.onpointermove = (e) => {
    const { x, y } = point(e);
    if (stroke?.id === e.pointerId && tool !== "fill") strokeTo(x, y);
    else read(stroke?.cell ?? get(), x, y);
  };
  c.onlostpointercapture = () => {
    stroke = undefined;
  };
  c.onpointerup = (e) => {
    if (c.hasPointerCapture(e.pointerId)) c.releasePointerCapture(e.pointerId);
  };
  window.addEventListener("keydown", (e) => {
    if (
      document.querySelector("dialog[open]") ||
      e.target instanceof Element && e.target.closest("input,textarea,select,[contenteditable]")
    ) return;
    const key = e.key.toLowerCase();
    if (e.ctrlKey || e.metaKey) {
      if (key === "z" || key === "y") {
        e.preventDefault();
        history(key === "y" || e.shiftKey);
      }
      return;
    }
    const toolKey: Record<string, string> = { b: "pencil", e: "eraser", g: "fill", i: "dropper" };
    if (toolKey[key]) choose(toolKey[key]);
    if (key === "m") mirrorToggle.querySelector("input")!.click();
  }, { signal });
  player.append(preview, playButton, strip, options);
  const targets = ctx.instances.filter((i) => i.runtime.state === "running"),
    target = select(targets.map((i) => [i.id, i.name]));
  async function save(push: boolean) {
    const sheetCanvas = canvas(doc.pixels.width, doc.pixels.height);
    paintSurface(sheetCanvas, doc.pixels);
    const body = {
      path,
      width: w,
      height: h,
      states: doc.sheet.states,
      png_base64: sheetCanvas.toDataURL("image/png").split(",")[1],
      ...(push && { live_push_target: target.value }),
    };
    const snapshot = doc.history.undoTarget,
      instance_id = target.value,
      name = target.selectedOptions[0]?.text;
    const result = await api.request<{ live_push?: unknown }>("atelier/dmi/save", {
      method: "POST",
      body,
      signal,
      wrap: "result",
    });
    if (doc.history.undoTarget === snapshot) {
      drafts.delete(key);
      doc.dirty = false;
      title.textContent = path;
    }
    toast(t("saved") + " · " + path);
    if (push) {
      try {
        if (!result.live_push) {
          await api.request("dev/hot-reload", {
            method: "POST",
            body: { instance_id, paths: [path] },
            signal,
          });
        }
        toast(t("pushSent", { name }));
      } catch (error) {
        throw Error(t("partialPush", { error: String(error) }));
      }
    }
  }
  const push = btn("push", () => save(true));
  push.disabled = !targets.length;
  const swatches = row(...palette.map((hex) => {
    const b = action("", () => {
      color.value = hex;
      alpha = 255;
    }, "swatch");
    b.style.backgroundColor = hex;
    b.title = t("color") + " " + hex;
    b.setAttribute("aria-label", b.title);
    return b;
  }));
  const statesPanel = panel("states", stateList);
  ctx.root.querySelector(".rail")?.append(statesPanel);
  signal.addEventListener("abort", () => statesPanel.remove(), { once: true });
  root.append(
    title,
    el(
      "div",
      "pixel-layout",
      panel(
        "editor",
        toolbar,
        board,
        row(
          field("zoom", zoom),
          scale,
          toggle("grid", true, (v) => {
            showGrid = v;
            sizing();
          }),
          toggle("onion", false, (v) => {
            onion = v;
            redraw();
          }),
        ),
        row(field("color", color), swatches),
        readout,
      ),
      panel("animation", controls, player),
    ),
    row(btn("saveDmi", () => save(false), "primary"), field("selectInstance", target), push),
  );
  if (doc.dirty) title.textContent += " *";
  refresh();
}
