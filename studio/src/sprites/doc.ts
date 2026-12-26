import { UndoStack } from "../pixel-core.ts";
import { type Cell, layOut, readCell, sheetCols, writeCell } from "../sheet.ts";
import type { Sheet, State } from "../types.ts";
import { type Pixels, type SpriteState } from "./states.ts";

export interface Place {
  state: number;
  dir: number;
  frame: number;
}
interface Step {
  states: readonly SpriteState[];
  /** Where to go with these states, and where the change led to */
  at: Place;
  then: Place;
}

const UNDO_BYTES = 64 << 20;

export class SpriteDoc {
  readonly width: number;
  readonly height: number;
  readonly blank: Pixels;
  readonly history = new UndoStack<Step>();
  states: readonly SpriteState[];
  saved: readonly SpriteState[];
  at: Place = { state: 0, dir: 0, frame: 0 };

  private readonly sheet: Sheet;
  private lastId = 0;

  constructor(sheet: Sheet, pixels: Cell) {
    this.sheet = sheet;
    this.width = sheet.width;
    this.height = sheet.height;
    this.blank = new Uint8ClampedArray(this.width * this.height * 4);
    this.states = this.saved = sheet.states.map(({ first_slot, ...state }) => ({
      ...state, id: this.newId(),
      cells: Array.from({ length: state.dirs * state.frames }, (_, i) => readCell(sheet, pixels, first_slot + i).data as Pixels),
    }));
  }

  // The page may come from another bundle, a counter in a module would start over there
  newId() {
    return ++this.lastId;
  }

  get state(): SpriteState {
    return this.states[this.at.state];
  }

  get dirty(): boolean {
    return this.states !== this.saved;
  }

  cell(frame = this.at.frame, dir = this.at.dir): Pixels {
    return this.state.cells[frame * this.state.dirs + dir];
  }

  /** Remembers the present states, whatever is drawn until the next step belongs to it */
  begin(then: Place = this.at) {
    this.history.push({ states: this.states, at: this.at, then });
  }

  draw(cell: Pixels) {
    const { frame, dir } = this.at, { state } = this, cells = [...state.cells];
    cells[frame * state.dirs + dir] = cell;
    this.states = swap(this.states, this.at.state, { ...state, cells });
  }

  change(states: readonly SpriteState[], then: Partial<Place> = {}) {
    const at = clamp(states, { ...this.at, ...then });
    this.begin(at);
    this.states = states;
    this.at = at;
  }

  changeState(state: SpriteState, then?: Partial<Place>) {
    this.change(swap(this.states, this.at.state, state), then);
  }

  addState(state: SpriteState, index = this.states.length) {
    this.change([...this.states.slice(0, index), state, ...this.states.slice(index)], { state: index, dir: 0, frame: 0 });
  }

  removeState(index: number) {
    this.change(this.states.filter((_, i) => i !== index), { state: Math.min(index, this.states.length - 2), dir: 0, frame: 0 });
  }

  select(place: Partial<Place>) {
    this.at = clamp(this.states, { ...this.at, ...place });
  }

  /** Undo goes to the place of the change, even if another frame was chosen since */
  travel(redo: boolean): boolean {
    const { history } = this, target = redo ? history.redoTarget : history.undoTarget;
    if (!target) return false;
    const back = { states: this.states, at: target.then, then: target.at };
    if (redo) history.redo(back);
    else history.undo(back);
    this.states = target.states;
    this.at = target.at;
    return true;
  }

  allowLongHistory() {
    this.history.limit = Math.max(30, Math.min(200, Math.floor(UNDO_BYTES / this.blank.length)));
  }

  isChanged(state: SpriteState): boolean {
    return this.dirty && !this.savedStates().has(state);
  }

  isCellChanged(state: SpriteState, index: number): boolean {
    if (!this.isChanged(state)) return false;
    const before = this.saved.find(({ id }) => id === state.id);
    return before?.dirs !== state.dirs || before.cells[index] !== state.cells[index];
  }

  fits(states: readonly SpriteState[]): boolean {
    return sheetCols(this.sheet, states.reduce((count, { dirs, frames }) => count + dirs * frames, 0)) > 0;
  }

  laidOut(): Sheet {
    return layOut(this.sheet, this.states.map(({ dirs, frames, name, delays, rewind, loop_count, movement, hotspot }): State => (
      { dirs, frames, name, delays, rewind, loop_count, movement, hotspot, first_slot: 0 }
    )));
  }

  /** The sheet as it goes into the file */
  pack(): { sheet: Sheet; pixels: Cell } {
    const sheet = this.laidOut();
    const pixels: Cell = {
      width: sheet.sheet_width, height: sheet.sheet_height, data: new Uint8ClampedArray(sheet.sheet_width * sheet.sheet_height * 4),
    };
    for (const [i, { cells }] of this.states.entries()) {
      for (const [k, data] of cells.entries()) writeCell(sheet, pixels, sheet.states[i].first_slot + k, { width: this.width, height: this.height, data });
    }
    return { sheet, pixels };
  }

  private savedSet?: { of: readonly SpriteState[]; items: Set<SpriteState> };
  private savedStates() {
    if (this.savedSet?.of !== this.saved) this.savedSet = { of: this.saved, items: new Set(this.saved) };
    return this.savedSet.items;
  }
}

function swap(states: readonly SpriteState[], at: number, state: SpriteState) {
  return states.map((old, i) => i === at ? state : old);
}

function clamp(states: readonly SpriteState[], place: Place): Place {
  const state = Math.max(0, Math.min(place.state, states.length - 1)), { dirs, frames } = states[state] ?? { dirs: 1, frames: 1 };
  return { state, dir: Math.max(0, Math.min(place.dir, dirs - 1)), frame: Math.max(0, Math.min(place.frame, frames - 1)) };
}
