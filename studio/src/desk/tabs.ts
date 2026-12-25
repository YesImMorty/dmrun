import type { AtelierTool, View } from "../context";

export type TabKind = "map" | Exclude<AtelierTool, "world"> | Exclude<View, "atelier">;
export interface Tab {
  kind: TabKind;
  path?: string;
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
  tabs: Tab[] = [{ kind: "map" }];
  active: Tab = this.tabs[0];

  static parse(raw: string | null): TabList {
    const list = new TabList();
    try {
      const saved = JSON.parse(raw ?? "") as { tabs: Tab[]; active: number };
      for (const { kind, path } of saved.tabs.slice(0, 24)) {
        if (![...FILES, ...PAGES].includes(kind) || list.has(kind, path)) continue;
        list.tabs.push(typeof path === "string" && FILES.includes(kind) ? { kind, path } : { kind });
      }
      list.active = list.tabs[saved.active] ?? list.tabs[0];
    } catch {
      return new TabList();
    }
    return list;
  }

  toString(): string {
    return JSON.stringify({ tabs: this.tabs, active: this.tabs.indexOf(this.active) });
  }

  show(kind: TabKind, path?: string): Tab {
    const same = this.active.kind === kind && (!path || this.active.path === path) ? this.active : undefined;
    const found = same ?? this.tabs.find((tab) => tab.kind === kind && (!path || tab.path === path));
    if (found) return this.active = found;
    const tab: Tab = path ? { kind, path } : { kind };
    this.tabs.splice(this.tabs.indexOf(this.active) + 1, 0, tab);
    return this.active = tab;
  }

  close(tab: Tab): void {
    const at = this.tabs.indexOf(tab);
    if (at < 1) return;
    this.tabs.splice(at, 1);
    if (this.active === tab) this.active = this.tabs[Math.min(at, this.tabs.length - 1)];
  }

  private has(kind: TabKind, path?: string): boolean {
    return this.tabs.some((tab) => tab.kind === kind && tab.path === path);
  }
}
