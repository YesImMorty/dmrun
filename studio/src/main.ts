import { api, HttpError, withBridgeToken } from "./api";
import { demoTransport } from "./demo";
import type { Info, Instance } from "./types";
import { type AtelierTool, type Context, presets, type View } from "./context";
import { LOCALE_NAMES, LOCALES, language, normalizeLanguage, setLanguage, t, type Locale } from "./i18n";
import {
  action,
  badge,
  btn,
  el,
  field,
  form,
  grid,
  iconButton,
  input,
  modal,
  muted,
  numeric,
  row,
  run,
  select,
  stack,
  toast,
} from "./ui";
import { overview } from "./views/overview";
import { operator } from "./views/operator";
import { developer } from "./views/developer";
import { atelier } from "./views/atelier";

function preference(key: string, value?: string) {
  try {
    if (value !== undefined) localStorage.setItem("dmrun_studio_" + key, value);
    return localStorage.getItem("dmrun_studio_" + key);
  } catch {
    return null;
  }
}
const url = new URL(location.href), q = url.searchParams, rootEl = document.documentElement;
const embedded = /^(1|true)$/.test(q.get("embed") ?? "");
if (embedded) rootEl.dataset.embed = "1";
const readCookie = (n: string) => new RegExp(`(?:^|;\\s*)${n}=([^;]+)`).exec(document.cookie)?.[1];
api.bridgeToken =
  document.querySelector<HTMLMetaElement>('meta[name="dmrun-bridge-token"]')?.content.trim() ||
  q.get("dmrun_tok")?.trim() ||
  decodeURIComponent((location.port && readCookie("dmrun_tok_" + location.port)) || readCookie("dmrun_tok") || "");
api.token = q.get("token") ?? preference("token") ?? "";
const views = { overview, operator, developer, atelier };
const parseTool = (r?: string | null) =>
  /^(?:atelier-)?(dmi|gags|dmm)$/i.exec(r?.trim() ?? "")?.[1].toLowerCase() as AtelierTool | undefined;
