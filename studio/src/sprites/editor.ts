import type { Place, SpriteDoc } from "./doc";
import type { SpriteFile } from "./files";
import type { Player } from "./player";
import type { SpriteState } from "./states";

export type Tool = "pencil" | "eraser" | "fill" | "dropper";

/** What every part of the page works with */
export interface SpriteEditor {
  file: SpriteFile;
  doc: SpriteDoc;
  player: Player;
  signal: AbortSignal;
  readonly: boolean;
  go(place: Partial<Place>): void;
  /** Runs an edit and draws the page again */
  edit(change: () => void): void;
  /** A stroke changed the open frame, the rest of the page waits for its end */
  stroked(end: boolean): void;
  /** False when the file has no room for these states */
  fits(states: readonly SpriteState[]): boolean;
  toolChanged(): void;
  hover(spot?: { x: number; y: number }): void;
  openState(index: number): void;
  addState(): void;
  copyState(index: number): void;
  deleteState(index: number): void;
}

/** Stays the same when another file is opened */
export const kit = {
  tool: "pencil" as Tool,
  color: "",
  alpha: 255,
  mirror: false,
  onion: false,
};
