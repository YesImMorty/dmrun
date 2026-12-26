import { lazyPart, type PartScript } from "./load-part";
import { muted, t } from "./tools-host";
import type { Crop } from "./world/model";

type Mount = (root: HTMLElement, signal: AbortSignal, crop?: Crop) => void;
export type WorldScript = PartScript<Mount>;

declare const __WORLD_ASSET_VER__: string | undefined;

const load = lazyPart<Mount>("world.js", typeof __WORLD_ASSET_VER__ === "string" ? __WORLD_ASSET_VER__ : undefined);
export async function world(root: HTMLElement, signal: AbortSignal, crop?: Crop) {
  const wait = muted(t("loading"));
  root.replaceChildren(wait);
  try {
    const mount = await load();
    if (!signal.aborted) mount(root, signal, crop);
  } finally {
    wait.remove();
  }
}
