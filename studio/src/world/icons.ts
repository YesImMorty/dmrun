import { el, host } from "../tools-host";
import { tr } from "./copy";

const paths: Record<string, string> = {
  catalog: "M3 4h7v7H3z M14 4h7v7h-7z M3 15h7v5H3z M14 15h7v5h-7z",
  brush: "M19 3c2-1 3 0 2 2L11 16l-4-4z M7 12c-4 0-3 6-5 8 3 0 8 1 9-4",
  line: "M5 17 17 5 M3 17h4v4H3z M17 3h4v4h-4z",
  rect: "M3 5h18v14H3z",
  fill: "m3 12 9-9 9 9-9 9z M6 2l7 7 M6 14h12 M21 16v5",
  erase: "m3 14 11-11 7 7-11 11H8z M8 9l7 7 M9 21h12",
  pan: "M12 2v20M2 12h20M9 5l3-3 3 3M19 9l3 3-3 3M9 19l3 3 3-3M5 9l-3 3 3 3",
  compare: "M3 4h7v16H3zM14 4h7v16h-7zM17.5 8v8M5 12h3",
  checkMap: "M3 3h18v18H3z M7 12l3 3 7-7",
  inspect: "M19 11a8 8 0 1 0-16 0 8 8 0 0 0 16 0ZM17 17l5 5M8 11h6M11 8v6",
  play: "M6 4v16l14-8z",
  stop: "M5 5h14v14H5z",
  undo: "m8 4-6 6 6 6 M3 10h12a6 6 0 0 1 6 6v3",
  redo: "m16 4 6 6-6 6 M21 10H9a6 6 0 0 0-6 6v3",
  rotate: "M3 4v6h6 M3 10a9 9 0 1 1 3 9",
  new: "M4 12h16M12 4v16",
  openMap: "M3 19V5h7l3 3h7v3M3 19l3-8h16l-3 8z",
  export: "M12 2v13 M7 10l5 5 5-5 M4 15v6h16v-6",
  grid: "M3 3h18v18H3z M9 3v18M15 3v18M3 9h18M3 15h18",
  zoomIn: "M5 12h14M12 5v14",
  zoomOut: "M5 12h14",
  fit: "M9 3H3v6 M15 3h6v6 M9 21H3v-6 M15 21h6v-6 M8 8h8v8H8z",
  expand: "M3 9V3h6M15 3h6v6M3 15v6h6M15 21h6v-6M4 4l5 5m6 6 5 5M20 4l-5 5m-6 6-5 5",
  projectIcons: "M3 3h18v18H3z M3 17l5-6 4 4 3-3 6 6 M15 7h2v2h-2z",
  capture: "M3 6V3h3M10 3h3M17 3h3v3M3 10v3M3 17v3h3M9 9h12v12H9z",
  stamp: "M9 9h12v12H9zM15 6V3H3v12h3",
  remove: "M5 5l14 14M19 5 5 19",
  follow: "M12 5a7 7 0 1 1 0 14 7 7 0 1 1 0-14ZM12 2v6M2 12h6M12 16v6M16 12h6",
};
export function icon(k: string) {
  const svg = host.services.svg;
  return svg("svg", {
    viewBox: "0 0 24 24",
    width: "17",
    height: "17",
    stroke: "currentColor",
    "stroke-width": "1.7",
    "stroke-linecap": "round",
    "stroke-linejoin": "round",
    fill: k === "play" || k === "stop" ? "currentColor" : "none",
    "aria-hidden": "true",
  }, svg("path", { d: paths[k] ?? paths.new }));
}
export function button(k: string, fn: () => void, text = false, key = "") {
  const b = el(
    "button",
    "wb-btn" + (text ? " wb-label" : ""),
    paths[k] ? icon(k) : null,
    (text || !paths[k]) && el("span", "", tr(k)),
  );
  b.type = "button";
  b.dataset.action = k;
  b.title = tr(k) + (key ? " · " + key : "");
  b.setAttribute("aria-label", tr(k));
  b.onclick = fn;
  return b;
}
