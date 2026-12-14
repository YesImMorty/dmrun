import { action, el, mono, muted } from "../tools-host";
import { changes } from "./changes";
import { tr } from "./copy";
import { areaColor } from "./display";
import { dialog, download } from "./files";
import type { Plan, Tile } from "./model";
import { WorldRenderer } from "./renderer";
import type { Camera, Pos } from "./scene";

const range = (a: number, b: number) => a === b ? String(a) : a + "–" + b;
const labels = ["compareBefore", "compareAfter"];
const arrows: Record<number, string> = { 1: "↑", 2: "↓", 4: "→", 8: "←", 5: "↗", 6: "↘", 9: "↖", 10: "↙" };

// Fixed, local composition of the two simplified views. No DOM capture, project
// artwork, filenames, paths, mapping variables or remote image requests.
function saveImage(images: HTMLCanvasElement[], summary: string, detail: string) {
  const image = el("canvas"), ctx = image.getContext("2d")!;
  const w = 640, h = Math.min(1024, Math.round(w * images[0].height / images[0].width));
  image.width = w * 2 + 72;
  image.height = h + 146;
  ctx.fillStyle = "#0c1c2b";
  ctx.fillRect(0, 0, image.width, image.height);
  ctx.font = "bold 24px sans-serif";
  ctx.fillStyle = "#eef7ff";
  ctx.fillText(summary, 24, 40);
  ctx.imageSmoothingEnabled = false;
  images.forEach((canvas, i) => {
    const x = 24 + i * (w + 24);
    ctx.fillStyle = i ? "#6be8dc" : "#b3c6db";
    ctx.fillText(tr(labels[i]), x, 80);
    ctx.drawImage(canvas, x, 96, w, h);
  });
  ctx.fillStyle = "#ffc485";
  ctx.font = "20px sans-serif";
  ctx.fillText(detail, 24, h + 129);
  image.toBlob(blob => {
    if (blob) download("map-comparison.png", blob);
  }, "image/png");
}

export function compare(
  signal: AbortSignal,
  plan: Plan,
  original: readonly (Tile | null)[],
  locate: (p: Pos) => void,
) {
  const { points, bounds } = changes(plan, original);
  const count = tr("changeCount") + " " + points.length;
  if (!bounds) {
    dialog("compare", signal, el("strong", "", count), muted(tr("noEdits")));
    return;
  }
  const { from, to } = bounds;
  const span = "X " + range(from.x, to.x) + "   Y " + range(from.y, to.y) + "   Z " + from.z;
  const summary = el("div", "wb-summary", el("strong", "", count), mono(span));
  const prior = plan.cells.slice();
  const areas = new Set<number>();
  for (const { index, layers } of points) {
    prior[index] = plan.view(original[index]);
    if (layers.includes("area")) areas.add(index);
  }
  const images = labels.map(() => el("canvas"));
  const renderers = images.map(canvas => new WorldRenderer(canvas));
  const readout = mono("");
  readout.setAttribute("role", "status");
  let current = 0, closeup = false, detail = "";
  let camera: Camera;
  const zoom = action(tr("changeZoom"), () => {
    closeup = !closeup;
    draw();
  });
  const go = action(tr("locate"), () => {
    d.close();
    locate(points[current]);
  }, "primary");
  const save = action(tr("comparePng") + " · PNG", () => {
    saveImage(images, count + "   /   " + span, detail);
  });
  function draw() {
    const { width, height } = plan, p = points[current], at = plan.absolute(p);
    const w = images[0].clientWidth, h = images[0].clientHeight;
    if (!w || !h || !d.open) return;
    const fit = Math.min(48, (w - 12) / width, (h - 12) / height);
    camera = closeup
      ? { x: p.x, y: p.y, size: Math.max(28, fit) }
      : { x: (width + 1) / 2, y: (height + 1) / 2, size: fit };
    zoom.textContent = tr(closeup ? "fit" : "changeZoom");
    const parts = p.layers.map(tr);
    if (p.rotation) parts.push(p.rotation.map(n => arrows[n] ?? "?").join(" → "));
    detail = [
      current + 1 + " / " + points.length,
      "X " + at.x + "  Y " + at.y + "  Z " + at.z,
      ...parts,
    ].join(" · ");
    readout.textContent = detail;
    renderers.forEach((renderer, i) => renderer.draw({
      width, height, camera, cells: i ? plan.cells : prior, selected: p, highlights: points,
      display: areas.size ? {
        mode: "allView",
        at: n => areas.has(n) ? {
          tint: areaColor(plan.path((i ? plan.tiles : original)[n]!, "area")), overlays: [],
        } : undefined,
      } : undefined,
      grid: false, reducedMotion: true, lightTheme: document.documentElement.dataset.theme === "light",
    }));
  }
  function select(n: number) {
    current = (n + points.length) % points.length;
    draw();
  }
  const pair = el("div", "wb-pair", ...images.map((canvas, i) => {
    const panel = el("button", "wb-pane", el("strong", "", tr(labels[i])), canvas);
    panel.type = "button";
    panel.onclick = e => {
      if (e.detail) {
        const box = canvas.getBoundingClientRect();
        const x = camera.x + (e.clientX - box.left - box.width / 2) / camera.size;
        const y = camera.y - (e.clientY - box.top - box.height / 2) / camera.size;
        let min = Infinity;
        points.forEach((p, j) => {
          const dist = (p.x - x) ** 2 + (p.y - y) ** 2;
          if (dist < min) {
            min = dist;
            current = j;
          }
        });
        closeup = true;
      } else closeup = !closeup;
      draw();
    };
    return panel;
  }));
  const step = (dir: number, label: string) => {
    const b = action(dir < 0 ? "←" : "→", () => select(current + dir));
    b.title = tr(label);
    b.setAttribute("aria-label", b.title);
    b.disabled = points.length === 1;
    return b;
  };
  const controls = el("div", "wb-group", step(-1, "changePrev"), step(1, "changeNext"), zoom, go, save);
  const d = dialog("compare", signal, summary, pair, readout, controls, muted(tr("compareHelp")));
  d.classList.add("wb-compare");
  d.onkeydown = e => {
    if (e.isComposing || e.keyCode === 229 || e.ctrlKey || e.metaKey || e.altKey) return;
    const n = { ArrowLeft: current - 1, ArrowRight: current + 1, Home: 0, End: points.length - 1 }[e.key];
    if (n === undefined) return;
    e.preventDefault();
    select(n);
  };
  const resize = new ResizeObserver(draw);
  resize.observe(images[0]);
  d.addEventListener("close", () => {
    resize.disconnect();
    renderers.forEach(renderer => renderer.dispose());
  }, { once: true });
  draw();
}
