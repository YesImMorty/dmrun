import type { Context } from "./context";
import { lazyPart, type PartScript } from "./load-part";
import type { SpriteFiles } from "./sprites/files";
import { muted, t } from "./tools-host";

type Mount = (ctx: Context, files: SpriteFiles) => void;
export type SpritesScript = PartScript<Mount>;

declare const __SPRITES_ASSET_VER__: string | undefined;

const load = lazyPart<Mount>("sprites.js", typeof __SPRITES_ASSET_VER__ === "string" ? __SPRITES_ASSET_VER__ : undefined);
export async function sprites(ctx: Context, files: SpriteFiles) {
  const wait = muted(t("loading"));
  ctx.root.append(wait);
  try {
    const mount = await load();
    if (!ctx.signal.aborted) mount(ctx, files);
  } finally {
    wait.remove();
  }
}
