import { dmiAnimationSequence } from "../pixel-core.ts";
import type { State } from "../types.ts";

export type Pixels = Uint8ClampedArray<ArrayBuffer>;

/** Never changed in place: an edit makes a new state and shares the untouched frames, so undo steps cost little */
export interface SpriteState extends Readonly<Omit<State, "first_slot">> {
  readonly id: number;
  readonly delays: number[];
  /** Frame by frame, all directions of a frame together */
  readonly cells: readonly Pixels[];
}

export function withDirs(state: SpriteState, dirs: number, blank: Pixels): SpriteState {
  return { ...state, dirs, cells: grid(state.frames, dirs, (frame, dir) => dir < state.dirs ? state.cells[frame * state.dirs + dir] : blank) };
}

export function insertFrame(state: SpriteState, at: number, cells: readonly Pixels[], delay: number): SpriteState {
  return {
    ...state, frames: state.frames + 1, delays: put(state.delays, at, 0, delay),
    cells: [...state.cells.slice(0, at * state.dirs), ...cells, ...state.cells.slice(at * state.dirs)],
  };
}

export function removeFrame(state: SpriteState, at: number): SpriteState {
  return {
    ...state, frames: state.frames - 1, delays: put(state.delays, at, 1),
    cells: [...state.cells.slice(0, at * state.dirs), ...state.cells.slice((at + 1) * state.dirs)],
  };
}

export function moveFrame(state: SpriteState, from: number, to: number): SpriteState {
  return insertFrame(removeFrame(state, from), to, frameCells(state, from), state.delays[from] ?? 1);
}

export function withFrames(state: SpriteState, frames: number, blank: Pixels): SpriteState {
  const delay = state.delays.at(-1) ?? 1;
  return {
    ...state, frames, delays: Array.from({ length: frames }, (_, i) => state.delays[i] ?? delay),
    cells: grid(frames, state.dirs, (frame, dir) => state.cells[frame * state.dirs + dir] ?? blank),
  };
}

export const frameCells = (state: SpriteState, frame: number) => state.cells.slice(frame * state.dirs, (frame + 1) * state.dirs);

/** Files hold a still and a moving state under one name, two of the same sort would hide each other */
export function nameTaken(states: readonly SpriteState[], name: string, movement: boolean, except?: number): boolean {
  return states.some((state) => state.name === name && state.movement === movement && state.id !== except);
}

export function copyName(states: readonly SpriteState[], { name, movement }: SpriteState): string {
  for (let n = 1;; n++) {
    const next = `${name}_copy${n > 1 ? n : ""}`;
    if (!nameTaken(states, next, movement)) return next;
  }
}

export const isEmpty = (cell: Pixels) => {
  for (let i = 3; i < cell.length; i += 4) if (cell[i]) return false;
  return true;
};

const lengths = new WeakMap<SpriteState, { frame: number; end: number }[]>();

function timeline(state: SpriteState) {
  let known = lengths.get(state);
  if (!known) {
    let end = 0;
    known = dmiAnimationSequence(state.frames, state.delays, state.rewind).map(({ frame, ms }) => ({ frame, end: end += ms }));
    lengths.set(state, known);
  }
  return known;
}

export const duration = (state: SpriteState) => timeline(state).at(-1)!.end;

/** The frame shown after a time and how long it stays */
export function frameAt(state: SpriteState, ms: number): { frame: number; left: number } {
  if (state.frames < 2) return { frame: 0, left: Infinity };
  const steps = timeline(state), at = ms % steps.at(-1)!.end;
  const { frame, end } = steps.find((step) => at < step.end) ?? steps[0];
  return { frame, left: end - at };
}

const best = new WeakMap<SpriteState, number>();

/** Some animations start on an empty frame, a still picture skips it */
export function bestFrame(state: SpriteState): number {
  let known = best.get(state);
  if (known === undefined) {
    const filled = Array.from({ length: state.frames }, (_, frame) => countPixels(state.cells[frame * state.dirs]));
    const most = Math.max(...filled);
    best.set(state, known = Math.max(0, filled.findIndex((count) => count > most / 4)));
  }
  return known;
}

function countPixels(cell: Pixels) {
  let count = 0;
  for (let i = 3; i < cell.length; i += 4) if (cell[i]) count++;
  return count;
}

function grid(frames: number, dirs: number, cell: (frame: number, dir: number) => Pixels) {
  return Array.from({ length: frames * dirs }, (_, i) => cell(Math.floor(i / dirs), i % dirs));
}

function put(list: readonly number[], at: number, drop: number, ...items: number[]) {
  const next = [...list];
  next.splice(at, drop, ...items);
  return next;
}
