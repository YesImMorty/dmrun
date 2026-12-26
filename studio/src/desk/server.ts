import type { Context } from "../context";
import { blockedKey, clock as clockIn, nextPull, serverStatus, type ServerStatus } from "../server-state";
import { action, el, host, muted, poll, run, t } from "../tools-host";
import { roundOrder } from "../views/live-ops";
import type { Hot, Instance, RoundWindow } from "../types";
import { icon } from "./icons";
import type { Layout } from "./layout";
import { type MenuItem, openMenu, toggles } from "./menu";
import { locked, mainChoice, type PowerChoice, powerChoices, serverTone } from "./server-choice";
import { settingsDock } from "./server-dock";
import { serverPanes } from "./server-panes";
import { hasDock, type ServerEdits } from "./server-settings";

export interface ServerDesk {
  readonly layout: Layout;
  saveLayout(change: Partial<Layout>): void;
  edits(id: string): ServerEdits;
  changed(): void;
  editLive(id: string): void;
  sampled(items: Instance[] | undefined, note: string): void;
}

const POWER_ICONS: Record<PowerChoice, string> = {
  start: "play", restart: "refresh", stop: "power", prepare: "download", cancel: "close", armUpgrade: "upload", reboot: "rotate", remove: "trash",
};
const clock = (ms?: number) => clockIn(document.documentElement.lang, ms);
const MAIN_ICONS = { sync: "refresh", start: "play", deploy: "upload", cancel: "close" };

