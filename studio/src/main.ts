import { studioPath } from "./paths.ts";
import { api, HttpError, withBridgeToken } from "./api";
import type { Info, Instance } from "./types";
import { type AtelierTool, type Context, presets, type View } from "./context";
import { browserLanguage, LOCALE_NAMES, LOCALES, language, matchLanguage, setLanguage, t, type Locale } from "./i18n";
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
  installCustomSelectObserver,
  modal,
  muted,
  numeric,
  row,
  run,
  scoped,
  select,
  svg,
  toast,
} from "./ui";
import { overview } from "./views/overview";
import { operator } from "./views/operator";
import { recentSync } from "./views/server-actions";
import { loadTools, toolView } from "./load-tools";
import { loadDesk } from "./load-desk";
import type { DeskApp, DeskShell } from "./desk/app";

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
const views = {
  overview,
  operator,
  developer: toolView("developer"),
  atelier: toolView("atelier"),
  access: toolView("access"),
};
const parseTool = (r?: string | null) =>
  /^(?:atelier-)?(world|dmi|gags|dmm)$/i.exec(r?.trim() ?? "")?.[1].toLowerCase() as AtelierTool | undefined;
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
const parseLang = matchLanguage;
const parseTheme = (r?: string | null): ThemeMode | undefined =>
  r === "light" || r === "dark" || r === "system" ? r : undefined;
const personaView = parseView(q.get("persona"));
let activeAtelierTool = parseTool(q.get("tool")) ?? parseTool(q.get("persona"));
const initialInstanceHint = q.get("instance")?.trim() ?? "";
if (initialInstanceHint) {
  rootEl.dataset.pendingLiveInstance = initialInstanceHint;
}
if (q.has("token") || q.has("dmrun_tok") || q.has("instance")) {
  if (q.has("token")) preference("token", api.token);
  q.delete("token");
  q.delete("dmrun_tok");
  q.delete("instance");
  try {
    history.replaceState(history.state, "", url);
  } catch {
    location.replace(url.href);
  }
}
setLanguage(parseLang(q.get("lang")) ?? parseLang(preference("lang")) ?? browserLanguage() ?? "zh-Hans");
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
  selected = initialInstanceHint,
  info: Info = {},
  instances: Instance[] = [],
  life = new AbortController();
let lastNotifiedView = "";
let lastNotifiedTool = "";
function notifyParentViewChanged() {
  if (!embedded || parent === window) return;
  const curTool = view === "atelier" ? (activeAtelierTool ?? "world") : "";
  if (view === lastNotifiedView && curTool === lastNotifiedTool) return;
  lastNotifiedView = view;
  lastNotifiedTool = curTool;
  try {
    const targetOrigin = location.origin && location.origin !== "null" ? location.origin : "*";
    parent.postMessage(
      {
        type: "dmrun:studio-view-changed",
        view,
        ...(curTool ? { tool: curTool } : {}),
      },
      targetOrigin,
    );
  } catch {
    /* ignore postMessage failure */
  }
}
let status = "connecting", authDialog: HTMLDialogElement | undefined;
const header = el("header", "topbar"),
  banner = el("aside", "demo-banner"),
  main = el("main", "main"),
  toasts = el("div", "toasts");
toasts.id = "toasts";
toasts.setAttribute("aria-live", "polite");
document.querySelector("#studio")!.append(header, banner, main, toasts);
installCustomSelectObserver(document);
const can = (perm: string) =>
  !info.principal || info.principal.permissions.includes(perm);
const canView = (v: View) =>
  v === "access"
    ? can("manage_access") || can("view_audit")
    : v === "developer"
    ? can("use_developer")
    : v === "atelier"
    ? can("use_atelier")
    : true;
