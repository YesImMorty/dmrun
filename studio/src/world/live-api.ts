import { inferAtomKind } from "./map-doc";
import type { PrefabDto, VarEntry } from "./project-types";

export function isEmbeddedInNativeApp(): boolean {
  if (window.parent === window) return false;
  try {
    return new URLSearchParams(window.location.search).get("embed") === "1";
  } catch {
    return false;
  }
}

function isLoopbackHost(host: string): boolean {
  const h = host.trim().toLowerCase();
  return h === "127.0.0.1" || h === "localhost" || h === "[::1]" || h === "::1";
}

export function isRemoteStudioOrigin(): boolean {
  if (typeof document !== "undefined") {
    const meta = document.querySelector?.('meta[name="dmrun-studio-remote"]');
    if (meta?.getAttribute("content")?.trim() === "1") {
      return true;
    }
  }
  if (typeof window === "undefined" || !window.location?.hostname) return false;
  return !isLoopbackHost(window.location.hostname);
}

export function isUnreachableRemoteLoopback(rawUrl: string): boolean {
  if (!rawUrl || !isRemoteStudioOrigin()) return false;
  try {
    const base = typeof window !== "undefined" && window.location?.origin ? window.location.origin : undefined;
    const parsed = base ? new URL(rawUrl, base) : new URL(rawUrl);
    return isLoopbackHost(parsed.hostname);
  } catch {
    return false;
  }
}

export function buildLiveClientUrl(rawUrl: string): string {
  if (!rawUrl) return "";
  try {
    const base = typeof window !== "undefined" && window.location?.origin ? window.location.origin : undefined;
    const parsed = base ? new URL(rawUrl, base) : new URL(rawUrl);
    if (isLoopbackHost(parsed.hostname)) {
      if (isRemoteStudioOrigin()) return "";
      parsed.searchParams.set("autoconnect", "1");
      parsed.searchParams.set("player", "Mapper");
    }
    return parsed.href;
  } catch {
    return rawUrl;
  }
}

export interface LiveClientInfo {
  ckey: string;
  key: string;
  mob_id: number | null;
  mob_path: string | null;
  mob_name: string | null;
  x: number | null;
  y: number | null;
  z: number | null;
  is_ghost: boolean;
}

export interface LiveClientsResponse {
  ok?: boolean;
  paused?: boolean;
  tick?: number;
  clients?: LiveClientInfo[];
}

export interface LiveControlResponse {
  ok?: boolean;
  action?: string;
  ckey?: string;
  mob_id?: number;
  mob_path?: string;
  x?: number | null;
  y?: number | null;
  z?: number | null;
  paused?: boolean;
  error?: string;
  message?: string;
}

export type LiveSessionPhase = "idle" | "booting" | "ready" | "error";

export interface StudioLiveInstanceInfo {
  id: string;
  name: string;
  base_url: string;
  public_url?: string | null;
  has_admin_token?: boolean;
  external_managed?: boolean;
}

export interface LiveCurrentMapInfo {
  name: string;
  map_path?: string | null;
  map_files?: string[];
  config_filename?: string | null;
}

export interface LiveZLevelInfo {
  z: number;
  name: string;
  traits?: string[];
  is_station?: boolean;
}

export interface LiveAreaInfo {
  area_id: number;
  path: string;
  name: string;
  min_x: number;
  min_y: number;
  max_x: number;
  max_y: number;
  width: number;
  height: number;
  tile_count: number;
  is_ruin?: boolean;
  is_default_space?: boolean;
}

