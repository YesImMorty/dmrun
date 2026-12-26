import type { AtelierTool, Context, View } from "../context";
import type { Locale } from "../i18n";
import type { Info, Instance } from "../types";
import type { Crop } from "../world/model";
import type { KeyPreset } from "./keys";
import type { Layout, ListId } from "./layout";
import type { MenuItem } from "./menu";

export type ThemeMode = "system" | "light" | "dark";

export interface AppState {
  view: View;
  tool?: AtelierTool;
  status: string;
  info: Info;
  instances: Instance[];
  selected: string;
  themeMode: ThemeMode;
}

export interface DeskApp {
  banner: HTMLElement;
  main: HTMLElement;
  state(): AppState;
  canView(view: View): boolean;
  open(view: View, tool?: AtelierTool, id?: string): void;
  unlock(): void;
  preference(key: string, value?: string): string | null;
  chooseLanguage(next: Locale): void;
  chooseTheme(next: ThemeMode): void;
  styleField(): HTMLElement;
  create(preset?: string): void;
}

export interface DeskShell {
  readonly onMap: boolean;
  sync(): void;
  page(): { host: HTMLElement; ctx: Partial<Context>; view?: (ctx: Context) => void } | null;
  /** False when the user wants to keep unsaved settings */
  leave(): Promise<boolean>;
  forget(): void;
  close(): void;
}

export interface MapTab {
  id: string;
  name: string;
  path: string;
  dirty: boolean;
  active: boolean;
  fixed: boolean;
  /** Set for the map of the running game */
  live?: "ok" | "warn" | "bad" | "lost";
}

export interface MapSide {
  maps(): MapTab[];
  showMap(id: string): void;
  closeMap(id: string): void;
  project(): string;
  lists: Record<Exclude<ListId, "console">, HTMLElement>;
  counts(): Record<Exclude<ListId, "console">, string>;
  onList(id: ListId | null): void;
  top: { live: HTMLElement; history: HTMLElement; save: HTMLElement };
  status: HTMLElement;
  openMenu(): MenuItem[];
  projectMenu(): MenuItem[];
  find(query: string): MenuItem[];
  commands(): MenuItem[];
  openMap(crop: Crop): void;
  /** Width the map needs next to it for the game view */
  beside(): number;
}

export interface SpriteSide {
  history: HTMLElement;
  save: HTMLElement;
  status: HTMLElement;
}

export interface DeskBridge {
  readonly onMap: boolean;
  readonly layout: Layout;
  readonly keys: KeyPreset;
  saveLayout(change: Partial<Layout>): void;
  resetLayout(): void;
  fit(): void;
  attach(side: MapSide, signal: AbortSignal): void;
  attachSprite(side: SpriteSide, signal: AbortSignal): void;
  maps(): MapTab[];
  changed(): void;
  showList(id: ListId | null): void;
  openSprite(path: string): void;
  showMap(): void;
}
