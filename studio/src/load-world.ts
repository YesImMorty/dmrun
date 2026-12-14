import { host, muted, t } from "./tools-host";
import type { Crop } from "./world/model";

type Mount = (root: HTMLElement, signal: AbortSignal, crop?: Crop) => void;
export type WorldScript = HTMLScriptElement & { services: typeof host.services; mount?: Mount };

let pending: Promise<Mount> | undefined;
export async function world(root: HTMLElement, signal: AbortSignal, crop?: Crop) {
  pending ??= new Promise<Mount>((resolve, reject) => {
    const s = document.createElement("script") as WorldScript;
    s.services = host.services;
    s.src = host.services.withBridgeToken("./world.js");
    s.onload = s.onerror = () => {
      s.remove();
      if (s.mount) resolve(s.mount);
      else {
        pending = undefined;
        reject(Error(t("error")));
      }
    };
    document.head.append(s);
  });
  const wait = muted(t("loading"));
  root.replaceChildren(wait);
  try {
    const mount = await pending;
    if (!signal.aborted) mount(root, signal, crop);
  } finally {
    wait.remove();
  }
}
