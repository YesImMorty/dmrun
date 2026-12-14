// Scene shared by the editor and the isolated playtest. Positions are
// one-based tile centers, with y increasing north, as in a DM map.
export const grounds = ["space", "floor", "grate", "plate", "wall", "window", "water"] as const;
export const props = [
  "door",
  "lamp",
  "crate",
  "console",
  "plant",
  "chair",
  "table",
  "spawn",
  "unknown",
] as const;
export type Ground = typeof grounds[number];
export type Prop = typeof props[number];
export type Kind = Ground | Prop;
export type Pos = { x: number; y: number };
export type Facing = 1 | 2 | 4 | 8;
export type Actor = Pos & { dir: Facing };
export type PropView = { kind: Prop; dir: Facing; open?: boolean; lit?: boolean };
export type Cell = { ground: Ground; props: readonly PropView[] };
export type Camera = Pos & { size: number }; // tile size in CSS pixels
export type DisplayTile = {
  tint?: string;
  overlays: ("visible" | "hidden" | "pipe" | "wire")[];
};
export interface Scene {
  width: number;
  height: number;
  cells: readonly Cell[]; // (y - 1) * width + (x - 1)
  camera: Camera;
  display?: ReturnType<typeof import("./display").display>;
  // Visual references are local to the editor. Cell stays serializable for the VM.
  sprites?: (index: number) => {
    ground?: HTMLCanvasElement;
    props: (HTMLCanvasElement | undefined)[];
  } | undefined;
  player?: Actor;
  cursor?: Pos;
  selected?: Pos;
  highlights?: readonly Pos[];
  ghost?: { points: readonly Pos[]; kind: Kind | "erase"; dir: Facing; sprite?: HTMLCanvasElement };
  region?: {
    corner: Pos;
    width: number;
    height: number;
    valid: boolean;
    entries?: readonly (Pos & { cell: Cell })[];
  };
  grid: boolean;
  reducedMotion: boolean;
  lightTheme: boolean;
}
