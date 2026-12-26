import { LivePending, type PendingNote, textHash } from "./live-pending";
import type { MapDocument } from "./map-doc";

const KEY = "dmrun-studio-live-edits";

// Outlives the editor, a switch of the style must not forget what the game already has
let session = "";
let maps = new Map<MapDocument, LivePending>();
let notes: Record<string, PendingNote> = {};

export function pendingOf(sessionId: string, doc: MapDocument): LivePending {
  if (sessionId !== session) {
    session = sessionId;
    maps = new Map();
    notes = recall(sessionId);
  }
  let pending = maps.get(doc);
  if (!pending) maps.set(doc, pending = new LivePending(doc, doc.path ? notes[doc.path] : undefined));
  return pending;
}

export function allPending(sessionId: string): [MapDocument, LivePending][] {
  return sessionId === session ? [...maps] : [];
}

/** For a reload of the page. The storage gets no id of the session, only its hash */
export function rememberEdits(open: (doc: MapDocument) => boolean): void {
  if (!session) return;
  const kept: Record<string, PendingNote> = {};
  for (const [doc, pending] of maps) {
    const note = doc.path && open(doc) ? pending.note() : undefined;
    if (note) kept[doc.path!] = note;
  }
  try {
    sessionStorage.setItem(KEY, JSON.stringify({ session: textHash(session), maps: { ...notes, ...kept } }));
  } catch {
    // Without storage every edit counts as not sent after a reload
  }
}

export function forgetEdits(): void {
  session = "";
  maps = new Map();
  notes = {};
  try {
    sessionStorage.removeItem(KEY);
  } catch {
    // Nothing was stored then
  }
}

function recall(sessionId: string): Record<string, PendingNote> {
  try {
    const saved = JSON.parse(sessionStorage.getItem(KEY) ?? "");
    return saved.session === textHash(sessionId) && saved.maps ? saved.maps : {};
  } catch {
    return {};
  }
}
