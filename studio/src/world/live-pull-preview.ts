import type { LiveAreaInfo, LiveClientInfo } from "./live-api";
import type { LiveSpace } from "./live-space";

interface Preview {
  space: LiveSpace;
  areas: LiveAreaInfo[];
  area: LiveAreaInfo | null;
  hovered: LiveAreaInfo | null;
  clients: LiveClientInfo[];
  z: number;
  level?: string;
  rect: { x: number; y: number; z: number; width: number; height: number } | null;
  note: string;
  loading: boolean;
}

export function drawPullPreview(canvas: HTMLCanvasElement, shown: Preview): void {
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  const { space, area, hovered, z, level, rect } = shown;
  const cw = canvas.width, ch = canvas.height, maxX = Math.max(1, space.maxX), maxY = Math.max(1, space.maxY);
  const toCx = (x: number) => ((x - 1) / maxX) * cw, toCy = (y: number) => ((maxY - y) / maxY) * ch;
  const line = (x1: number, y1: number, x2: number, y2: number) => {
    ctx.beginPath();
    ctx.moveTo(x1, y1);
    ctx.lineTo(x2, y2);
    ctx.stroke();
  };

  ctx.fillStyle = "#0b111b";
  ctx.fillRect(0, 0, cw, ch);
  ctx.strokeStyle = "rgba(148, 163, 184, 0.1)";
  ctx.lineWidth = 1;
  for (let x = 32; x < maxX; x += 32) line(Math.round(toCx(x)) + 0.5, 0, Math.round(toCx(x)) + 0.5, ch);
  for (let y = 32; y < maxY; y += 32) line(0, Math.round(toCy(y)) + 0.5, cw, Math.round(toCy(y)) + 0.5);

  const named = shown.areas.filter((item) => !item.is_default_space);
  for (const item of named) {
    const x = toCx(item.min_x), y = toCy(item.max_y);
    const w = Math.max(2, ((item.max_x - item.min_x + 1) / maxX) * cw), h = Math.max(2, ((item.max_y - item.min_y + 1) / maxY) * ch);
    [ctx.fillStyle, ctx.strokeStyle, ctx.lineWidth] = areaColors(item, area, hovered);
    ctx.fillRect(x, y, w, h);
    ctx.strokeRect(x + 0.5, y + 0.5, Math.max(1, w - 1), Math.max(1, h - 1));
  }

  for (const client of shown.clients) {
    if (client.z !== z || typeof client.x !== "number" || typeof client.y !== "number") continue;
    ctx.fillStyle = "#22c55e";
    ctx.beginPath();
    ctx.arc(toCx(client.x + 0.5), toCy(client.y - 0.5), 3.5, 0, Math.PI * 2);
    ctx.fill();
    ctx.strokeStyle = "#052e16";
    ctx.lineWidth = 1;
    ctx.stroke();
  }

  if (rect && rect.z === z) {
    const w = Math.max(3, (rect.width / maxX) * cw), h = Math.max(3, (rect.height / maxY) * ch);
    ctx.save();
    ctx.strokeStyle = "#38bdf8";
    ctx.lineWidth = 2;
    ctx.setLineDash([4, 3]);
    ctx.strokeRect(toCx(rect.x) + 1, toCy(rect.y + rect.height - 1) + 1, Math.max(2, w - 2), Math.max(2, h - 2));
    ctx.restore();
  }

  ctx.fillStyle = "rgba(226, 232, 240, 0.75)";
  ctx.font = "10px ui-monospace, SFMono-Regular, monospace";
  ctx.fillText(`Z${z}${level !== undefined && level !== `Z${z}` ? ` · ${level}` : ""}`, 6, 13);
  if (!shown.note || (!shown.loading && named.length)) return;
  if (shown.loading) {
    ctx.fillStyle = "rgba(15, 23, 42, 0.72)";
    ctx.fillRect(0, ch / 2 - 14, cw, 28);
  }
  ctx.fillStyle = shown.loading ? "#cbd5e1" : "rgba(148, 163, 184, 0.75)";
  ctx.textAlign = "center";
  ctx.fillText(shown.note, cw / 2, ch / 2 + 4);
  ctx.textAlign = "start";
}

function areaColors(item: LiveAreaInfo, area: LiveAreaInfo | null, hovered: LiveAreaInfo | null): [string, string, number] {
  if (area?.area_id === item.area_id) return ["rgba(56, 189, 248, 0.42)", "#7dd3fc", 1.5];
  if (hovered?.area_id === item.area_id) {
    return item.is_ruin ? ["rgba(251, 191, 36, 0.45)", "#fde68a", 1.25] : ["rgba(56, 189, 248, 0.34)", "#bae6fd", 1.25];
  }
  return item.is_ruin ? ["rgba(245, 158, 11, 0.28)", "rgba(251, 191, 36, 0.72)", 1] : ["rgba(45, 212, 191, 0.2)", "rgba(45, 212, 191, 0.55)", 1];
}

/** The smallest area under the pointer, so an area inside another one can be picked */
export function areaAt(canvas: HTMLCanvasElement, e: MouseEvent, areas: LiveAreaInfo[], { maxX, maxY }: LiveSpace): LiveAreaInfo | null {
  const box = canvas.getBoundingClientRect();
  if (!box.width || !box.height) return null;
  const x = 1 + ((e.clientX - box.left) / box.width) * maxX, y = maxY - ((e.clientY - box.top) / box.height) * maxY;
  let best: LiveAreaInfo | null = null;
  for (const area of areas) {
    if (area.is_default_space || x < area.min_x - 2 || x > area.max_x + 2 || y < area.min_y - 2 || y > area.max_y + 2) continue;
    if (!best || area.width * area.height < best.width * best.height) best = area;
  }
  return best;
}
