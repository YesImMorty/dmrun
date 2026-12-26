import { el } from "../tools-host";
import { icon } from "./icons";

export interface SectionState {
  sections: () => Record<string, boolean>;
  onSection: (key: string, open: boolean) => void;
}

/** A part of a dock that folds, its content is made when it is shown */
export function foldSection(
  state: SectionState, key: string, title: string, note: string, body: () => HTMLElement[], actions: HTMLElement[] = [], open = true,
): HTMLElement {
  const fold = el("button", "dk-sec-head", el("b", "dk-cut", title), note ? el("span", "dk-count", note) : null);
  fold.type = "button";
  fold.title = title;
  const section = el("section", "dk-sec", el("header", "", fold, ...actions));
  const draw = (shown: boolean) => {
    fold.setAttribute("aria-expanded", String(shown));
    fold.querySelector("svg")?.remove();
    fold.prepend(icon(shown ? "down" : "right", 12));
    while (section.children.length > 1) section.lastChild!.remove();
    if (shown) section.append(...body());
  };
  fold.onclick = () => {
    const next = fold.getAttribute("aria-expanded") !== "true";
    state.onSection(key, next);
    draw(next);
  };
  draw(state.sections()[key] ?? open);
  return section;
}
