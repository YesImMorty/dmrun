import type { Info, Instance } from "./types";
import type { Crop } from "./world/model";
export type View = "overview" | "operator" | "developer" | "atelier" | "access";
export type AtelierTool = "world" | "dmi" | "gags" | "dmm";
export interface Context {
  root: HTMLElement;
  signal: AbortSignal;
  instances: Instance[];
  info: Info;
  selected: string;
  embedded?: boolean;
  initialTool?: AtelierTool;
  can: (perm: string) => boolean;
  navigate: (view: View, id?: string) => void;
  refresh: () => Promise<void>;
  sampleFleet: () => Promise<Instance[] | undefined>;
  create: (preset?: string) => void;
  desk?: DeskPage;
}
export interface DeskPage {
  path?: string;
  /** Start with the dialog for a new file */
  create?: boolean;
  opened: (path: string) => void;
  openMap: (crop?: Crop) => void;
}
export const presets: Record<string, { name: string; repo: string }> = {
  nova: { name: "NovaSector", repo: "https://github.com/NovaSector/NovaSector.git" },
  splurt: { name: "tgstation", repo: "https://github.com/tgstation/tgstation.git" },
  custom: { name: "", repo: "" },
};
