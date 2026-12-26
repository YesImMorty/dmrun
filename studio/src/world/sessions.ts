import type { DraftStore, OpenMapNote } from "./drafts";
import type { MapDocument } from "./map-doc";
import type { LintIssue, MapCamera } from "./project-types";
import type { SearchMemo } from "./search";

export interface SelectionRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface MapSession {
  readonly id: string;
  /** Missing until the tab of a map from before a reload is shown */
  doc?: MapDocument;
  note: OpenMapNote;
  camera?: MapCamera;
  selection: SelectionRect | null;
  tile: { x: number; y: number } | null;
  tileChosen: boolean;
  multiZ: boolean;
  lint: LintIssue[];
  lintDone: boolean;
  hits?: SearchMemo;
  saving: boolean;
  /** An untouched starter map gives way to the first map that is opened */
  fresh: boolean;
  /** Edited since the draft was last written */
  touched: boolean;
  drafted: boolean;
  draftFailed: boolean;
}

export class OpenMaps {
  list: MapSession[] = [];
  active?: MapSession;

  constructor(readonly drafts: DraftStore) {}

  get unsaved(): MapSession[] {
    return this.list.filter((session) => this.dirty(session));
  }

  add(doc: MapDocument, fresh = false): MapSession {
    const session = this.spare(doc, fresh);
    this.list.splice(this.active ? this.list.indexOf(this.active) + 1 : this.list.length, 0, session);
    return session;
  }

  /** Stands in while a map is loading and is never listed */
  spare(doc: MapDocument, fresh = false): MapSession {
    const id = this.freeId();
    return { ...blank(id, noteOf(id, doc)), doc, multiZ: doc.zLevels.length > 1, fresh };
  }

  /** Puts another document into the same tab, what was there is gone */
  replace(session: MapSession, doc: MapDocument): void {
    const { id } = session;
    Object.assign(session, blank(id, noteOf(id, doc)), { hits: undefined, camera: undefined }, { doc, multiZ: doc.zLevels.length > 1 });
  }

  /** Swaps the shown tab for one that keeps the id of a restored draft */
  restore(id: string, doc: MapDocument): MapSession {
    const session: MapSession = { ...blank(id, noteOf(id, doc)), doc, multiZ: doc.zLevels.length > 1 };
    this.list = this.list.filter((other) => other === this.active || other.id !== id);
    this.list.splice(Math.max(0, this.list.indexOf(this.active!)), this.active ? 1 : 0, session);
    return this.active = session;
  }

  close(session: MapSession): MapSession | undefined {
    const at = this.list.indexOf(session);
    if (at < 0) return this.active;
    this.list.splice(at, 1);
    this.drafts.drop(session.id);
    if (this.active === session) this.active = undefined;
    return this.active ?? this.list[Math.min(at, this.list.length - 1)];
  }

  byPath(path: string): MapSession | undefined {
    return this.list.find((session) => sessionPath(session) === path);
  }

  dirty(session: MapSession): boolean {
    return session.doc ? session.doc.dirty : session.drafted;
  }

  replaceable(session: MapSession): boolean {
    const { doc, fresh } = session;
    return fresh && !!doc && !doc.dirty && !doc.canUndo && !doc.canRedo;
  }

  /** Writes the draft of an edited map, or removes the one of a map without edits */
  keep(session: MapSession): void {
    if (!session.touched || !session.doc || !this.list.includes(session)) return;
    session.touched = false;
    session.draftFailed = false;
    if (session.doc.dirty) session.draftFailed = !this.drafts.write(session.id, session.doc);
    else this.drafts.drop(session.id);
  }

  /** Notes which maps are open, for the next load of the page */
  remember(): void {
    const shown = this.list.filter((session) => !this.replaceable(session));
    this.drafts.remember({
      active: this.active?.id ?? "",
      maps: shown.map((session) => session.note = session.doc ? noteOf(session.id, session.doc, session.camera) : session.note),
    });
  }

  /** Brings back maps from before a reload as tabs that load when they are shown */
  recover(): MapSession | undefined {
    const { active, maps } = this.drafts.notes();
    const known = new Set(this.list.map((session) => session.id));
    for (const id of this.drafts.ids()) {
      const snap = this.drafts.read(id);
      if (snap && !maps.some((note) => note.id === id)) maps.push({ id, path: snap.path, title: snap.title, z: snap.z || 1 });
    }
    const drafted = new Set(this.drafts.ids());
    const found = maps.filter(({ id, path }) => !known.has(id) && (path || drafted.has(id)));
    this.list.push(...found.map((note) => ({ ...blank(note.id, note), drafted: drafted.has(note.id) })));
    return this.list.find((session) => session.id === active) ?? this.list[0];
  }

  forget(): void {
    this.list = [];
    this.active = undefined;
    this.drafts.clear();
  }

  private freeId(): string {
    const taken = new Set([
      ...this.list.map((session) => session.id), ...this.drafts.ids(), ...this.drafts.notes().maps.map((note) => note.id),
    ]);
    if (!taken.has("")) return "";
    let n = 2;
    while (taken.has(`m${n}`)) n++;
    return `m${n}`;
  }
}

export function sessionPath({ doc, note }: MapSession): string | null {
  return doc ? doc.path : note.path;
}

export function sessionName({ doc, note }: MapSession): string {
  const { path, title } = doc ? noteOf("", doc) : note;
  return title || path?.split(/[\\/]/).at(-1) || "";
}

function noteOf(id: string, doc: MapDocument, camera?: MapCamera): OpenMapNote {
  return {
    id, path: doc.path, z: doc.z,
    ...(doc.displayTitle && { title: doc.displayTitle }),
    ...(camera && { camera: { ...camera } }),
  };
}

function blank(id: string, note: OpenMapNote): MapSession {
  return {
    id, note, camera: note.camera, selection: null, tile: null, tileChosen: false, multiZ: false, lint: [], lintDone: false,
    saving: false, fresh: false, touched: false, drafted: false, draftFailed: false,
  };
}
