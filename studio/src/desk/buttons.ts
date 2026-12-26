import { el } from "../tools-host";
import { icon } from "./icons";

export function deskIcon(name: string, title: string, run?: (e: MouseEvent) => void, size = 15): HTMLButtonElement {
  const button = el("button", "dk-ib");
  button.type = "button";
  button.append(icon(name, size));
  button.title = title;
  button.setAttribute("aria-label", title);
  if (run) button.onclick = run;
  return button;
}

export function deskButton(name: string, text: string, run: () => void, cls = "dk-btn"): HTMLButtonElement {
  const button = el("button", cls, el("span", "", text));
  button.type = "button";
  if (name) button.prepend(icon(name, 14));
  button.onclick = run;
  return button;
}
