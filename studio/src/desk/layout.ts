export type ListId = "problems" | "search" | "console";
export type LeftTab = "types" | "prefabs" | "files";
export type RightTab = "inspector" | "live";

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
  sections: Record<string, boolean>;
}

export const LIMITS = {
  left: [200, 460],
  right: [280, 520],
  bottom: [120, 560],
  overview: [90, 360],
} as const;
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
  for (const flag of ["leftOpen", "rightOpen", "overviewOpen"] as const) {
    if (typeof saved[flag] === "boolean") layout[flag] = saved[flag] as boolean;
  }
  layout.list = oneOf<ListId>(["problems", "search", "console"], saved.list) ?? null;
  layout.leftTab = oneOf(["types", "prefabs", "files"], saved.leftTab) ?? layout.leftTab;
  layout.rightTab = oneOf(["inspector", "live"], saved.rightTab) ?? layout.rightTab;
  if (saved.sections && typeof saved.sections === "object") {
    for (const [key, open] of Object.entries(saved.sections)) if (typeof open === "boolean") layout.sections[key] = open;
  }
  return layout;
}

// Saved sizes stay as they are, only what is drawn shrinks in a small window
export function fitLayout(layout: Layout, width: number, height: number) {
  const left = layout.leftOpen ? layout.left : 0;
  const right = layout.rightOpen ? layout.right : 0;
  const over = Math.max(0, left + right + MIN_MAP.width - width);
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

function oneOf<T extends string>(values: readonly T[], value: unknown): T | undefined {
  return values.find((item) => item === value);
}
