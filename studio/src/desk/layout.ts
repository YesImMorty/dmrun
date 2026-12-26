export type ListId = "problems" | "search" | "console";
export type LeftTab = "types" | "prefabs" | "files";
export type RightTab = "inspector" | "live";
export type SpriteTab = "states" | "files";

export interface Layout {
  left: number;
  right: number;
  bottom: number;
  overview: number;
  leftOpen: boolean;
  rightOpen: boolean;
  overviewOpen: boolean;
  list: ListId | null;
  leftTab: LeftTab;
  rightTab: RightTab;
  gameView: boolean;
  /** Part of the space of the map */
  gameShare: number;
  spriteTab: SpriteTab;
  /** Show the states of a sprite file as a grid of pictures when it is opened */
  spriteGrid: boolean;
  pixelGrid: boolean;
  sections: Record<string, boolean>;
}

export const LIMITS = {
  left: [200, 460],
  right: [280, 520],
  bottom: [120, 560],
  overview: [90, 360],
} as const;
export const GAME_WIDTH = 300;
const STACK_BELOW = 620;
// The smallest map and game view in pixels
const MIN_SPLIT = { columns: [300, 290], rows: [170, 130] } as const;
const MIN_MAP = { width: 420, height: 200 };

export const defaultLayout = (): Layout => ({
  left: 240,
  right: 318,
  bottom: 220,
  overview: 174,
  leftOpen: true,
  rightOpen: true,
  overviewOpen: true,
  list: null,
  leftTab: "types",
  rightTab: "inspector",
  gameView: true,
  gameShare: .5,
  spriteTab: "states",
  spriteGrid: false,
  pixelGrid: true,
  sections: {},
});

export function parseLayout(raw: string | null | undefined): Layout {
  const layout = defaultLayout();
  let saved: Record<string, unknown>;
  try {
    saved = JSON.parse(raw ?? "");
  } catch {
    return layout;
  }
  if (!saved || typeof saved !== "object") return layout;
  for (const side of Object.keys(LIMITS) as (keyof typeof LIMITS)[]) layout[side] = clampSize(side, saved[side]);
  for (const flag of ["leftOpen", "rightOpen", "overviewOpen", "gameView", "spriteGrid", "pixelGrid"] as const) {
    if (typeof saved[flag] === "boolean") layout[flag] = saved[flag] as boolean;
  }
  layout.gameShare = clampShare(saved.gameShare);
  layout.list = oneOf<ListId>(["problems", "search", "console"], saved.list) ?? null;
  layout.leftTab = oneOf(["types", "prefabs", "files"], saved.leftTab) ?? layout.leftTab;
  layout.rightTab = oneOf(["inspector", "live"], saved.rightTab) ?? layout.rightTab;
  layout.spriteTab = oneOf(["states", "files"], saved.spriteTab) ?? layout.spriteTab;
  if (saved.sections && typeof saved.sections === "object") {
    for (const [key, open] of Object.entries(saved.sections)) if (typeof open === "boolean") layout.sections[key] = open;
  }
  return layout;
}

// Saved sizes stay as they are, only what is drawn shrinks in a small window
export function fitLayout(layout: Layout, width: number, height: number, beside = 0) {
  const left = layout.leftOpen ? layout.left : 0;
  const right = layout.rightOpen ? layout.right : 0;
  const over = Math.max(0, left + right + MIN_MAP.width + beside - width);
  const spareLeft = left && left - LIMITS.left[0], spareRight = right && right - LIMITS.right[0];
  const spare = Math.max(1, spareLeft + spareRight);
  const take = Math.min(over, spareLeft + spareRight);
  return {
    left: Math.round(layout.left - take * spareLeft / spare),
    right: Math.round(layout.right - take * spareRight / spare),
    bottom: Math.max(LIMITS.bottom[0], Math.min(layout.bottom, height - MIN_MAP.height)),
    overview: Math.max(LIMITS.overview[0], Math.min(layout.overview, Math.round(height / 3))),
  };
}

export function clampSize(side: keyof typeof LIMITS, value: unknown): number {
  const [min, max] = LIMITS[side];
  return typeof value === "number" && Number.isFinite(value) ? Math.round(Math.max(min, Math.min(max, value))) : defaultLayout()[side];
}

export function clampShare(value: unknown): number {
  return typeof value === "number" && Number.isFinite(value) ? Math.max(.2, Math.min(.8, value)) : defaultLayout().gameShare;
}

/** The game view goes under the map where both would be too narrow. Neither gets so small that its bar does not fit */
export function splitGame(width: number, height: number, share: number): { stacked: boolean; size: number } {
  const stacked = width < STACK_BELOW;
  const total = stacked ? height : width, [map, game] = stacked ? MIN_SPLIT.rows : MIN_SPLIT.columns;
  return { stacked, size: Math.round(Math.max(Math.min(game, total / 2), Math.min(total * share, total - map))) };
}

function oneOf<T extends string>(values: readonly T[], value: unknown): T | undefined {
  return values.find((item) => item === value);
}
