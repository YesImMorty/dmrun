import { inject } from "./load-tools";

declare const __DESK_ASSET_VER__: string | undefined;

export const loadDesk = () =>
  inject("desk.js", typeof __DESK_ASSET_VER__ === "string" ? __DESK_ASSET_VER__ : "", (script) => script.desk);
