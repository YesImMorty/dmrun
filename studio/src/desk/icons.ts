const PATHS: Record<string, string> = {
  right: "M9 6l6 6-6 6",
  down: "M6 9l6 6 6-6",
  pages: "M8 9l4-4 4 4M8 15l4 4 4-4",
  plus: "M12 5v14M5 12h14",
  close: "M6 6l12 12M18 6L6 18",
  search: "M17 10.5a6.5 6.5 0 1 1-13 0a6.5 6.5 0 0 1 13 0M15.5 15.5L21 21",
  gear: "M4 7h9M17 7h3M4 17h3M11 17h9M17 7a2 2 0 1 1-4 0a2 2 0 0 1 4 0M11 17a2 2 0 1 1-4 0a2 2 0 0 1 4 0",
  user: "M16 8a4 4 0 1 1-8 0a4 4 0 0 1 8 0M4 21c0-4.5 3.5-7 8-7s8 2.5 8 7",
  map: "M3 6l6-2l6 2l6-2v14l-6 2l-6-2l-6 2zM9 4v14M15 6v14",
  image: "M4 4h16v16H4zM4 17l5-5l4 4l3-3l4 4M10 8.5a1.5 1.5 0 1 1-3 0a1.5 1.5 0 0 1 3 0",
  palette: "M12 3a9 9 0 1 0 0 18c2 0 2-1.500 1.500-2.500c-.7-1.500 0-3 2-3H18a3 3 0 0 0 3-3C21 7 17 3 12 3M8 10h.01M12 7h.01M16 10h.01",
  region: "M3 8V3h5M16 3h5v5M21 16v5h-5M8 21H3v-5M9 9h6v6H9z",
  server: "M3 4h18v6H3zM3 14h18v6H3zM7 7h.01M7 17h.01",
  code: "M8 7l-5 5l5 5M16 7l5 5l-5 5M14 4l-4 16",
  access: "M14 9a5 5 0 1 1-10 0a5 5 0 0 1 10 0M13 12l8 8M17 16l-2 2M20 19l-2 2",
  home: "M4 11l8-7l8 7v9H4zM10 20v-6h4v6",
  folder: "M3 19V5h6l2 3h10v11z",
  tree: "M4 4h5v5H4zM15 8h5v4h-5zM15 16h5v4h-5zM6.500 9v9H15M6.500 10H15",
  blocks: "M4 10h10v10H4zM14 3h7v7h-7z",
  star: "M12 3.500l2.600 5.400l5.900.8l-4.300 4.100l1.100 5.900L12 16.800l-5.300 2.900l1.100-5.900l-4.300-4.100l5.900-.8z",
  clock: "M21 12a9 9 0 1 1-18 0a9 9 0 0 1 18 0M12 7v5l3.500 2",
  more: "M5 12h.01M12 12h.01M19 12h.01",
  pick: "M13 7l4 4M15.500 4.500a2.500 2.500 0 0 1 4 4L10 18H6v-4zM6 18l-3 3",
  copy: "M9 9h11v11H9zM5 15H4V4h11v1",
  paste: "M8 4H5v16h6M16 9V4h-3M8 3h5v3H8zM12 11h8v10h-8z",
  trash: "M4 7h16M9 7V4h6v3M6 7l1 14h10l1-14M10 11v6M14 11v6",
  up: "M12 20V5M6 11l6-6l6 6",
  arrowDown: "M12 4v15M6 13l6 6l6-6",
  arrowLeft: "M20 12H5M11 6l-6 6l6 6",
  arrowRight: "M4 12h15M13 6l6 6l-6 6",
  rotate: "M20 12a8 8 0 1 1-2.500-5.800M20 3v5h-5",
  reset: "M4 12a8 8 0 1 0 2.500-5.800M4 3v5h5",
  clean: "M4 20L15 9M17 3v4M15 5h4M20 12v3M18.500 13.500h3M8 4v3M6.500 5.500h3",
  replace: "M4 4h7v7H4zM13 13h7v7h-7zM15 5h4v4M9 19H5v-4",
  duplicate: "M4 4h12v12H4zM8 20h12V8M10 7v6M7 10h6",
  sliders: "M4 6h10M18 6h2M4 12h3M11 12h9M4 18h8M16 18h4M16 4v4M9 10v4M14 16v4",
  pulse: "M3 12h4l3-8l4 16l3-8h4",
  warning: "M12 4L2.500 20h19zM12 10v4M12 17h.01",
  terminal: "M4 6l6 6l-6 6M13 18h7",
  check: "M5 12.500l4.500 4.500L19 7",
  external: "M14 4h6v6M20 4l-9 9M18 14v6H4V6h6",
  dock: "M3 4h18v16H3zM9 4v16",
  dockRight: "M3 4h18v16H3zM15 4v16",
  hidden: "M4 4l16 16M9.500 5.500A10 10 0 0 1 22 12a15 15 0 0 1-3 3.700M6 7.500A15 15 0 0 0 2 12c2 4 6 7 10 7c1.500 0 3-.4 4.300-1",
  lock: "M5 11h14v9H5zM8 11V8a4 4 0 0 1 8 0v3",
  download: "M12 4v11M7 11l5 5l5-5M4 20h16",
  open: "M3 19V5h6l2 3h8v3M3 19l3-8h16l-3 8z",
  next: "M12 5v14M6 13l6 6l6-6",
  full: "M9 4H4v5M15 4h5v5M9 20H4v-5M15 20h5v-5",
  target: "M12 3v5M12 16v5M3 12h5M16 12h5M15 12a3 3 0 1 1-6 0a3 3 0 0 1 6 0",
  power: "M12 3v9M6.500 6.500a8 8 0 1 0 11 0",
  play: "M7 4v16l13-8z",
  players: "M12.500 8a3.500 3.500 0 1 1-7 0a3.500 3.500 0 0 1 7 0M2 20c0-4 3-6 7-6s7 2 7 6M15.500 4.700a3.500 3.500 0 0 1 0 6.600M18 14.500c2.500.8 4 2.700 4 5.500",
  film: "M4 4h16v16H4zM8 4v16M16 4v16M4 9h4M4 15h4M16 9h4M16 15h4M8 12h8",
  file: "M6 3h8l5 5v13H6zM14 3v5h5M9 13h6M9 17h6",
  eye: "M2 12c2-4 6-7 10-7s8 3 10 7c-2 4-6 7-10 7s-8-3-10-7M15 12a3 3 0 1 1-6 0a3 3 0 0 1 6 0",
  pause: "M7 4h3v16H7zM14 4h3v16h-3z",
  step: "M8 4v16l10-8zM4 4v16",
  step10: "M4 5v14l7-7zM12 5v14l7-7zM21 5v14",
  stop: "M5 5h14v14H5z",
  monitor: "M3 4h18v12H3zM8 20h8M12 16v4",
  unlink: "M9 15l-2 2a3.500 3.500 0 0 1-5-5l3-3M15 9l2-2a3.500 3.500 0 0 1 5 5l-3 3M8 3v3M3 8h3M16 21v-3M21 16h-3",
  ghost: "M5 21V10a7 7 0 0 1 14 0v11l-3.500-2.500L12 21l-3.500-2.500zM9.500 10h.01M14.500 10h.01",
  refresh: "M20 11a8 8 0 0 0-14-4.500L4 9M4 4v5h5M4 13a8 8 0 0 0 14 4.500l2-2.500M20 20v-5h-5",
  upload: "M12 15V4M7 8l5-5l5 5M4 15v5h16v-5",
  swap: "M4 8h14M14 4l4 4l-4 4M20 16H6M10 12l-4 4l4 4",
};

export const addIcons = (more: Record<string, string>) => void Object.assign(PATHS, more);

export function icon(name: string, size = 15): SVGSVGElement {
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg"), path = document.createElementNS(ns, "path");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("width", String(size));
  svg.setAttribute("height", String(size));
  svg.setAttribute("aria-hidden", "true");
  svg.classList.add("dk-i");
  svg.classList.toggle("dk-dots", name === "more");
  path.setAttribute("d", PATHS[name] ?? PATHS.more);
  svg.append(path);
  return svg;
}
