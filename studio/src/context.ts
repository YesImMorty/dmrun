import type { Info, Instance } from "./types";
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
}
export const presets: Record<string, { name: string; repo: string }> = {
  nova: { name: "NovaSector", repo: "https://github.com/NovaSector/NovaSector.git" },
  splurt: { name: "tgstation", repo: "https://github.com/tgstation/tgstation.git" },
  custom: { name: "", repo: "" },
};