const parseView = (r?: string | null): View | undefined => {
  const s = (r ?? "").trim().toLowerCase().replace(/^#/, "");
  return parseTool(s) || s.startsWith("atelier")
    ? "atelier"
    : s === "dev"
    ? "developer"
    : Object.hasOwn(views, s)
    ? s as View
    : undefined;
};
type ThemeMode = "system" | "light" | "dark";
const parseLang = (r?: string | null): Locale | undefined =>
  r && /^(?:zh|en|ja|jp|ko|kr|ru|es)/i.test(r.trim()) ? normalizeLanguage(r) : undefined;
const parseTheme = (r?: string | null): ThemeMode | undefined =>
  r === "light" || r === "dark" || r === "system" ? r : undefined;
const personaView = parseView(q.get("persona"));
let activeAtelierTool = parseTool(q.get("tool")) ?? parseTool(q.get("persona"));
if (q.has("token") || q.has("dmrun_tok")) {
  if (q.has("token")) preference("token", api.token);
  q.delete("token");
  q.delete("dmrun_tok");
  try {
    history.replaceState(history.state, "", url);
  } catch {
    location.replace(url.href);
  }
}
setLanguage(parseLang(q.get("lang")) ?? parseLang(preference("lang")) ?? "zh-Hans");
let themeMode: ThemeMode = parseTheme(q.get("theme")) ?? parseTheme(preference("theme")) ?? "dark";
const mqLight = typeof matchMedia === "function" ? matchMedia("(prefers-color-scheme: light)") : null;
const applyTheme = () => {
  const eff = themeMode === "system" ? (mqLight?.matches ? "light" : "dark") : themeMode;
  rootEl.dataset.theme = rootEl.style.colorScheme = eff;
};
applyTheme();
mqLight?.addEventListener?.("change", () => {
  if (themeMode === "system") {
    applyTheme();
    shell();
  }
});
const route = (): View => {
  const name = location.hash.slice(1);
  return Object.hasOwn(views, name) ? name as View : (personaView ?? "overview");
};
let view = route(),
  selected = "",
  info: Info = {},
  instances: Instance[] = [],
  life = new AbortController();
let status = "connecting", bannerVisible = true, authDialog: HTMLDialogElement | undefined;
const header = el("header", "topbar"),
  banner = el("aside", "demo-banner"),
  main = el("main", "main"),
  toasts = el("div", "toasts");
toasts.id = "toasts";
document.querySelector("#studio")!.append(header, banner, main, toasts);
function shell() {
  rootEl.lang = language;
  header.hidden = embedded;
  if (!embedded) {
    const mark = el("img");
    mark.src = withBridgeToken("./assets/dmrun-studio-mark.svg");
    mark.alt = "";
    const brand = action("", () => navigate("overview"), "brand");
    brand.append(mark, t("brand"));
    const nav = el("nav", "tabs");
    nav.setAttribute("aria-label", t("nav"));
    for (const v of Object.keys(views) as View[]) {
      const tab = btn(v, () => navigate(v), v === view ? "active" : "");
      if (v === view) tab.setAttribute("aria-current", "page");
      nav.append(tab);
    }
    const langSel = select(LOCALES.map((c) => [c, LOCALE_NAMES[c]] as const), language);
    langSel.className = "utility";
    langSel.style.cssText = "width:auto;padding:3px 6px";
    langSel.title = t("language");
    langSel.setAttribute("aria-label", t("language"));
    langSel.onchange = () => {
      setLanguage(langSel.value as Locale);
      preference("lang", language);
      render();
    };
    const theme = iconButton(
      themeMode === "system" ? "◐" : rootEl.dataset.theme === "dark" ? "☀" : "☾",
      "theme",
      () => {
        themeMode = themeMode === "dark" ? "light" : themeMode === "light" ? "system" : "dark";
        preference("theme", themeMode);
        applyTheme();
        shell();
      },
    );
    const lock = btn(api.token ? "unlocked" : "lock", unlock, "utility");
    lock.prepend(lockIcon());
    header.replaceChildren(
      brand,
      nav,
      el(
        "div",
        "utilities",
        badge(t(status), status === "online" ? "ok" : "amber"),
        lock,
        langSel,
        theme,
      ),
    );
  }
  banner.hidden = !api.demo || !bannerVisible;
  banner.replaceChildren(
    el("span", "", t("banner")),
    iconButton("×", "close", () => {
      bannerVisible = false;
      banner.hidden = true;
    }),
  );
}
function lockIcon() {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 16 16");
  svg.setAttribute("width", "14");
  svg.setAttribute("aria-hidden", "true");
  const p = document.createElementNS(svg.namespaceURI, "path");
  p.setAttribute("d", "M4.5 7V5a3.5 3.5 0 017 0v2M3 7h10v7H3z");
  p.setAttribute("fill", "none");
  p.setAttribute("stroke", "currentColor");
  svg.append(p);
  return svg;
}
let listVersion = 0;
async function list() {
  const version = ++listVersion,
    next = await api.request<Instance[]>("instances", { wrap: "instances" });
  if (!Array.isArray(next)) throw Error(t("error"));
  if (version !== listVersion) return;
  instances = next;
  if (!next.some((i) => i.id === selected)) selected = next[0]?.id ?? "";
}
async function refresh() {
  await list();
  render();
}
function navigate(v: View, id?: string) {
  if (id) selected = id;
  view = v;
  if (location.hash !== "#" + v) {
    try {
      history.pushState(null, "", "#" + v);
    } catch {
      location.hash = v;
    }
  }
  render();
  window.scrollTo(0, 0);
}
window.addEventListener("hashchange", () => {
  const target = route();
  if (view !== target) {
    view = target;
    render();
  }
});
if (embedded) {
  window.addEventListener("message", (ev) => {
    if (ev.source !== parent || ev.origin !== location.origin || ev.data?.type !== "dmrun-studio-sync") return;
    const m = ev.data;
    let redraw = false;
    const ntTheme = parseTheme(m.theme);
    if (ntTheme) {
      themeMode = ntTheme;
      applyTheme();
    }
    const nl = parseLang(m.lang), nt = parseTool(m.tool), nv = parseView(m.view);
    if (nl && nl !== language) { setLanguage(nl); redraw = true; }
    if (nt && nt !== activeAtelierTool) { activeAtelierTool = nt; redraw = true; }
    if (nv && nv !== view) { view = nv; redraw = true; }
    if (redraw) render();
  });
}
function render() {
  life.abort();
  life = new AbortController();
  shell();
  main.replaceChildren();
  if (status === "connecting") {
    main.append(muted(t("loading")));
    return;
  }
  if (status === "locked" || status === "offline") {
    main.append(
      stack(
        muted(t(status)),
        btn(status === "locked" ? "lock" : "refresh", status === "locked" ? unlock : boot),
      ),
    );
    return;
  }
  const root = el("div", "view " + view);
  main.append(root);
  const ctx: Context = {
    root,
    signal: life.signal,
    instances,
    info,
    selected,
    embedded,
    initialTool: activeAtelierTool,
    navigate,
    refresh,
    create,
  };
  run(() => views[view](ctx));
}
async function create(chosen?: string) {
  const preset = chosen ?? "nova";
  async function submit(
    name: string,
    repo_url: string,
    branch: string,
    dme_path: string,
    http_port: number,
  ) {
    const i = await api.request<Instance>("instances", {
      method: "POST",
      body: { name, repo_url, branch, dme_path, http_port, defines: ["CBT"], lenient: true },
      wrap: "instance",
    });
    await list();
    navigate("operator", i?.id);
    toast(t("done"));
  }
  const nextPort = Math.max(8379, ...instances.map((i) => i.http_port)) + 1;
  if (chosen && chosen !== "custom") {
    await submit(presets[chosen].name, presets[chosen].repo, "master", "tgstation.dme", nextPort);
    return;
  }
  const picker = select(Object.keys(presets), preset),
    name = input(),
    repo = input("", "url"),
    branch = input("master"),
    dme = input("tgstation.dme"),
    port = numeric(nextPort, 1, 65535);
  name.required =
    repo.required =
    branch.required =
    dme.required =
    port.required =
      true;
  const fill = () => {
    name.value = presets[picker.value].name;
    repo.value = presets[picker.value].repo;
  };
  picker.onchange = fill;
  fill();
  const dialog = modal(
    "newInstance",
    form("create", [
      field("preset", picker),
      grid(field("name", name), field("http_port", port)),
      field("repo_url", repo),
      grid(field("branch", branch), field("dme_path", dme)),
    ], async () => {
      await submit(
        name.value.trim(),
        repo.value.trim(),
        branch.value,
        dme.value,
        port.valueAsNumber,
      );
      dialog.close();
    }),
  );
}
function unlock() {
  if (authDialog?.open) return;
  const token = input(api.token, "password");
  token.autocomplete = "off";
  token.required = true;
  const dialog = modal(
    "unlockTitle",
    muted(t("tokenHint")),
    form("lock", [field("token", token)], async () => {
      const old = api.token;
      api.token = token.value.trim();
      try {
        if (!api.demo) await list();
      } catch (e) {
        api.token = old;
        throw e;
      }
      preference("token", api.token);
      dialog.close();
      await boot();
    }),
    btn("signout", async () => {
      api.token = "";
      preference("token", "");
      dialog.close();
      await boot();
    }, "text-btn"),
  );
  authDialog = dialog;
  token.focus();
}
api.onUnauthorized = () => {
  status = "locked";
  render();
  unlock();
};
async function boot() {
  status = "connecting";
  api.demo = undefined;
  render();
  try {
    if (location.protocol === "file:") throw new TypeError("file");
    let err: unknown;
    for (const path of ["studio/info", "health"]) {
      try {
        info = await api.request<Info>(path, { wrap: "info", signal: AbortSignal.timeout(5000) });
        err = undefined;
        break;
      } catch (e) {
        if (e instanceof HttpError && e.status === 401) throw e;
        err = e;
      }
    }
    if (err) throw err;
  } catch (e) {
    if (e instanceof HttpError && e.status === 401) return;
    api.demo = demoTransport;
    info = { mode: "demo" };
  }
  try {
    await list();
    status = api.demo ? "demo" : "online";
    render();
    if (embedded && parent !== window) {
      parent.postMessage({ type: "dmrun-studio-ready", status, view }, location.origin);
    }
  } catch (e) {
    if (e instanceof HttpError && e.status === 401) return;
    status = "offline";
    render();
    toast(t("error"), true);
  }
}
run(boot);
