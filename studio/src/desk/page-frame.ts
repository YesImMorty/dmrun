import { api, el } from "../tools-host";
import { type DockTab, dock } from "./dock";
import { clampSize } from "./layout";
import { sash } from "./sash";

interface Sides {
  left?: DockTab<string>;
  right?: DockTab<string>;
}

/** A page between docks that fold and share their sizes with the ones of the map */
export function pageFrame(signal: AbortSignal, center: HTMLElement, sides: Sides): { nodes: HTMLElement[]; open: (side: keyof Sides) => void } {
  const desk = api.desk!, draws: (() => void)[] = [];
  const nodes = [...side("left"), center, ...side("right")];
  window.addEventListener("dmrun-desk-layout", draw, { signal });
  draw();
  return { nodes, open: (name) => fold(name, true) };

  function side(name: keyof Sides): HTMLElement[] {
    const tab = sides[name];
    if (!tab) return [];
    tab.body.hidden = true;
    const panel = dock(name, [tab], () => fold(name, true), () => fold(name, false));
    const bar = sash("column", () => panel.root.getBoundingClientRect().width, (size) => desk.saveLayout({ [name]: clampSize(name, size) }),
      () => fold(name, false), name === "left" ? 1 : -1);
    draws.push(() => {
      const open = desk.layout[`${name}Open`];
      panel.draw(tab.id, open);
      bar.hidden = !open;
    });
    return name === "left" ? [panel.root, bar] : [bar, panel.root];
  }

  function fold(name: keyof Sides, open: boolean) {
    desk.saveLayout({ [`${name}Open`]: open });
    draw();
  }

  function draw() {
    for (const item of draws) item();
  }
}

export function bar(title: string, ...items: (HTMLElement | false | null | undefined)[]) {
  return el("header", "dk-srv-sub", el("h2", "", title), ...items);
}