export interface LiveStatusResponse {
  session_id?: string;
  active?: boolean;
  state?: string;
  status?: string;
  paused?: boolean;
  running?: boolean;
  tick?: number;
  ticks?: number;
  tick_count?: number;
  exit_code?: number | null;
  elapsed_ms?: number;
  http_url?: string | null;
  public_url?: string | null;
  target_url?: string | null;
  url?: string | null;
  instance_id?: string | null;
  instance_name?: string | null;
  studio_instances?: StudioLiveInstanceInfo[];
  dme?: string | null;
  map_path?: string | null;
  mode?: string | null;
  boot_logs?: string[];
  logs?: string[];
  snapshots?: string[];
  checkpoints?: string[];
  error?: string | null;
  maxx?: number;
  maxy?: number;
  maxz?: number;
  world_maxx?: number;
  world_maxy?: number;
  world_maxz?: number;
  station_z_levels?: number[];
  current_map?: LiveCurrentMapInfo | null;
  z_levels?: LiveZLevelInfo[];
}

export interface LiveVvAtomSummary {
  id: number | string;
  path?: string;
  type?: string;
  type_path?: string;
  name?: string;
  icon_state?: string;
  dir?: number;
  kind?: string;
}

export interface LiveVvObject {
  id: string;
  path: string;
  name: string;
  kind: string;
  vars: LiveVvVarEntry[];
}

export interface LiveVvVarEntry {
  name: string;
  value: string;
  defaultValue?: string;
  isOwn: boolean;
}

function safeHttpUrl(raw: string | null | undefined): string {
  if (!raw || !raw.trim()) return "";
  try {
    const base = typeof window !== "undefined" && window.location?.origin ? window.location.origin : undefined;
    const parsed = base ? new URL(raw.trim(), base) : new URL(raw.trim());
    if (parsed.protocol === "http:" || parsed.protocol === "https:") {
      return parsed.href;
    }
  } catch {
    // ignore invalid url
  }
  return "";
}

export function resolveLiveClientDisplayUrl(
  resp: Pick<LiveStatusResponse, "public_url" | "http_url" | "target_url" | "url">,
  matchedInst?: Pick<StudioLiveInstanceInfo, "public_url"> | null,
  remote = isRemoteStudioOrigin(),
): string {
  const candidates = [
    safeHttpUrl(resp.public_url),
    safeHttpUrl(matchedInst?.public_url),
    safeHttpUrl(resp.http_url),
    safeHttpUrl(resp.target_url),
    safeHttpUrl(resp.url),
  ].filter(Boolean);
  if (candidates.length === 0) return "";
  if (remote) {
    const nonLoopback = candidates.find((u) => {
      try {
        return !isLoopbackHost(new URL(u).hostname);
      } catch {
        return false;
      }
    });
    if (nonLoopback) return nonLoopback;
  }
  return candidates[0];
}

function formatLiveValue(val: unknown): string {
  if (val === null || val === undefined) return "null";
  if (typeof val === "string") return val;
  if (typeof val === "number" || typeof val === "boolean") return String(val);
  try {
    return JSON.stringify(val);
  } catch {
    return String(val);
  }
}

export function normalizePrefab(raw: unknown): PrefabDto | null {
  if (!raw || typeof raw !== "object") return null;
  const obj = raw as Record<string, unknown>;
  const path = typeof obj.path === "string"
    ? obj.path
    : typeof obj.type === "string"
    ? obj.type
    : typeof obj.type_path === "string"
    ? obj.type_path
    : "";
  if (!path) return null;

  const vars: VarEntry[] = [];
  if (Array.isArray(obj.vars)) {
    for (const v of obj.vars) {
      if (v && typeof v === "object") {
        const vo = v as Record<string, unknown>;
        const k = typeof vo.key === "string" ? vo.key : typeof vo.name === "string" ? vo.name : "";
        if (k) vars.push({ key: k, value: formatLiveValue(vo.value) });
      }
    }
  } else if (obj.vars && typeof obj.vars === "object") {
    for (const [k, v] of Object.entries(obj.vars as Record<string, unknown>)) {
      vars.push({ key: k, value: formatLiveValue(v) });
    }
  }

  return {
    kind: typeof obj.kind === "string" && obj.kind ? obj.kind : inferAtomKind(path),
    path,
    vars,
  };
}

