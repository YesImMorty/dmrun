import type { AtelierTool, View } from "../context";

export type TabKind = "map" | Exclude<AtelierTool, "world"> | Exclude<View, "atelier">;
export interface Tab {
  kind: TabKind;
  path?: string;
  /** The open map behind a map tab, page and file tabs have none */
  map?: string;
  /** The server of a server tab, without one the page says that there are none */
  server?: string;
}

const FILES: readonly TabKind[] = ["dmi", "gags", "dmm"];
const PAGES: readonly TabKind[] = ["overview", "operator", "developer", "access"];

export const tabView = (kind: TabKind): { view: View; tool?: AtelierTool } =>
  kind === "map" ? { view: "atelier", tool: "world" }
    : FILES.includes(kind) ? { view: "atelier", tool: kind as AtelierTool }
    : { view: kind as View };
export const viewTab = (view: View, tool?: AtelierTool): TabKind =>
  view !== "atelier" ? view : !tool || tool === "world" ? "map" : tool;

export class TabList {
  tabs: Tab[] = [{ kind: "map", map: "" }];
  active: Tab = this.tabs[0];

  static parse(raw: string | null): TabList {
    const list = new TabList();
    try {
      const saved = JSON.parse(raw ?? "") as { tabs: Tab[]; active: number };
      const maps = saved.tabs.filter((tab) => tab.kind === "map" && typeof tab.map === "string");
      if (maps.length) list.tabs = [];
      let active: Tab | undefined;
      for (const [i, { kind, path, map, server }] of saved.tabs.slice(0, 32).entries()) {
        const tab: Tab | undefined = kind === "map" ? maps.length && typeof map === "string" ? { kind, map } : undefined
          : ![...FILES, ...PAGES].includes(kind) ? undefined
          : kind === "operator" && typeof server === "string" ? { kind, server }
          : typeof path === "string" && FILES.includes(kind) ? { kind, path }
          : { kind };
        if (!tab || list.has(tab)) continue;
        list.tabs.push(tab);
        if (i === saved.active) active = tab;
      }
      list.active = active ?? list.tabs[0];
    } catch {
      return TabList.firstVisit();
    }
    return list;
  }

  private static firstVisit(): TabList {
    const list = new TabList();
    list.tabs.unshift(list.active = { kind: "overview" });
    return list;
  }

  toString(): string {
    return JSON.stringify({ tabs: this.tabs, active: this.tabs.indexOf(this.active) });
  }

  show(kind: TabKind, path?: string): Tab {
    if (kind === "map") return this.active = this.active.kind === "map" ? this.active : this.mapTab;
    const same = this.active.kind === kind && (!path || this.active.path === path) ? this.active : undefined;
    const found = same ?? this.tabs.find((tab) => tab.kind === kind && (!path || tab.path === path));
    if (found) return this.active = found;
    if (path && this.active.kind === kind && !this.active.path) {
      this.active.path = path;
      return this.active;
    }
    return this.active = this.add(path ? { kind, path } : { kind });
  }

  /** A tab of this kind that still waits for a file */
  showEmpty(kind: TabKind): Tab {
    return this.active = this.tabs.find((tab) => tab.kind === kind && !tab.path) ?? this.add({ kind });
  }

  /** Adds tabs for files with unsaved edits without leaving the tab in front */
  keepFiles(kind: TabKind, paths: readonly string[]): void {
    for (const path of paths) if (!this.has({ kind, path })) this.add({ kind, path });
  }

  showServer(server?: string): Tab {
    const found = this.tabs.find((tab) => tab.kind === "operator" && tab.server === server);
    if (found) return this.active = found;
    const empty = this.tabs.find((tab) => tab.kind === "operator" && !tab.server);
    if (!empty) return this.active = this.add(server ? { kind: "operator", server } : { kind: "operator" });
    empty.server = server;
    return this.active = empty;
  }

  /** Returns false when the tab in front lost its server */
  syncServers(known: readonly string[]): boolean {
    const { active } = this;
    for (const tab of [...this.tabs]) {
      if (tab.server ? !known.includes(tab.server) : tab.kind === "operator" && known.length && tab !== active) this.close(tab);
    }
    return this.active === active;
  }

  close(tab: Tab): void {
    const at = this.tabs.indexOf(tab);
    if (at < 0 || tab.kind === "map") return;
    this.tabs.splice(at, 1);
    if (this.active === tab) this.active = this.tabs[Math.min(at, this.tabs.length - 1)];
  }

  /** The editor owns the open maps, the tabs follow it */
  sync(maps: readonly string[], shown: string): void {
    if (!maps.length) return;
    const before = this.mapTab;
    for (const map of maps) {
      if (this.tabs.some((tab) => tab.map === map)) continue;
      const at = this.tabs.indexOf(before);
      this.tabs.splice(at < 0 ? this.tabs.length : at + 1, 0, { kind: "map", map });
    }
    this.tabs = this.tabs.filter((tab) => tab.kind !== "map" || maps.includes(tab.map!));
    this.lastMap = this.tabs.find((tab) => tab.map === shown) ?? this.tabs.find((tab) => tab.kind === "map")!;
    if (this.active.kind === "map") this.active = this.lastMap;
  }

  private add(tab: Tab): Tab {
    this.tabs.splice(this.tabs.indexOf(this.active) + 1, 0, tab);
    return tab;
  }

  private lastMap?: Tab;
  private get mapTab(): Tab {
    if (this.active.kind === "map") return this.active;
    return this.lastMap && this.tabs.includes(this.lastMap) ? this.lastMap : this.tabs.find((tab) => tab.kind === "map")!;
  }

  private has({ kind, path, map, server }: Tab): boolean {
    return this.tabs.some((tab) => tab.kind === kind && tab.path === path && tab.map === map && tab.server === server);
  }
}
