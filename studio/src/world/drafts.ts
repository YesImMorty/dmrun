import type { MapDocument, MapDraftSnapshot } from "./map-doc";
import type { MapCamera } from "./project-types";

// The first open map keeps the plain key, so drafts of a Studio with one map are still found
export const DRAFT_KEY = "dmrun.world2.autosave";
export const OPEN_MAPS_KEY = "dmrun.world2.maps";

export interface OpenMapNote {
  id: string;
  path: string | null;
  title?: string;
  z: number;
  camera?: MapCamera;
}
export interface OpenMapNotes {
  active: string;
  maps: OpenMapNote[];
}
export type DraftStorage = Pick<Storage, "getItem" | "setItem" | "removeItem" | "key" | "length">;

export class DraftStore {
  constructor(private storage: DraftStorage | undefined) {}

  raw(id: string): string | null {
    return this.attempt((storage) => storage.getItem(draftKey(id))) ?? null;
  }

  read(id: string): MapDraftSnapshot | undefined {
    return parseDraft(this.raw(id));
  }

  write(id: string, doc: MapDocument): boolean {
    return this.attempt((storage) => {
      storage.setItem(draftKey(id), JSON.stringify(doc.toDraftSnapshot()));
      return true;
    }) ?? false;
  }

  drop(id: string): void {
    this.attempt((storage) => storage.removeItem(draftKey(id)));
  }

  ids(): string[] {
    return this.attempt((storage) => {
      const ids: string[] = [];
      for (let i = 0; i < storage.length; i++) {
        const key = storage.key(i);
        if (key === DRAFT_KEY) ids.unshift("");
        else if (key?.startsWith(DRAFT_KEY + ".")) ids.push(key.slice(DRAFT_KEY.length + 1));
      }
      return ids.filter((id) => this.read(id));
    }) ?? [];
  }

  notes(): OpenMapNotes {
    try {
      const { active, maps } = JSON.parse(this.attempt((storage) => storage.getItem(OPEN_MAPS_KEY)) ?? "") as OpenMapNotes;
      return { active: String(active), maps: maps.filter(isNote).slice(0, 32) };
    } catch {
      return { active: "", maps: [] };
    }
  }

  remember(notes: OpenMapNotes): void {
    this.attempt((storage) => storage.setItem(OPEN_MAPS_KEY, JSON.stringify(notes)));
  }

  clear(): void {
    for (const id of this.ids()) this.drop(id);
    this.attempt((storage) => storage.removeItem(OPEN_MAPS_KEY));
  }

  // Storage can be blocked or full
  private attempt<T>(use: (storage: DraftStorage) => T): T | undefined {
    try {
      return this.storage && use(this.storage);
    } catch {
      return undefined;
    }
  }
}

export function tabStorage(): DraftStorage | undefined {
  try {
    return sessionStorage;
  } catch {
    return undefined;
  }
}

function draftKey(id: string): string {
  return id ? `${DRAFT_KEY}.${id}` : DRAFT_KEY;
}

function parseDraft(raw: string | null): MapDraftSnapshot | undefined {
  try {
    const snap = JSON.parse(raw ?? "") as MapDraftSnapshot;
    return snap.format === "dmrun-world-doc-v2" && snap.edits?.length > 0 ? snap : undefined;
  } catch {
    return undefined;
  }
}

function isNote(note: OpenMapNote): boolean {
  return typeof note?.id === "string" && Number.isInteger(note.z) && (note.path === null || typeof note.path === "string");
}
