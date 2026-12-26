import { el, t } from "../tools-host";
import { deskIcon } from "./buttons";
import { icon } from "./icons";

export interface DockTab<T extends string> {
  id: T;
  icon: string;
  label: string;
  body: HTMLElement;
  show?: () => void;
}

export function dock<T extends string>(
  side: "left" | "right", tabs: DockTab<T>[], choose: (id: T) => void, fold: () => void, extra: HTMLElement[] = [],
) {
  const head = el("div", "dk-dock-tabs"), rail = el("div", "dk-rail");
  const root = el("aside", `dk-dock dk-dock-${side}`, head, ...tabs.map((tab) => tab.body), ...extra, rail);
  head.setAttribute("role", "tablist");
  return {
    root,
    draw(shown: T, open: boolean) {
      root.classList.toggle("dk-folded", !open);
      head.replaceChildren(...tabs.map((tab) => {
        const button = el("button", "dk-dock-tab", icon(tab.icon, 14), el("span", "dk-cut", t(tab.label)));
        button.type = "button";
        button.setAttribute("role", "tab");
        button.setAttribute("aria-selected", String(tab.id === shown));
        button.onclick = () => choose(tab.id);
        return button;
      }), el("span", "dk-gap"), deskIcon(side === "left" ? "dock" : "dockRight", t("dk_foldPanel"), fold, 14));
      rail.replaceChildren(...tabs.map((tab) => deskIcon(tab.icon, t(tab.label), () => choose(tab.id))));
      for (const tab of tabs) {
        const hide = !open || tab.id !== shown;
        if (tab.body.hidden && !hide) tab.show?.();
        tab.body.hidden = hide;
      }
      for (const item of extra) item.hidden = !open;
    },
  };
}