export function serverPage(outer: Context, desk: ServerDesk) {
  const { signal, can } = outer, { serverCommands, gameLink, removeServer } = host.services;
  const instance = outer.instances.find((item) => item.id === outer.selected);
  if (!instance) return noServers(outer);
  const ctx: Context = { ...outer, refresh };
  const { id } = instance, path = "instances/" + encodeURIComponent(id);
  let current: Instance | undefined = instance, status: ServerStatus = serverStatus(instance, can);
  let asked = 0, hot: Hot | undefined;
  const commands = serverCommands(ctx, id, path, (suffix) =>
    !current ? "noProbe" : (status.switching || status.review && suffix !== "start") && "interrupted");

  const lamp = el("span", "dk-lamp"), name = el("h1", "dk-cut"), line = el("p", "dk-srv-line");
  const main = el("span", "dk-row"), game = gameLink(ctx, instance, "button dk-btn", icon("external", 14), t("game"));
  const live = el("button", "dk-btn", icon("map", 14), el("span", "", t("lv_editLive")));
  live.type = "button";
  live.onclick = () => desk.editLive(id);
  const power = el("button", "dk-btn dk-power", icon("power", 16), icon("down", 12));
  power.type = "button";
  power.title = t("srv_power");
  power.setAttribute("aria-label", power.title);
  toggles(power, () => openMenu(power, powerItems(), { end: true, width: 260 }));
  const head = el("header", "dk-srv-head", lamp, name, line, el("span", "dk-row dk-srv-acts", live, game, main, power));
  const bar = el("div", "dk-srv-bar");
  bar.setAttribute("role", "status");
  const prewarm = small("prewarm", () => commands.command("prewarm"));
  const rollback = small("rollback", () => commands.ask("rollback", {},
    t(status.running ? "srv_rollbackLater" : "srv_rollbackNow", { commit: current?.runtime.previous_commit?.slice(0, 8) ?? "" })));
  const versions = el("div", "dk-srv-table"), metrics = el("div", "dk-srv-table"), tables = el("div", "dk-srv-tables", versions, metrics);
  const panes = serverPanes({ ctx, instance, path, edits: desk.edits(id), game: () => game.href, onHot });
  const dock = hasDock(can) ? settingsDock({ ctx, instance, path, desk, edits: desk.edits(id), sync: () => commands.command("git/sync") }) : undefined;
  outer.root.classList.add("dk-srv");
  outer.root.append(el("div", "dk-srv-main", head, bar, tables, panes.tabs, panes.body), ...(dock?.nodes ?? []));

  desk.edits(id).changed = () => {
    desk.changed();
    dock?.redraw();
    panes.filesChanged();
  };
  draw();
  desk.sampled(outer.instances, note());
  poll(signal, 3500, refresh);

  async function refresh() {
    const request = ++asked, items = await outer.sampleFleet();
    // Only the latest answer counts, an older one comes back empty
    if (signal.aborted || request !== asked) return;
    current = items?.find((item) => item.id === id);
    if (current) status = serverStatus(current, can);
    if (current || !items) draw();
    desk.sampled(items, note());
  }

  function note() {
    const time = current?.runtime.telemetry?.sampled_at_ms;
    return time ? t("srv_sampled", { time: clock(time) }) : "";
  }

  function draw() {
    const shown = current;
    lamp.className = "dk-lamp " + (shown ? serverTone(shown, status) : "lost");
    if (shown) name.textContent = name.title = shown.name;
    line.replaceChildren(...(shown ? headline(shown, status) : [t("outdated")]));
    const pick = shown && mainChoice(shown, status, can);
    if (main.dataset.pick !== (pick?.label ?? "")) {
      main.dataset.pick = pick?.label ?? "";
      main.replaceChildren(...(pick ? [mainButton(pick.action, pick.label)] : []));
    }
    game.hidden = !shown || !status.allowed.game;
    live.hidden = shown?.runtime.state !== "running" || !can("use_atelier") || !can("operate_instance") || !can("edit_vv");
    if (shown) game.href = gameLink(ctx, shown).href;
    power.hidden = !shown || !powerChoices(shown, status, can).length;
    tables.hidden = !shown;
    bar.replaceChildren(...notes(shown));
    bar.hidden = !bar.childNodes.length;
    if (shown) {
      drawVersions(shown);
      drawMetrics(shown);
    }
    panes.update(shown, status);
    dock?.update(shown, status, hot);
  }

  function mainButton(name: keyof typeof MAIN_ICONS, label: string) {
    const act = action("", () => {
      if (name === "sync") return dock ? dock.sync() : commands.command("git/sync");
      if (name === "deploy") return commands.command("deploy-round-end");
      if (name === "cancel") return commands.command("cancel-deploy");
      return status.review ? commands.ask("start") : commands.command("start");
    }, name === "cancel" ? "dk-btn" : "dk-btn primary");
    act.append(icon(MAIN_ICONS[name], 14), t(label));
    return act;
  }

  function powerItems(): MenuItem[] {
    const orders: Record<PowerChoice, () => unknown> = {
      start: () => commands.command("start"),
      restart: () => commands.ask("restart"),
      stop: () => commands.ask("stop"),
      prepare: () => commands.command("deploy", { mode: "manual" }),
      cancel: () => commands.command("cancel-deploy"),
      armUpgrade: roundOrder(path, signal, "armUpgrade"),
      reboot: roundOrder(path, signal, "reboot"),
      remove: () => removeServer(ctx, instance!.name, path),
    };
    const items = (current ? powerChoices(current, status, can) : []).map((key): MenuItem => ({
      label: t(key === "start" ? key : "srv_do_" + key), icon: POWER_ICONS[key], run: () => run(orders[key]),
    }));
    const at = items.length - 1;
    if (at > 0 && can("manage_instances") && !locked(status)) items.splice(at, 0, { line: true });
    return items;
  }

  function notes(shown?: Instance): (Node | string)[] {
    if (!shown) return [t("noProbe"), small("refresh", refresh)];
    if (status.review) return [t("reviewGuide")];
    if (!status.prepared) return [];
    return [t("preparedGuide"), ...(shown.no_cache ? [" ", t("noCacheNotice")] : [])];
  }

  function drawVersions(shown: Instance) {
    const { runtime: rt } = shown, d = rt.deployment, phase = d?.phase ?? "", reason = blockedKey(rt, status.fresh);
    const settled = ["", "active", "synced", "rolled_back", "cancelled"].includes(phase);
    const upcoming = phase !== "active" && (!!d?.candidate_commit || !settled);
    const state = el("span", "", phase && el("span", tone(phase, reason), t(phase === "waiting" ? "pendingDeploy" : phase)),
      reason && (phase ? ", " : ""), reason && el("span", status.fresh?.save_warnings ? "bad" : "", t(reason)));
    const success = d?.last_success_ms && (phase === "active" ? ", " : "") + (phase === "active" ? "" : t("lastOK") + " ") + clock(d.last_success_ms);
    const rows = [
      version("srv_next", d?.candidate_commit, d?.candidate_sha256, upcoming ? state : muted(t("srv_noNext")), "prewarm"),
      version("currentVer", rt.git_commit, d?.active_sha256,
        el("span", "", !upcoming && state, !upcoming && phase !== "active" && success && phase ? ", " : "", success)),
      version("previousVer", rt.previous_commit, d?.previous_sha256, "", "rollback"),
    ];
    if (!dock && rt.last_pull_at_ms) {
      const next = shown.auto_pull_interval_mins && nextPull(shown);
      rows.push(el("tr", "", el("th", "", t("lastPull")), cell(clock(rt.last_pull_at_ms) +
        (next ? `, ${lower(t("nextPull"))} ${clock(next)}` : ""), 3)));
    }
    fill(versions, ["srv_version", "srv_commit", "srv_state", ""], rows);
    place("prewarm", prewarm, status.allowed.prewarm);
    place("rollback", rollback, status.allowed.rollback && !!rt.previous_commit);
  }

  // The buttons outlive the table, or a running request would get its button back
  function place(name: string, button: HTMLElement, shown: boolean) {
    const spot = versions.querySelector(`[data-act="${name}"]`)!;
    button.hidden = !shown;
    if (button.parentElement !== spot) spot.append(button);
  }

  function drawMetrics(shown: Instance) {
    const round = status.fresh?.round;
    if (!round) return metrics.replaceChildren(el("p", "dk-empty", t(/stopped|crashed/.test(shown.runtime.state) ? "srv_off" : "srv_noMetrics")));
    const rows = (["fast_init", "first", "second", "steady"] as const).map((key) => window(key, round[key]));
    if (round.first_view_ms > 0) rows.push(el("tr", "", el("th", "", t("firstView")), el("td"), el("td"), cell(t("srv_ms", { n: Math.round(round.first_view_ms) })), el("td")));
    fill(metrics, ["roundHealth", "srv_ticks", "overBudget", "slowest", "srv_inputWait"], rows);
  }

  function onHot(next?: Hot) {
    hot = next;
    dock?.update(current, status, hot);
  }
}

