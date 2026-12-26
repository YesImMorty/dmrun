import { host, t } from "./tools-host";

export type PartScript<T> = HTMLScriptElement & { services: typeof host.services; mount?: T };

/** A bundle that is fetched when its page is opened first */
export function lazyPart<T>(file: string, version: string | undefined): () => Promise<T> {
  let pending: Promise<T> | undefined;
  return () => pending ??= new Promise<T>((resolve, reject) => {
    const s = document.createElement("script") as PartScript<T>;
    s.services = host.services;
    s.src = host.services.withBridgeToken(`./${file}${version ? `?v=${version}` : ""}`);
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
}
