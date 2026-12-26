import { el, t } from "../tools-host";
import { addIcons } from "../desk/icons";
import type { SpriteState } from "./states";

addIcons({
  pencil: "M4 20l1-5L16 4l4 4L9 19zM13 7l4 4",
  eraser: "M9 20l-5-5L14 5l6 6l-9 9zM9 10l6 6M9 20h11",
  bucket: "M10 3l9 9l-8 8l-8-8l8-8M3 12h16M21 15c1 2 1.500 3 1.500 4a1.500 1.500 0 0 1-3 0c0-1 .5-2 1.500-4",
  dropper: "M12 9L4 17v3h3l8-8M11 6l7 7M14 9l4-4a2.100 2.100 0 0 0-3-3l-4 4",
  mirror: "M12 3v3M12 10.500v3M12 18v3M8 7v10H3zM16 7v10h5z",
  steps: "M4 13c0-3-1-4-1-6.500a2.700 2.700 0 0 1 5.500 0c0 2.500-.5 4-.5 6.500zM4 16.500h4v1a2 2 0 0 1-4 0zM16 16c0-3-.5-4-.5-6.500a2.700 2.700 0 0 1 5.500 0c0 2.500-1 3.500-1 6.500zM16 19.500h4v1a2 2 0 0 1-4 0z",
  onion: "M12 3l9 5l-9 5l-9-5zM3 13l9 5l9-5",
  pixels: "M4 4h16v16H4zM4 9.300h16M4 14.700h16M9.300 4v16M14.700 4v16",
  tiles: "M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM14 14h6v6h-6z",
  left: "M15 6l-6 6l6 6",
  zoomOut: "M5 12h14",
  undo: "M8 5L4 9l4 4M4 9h11a5 5 0 0 1 0 10H9",
  redo: "M16 5l4 4l-4 4M20 9H9a5 5 0 0 0 0 10h6",
  copyFrame: "M8 8h13v13H8zM4 16H3V3h13v1M14.500 11.500v6M11.500 14.500h6",
  southEast: "M6 6l12 12M18 9v9H9",
  southWest: "M18 6L6 18M6 9v9h9",
  northEast: "M6 18L18 6M9 6h9v9",
  northWest: "M18 18L6 6M15 6H6v9",
});

const DIRS = [
  ["south", "arrowDown"], ["north", "up"], ["east", "arrowRight"], ["west", "arrowLeft"],
  ["southEast", "southEast"], ["southWest", "southWest"], ["northEast", "northEast"], ["northWest", "northWest"],
] as const;
export const dirIcon = (dir: number) => DIRS[dir][1];
export const dirName = (dir: number) => t("spr_" + DIRS[dir][0]);

export const stateName = ({ name }: SpriteState) => name || t("spr_noName");
export const shape = ({ dirs, frames }: SpriteState) =>
  [dirs > 1 && t("spr_dirs", { n: dirs }), frames > 1 && t("spr_frames", { n: frames })].filter(Boolean).join(", ");

/** Whole multiples for small pictures, large ones shrink to the box */
export function scaleFor(box: number, width: number, height: number): number {
  const side = Math.max(width, height);
  return side <= box ? Math.floor(box / side) : box / side;
}

export function dot(cls = "dk-dot") {
  const mark = el("span", cls);
  mark.title = t("dk_unsaved");
  return mark;
}

export function press(button: HTMLElement, on: boolean) {
  button.setAttribute("aria-pressed", String(on));
}

/** Leaves nodes that are in place alone, so scrolling and focus stay */
export function arrange(root: HTMLElement, nodes: readonly HTMLElement[]) {
  const wanted = new Set(nodes);
  for (const child of [...root.children]) if (!wanted.has(child as HTMLElement)) child.remove();
  nodes.forEach((node, i) => {
    if (root.children[i] !== node) root.insertBefore(node, root.children[i] ?? null);
  });
}