function noServers(ctx: Context) {
  const { imports, createWithBrowse } = host.services;
  const box = el("div", "dk-srv-none", el("h1", "", t("srv_none")));
  if (ctx.can("manage_instances")) box.append(el("p", "", t("srv_noneHint")), imports({ ...ctx, create: (preset) => createWithBrowse(ctx, preset) }));
  ctx.root.classList.add("dk-srv");
  ctx.root.append(box);
}

function headline({ runtime: rt, ...instance }: Instance, { fresh, review, running }: ServerStatus): (Node | string)[] {
  const parts: (Node | string)[] = [];
  if (review) parts.push(t("interrupted"));
  else if (rt.state === "running" && rt.started_at_ms) parts.push(t("srv_since", { time: clock(rt.started_at_ms) }));
  else parts.push(t(rt.state));
  if (instance.external_managed) parts.push(t("srv_external", { unit: instance.systemd_unit || "systemd" }));
  if (fresh) {
    parts.push(t("srv_players", { n: fresh.players }));
    if (Number.isFinite(fresh.tick_lag_ms)) parts.push(t("srv_target", { n: +fresh.tick_lag_ms.toFixed(1) }));
    if (fresh.save_warnings) parts.push(el("span", "bad", `${lower(t("saveWarnings"))}: ${fresh.save_warnings}`));
    if (fresh.runtime_errors) parts.push(el("span", "amber", `${lower(t("errorsSinceBoot"))}: ${fresh.runtime_errors}`));
  } else if (running && rt.state === "running" && !review) parts.push(el("span", "amber", lower(t("outdated"))));
  return parts.flatMap((part, i) => i ? [", ", part] : [part]);
}

const lower = (text: string) => text.charAt(0).toLowerCase() + text.slice(1);

const tone = (phase: string, reason?: string) =>
  /failed|interrupted/.test(phase) ? "bad" : reason ? "amber" : phase === "active" ? "ok" : "";

function version(label: string, commit: string | undefined, sha: string | undefined, state: Node | string, act = "") {
  const code = el("td", "mono", commit?.slice(0, 8) ?? "");
  code.title = [commit, sha && "SHA-256: " + sha].filter(Boolean).join("\n");
  const spot = el("td", "dk-srv-act");
  if (act) spot.dataset.act = act;
  return el("tr", "", el("th", "", t(label)), code, el("td", "dk-srv-state", state), spot);
}

function window(key: string, data?: RoundWindow) {
  const known = !!data && data.ticks > 0 && [data.ticks, data.overruns, data.max_ms, data.input_wait_ms].every(Number.isFinite);
  const label = el("th", "", t(key === "first" || key === "second" ? "srv_" + key : key));
  if (!known) return el("tr", "", label, ...[0, 1, 2, 3].map(() => cell("-")));
  const over = cell(data.overruns);
  if (data.overruns) over.className = "amber";
  return el("tr", "", label, cell(data.ticks), over, cell(t("srv_ms", { n: data.max_ms.toFixed(1) })), cell(t("srv_ms", { n: data.input_wait_ms.toFixed(1) })));
}

function cell(value: string | number, span = 1) {
  const node = el("td", "", value);
  node.colSpan = span;
  return node;
}

const drawn = new WeakMap<HTMLElement, string>();
// A table that did not change stays as it is, so a selection in it is not lost
function fill(root: HTMLElement, heads: string[], rows: HTMLElement[]) {
  const table = el("table", "", el("thead", "", el("tr", "", ...heads.map((key) => el("th", "", key && t(key))))), el("tbody", "", ...rows));
  if (drawn.get(root) === table.outerHTML && root.firstElementChild?.tagName === "TABLE") return;
  drawn.set(root, table.outerHTML);
  root.replaceChildren(table);
}

function small(key: string, act: () => unknown) {
  return action(t(key), act, "dk-btn");
}
