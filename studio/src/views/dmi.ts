import { blankState } from "../demo-atelier";
import {
  action,
  btn,
  el,
  field,
  form,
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
import { dirOrderForCount, dmiAnimationSequence } from "../pixel-core";
import { loadSprite, pushSprite, saveSprite, SpriteFiles } from "../sprites/files";
import { hex, paint, rgba, type Spot, spotAt } from "../sprites/paint";
import { shared } from "../sprites/shared";
import { insertFrame, type Pixels, removeFrame, type SpriteState, withDirs } from "../sprites/states";

function canvas(w: number, h: number) {
  const c = el("canvas");
  c.width = w;
  c.height = h;
  c.getContext("2d")!.imageSmoothingEnabled = false;
  return c;
}
function paintSurface(c: HTMLCanvasElement, pixels: Pixels) {
  c.getContext("2d")!.putImageData(new ImageData(pixels, c.width, c.height), 0, 0);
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

export const files = shared.sprites = new SpriteFiles();
export async function dmiEditor(
  ctx: Context,
  root: HTMLElement,
  path: string,
  signal: AbortSignal,
) {
  const file = files.isUnsaved(path) ? files.get(path)! : await loadSprite(path, signal);
  const { doc } = file, { width: w, height: h } = doc;
  const get = (frame?: number) => doc.cell(frame);
  const changed = () => {
    files.keep(file);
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
  const scale = mono("8×"), state = () => doc.state;
  let tool = "pencil",
    mirror = false,
    onion = false,
    showGrid = true,
    playing = true,
    playIndex = 0,
    timer = 0,
    completedLoops = 0;
  let stroke: (Spot & { id: number }) | undefined;
  c.tabIndex = 0;
  c.setAttribute("aria-label", t("editor"));
  preview.setAttribute("aria-label", t("animation"));
  function history(redo: boolean) {
    if (!doc.travel(redo)) return;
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
      paintSurface(overlay, get((doc.at.frame + state().frames - 1) % state().frames));
    }
    if (activeOnly) {
      const thumb = strip.children[doc.at.frame]?.querySelector("canvas");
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
  function reshape(next: SpriteState) {
    doc.changeState(next);
    changed();
    refresh();
  }
  function newState() {
    const name = input(), dirs = select(["1", "4", "8"]);
    const d = modal(
      "newState",
      form("add", [field("stateName", name), field("dirs", dirs)], () => {
        if (doc.states.some((s) => s.name === name.value)) throw Error(t("duplicate"));
        const { first_slot: _, ...added } = blankState(name.value, Number(dirs.value));
        doc.addState({ ...added, id: doc.newId(), cells: Array(added.dirs).fill(doc.blank) });
        changed();
        refresh();
        d.close();
      }),
    );
  }
  function refresh() {
    stateList.replaceChildren(
      ...doc.states.map((s, i) => {
        const label = (s.name || t("blankState")) + " · " + s.dirs + "×" + s.frames;
        const b = action(label, () => {
          doc.select({ state: i, dir: 0, frame: 0 });
          refresh();
        }, i === doc.at.state ? "selected" : "");
        b.title = label;
        return b;
      }),
      btn("newState", newState),
    );
    const dirs = select(["1", "4", "8"], String(state().dirs)),
      delay = numeric(state().delays[doc.at.frame] ?? 1, .01);
    delay.step = "any";
    dirs.onchange = () => {
      reshape(withDirs(state(), Number(dirs.value), doc.blank));
    };
    delay.onchange = () => {
      if (!delay.value || !delay.reportValidity()) return;
      const delays = [...state().delays];
      delays[doc.at.frame] = delay.valueAsNumber;
      doc.changeState({ ...state(), delays });
      changed();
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
            doc.select({ dir: i });
            refresh();
          }, i === doc.at.dir ? "selected" : "")
        ),
      ),
    );
    strip.replaceChildren(...Array.from({ length: state().frames }, (_, i) => {
      const b = action("", () => {
          doc.select({ frame: i });
          refresh();
        }, i === doc.at.frame ? "selected" : ""),
        thumb = canvas(w, h);
      b.title = t("frame", { n: i + 1 });
      b.setAttribute("aria-label", b.title);
      b.append(thumb, mono(i + 1));
      return b;
    }));
    const remove = btn("delFrame", () => reshape(removeFrame(state(), doc.at.frame)));
    remove.disabled = state().frames === 1;
    options.replaceChildren(
      field("delay", delay),
      toggle("rewind", state().rewind, (v) => {
        doc.changeState({ ...state(), rewind: v });
        changed();
        playIndex = 0;
        animate();
      }),
      row(
        btn("addFrame", () => reshape(insertFrame(state(), state().frames, Array(state().dirs).fill(doc.blank), 1))),
        remove,
      ),
    );
    playIndex = doc.at.frame;
    completedLoops = 0;
    redraw();
    animate();
    sizing();
  }
  function read(cell: Pixels, { x, y }: Spot) {
    readout.textContent = "(" + x + ", " + y + ")  " +
      hex(cell, (y * w + x) * 4, 4).toUpperCase();
  }
  function strokeTo(spot: Spot) {
    if (!stroke) return;
    const [r, g, b] = rgba(color.value), cell = get().slice();
    paint({ width: w, height: h, data: cell }, { tool, mirror, color: [r, g, b, alpha] }, stroke, spot);
    Object.assign(stroke, spot);
    doc.draw(cell);
    redraw(true);
    read(cell, spot);
  }
  c.onpointerdown = (e) => {
    if (e.button !== 0 || stroke) return;
    const spot = spotAt(c, e, w, h), cell = get(), at = (spot.y * w + spot.x) * 4;
    c.focus();
    read(cell, spot);
    if (tool === "dropper") {
      color.value = hex(cell, at);
      alpha = cell[at + 3];
      return;
    }
    doc.begin();
    changed();
    c.setPointerCapture(e.pointerId);
    stroke = { id: e.pointerId, ...spot };
    strokeTo(spot);
  };
  c.onpointermove = (e) => {
    const spot = spotAt(c, e, w, h);
    if (stroke?.id === e.pointerId && tool !== "fill") strokeTo(spot);
    else read(get(), spot);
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
    const live = { id: target.value, name: target.selectedOptions[0]?.text };
    const result = await saveSprite(path, doc, push ? live.id : undefined, signal);
    if (!doc.dirty) {
      files.drop(path);
      title.textContent = path;
    }
    toast(t("saved") + " · " + path);
    if (push) await pushSprite(path, result, live, signal);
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
