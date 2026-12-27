import type { Context } from "../context";
import { action, badge, el, poll, run, scoped, select, t } from "../tools-host";
import type { Hot, Instance } from "../types";
import { incidentsPart } from "../views/blackbox";
import { copyEditorSettings, loadToolchain, profileReport, replaysPart, roundTools } from "../views/developer";
import { deskButton, deskIcon } from "./buttons";
import { bar } from "./page-frame";

export function developerPage(ctx: Context) {
  const { signal, root } = ctx, path = "instances/" + encodeURIComponent(ctx.selected);
  const lamp = el("span", "dk-lamp"), line = el("p", "dk-srv-line"), tools = el("p", "dk-dev-tools");
  const parts = el("div", "dk-dev-parts");
  let shown: boolean | undefined, life = scoped(signal);

  root.classList.add("dk-srv");
  root.append(el("div", "dk-srv-main",
    el("header", "dk-srv-head", lamp, el("h1", "dk-cut", t("dk_developer")), servers(), line),
    el("div", "dk-srv-bar dk-dev-bar", el("b", "", t("pg_tools")), tools, deskButton("copy", t("pg_vscode"), () => run(copyEditorSettings))),
    parts));
  draw(ctx.instances.find((item) => item.id === ctx.selected));
  run(listTools);
  poll(signal, 5000, async () => {
    const items = await ctx.sampleFleet();
    if (items) draw(items.find((item) => item.id === ctx.selected));
  });

  function servers() {
    if (ctx.instances.length < 2) return ctx.instances[0] && el("b", "dk-cut", ctx.instances[0].name);
    const pick = select(ctx.instances.map((item) => [item.id, item.name] as const), ctx.selected);
    pick.onchange = () => ctx.navigate("developer", pick.value);
    return pick;
  }

  // A round that starts or ends gets fresh parts, everything in them belongs to it
  function draw(instance?: Instance) {
    const running = instance?.runtime.state === "running";
    lamp.className = "dk-lamp " + (running ? "ok" : "off");
    line.textContent = instance ? t(instance.runtime.state) : t("srv_none");
    if (shown === running) return;
    shown = running;
    life.abort();
    life = scoped(signal);
    parts.replaceChildren(...(running ? round(life.signal) : [closed("hot"), closed("srv_tab_profiler"), closed("srv_tab_incidents")]),
      recordings(running ? instance.name : undefined, life.signal));
  }

  function round(life: AbortSignal) {
    const state = badge(t("waiting")), sampling = badge(t("waiting"));
    const hot = el("div", "dk-dev-body"), report = el("div", "dk-dev-body", el("p", "dk-note", t("pg_noProfile")));
    let measured = false;
    const { reload, sample, analyze, trace } = roundTools(ctx.selected, life, {
      hot(status) {
        if (typeof status === "string") return hot.replaceChildren(el("p", "dk-note", status));
        state.className = "badge " + (status.enabled ? "ok" : "");
        state.textContent = t(!status.enabled ? "pg_hotOff" : status.watch ? "pg_hotWatch" : "pg_hotOn");
        hot.replaceChildren(...hotReport(status));
      },
      sampling(active) {
        sampling.className = "badge " + (active ? "amber" : "");
        sampling.textContent = t(active === undefined ? "missing" : active ? "sampling" : "idle");
      },
      profile(data, fresh) {
        if (measured && !fresh) return;
        measured = true;
        report.replaceChildren(profileReport(data));
      },
    });
    const incidents = incidentsPart(path, life);
    return [
      el("section", "dk-srv-col", bar(t("hot"), state, action(t("reload"), reload, "dk-btn primary")), hot),
      el("section", "dk-srv-col", bar(t("srv_tab_profiler"), sampling, action(t("sample"), sample, "dk-btn"),
        action(t("pg_analyze"), analyze, "dk-btn"), action(t("pg_trace"), trace, "dk-btn")), report),
      el("section", "dk-srv-col", bar(t("srv_tab_incidents"), ctx.can("capture_incidents") && incidents.capture, again(incidents.refresh)),
        el("div", "dk-dev-body", incidents.list, incidents.details)),
    ];
  }

  function recordings(name: string | undefined, life: AbortSignal) {
    const { refresh, recovery, report, list } = replaysPart(life, path, name);
    return el("section", "dk-srv-col", bar(t("srv_tab_recordings"), again(refresh)), el("div", "dk-dev-body", recovery, report, list));
  }

  async function listTools() {
    tools.replaceChildren(...(await loadToolchain(signal)).map(({ label, ok, detail }) => {
      const item = el("span", ok ? "" : "dk-note", el("i", "dk-lamp " + (ok ? "ok" : "off")), label, !ok && " " + t("pg_notFound"));
      item.title = detail;
      return item;
    }));
  }
}

function hotReport(status: Hot) {
  const numbers = (["watched_files", "reload_count", "failed_reload_count", "last_reload_ms", "total_procs_reloaded", "total_assets_reloaded"] as const)
    .map((key) => el("div", key === "failed_reload_count" && status[key] ? "bad" : "", el("span", "", t("pg_" + key)),
      el("b", "", key === "last_reload_ms" ? t("srv_ms", { n: Number(status[key] ?? 0) }) : String(status[key] ?? 0))));
  const lists = ([["errors", status.errors], ["changes", status.last_changed_files], ["procs", status.recompiled_procs]] as const)
    .filter(([, values]) => values?.length)
    .map(([key, values]) => el("div", "dk-dev-list" + (key === "errors" ? " bad" : ""), el("h4", "", t("pg_" + key)),
      ...values!.map((value) => el("div", "mono", typeof value === "string" ? value : JSON.stringify(value)))));
  return [el("div", "dk-dev-numbers", ...numbers), ...lists];
}

function closed(title: string) {
  return el("section", "dk-srv-col", bar(t(title)), el("p", "dk-empty", t("srv_off")));
}

function again(refresh: () => unknown) {
  return deskIcon("refresh", t("refresh"), () => run(refresh), 14);
}
