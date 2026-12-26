import { deskButton, deskIcon } from "../desk/buttons";
import { icon } from "../desk/icons";
import { el, input, t, toast } from "../tools-host";
import type { SpriteEditor } from "./editor";
import { dirIcon, dirName, dot, scaleFor } from "./look";
import { duration, frameCells, insertFrame, moveFrame, removeFrame, type SpriteState } from "./states";

const SMALL_BOX = 32, LARGE_BOX = 48;

/** Directions down, frames across. The fewer a state has, the less room it takes */
export function strip(ed: SpriteEditor) {
  const { doc, player, signal } = ed, { width: w, height: h } = doc;
  const root = el("section", "dk-spr-strip");
  const scale = scaleFor(Math.max(w, h) > SMALL_BOX ? LARGE_BOX : SMALL_BOX, w, h);
  let form = "", heads: HTMLElement[] = [], cells: { root: HTMLElement; canvas: HTMLCanvasElement }[] = [], sides: HTMLElement[] = [];
  let delays: HTMLInputElement[] = [], buttons: Record<string, HTMLButtonElement> = {};
  let length = el("span"), preview = el("div", "dk-spr-preview"), lit = -1, table: HTMLElement | undefined;

  const sizes = new ResizeObserver(() => drawPreview());
  sizes.observe(root);
  signal.addEventListener("abort", () => sizes.disconnect(), { once: true });
  player.onFrame = (frame) => {
    if (lit === frame) return;
    heads[lit]?.classList.remove("play");
    lit = frame ?? -1;
    heads[lit]?.classList.add("play");
  };
  player.onStop = drawPlay;
  return { root, refresh, togglePlay, reveal };

  function refresh() {
    const { state, at } = doc, next = [state.id, state.dirs, state.frames].join();
    if (next !== form) {
      form = next;
      build(state);
    }
    player.held = at.frame;
    player.preview(state);
    for (const [i, { root: box, canvas }] of cells.entries()) {
      const frame = Math.floor(i / state.dirs), dir = i % state.dirs, on = frame === at.frame && dir === at.dir;
      player.show(canvas, state, dir, frame, scale);
      box.classList.toggle("on", on);
      box.classList.toggle("near", !on && state.frames > 1 && (frame === at.frame || dir === at.dir));
      box.setAttribute("aria-pressed", String(on));
      const mark = box.querySelector(".dk-spr-mark"), changed = doc.isCellChanged(state, i);
      if (changed && !mark) box.append(dot("dk-spr-mark"));
      else if (!changed) mark?.remove();
    }
    heads.forEach((head, frame) => head.classList.toggle("on", frame === at.frame));
    sides.forEach((side, dir) => side.classList.toggle("on", dir === at.dir));
    delays.forEach((field, frame) => {
      field.classList.toggle("on", frame === at.frame);
      if (document.activeElement !== field) field.value = String(+state.delays[frame].toFixed(4));
    });
    if (state.frames > 1) {
      length.textContent = t("spr_seconds", { n: +(duration(state) / 1000).toFixed(2) });
      buttons.left.disabled = !at.frame;
      buttons.right.disabled = at.frame === state.frames - 1;
      drawPlay();
      drawPreview();
    }
  }

  function build(state: SpriteState) {
    const { dirs, frames } = state;
    player.forget(root);
    heads = [];
    cells = [];
    sides = [];
    delays = [];
    lit = -1;
    table = undefined;
    root.className = "dk-spr-strip" + (frames > 1 ? " moving" : "");
    if (frames > 1) buildTable(dirs, frames);
    else buildLine(dirs);
  }

  function buildLine(dirs: number) {
    const add = deskButton("plus", t("spr_addFrame"), addFrame);
    if (dirs === 1) {
      root.replaceChildren(el("div", "dk-spr-line", el("span", "dk-count", t("spr_onePicture")), el("span", "dk-gap"), add));
      return;
    }
    const line = el("div", "dk-spr-line dirs", ...Array.from({ length: dirs }, (_, dir) => {
      const { root: box, canvas } = cell(dir, 0, "span"), side = el("button", "dk-spr-side", box, icon(dirIcon(dir), 13), el("span", "dk-cut", dirName(dir)));
      side.type = "button";
      side.onclick = () => ed.go({ dir });
      sides.push(side);
      cells.push({ root: box, canvas });
      return side;
    }));
    root.replaceChildren(el("div", "dk-spr-still", line, add));
  }

  function buildTable(dirs: number, frames: number) {
    buttons = {
      play: deskIcon("play", "", togglePlay),
      add: deskIcon("plus", t("spr_addFrame"), addFrame),
      copy: deskIcon("copyFrame", t("spr_copyFrame"), copyFrame),
      left: deskIcon("left", t("spr_frameLeft"), () => shift(-1)),
      right: deskIcon("right", t("spr_frameRight"), () => shift(1)),
      remove: deskIcon("trash", t("spr_deleteFrame"), dropFrame),
    };
    length = el("span", "dk-spr-length");
    const { play, add, copy, left, right, remove } = buttons;
    const bar = el("div", "dk-spr-acts", play, length, el("span", "dk-sep"), add, copy, left, right, remove);
    const columns = Array.from({ length: frames }, (_, frame) => frame);
    table = el("div", "dk-spr-table", el("span", "dk-spr-corner"));
    table.style.gridTemplateColumns = `max-content repeat(${frames}, ${Math.max(38, Math.ceil(w * scale) + 6)}px)`;
    table.style.setProperty("--row", `${Math.max(dirs === 8 ? 34 : 36, Math.ceil(h * scale) + 2)}px`);
    heads = columns.map((frame) => {
      const head = el("button", "dk-spr-head", String(frame + 1));
      head.type = "button";
      head.setAttribute("aria-label", t("spr_frameN", { n: frame + 1 }));
      head.onclick = () => ed.go({ frame });
      return head;
    });
    table.append(...heads);
    const byDir = Array.from({ length: dirs }, (_, dir) => columns.map((frame) => cell(dir, frame, "button")));
    byDir.forEach((row, dir) => {
      const side = el("button", "dk-spr-side", icon(dirIcon(dir), 13), el("span", "", dirName(dir)));
      side.type = "button";
      side.onclick = () => ed.go({ dir });
      sides.push(side);
      table!.append(side, ...row.map(({ root: box }) => box));
    });
    cells = columns.flatMap((frame) => byDir.map((row) => row[frame]));
    delays = columns.map(delayField);
    table.append(el("span", "dk-spr-side foot", t("spr_delay")), ...delays);
    preview = el("div", "dk-spr-preview");
    root.replaceChildren(bar, el("div", "dk-spr-body", table, preview));
  }

  function cell(dir: number, frame: number, tag: "button" | "span") {
    const canvas = el("canvas"), box = el(tag, "dk-spr-frame", canvas);
    if (box instanceof HTMLButtonElement) {
      box.type = "button";
      box.setAttribute("aria-label", t("spr_dirFrame", { dir: dirName(dir), n: frame + 1 }));
      box.onclick = () => ed.go({ dir, frame });
    }
    return { root: box, canvas };
  }

  function delayField(frame: number) {
    const field = input();
    field.className = "dk-spr-delay";
    field.inputMode = "decimal";
    field.setAttribute("aria-label", t("spr_delayOf", { n: frame + 1 }));
    field.onfocus = () => {
      field.select();
      if (doc.at.frame !== frame) ed.go({ frame });
    };
    field.onchange = () => {
      const value = Number(field.value.trim().replace(",", ".")), { state } = doc;
      if (field.value.trim() && Number.isFinite(value) && value > 0 && value !== state.delays[frame]) {
        const next = [...state.delays];
        next[frame] = value;
        ed.edit(() => doc.changeState({ ...state, delays: next }, { frame }));
      }
      field.value = String(+doc.state.delays[frame].toFixed(4));
    };
    field.onkeydown = (e) => {
      if (e.key !== "Enter") return;
      const next = delays[frame + (e.shiftKey ? -1 : 1)];
      if (next) next.focus();
      else field.blur();
    };
    return field;
  }

  function addFrame() {
    const { state, at } = doc, next = insertFrame(state, at.frame + 1, Array(state.dirs).fill(doc.blank), state.delays[at.frame] ?? 1);
    put(next, at.frame + 1);
  }

  function copyFrame() {
    const { state, at } = doc;
    put(insertFrame(state, at.frame + 1, frameCells(state, at.frame), state.delays[at.frame] ?? 1), at.frame + 1);
  }

  function put(next: SpriteState, frame: number) {
    if (!ed.fits(doc.states.map((state) => state.id === next.id ? next : state))) return toast(t("spr_tooMany"), true);
    ed.edit(() => doc.changeState(next, { frame }));
    reveal();
  }

  function shift(by: number) {
    const { state, at } = doc;
    ed.edit(() => doc.changeState(moveFrame(state, at.frame, at.frame + by), { frame: at.frame + by }));
    reveal();
  }

  function dropFrame() {
    const { state, at } = doc;
    ed.edit(() => doc.changeState(removeFrame(state, at.frame), { frame: Math.min(at.frame, state.frames - 2) }));
  }

  function togglePlay() {
    if (doc.state.frames < 2) return;
    player.play(!player.playing);
    drawPlay();
  }

  function drawPlay() {
    const { play } = buttons, on = player.playing;
    if (!play || play.dataset.on === String(on)) return;
    play.dataset.on = String(on);
    play.title = t(on ? "spr_pause" : "spr_play");
    play.setAttribute("aria-label", play.title);
    play.replaceChildren(icon(on ? "pause" : "play"));
  }

  /** As many directions and as large as there is room next to the table */
  function drawPreview() {
    const { state, at } = doc;
    if (state.frames < 2 || !table) return;
    const across = Math.max(38, Math.ceil(w * scale) + 6) + 2;
    const room = root.clientWidth - sides[0].offsetWidth - 10 - state.frames * across, tall = preview.parentElement!.clientHeight - 16;
    const all = Array.from({ length: state.dirs }, (_, dir) => dir), rows = state.dirs === 8 ? 2 : 1;
    const fits = (size: number, count: number) => count / Math.min(rows, count) * (w * size + 12) + 12 <= room && Math.min(rows, count) * (h * size + 8) <= tall;
    const least = scaleFor(LARGE_BOX * 2, w, h) < 1 ? scaleFor(LARGE_BOX * 2, w, h) : 1;
    const size = [4, 3, 2].find((n) => h * n <= 128 && fits(n, state.dirs)) ?? (fits(least, state.dirs) ? least : [3, 2].find((n) => h * n <= 96) ?? least);
    const shown = fits(size, state.dirs) ? all : [at.dir];
    const small = size > 1 && (h * size + h) * (shown.length > 4 ? 2 : 1) + 30 <= tall;
    const next = [size, shown, small].join();
    if (preview.dataset.form !== next) {
      preview.dataset.form = next;
      player.forget(preview);
      const line = (n: number) => el("div", shown.length > 4 ? "eight" : "", ...shown.map(() => {
        const canvas = el("canvas");
        canvas.dataset.scale = String(n);
        return canvas;
      }));
      preview.replaceChildren(line(size), small ? line(1) : "");
    }
    for (const line of preview.children) {
      [...line.children].forEach((canvas, i) => player.show(canvas as HTMLCanvasElement, state, shown[i], "preview", Number((canvas as HTMLElement).dataset.scale)));
    }
  }

  function reveal() {
    root.querySelector(".dk-spr-frame.on")?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }
}
