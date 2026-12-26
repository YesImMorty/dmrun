import type { LiveZLevelInfo } from "./live-api";
import type { MapDocument } from "./map-doc";

export interface LiveSpace {
  maxX: number;
  maxY: number;
  maxZ: number;
  stationZ: number[];
}
type Place = Pick<MapDocument, "isLiveSnapshot" | "liveZ" | "liveOriginX" | "liveOriginY">;

export function toLiveTile(space: LiveSpace, doc: Place, x: number, y: number, z: number): { x: number; y: number; z: number } {
  const ox = doc.isLiveSnapshot ? Math.max(1, doc.liveOriginX || 1) : 1;
  const oy = doc.isLiveSnapshot ? Math.max(1, doc.liveOriginY || 1) : 1;
  const maxX = space.maxX > 0 ? space.maxX : 1024;
  const maxY = space.maxY > 0 ? space.maxY : 1024;
  const maxZ = space.maxZ > 0 ? space.maxZ : 256;
  return {
    x: Math.max(1, Math.min(maxX, Math.round(x) + ox - 1)),
    y: Math.max(1, Math.min(maxY, Math.round(y) + oy - 1)),
    z: Math.max(1, Math.min(maxZ, toLiveZ(space, doc, z))),
  };
}

export function toLiveZ({ stationZ }: LiveSpace, doc: Place, z: number): number {
  if (doc.isLiveSnapshot && typeof doc.liveZ === "number" && doc.liveZ >= 1) return doc.liveZ;
  if (stationZ.length > 0) return stationZ[Math.max(0, Math.min(stationZ.length - 1, Math.round(z) - 1))];
  return z;
}

export function toMapZ(space: LiveSpace, doc: Place, liveZ: number, fallback: number): number {
  const at = space.stationZ.indexOf(liveZ);
  if (at >= 0) return at + 1;
  return liveZ === toLiveZ(space, doc, fallback) ? fallback : liveZ;
}

export function levelsOf(space: LiveSpace, known: LiveZLevelInfo[], stationName: (z: number) => string): LiveZLevelInfo[] {
  if (known.length > 0) return known;
  return Array.from({ length: Math.max(1, space.maxZ) }, (_, i) => {
    const z = i + 1, station = space.stationZ.includes(z);
    return { z, name: station ? stationName(z) : `Z${z}`, traits: station ? ["Station"] : [], is_station: station };
  });
}
