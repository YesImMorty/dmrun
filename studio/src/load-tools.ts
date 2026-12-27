import { api, buildApiUrl, buildAtelierImageUrl, HttpError, withBridgeToken } from "./api";
import type { Context } from "./context";
import { addMessages, t } from "./i18n";
import * as ui from "./ui";
import { imports, platformUpdatePanel } from "./views/overview";
import { consoleView } from "./views/console";
import { withBrowse } from "./browse";
import { createWithBrowse, gameLink, removeServer, saveInstance, serverCommands } from "./views/server-actions";
import { tags } from "./views/settings";

// Use a classic script for the optional workbench so file:// previews and
// embedded WebViews can load it without module CORS or a second API session.
const services = {
  ...ui, addMessages, t, api, buildApiUrl, HttpError, withBridgeToken, buildAtelierImageUrl, imports, platformUpdatePanel, withBrowse, consoleView,
  createWithBrowse, gameLink, removeServer, saveInstance, serverCommands, tags,
};
type ToolView = "developer" | "atelier" | "access";
type Tools = Record<ToolView, (ctx: Context) => void> & {
  roundControls: typeof import("./views/rounds").roundControls;
  liveOps: typeof import("./views/live-ops").liveOps;
  configPanel: typeof import("./views/config-files").configPanel;
  demoTransport: typeof import("./demo").demoTransport;
};
export type WorkbenchScript = HTMLScriptElement & {
  services: typeof services;
  tools?: Tools;
  desk?: typeof import("./desk/desk").desk;
};

declare const __TOOLS_ASSET_VER__: string | undefined;

export const loadTools = () =>
  inject("tools.js", typeof __TOOLS_ASSET_VER__ === "string" ? __TOOLS_ASSET_VER__ : "", (script) => script.tools);

const pending: Record<string, Promise<unknown>> = {};
export function inject<T>(file: string, version: string, read: (script: WorkbenchScript) => T | undefined) {
  return (pending[file] ??= new Promise<T>((resolve, reject) => {
    const s = document.createElement("script") as WorkbenchScript;
    s.services = services;
    s.src = withBridgeToken(`./${file}${version && `?v=${version}`}`);
    s.onload = s.onerror = () => {
      s.remove();
      const result = read(s);
      if (result) resolve(result);
      else {
        delete pending[file];
        reject(Error(t("error")));
      }
    };
    document.head.append(s);
  })) as Promise<T>;
}

export const toolView = (name: ToolView) => async (ctx: Context) => {
  const wait = ui.muted(t("loading"));
  ctx.root.append(wait);
  try {
    const tools = await loadTools();
    if (!ctx.signal.aborted) tools[name](ctx);
  } catch (e) {
    if (!ctx.signal.aborted) {
      ctx.root.append(ui.btn("refresh", () => toolView(name)(ctx)));
      throw e;
    }
  } finally {
    wait.remove();
  }
};