let desk: DeskShell | undefined;
const app: DeskApp = {
  banner, main, canView, unlock, preference, chooseLanguage, chooseTheme, styleField, create,
  state: () => ({ view, tool: activeAtelierTool, status, info, instances, selected, themeMode }),
  open(next, tool, id) {
    activeAtelierTool = tool ?? activeAtelierTool;
    navigate(next, id);
  },
};
function styleField() {
  const look = select([["default", t("styleDefault")], ["flat", t("styleFlat")]], desk ? "flat" : "default");
  look.onchange = () => run(async () => {
    const next = look.value === "flat";
    let current = true;
    try {
      current = await setFlat(next);
      if (current) choose("style", desk ? "flat" : "default");
    } finally {
      if (current) look.value = desk ? "flat" : "default";
    }
  });
  return field("look", look);
}
let wantFlat = false, flatSeq = 0;
async function setFlat(on: boolean): Promise<boolean> {
  const seq = ++flatSeq;
  wantFlat = on;
  const kit = on ? await loadDesk() : undefined;
  if (seq !== flatSeq || wantFlat !== on) return false;
  if (on !== !!desk) {
    if ((await desk?.leave()) === false) return true;
    if (seq !== flatSeq) return false;
    desk?.close();
    desk = kit?.open(app);
    render();
  }
  return true;
}
// A choice made here wins over the one of a shared link, also after a reload
function choose(key: "style" | "lang" | "theme", value: string) {
  preference(key, value);
  q.delete(key);
  url.hash = location.hash;
  try {
    history.replaceState(history.state, "", url);
  } catch { /* file pages keep their address */ }
}
function chooseLanguage(next: Locale) {
  setLanguage(next);
  choose("lang", language);
  handleLanguageChanged();
}
function chooseTheme(next: ThemeMode) {
  themeMode = next;
  choose("theme", themeMode);
  applyTheme();
  shell();
}
function shell() {
  rootEl.lang = language;
  desk?.sync();
  header.hidden = embedded;
  if (!embedded) {
    const mark = el("img");
    mark.src = withBridgeToken("./assets/dmrun-studio-mark.svg");
    mark.alt = "";
    const brand = action("", () => navigate("overview"), "brand");
    brand.append(mark, t("brand"));
    const nav = el("nav", "tabs");
    nav.setAttribute("aria-label", t("nav"));
    for (const v of (Object.keys(views) as View[]).filter(canView)) {
      const tab = btn(v, () => navigate(v), v === view ? "active" : "");
      if (v === view) tab.setAttribute("aria-current", "page");
      nav.append(tab);
    }
    const langSel = select(LOCALES.map((c) => [c, LOCALE_NAMES[c]] as const), language);
    langSel.className = "utility";
    langSel.style.cssText = "width:auto;padding:3px 6px";
    langSel.title = t("language");
    langSel.setAttribute("aria-label", langSel.title);
    langSel.setAttribute("aria-label", t("language"));
    langSel.onchange = () => chooseLanguage(langSel.value as Locale);
    const theme = iconButton(
      themeMode === "system" ? "◐" : rootEl.dataset.theme === "dark" ? "☀" : "☾",
      "theme",
      () => chooseTheme(themeMode === "dark" ? "light" : themeMode === "light" ? "system" : "dark"),
    );
    const lock = btn(api.token ? "unlocked" : "lock", unlock, "utility");
    lock.prepend(lockIcon());
    const roleChip = info.principal
      ? badge(t("role_" + info.principal.role), info.principal.role === "owner" || info.principal.role === "operator" ? "ok" : "amber")
      : "";
    header.replaceChildren(
      brand,
      nav,
      el(
        "div",
        "utilities",
        badge(t(status), status === "online" ? "ok" : "amber"),
        roleChip,
        lock,
        langSel,
        theme,
      ),
    );
  }
  // Embedded Studio has no header, so keep the sample-data warning visible; otherwise show staged Studio update notice.
  const su = !api.demo ? info.self_update : undefined;
  const pu = !api.demo ? info.platform_update : undefined;
  if (api.demo) {
    banner.hidden = false;
    banner.replaceChildren(t("banner"), location.protocol !== "file:" ? action(t("refresh") + " API", boot) : "");
  } else if (su?.staged_binary_pending) {
    banner.hidden = false;
    const triggerRestart = async () => {
      try {
        await api.request("studio/restart", { method: "POST", body: {} });
        toast(t("studioRestarting"), false);
        setTimeout(() => void boot(), 2200);
      } catch (e) {
        toast(String((e as Error)?.message ?? e), true);
      }
    };
    const isOwner = !info.principal || info.principal.permissions.includes("manage_access");
    banner.replaceChildren(
      t("studioUpdateReady"),
      isOwner ? action(t("studioRestartNow"), () => void triggerRestart()) : "",
    );
  } else if (pu?.configured && pu.update_available) {
    banner.hidden = false;
    const isOwner = !info.principal || info.principal.permissions.includes("manage_access");
    const triggerApply = async () => {
      try {
        await api.request("studio/platform-update/apply", {
          method: "POST",
          body: { target: "all", async: true },
        });
        toast(t("platformUpdateQueued"), false);
      } catch (e) {
        toast(String((e as Error)?.message ?? e), true);
      }
    };
    banner.replaceChildren(
      t("platformUpdateBanner"),
      isOwner && !pu.busy ? action(t("platformUpdateApplyAll"), () => void triggerApply()) : "",
    );
  } else {
    banner.hidden = true;
    banner.replaceChildren();
  }
}
function lockIcon() {
  return svg("svg", { viewBox: "0 0 16 16", width: "14", "aria-hidden": "true" },
    svg("path", { d: "M4.5 7V5a3.5 3.5 0 017 0v2M3 7h10v7H3z", fill: "none", stroke: "currentColor" }),
  );
}
let listVersion = 0;
async function list(parent?: AbortSignal) {
  const version = ++listVersion, request = parent ? scoped(parent) : new AbortController();
  const timer = setTimeout(() => request.abort(), 10000);
  try {
    const next = await api.request<Instance[]>("instances", { wrap: "instances", signal: request.signal });
    if (!Array.isArray(next)) throw Error(t("error"));
    if (version !== listVersion || parent?.aborted) return;
    instances = next;
    if (parent && status === "offline") {
      status = api.demo ? "demo" : "online";
      shell();
    }
    if (!next.some((i) => i.id === selected)) selected = next[0]?.id ?? "";
    return next;
  } catch (e) {
    if (!parent) throw e;
    // A failed overview sample must not leave a green badge and old player
    // counts. Navigation or a 401 already replaced this view.
    if (!parent.aborted && version === listVersion) {
      status = "offline";
      // Keep local edits in the operator view. Its controls are suspended
      // until this same list request succeeds again.
      if (view === "operator") shell();
      else render();
    }
  } finally {
    clearTimeout(timer);
    request.abort();
  }
}
async function refresh() {
  if (await list()) render();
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
    let langChanged = false;
    let navChanged = false;
    const ntTheme = parseTheme(m.theme);
    if (ntTheme) {
      themeMode = ntTheme;
      applyTheme();
    }
    const nl = parseLang(m.lang), nt = parseTool(m.tool), nv = parseView(m.view);
    const instHint = typeof m.instance === "string" ? m.instance.trim() : "";
    if (nl && nl !== language) { setLanguage(nl); langChanged = true; }
    if (nt && nt !== activeAtelierTool) { activeAtelierTool = nt; navChanged = true; }
    if (nv && nv !== view) {
      view = nv;
      if (location.hash !== "#" + nv) {
        try {
          history.replaceState(null, "", "#" + nv);
        } catch {
          /* ignore hash update failure */
        }
      }
      navChanged = true;
    }
    if (instHint) {
      selected = instHint;
      rootEl.dataset.pendingLiveInstance = instHint;
    }
    if (navChanged) render();
    else if (langChanged) handleLanguageChanged();
    if (instHint) {
      window.dispatchEvent(new CustomEvent("dmrun-studio-attach-instance", { detail: { instanceId: instHint } }));
    }
  });
}
function handleLanguageChanged() {
  // Preserve mounted World Builder state (loaded map, WebGL textures, camera, Live Mode)
  // when changing UI language instead of tearing down and reloading the map.
  if (desk ? desk.onMap : view === "atelier" && status !== "connecting" && status !== "locked" && status !== "offline" && main.querySelector(".wb2")) {
    shell();
    window.dispatchEvent(new CustomEvent("dmrun-studio-lang-changed", { detail: { language } }));
    return;
  }
  render();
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
      el("section", "hero",
        el("div", "hero-content",
          badge(t("brand"), "amber"),
          el("h1", "", t(status)),
          status === "locked" ? row(btn("lock", unlock, "primary"),
            view === "atelier" && activeAtelierTool === "world" && btn("demo", () => boot(true))) :
            row(btn("refresh", boot, "primary"), btn("demo", () => boot(true))),
        ),
      ),
    );
    return;
  }
  if (!canView(view)) view = "overview";
  notifyParentViewChanged();
  const page = desk?.page();
  if (page === null) return;
  const root = el("div", "view " + view);
  (page?.host ?? main).append(root);
  const ctx: Context = {
    root,
    signal: life.signal,
    instances,
    info,
    selected,
    embedded,
    initialTool: activeAtelierTool,
    can,
    navigate,
    refresh,
    sampleFleet: () => list(ctx.signal),
    create,
    ...page?.ctx,
  };
  run(() => (page?.view ?? views[view])(ctx));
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
    repo = input(),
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
        studioPath(repo.value),
        branch.value,
        studioPath(dme.value),
        port.valueAsNumber,
      );
      dialog.close();
    }),
  );
}
function forgetSession() {
  api.worldDraft?.forget();
  recentSync.clear();
  desk?.forget();
  try {
    sessionStorage.removeItem("dmrun-studio-live-edits");
  } catch {
    /* ignore storage errors */
  }
}
function unlock() {
  if (authDialog?.open) return;
  const token = input(api.token, "password");
  token.autocomplete = "off";
  token.required = true;
  const error = muted("");
  error.setAttribute("role", "alert");
  error.hidden = true;
  let probe: AbortController | undefined;
  token.addEventListener("input", () => {
    probe?.abort();
    error.hidden = true;
  });
  const dialog = modal(
    "unlockTitle",
    muted(t("tokenHint")),
    api.worldDraft?.recovery(),
    embedded ? undefined : styleField(),
    form("lock", [field("token", token), error], async () => {
      const next = token.value.trim();
      const session = api.session;
      error.hidden = true;
      if (location.protocol !== "file:") {
        // The editor, playtest and periodic requests keep using their current
        // credentials. A rejected candidate must not sign out that session.
        const candidate = { ...api, demo: undefined, token: next, onUnauthorized: () => {} };
        const check = probe = new AbortController();
        const timer = setTimeout(() => check.abort(new DOMException(t("error"), "TimeoutError")), 10000);
        const current = () => dialog.open && dialog === authDialog && api.session === session &&
          token.value.trim() === next && probe === check;
        try {
          const result = await candidate.request<Instance[]>("instances", {
            wrap: "instances", signal: check.signal,
          });
          if (!current() || check.signal.aborted) return;
          if (!Array.isArray(result)) throw Error(t("error"));
        } catch (e) {
          if (current() && (e as Error).name !== "AbortError") {
            error.textContent = (e as Error).message || t("error");
            error.hidden = false;
            token.focus();
          }
          return;
        } finally {
          clearTimeout(timer);
          probe = undefined;
        }
      }
      if (next !== api.token) {
        if ((await api.worldDraft?.confirmSwitch()) === false) return;
        if (!dialog.open || dialog !== authDialog || api.session !== session) return;
        forgetSession();
        api.token = next;
      } else if (status === "online" && view === "atelier") {
        // Rechecking the current token need not stop play or reset the viewport.
        dialog.close();
        return;
      }
      preference("token", api.token);
      dialog.close();
      await boot();
    }),
    btn("signout", async () => {
      const session = api.session;
      if ((await api.worldDraft?.confirmSwitch()) === false) return;
      if (!dialog.open || dialog !== authDialog || api.session !== session) return;
      forgetSession();
      api.token = "";
      preference("token", "");
      dialog.close();
      await boot();
    }, "text-btn"),
  );
  dialog.addEventListener("close", () => probe?.abort(), { once: true });
  authDialog = dialog;
  token.focus();
}
api.onUnauthorized = () => {
  status = "locked";
  instances = [];
  recentSync.clear();
  render();
  unlock();
};
async function boot(demo = location.protocol === "file:") {
  if (!!api.demo !== demo) {
    const session = api.session;
    if ((await api.worldDraft?.confirmSwitch()) === false) return;
    if (api.session !== session) return;
    forgetSession();
  }
  const session = ++api.session;
  listVersion++;
  status = "connecting";
  api.demo = undefined;
  instances = [];
  render();
  try {
    if (demo) {
      const tools = await loadTools();
      if (api.session !== session) return;
      api.demo = tools.demoTransport;
      info = { mode: "demo" };
    } else {
      for (const path of ["studio/info", "health"]) {
        try {
          const next = await api.request<Info>(path, { wrap: "info", signal: AbortSignal.timeout(5000) });
          if (api.session !== session) return;
          info = next;
          break;
        } catch (e) {
          if (api.session !== session) return;
          if (path === "health" || (e instanceof HttpError && e.status === 401)) throw e;
        }
      }
    }
    await list();
    if (api.session !== session) return;
    status = demo ? "demo" : "online";
  } catch (e) {
    if (api.session !== session) return;
    status = e instanceof HttpError && e.status === 401 ? "locked" : "offline";
    if (status === "locked") recentSync.clear();
  }
  render();
  if (embedded && parent !== window) {
    parent.postMessage(
      {
        type: "dmrun-studio-ready",
        status,
        view,
        ...(view === "atelier" ? { tool: activeAtelierTool ?? "world" } : {}),
      },
      location.origin,
    );
  }
}
run(async () => {
  if (!embedded && (q.get("style") || preference("style")) === "flat") await setFlat(true).catch((e) => toast(e.message, true));
  await boot();
});
