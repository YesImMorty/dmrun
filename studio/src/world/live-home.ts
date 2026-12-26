/** Whether a map is the one the game runs. "unknown" when the server does not say */
export type MapRelation = "same" | "other" | "unknown";

export type MapFile = { path?: string | null; isLiveSnapshot?: boolean };

export function relationOf(files: string[], doc: MapFile, pulled: boolean): MapRelation {
  if (doc.isLiveSnapshot) return pulled ? "same" : "unknown";
  if (!files.length) return "unknown";
  return doc.path && files.some((file) => samePath(file, doc.path!)) ? "same" : "other";
}

// A server may name its maps from another folder than the workspace of the Studio
export function samePath(a: string, b: string): boolean {
  const [x, y] = [a, b].map((path) => "/" + path.trim().replace(/\\/g, "/").replace(/^(?:\.?\/)+/, "").toLowerCase());
  return x === y || (x.split("/").length > 2 && y.endsWith(x)) || (y.split("/").length > 2 && x.endsWith(y));
}
