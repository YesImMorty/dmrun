import { deskIcon } from "../desk/buttons";
import { icon } from "../desk/icons";
import type { DeskBridge } from "../desk/app";
import { el, input, t, toast } from "../tools-host";
import { colorsOf } from "./colors";
import { kit, type SpriteEditor } from "./editor";
import { press, scaleFor } from "./look";
import { nameTaken, type SpriteState, withDirs, withFrames } from "./states";

type SectionId = "color" | "props" | "file";
const PALETTE = 60, MAX_FRAMES = 512, LOOK = 64;

export function stateDock(ed: SpriteEditor, desk: DeskBridge) {
  const { doc, file, player } = ed, { width: w, height: h } = doc;
  const look = el("canvas"), real = el("canvas"), lookScale = scaleFor(LOOK, w, h);
  const name = input(), taken = el("p", "dk-spr-taken", t("spr_nameTaken"));
  const remove = deskIcon("trash", t("spr_deleteState"), () => ed.deleteState(doc.at.state));
  const color = input("#000000", "color"), code = input(), opacity = input(), palette = el("div", "dk-spr-palette");
  const dirs = el("div", "dk-tray full"), frames = numberField(), repeat = numberField(), hot = [numberField(), numberField()];
  const rewind = check((on) => change({ rewind: on })), moving = check(setMoving);
  const size = el("span", ""), sections = {
    color: section("color", "spr_color", el("div", "dk-spr-color", color, box(code), el("span", "dk-gap"), el("span", "", t("spr_opacity")), box(opacity)), palette),
    props: section("props", "spr_props"),
    file: section("file", "spr_file", el("div", "dk-path", file.path), line("spr_iconSize", el("span", "", `${w} x ${h}`)), line("spr_sheet", size)),
  };
  const repeatLine = line("spr_repeat", el("div", "dk-in dk-val", repeat)), rewindLine = line("spr_rewind", rewind);
  sections.props.body.append(
    line("spr_directions", dirs), line("spr_framesLabel", chipped("#", "t-num", frames)), repeatLine, rewindLine,
    line("spr_moving", moving), line("spr_hotspot", el("div", "dk-two", chipped("X", "t-x", hot[0]), chipped("Y", "t-y", hot[1]))),
  );
  const root = el(
    "div", "dk-insp-scroll",
    el(
      "div", "dk-spr-top", el("span", "dk-spr-look", look),
      el(
        "div", "dk-spr-title", el("div", "dk-in", name),
        el("div", "dk-row", w <= 32 && h <= 32 && el("span", "dk-spr-look real", real), el("span", "dk-gap"), deskIcon("copy", t("spr_copyState"), () => ed.copyState(doc.at.state)), remove),
      ),
      taken,
    ),
    ...Object.values(sections).map((item) => item.root),
  );
  let coloredBy: SpriteState | undefined;

  color.className = "dk-swatch";
  for (const [field, label] of [[name, "spr_stateName"], [color, "spr_color"], [code, "spr_colorCode"], [opacity, "spr_opacity"], [frames, "spr_framesLabel"], [repeat, "spr_repeat"]] as const) {
    field.setAttribute("aria-label", t(label));
  }
  hot.forEach((field, i) => {
    field.placeholder = t("spr_none");
    field.setAttribute("aria-label", `${t("spr_hotspot")} ${"XY"[i]}`);
    field.onchange = () => setHotspot(i);
  });
  repeat.placeholder = t("spr_forever");
  repeat.title = t("spr_repeatHint");
  name.spellcheck = false;
  name.oninput = () => taken.hidden = !isTaken();
  name.onchange = rename;
  frames.onchange = setFrames;
  repeat.onchange = () => {
    const count = Math.round(Number(repeat.value));
    if (count >= 0 && count !== doc.state.loop_count) change({ loop_count: count });
    refresh();
  };
  color.oninput = () => {
    kit.color = color.value;
    ed.toolChanged();
  };
  code.onchange = () => {
    const digits = /^#?([\da-f]{3}|[\da-f]{6}|[\da-f]{8})$/i.exec(code.value.trim())?.[1].toLowerCase();
    if (digits) {
      kit.color = "#" + (digits.length === 3 ? [...digits].map((digit) => digit + digit).join("") : digits.slice(0, 6));
      if (digits.length === 8) kit.alpha = parseInt(digits.slice(6), 16);
    }
    ed.toolChanged();
  };
  opacity.onchange = () => {
    const percent = parseFloat(opacity.value.replace(",", "."));
    if (Number.isFinite(percent)) kit.alpha = Math.round(Math.max(0, Math.min(100, percent)) * 2.55);
    ed.toolChanged();
  };
  for (const field of [name, code, opacity, frames, repeat, ...hot]) {
    field.addEventListener("keydown", (e) => {
      if (e.key === "Enter") field.blur();
      if (e.key === "Escape") {
        refresh(true);
        field.blur();
      }
    });
  }
  return {
    root, refresh, drawColor,
    nameIt() {
      name.focus();
      name.select();
    },
  };

  function refresh(force = false) {
    const { state, at } = doc;
    player.show(look, state, at.dir, "preview", lookScale);
    if (real.parentElement) player.show(real, state, at.dir, "preview", 1);
    put(name, state.name, force);
    name.placeholder = t("spr_noName");
    taken.hidden = document.activeElement !== name || !isTaken();
    remove.disabled = doc.states.length < 2;
    dirs.replaceChildren(...[1, 4, 8].map((count) => {
      const button = el("button", "", String(count));
      button.type = "button";
      press(button, count === state.dirs);
      button.onclick = () => setDirs(count);
      return button;
    }));
    put(frames, String(state.frames), force);
    put(repeat, state.loop_count > 0 ? String(state.loop_count) : "", force);
    hot.forEach((field, i) => put(field, state.hotspot ? String(state.hotspot[i]) : "", force));
    repeatLine.hidden = rewindLine.hidden = state.frames < 2;
    rewind.checked = state.rewind;
    moving.checked = state.movement;
    size.textContent = `${sheetSize()}, ${t("spr_stateCount", { n: doc.states.length })}`;
    if (coloredBy !== state) {
      coloredBy = state;
      drawPalette();
    }
    drawColor();
  }

  function drawPalette() {
    const { colors, total } = colorsOf(doc.state, PALETTE);
    kit.color ||= colors[0] ?? "#ffffff";
    sections.color.note.textContent = total > colors.length ? t("spr_colorsSome", { n: colors.length, all: total }) : t("spr_colors", { n: total });
    palette.hidden = !total;
    palette.replaceChildren(...colors.map((hex) => {
      const swatch = el("button", "dk-spr-swatch");
      swatch.type = "button";
      swatch.dataset.color = hex;
      swatch.style.background = hex;
      swatch.title = hex.toUpperCase();
      swatch.setAttribute("aria-label", swatch.title);
      swatch.onclick = () => {
        kit.color = hex;
        kit.alpha = 255;
        ed.toolChanged();
      };
      return swatch;
    }));
  }

  function drawColor() {
    color.value = kit.color;
    put(code, kit.color.toUpperCase());
    put(opacity, Math.round(kit.alpha / 2.55) + "%");
    for (const swatch of palette.children) press(swatch as HTMLElement, (swatch as HTMLElement).dataset.color === kit.color);
  }

  function isTaken() {
    const { id, movement } = doc.state;
    return nameTaken(doc.states, name.value, movement, id);
  }

  function rename() {
    if (name.value !== doc.state.name) {
      if (isTaken()) toast(t("spr_nameTaken"), true);
      else change({ name: name.value });
    }
    refresh(true);
  }

  function setMoving(on: boolean) {
    const { name: title, id } = doc.state;
    if (nameTaken(doc.states, title, on, id)) {
      toast(t("spr_nameTaken"), true);
      refresh();
    } else change({ movement: on });
  }

  function setDirs(count: number) {
    if (count !== doc.state.dirs) reshape(withDirs(doc.state, count, doc.blank));
  }

  function setFrames() {
    const { state } = doc, count = Math.max(1, Math.min(Math.max(MAX_FRAMES, state.frames), Math.round(Number(frames.value)) || state.frames));
    if (count !== state.frames) reshape(withFrames(state, count, doc.blank));
    refresh(true);
  }

  function setHotspot(changed: number) {
    const typed = hot.map((field) => field.value.trim()), limits = [w, h];
    const empty = typed[changed] === "";
    const next = empty ? null : typed.map((value, i) => Math.max(1, Math.min(limits[i], Math.round(Number(value)) || 1))) as [number, number];
    if (String(next) !== String(doc.state.hotspot)) change({ hotspot: next });
    refresh(true);
  }

  function reshape(next: SpriteState) {
    if (!ed.fits(doc.states.map((state) => state.id === next.id ? next : state))) return toast(t("spr_tooMany"), true);
    ed.edit(() => doc.changeState(next));
  }

  function change(part: Partial<SpriteState>) {
    ed.edit(() => doc.changeState({ ...doc.state, ...part }));
  }

  function sheetSize() {
    const { sheet_width, sheet_height } = doc.laidOut();
    return `${sheet_width} x ${sheet_height}`;
  }

  function section(id: SectionId, title: string, ...children: HTMLElement[]) {
    const note = el("span", "dk-count"), arrow = el("span", "dk-spr-arrow"), body = el("div", "", ...children);
    const head = el("button", "dk-sec-head", arrow, el("b", "", t(title)), note);
    head.type = "button";
    head.onclick = () => {
      desk.saveLayout({ sections: { ...desk.layout.sections, ["sprite:" + id]: !isOpen() } });
      draw();
    };
    draw();
    return { root: el("section", "dk-sec", el("header", "", head), body), body, note };

    function isOpen() {
      return desk.layout.sections["sprite:" + id] ?? true;
    }

    function draw() {
      head.setAttribute("aria-expanded", String(isOpen()));
      arrow.replaceChildren(icon(isOpen() ? "down" : "right", 12));
      body.hidden = !isOpen();
    }
  }
}

/** What someone is typing stays until it is done */
function put(field: HTMLInputElement, value: string, force = false) {
  if (force || document.activeElement !== field) field.value = value;
}

function numberField() {
  const field = input("", "text");
  field.inputMode = "numeric";
  return field;
}

function check(change: (on: boolean) => void) {
  const field = input("", "checkbox");
  field.className = "dk-check";
  field.onchange = () => change(field.checked);
  return field;
}

const box = (field: HTMLElement) => el("div", "dk-in", field);
const chipped = (sign: string, tone: string, field: HTMLElement) => el("div", "dk-in dk-val", el("span", "dk-chip " + tone, sign), field);

function line(label: string, control: HTMLElement) {
  const text = t(label);
  if (control instanceof HTMLInputElement) control.setAttribute("aria-label", text);
  return el("div", "dk-fl", el("span", "", text), control);
}
