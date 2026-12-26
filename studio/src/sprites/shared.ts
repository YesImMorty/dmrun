import { api } from "../tools-host";
import type { SpriteFiles } from "./files";

/** One object for all bundles, the files themselves live in the bundle that edits sprites in the default style */
export const shared = api as typeof api & { sprites?: SpriteFiles };
