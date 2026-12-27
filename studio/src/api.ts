import { studioPath } from "./paths.ts";
import { t } from "./i18n.ts";
export { replayLinks } from "./replays.ts";
export type Query = Record<string, string | number | undefined>;
export function buildApiUrl(path: string, query: Query = {}) {
  const [base, existing] = path.split("?");
  const params = new URLSearchParams(existing);
  for (const [key, value] of Object.entries(query)) {
    if (value !== undefined) params.set(key, String(value));
  }
  const suffix = params.toString();
  return (base.startsWith("/api/v1/") ? base : "/api/v1/" + base.replace(/^\/+/, "")) +
    (suffix ? "?" + suffix : "");
}
export function withBridgeToken(url: string, tok = api.bridgeToken) {
  if (!tok || url.includes("dmrun_tok=")) return url;
  const [body, hash] = url.split("#");
  return body + (body.includes("?") ? "&" : "?") + "dmrun_tok=" + encodeURIComponent(tok) +
    (hash !== undefined ? "#" + hash : "");
}
export function buildSseUrl(id: string, token = "") {
  return buildApiUrl("instances/" + encodeURIComponent(id) + "/logs/stream", {
    token: token || undefined,
    dmrun_tok: api.bridgeToken || undefined,
  });
}
export function buildAtelierImageUrl(path: string, token = "") {
  return buildApiUrl("atelier/dmi/image", {
    path: studioPath(path),
    token: token || undefined,
    dmrun_tok: api.bridgeToken || undefined,
  });
}
export class HttpError extends Error {
  status: number;
  detail?: string;
  constructor(status: number, message: string, detail?: string) {
    super(detail ? `${message}: ${detail}` : message);
    this.status = status;
    this.detail = detail;
  }
}
export interface Options {
  method?: string;
  query?: Query;
  body?: object;
  upload?: Blob;
  /** Resolve with the file itself instead of JSON */
  download?: boolean;
  signal?: AbortSignal;
  wrap?: string;
  allowFailure?: boolean;
}
export type DemoTransport = (path: string, options: Options) => unknown;
export const api = {
  // A previous session can still have an in-flight request after a workspace
  // switch. Even a late 401 must not lock the new editor.
  session: 0,
  token: "",
  bridgeToken: "",
  demo: undefined as DemoTransport | undefined,
  onUnauthorized: () => {},
  // Registered only while the optional world editor is in memory.
  worldDraft: undefined as {
    confirmSwitch(): boolean | Promise<boolean>;
    forget(): void;
    recovery(): HTMLElement | undefined;
  } | undefined,
  desk: undefined as import("./desk/app").DeskBridge | undefined,
  async request<T>(path: string, options: Options = {}): Promise<T> {
    const { method = "GET", query, body, upload, signal, wrap } = options;
    const session = this.session;
    signal?.throwIfAborted();
    let payload;
    if (this.demo) payload = this.demo(path, options);
    else {
      const response = await fetch(buildApiUrl(path, query), {
        method,
        signal,
        cache: "no-store",
        credentials: "same-origin",
        headers: {
          Accept: "application/json",
          ...(body && { "Content-Type": "application/json" }),
          ...(this.token && { Authorization: "Bearer " + this.token }),
          ...(this.bridgeToken && { "X-DMRun-Token": this.bridgeToken }),
        },
        body: upload ?? (body ? JSON.stringify(body) : undefined),
      });
      signal?.throwIfAborted();
      if (session !== api.session) throw new DOMException("Stale session", "AbortError");
      if (response.status === 401) this.onUnauthorized();
      if (options.download && response.ok) return await response.blob() as T;
      const raw = await response.text();
      signal?.throwIfAborted();
      if (session !== api.session) throw new DOMException("Stale session", "AbortError");
      try {
        payload = raw ? JSON.parse(raw) : {};
      } catch {
        throw new HttpError(response.status, response.ok ? t("error") : "HTTP " + response.status);
      }
      if (!response.ok || (payload?.ok === false && !options.allowFailure)) {
        const errCode = String(payload?.error ?? payload?.message ?? "HTTP " + response.status);
        const detail = typeof payload?.detail === "string" && payload.detail.trim()
          ? payload.detail.trim()
          : undefined;
        throw new HttpError(response.status, errCode, detail);
      }
    }
    const data = payload?.data ?? payload;
    return (wrap && data && typeof data === "object" && wrap in data ? data[wrap] : data) as T;
  },
};
