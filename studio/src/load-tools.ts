import { api, buildApiUrl, buildAtelierImageUrl, HttpError, withBridgeToken } from "./api";
import type { Context } from "./context";
import { t } from "./i18n";
import * as ui from "./ui";
import { imports } from "./views/overview";
import { withBrowse } from "./browse";

// Use a classic script for the optional workbench so file:// previews and
// embedded WebViews can load it without module CORS or a second API session.
const services = { ...ui, t, api, buildApiUrl, HttpError, withBridgeToken, buildAtelierImageUrl, imports, withBrowse };
type ToolView = "developer" | "atelier" | "access";
type Tools = Record<ToolView, (ctx: Context) => void> & {
  configuration: typeof import("./views/settings").configuration;
  roundControls: typeof import("./views/rounds").roundControls;
  liveOps: typeof import("./views/live-ops").liveOps;
  demoTransport: typeof import("./demo").demoTransport;
};
export type WorkbenchScript = HTMLScriptElement & { services: typeof services; tools?: Tools };

declare const __TOOLS_ASSET_VER__: string | undefined;

let pending: Promise<Tools> | undefined;
export function loadTools() {
  return pending ??= new Promise<Tools>((resolve, reject) => {
    const s = document.createElement("script") as WorkbenchScript;
    s.services = services;
    const ver = typeof __TOOLS_ASSET_VER__ === "string" && __TOOLS_ASSET_VER__ ? `?v=${__TOOLS_ASSET_VER__}` : "";
    s.src = withBridgeToken(`./tools.js${ver}`);
    s.onload = s.onerror = () => {
      s.remove();
      if (s.tools) resolve(s.tools);
      else {
        pending = undefined;
        reject(Error(t("error")));
      }
    };
    document.head.append(s);
  });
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
