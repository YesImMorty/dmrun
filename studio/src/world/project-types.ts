//! Shared TypeScript contract for DMRun World Studio 2.0 (Phase 1 & Phase 2).
//! Consumed by both Renderer/Atlas/Smoothing/Layers (Agent 3) and Workbench UI/MapDoc/Tools (Agent 4).

export type AtomKind = "area" | "turf" | "obj" | "mob" | "unknown";

export interface VarEntry {
  key: string;
  value: string;
}

export interface PrefabDto {
  kind: string;
  path: string;
  vars: VarEntry[];
}

export interface TypeMeta {
  parent?: string | null;
  kind: AtomKind;
  name?: string | null;
  desc?: string | null;
  icon?: string | null;
  icon_state?: string | null;
  dir?: number;
  color?: string | null;
  alpha?: number;
  layer?: number;
  plane?: number;
  pixel_x?: number;
  pixel_y?: number;
  pixel_w?: number;
  pixel_z?: number;
  invisibility?: number;
  density?: boolean;
  opacity?: boolean;
  smoothing_flags?: number;
  smoothing_groups?: string[];
  can_smooth_with?: string[];
  base_icon_state?: string | null;
  greyscale_config?: string | null;
  greyscale_colors?: string | null;
  piping_layer?: number | null;
}

export interface ProjectIndexV2 {
  format: "dmrun-atelier-project-v2";
  dme: string;
  parse_ms: number;
  type_count: number;
  warnings: string[];
  types: Record<string, TypeMeta>;
}

export interface TypeVarMeta {
  name: string;
  default: string;
  declared_on: string;
  val_type: "text" | "number" | "dir" | "color" | "resource" | "path" | "list" | "bool" | "null" | "any";
}

export interface TypeVarsResponse {
  path: string;
  parent?: string | null;
  kind: string;
  vars: TypeVarMeta[];
}

export interface FullMapResponse {
  path: string;
  sha256: string;
  tgm: boolean;
  width: number;
  height: number;
  z: number;
  z_levels: number[];
  x: number;
  y: number;
  keys: (string | null)[];
  dictionary: Record<string, PrefabDto[]>;
}

export interface SaveMapResponse {
  ok: boolean;
  path: string;
  sha256: string;
  bytes: number;
  edited_tiles: number;
  new_keys: number;
  pruned_keys: number;
}

export interface DmmStationPreset {
  name: string;
  json_path: string;
  files: string[];
  z_levels_hint: number;
  z_names?: string[];
}

export interface MergeLayerSource {
  z: number;
  path: string;
  source_z: number;
  width: number;
  height: number;
}

export interface MergeMapResponse {
  width: number;
  height: number;
  z_levels: number[];
  sources: MergeLayerSource[];
  first_layer: FullMapResponse;
  saved_path?: string;
  sha256?: string;
}

export interface SaveMergedResponse {
  ok: boolean;
  path: string;
  sha256: string;
  bytes: number;
  z_levels: number[];
}

export interface LintIssue {
  code: string;
  severity: "error" | "warning" | "info";
  message: string;
  x: number;
  y: number;
  z: number;
  path?: string;
}

export interface LintResponse {
  path: string;
  z: number;
  issues: LintIssue[];
  summary: {
    errors: number;
    warnings: number;
    infos: number;
  };
}

export interface SavedPrefab {
  id: string;
  name: string;
  category?: string;
  width: number;
  height: number;
  created_at: number;
  /** Row-major (bottom-to-top, left-to-right) tile stacks */
  tiles: (PrefabDto[] | null)[];
}

export type LayerCategory =
  | "area"
  | "turf"
  | "cables"
  | "pipes"
  | "disposals"
  | "decals"
  | "objects"
  | "mobs"
  | "helpers";

export interface LayerFilterState {
  visible: Record<LayerCategory, boolean>;
  locked: Record<LayerCategory, boolean>;
  /** 1..5 pipe layer filter; empty/all true means show all pipe layers */
  pipeLayers: Record<1 | 2 | 3 | 4 | 5, boolean>;
  /** Show translucent area color tint and area border outlines */
  areaTint: boolean;
  /** Highlight area labels */
  areaLabels: boolean;
  /** Optional custom path include/exclude substring filters */
  includePaths: string[];
  excludePaths: string[];
}

export interface MapCamera {
  /** World tile coordinate (1-based) at center of viewport */
  x: number;
  y: number;
  /** CSS pixels per 32x32 tile (4..192) */
  zoom: number;
}

export interface GhostPreview {
  points: { x: number; y: number }[];
  valid: boolean;
  mode: "place" | "erase" | "pick" | "paste" | "rect" | "line";
  /** Optional prefabs to draw as translucent sprite ghost at each point */
  prefabs?: PrefabDto[];
  /** Optional paste block dimensions & per-offset prefabs */
  block?: {
    width: number;
    height: number;
    tiles: (PrefabDto[] | null)[];
  };
}

export interface HoverHighlight {
  x: number;
  y: number;
  color: "pick" | "delete" | "select" | "hover";
}

export interface MapRenderSource {
  width: number;
  height: number;
  z: number;
  /** Monotonic revision bumped whenever tile contents change */
  revision: number;
  /** Returns ordered PrefabDto[] stack for tile (x, y) (1-based) on active Z or explicit z, or null for hole */
  getStack(x: number, y: number, z?: number): readonly PrefabDto[] | null;
  /** Optional check whether a specific Z-level is currently loaded (enables multi-Z openspace preview) */
  hasZLoaded?(z: number): boolean;
  /** Optional dirty tile indices since last render (empty/undefined => check revision) */
  consumeDirty?(): ReadonlySet<number> | "all";
  /** Optional per-tile diff highlight indices */
  diffTiles?: ReadonlySet<number>;
  /** Optional lint issue indices by severity */
  lintHighlights?: Map<number, "error" | "warning" | "info">;
  /** Optional search result tile indices */
  searchHighlights?: ReadonlySet<number>;
  /** Optional live playtest player marker */
  player?: { x: number; y: number; dir: number };
}
