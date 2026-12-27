import { action, el, t } from "../tools-host";
import { icon } from "./icons";

export function bar(title: string, ...items: (HTMLElement | false)[]) {
  return el("header", "dk-srv-sub", el("h2", "", t(title)), ...items);
}

export function again(refresh: () => unknown) {
  return iconAction("refresh", "refresh", refresh);
}

export function iconAction(name: string, title: string, act: () => unknown) {
  const button = action("", act, "dk-ib");
  button.append(icon(name, 14));
  button.title = t(title);
  button.setAttribute("aria-label", button.title);
  return button;
}