export function parseLiveVvTileResponse(resp: unknown): LiveVvAtomSummary[] {
  let list: unknown[] = [];
  if (Array.isArray(resp)) {
    list = resp;
  } else if (resp && typeof resp === "object") {
    const r = resp as Record<string, unknown>;
    const direct = r.atoms ?? r.objects ?? r.items ?? r.contents;
    if (Array.isArray(direct)) {
      list = direct;
    } else {
      const combined: unknown[] = [];
      if (Array.isArray(r.movables)) combined.push(...r.movables);
      if (r.turf && typeof r.turf === "object") combined.push(r.turf);
      if (r.area && typeof r.area === "object") combined.push(r.area);
      list = combined;
    }
  }
  if (!Array.isArray(list)) return [];

  const out: LiveVvAtomSummary[] = [];
  for (const item of list) {
    if (!item || typeof item !== "object") continue;
    const o = item as Record<string, unknown>;
    const id = o.id ?? o.obj_id ?? o.ref;
    if (id === undefined || id === null) continue;
    const path = String(o.path ?? o.type ?? o.type_path ?? "/datum");
    out.push({
      id: typeof id === "number" || typeof id === "string" ? id : String(id),
      path,
      name: typeof o.name === "string" ? o.name : undefined,
      icon_state: typeof o.icon_state === "string" ? o.icon_state : undefined,
      dir: typeof o.dir === "number" ? o.dir : undefined,
      kind: typeof o.kind === "string" ? o.kind : inferAtomKind(path),
    });
  }
  return out;
}

export function parseLiveVvObjResponse(resp: unknown): LiveVvObject {
  const obj = (resp && typeof resp === "object" ? resp : {}) as Record<string, unknown>;
  const id = String(obj.id ?? obj.obj_id ?? "");
  const path = String(obj.path ?? obj.type ?? obj.type_path ?? "");
  const name = typeof obj.name === "string" ? obj.name : "";
  const kind = typeof obj.kind === "string" && obj.kind ? obj.kind : inferAtomKind(path);

  const byName = new Map<string, LiveVvVarEntry>();

  const ingestMap = (raw: unknown, isOwn: boolean) => {
    if (!raw || typeof raw !== "object") return;
    if (Array.isArray(raw)) {
      for (const entry of raw) {
        if (!entry || typeof entry !== "object") continue;
        const e = entry as Record<string, unknown>;
        const k = typeof e.name === "string" ? e.name : typeof e.key === "string" ? e.key : "";
        if (!k) continue;
        const valStr = formatLiveValue(e.value);
        const defStr = e.default !== undefined ? formatLiveValue(e.default) : undefined;
        const ownFlag = typeof e.is_own === "boolean"
          ? e.is_own
          : typeof e.modified === "boolean"
          ? e.modified
          : typeof e.overridden === "boolean"
          ? e.overridden
          : isOwn;
        const prev = byName.get(k);
        byName.set(k, {
          name: k,
          value: valStr,
          defaultValue: defStr ?? prev?.defaultValue ?? (!ownFlag ? valStr : undefined),
          isOwn: ownFlag || Boolean(prev?.isOwn),
        });
      }
      return;
    }
    for (const [k, v] of Object.entries(raw as Record<string, unknown>)) {
      const valStr = formatLiveValue(v);
      const prev = byName.get(k);
      if (isOwn) {
        byName.set(k, {
          name: k,
          value: valStr,
          defaultValue: prev?.defaultValue,
          isOwn: true,
        });
      } else if (prev) {
        prev.defaultValue = valStr;
      } else {
        byName.set(k, {
          name: k,
          value: valStr,
          defaultValue: valStr,
          isOwn: false,
        });
      }
    }
  };

  ingestMap(obj.default_vars ?? obj.defaults, false);
  ingestMap(obj.vars, false);
  ingestMap(obj.own_vars ?? obj.overrides ?? obj.modified_vars, true);

  const vars = Array.from(byName.values()).sort((a, b) => {
    if (a.isOwn !== b.isOwn) return a.isOwn ? -1 : 1;
    return a.name.localeCompare(b.name);
  });

  return { id, path, name, kind, vars };
}
