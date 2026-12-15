import {
  api,
  area,
  badge,
  btn,
  copy,
  el,
  field,
  grid,
  imports,
  mono,
  muted,
  panel,
  poll,
  row,
  run,
  select,
  stack,
  t,
  toast,
} from "../tools-host";
import type { Context } from "../context";
import type { Hot, LocalReplay, Profile, RecoveryReport, Repro, Verification } from "../types";
import { blackbox, phaseChart, roundError } from "./blackbox";
import { byteSize, replayBadge, replaySummary } from "../replays";
import { computeLineDiff } from "../pixel-core";
import { snippets } from "../samples";

function profileReport(p: Profile) {
  const { total, bar, labels } = phaseChart(p.phases_ms);
  const ticks = typeof p.ticks === "object" ? p.ticks.count : p.ticks;
  const report = stack(mono((ticks ?? 0) + " ticks · " + total.toFixed(2) + " ms"), bar, labels);
  for (
    const [key, items] of [["top_procs", p.top_procs], ["top_natives", p.top_natives]] as const
  ) {
    report.append(el("h4", "mono", t(key)));
    for (const r of [...(items ?? [])].sort((a, b) => b.share_pct - a.share_pct)) {
      const line = el("i");
      line.style.width = Math.max(0, Math.min(100, r.share_pct)) + "%";
      report.append(
        el(
          "div",
          "flame",
          line,
          row(
            mono(r.name),
            muted(
              t("calls", { n: r.calls }) + " · " + (r.self_ms ?? r.total_ms) + " ms · " +
                r.share_pct + "%",
            ),
          ),
        ),
      );
    }
  }
  return report;
}
type WireRepro = Repro & {
  match?: boolean;
  dmrun_log?: string;
  byond_log?: string;
  dmrun_stderr?: string;
  byond_stderr?: string;
  diff_lines?: string[];
};
function lab(signal: AbortSignal) {
  const preset = select(Object.keys(snippets)),
    editor = area(snippets.arithmetic),
    result = stack();
  preset.onchange = () => {
    editor.value = snippets[preset.value as keyof typeof snippets];
  };
  async function compare() {
    const r = await api.request<WireRepro>("dev/repro", {
      method: "POST",
      body: { code: editor.value, vs_byond: true, ticks: 2 },
      wrap: "result",
      allowFailure: true,
      signal,
    });
    const a = r.dmrun_stdout ?? r.dmrun_log ?? "", b = r.byond_stdout ?? r.byond_log ?? "";
    const diff = computeLineDiff(a, b);
    const side = (key: string, ms: number, skip: string) =>
      stack(
        row(mono(key), muted((ms ?? "—") + " ms")),
        el(
          "pre",
          "diff",
          ...diff.filter((l) => l.kind !== skip).map((l) => el("div", l.kind, l.text || " ")),
        ),
      );
    const match = r.matched ?? r.match;
    result.replaceChildren(
      badge(
        t(r.byond_available === false ? "missing" : match ? "matched" : "mismatch"),
        match ? "ok" : "bad",
      ),
      grid(side("DMRun", r.dmrun_ms, "add"), side("BYOND 516", r.byond_ms, "remove")),
    );
    for (const msg of [r.error, r.dmrun_stderr, r.byond_stderr]) {
      if (msg) result.append(el("pre", "diagnostic", msg));
    }
  }
  if (api.demo) run(compare);
  return panel(
    "lab",
    field("preset", preset),
    field("code", editor),
    btn("compare", compare, "primary"),
    result,
  );
}
async function toolchain(root: HTMLElement, signal: AbortSignal) {
  const tools = await api.request<
    Record<string, { available?: boolean; path?: string; version?: string } | string[]>
  >("dev/toolchain", { signal, wrap: "toolchain" });
  for (
    const [label, key] of [
      ["dmrun-lsp", "dmrun_lsp"],
      ["dmrun-dap", "dmrun_dap"],
      ["dmrun-pack", "dmrun_pack"],
      ["./dm", "dm_cli"],
      ["BYOND 516", "byond"],
    ]
  ) {
    const data = tools[key] ?? tools[label],
      ok = Array.isArray(data) ? data.length > 0 : data?.available;
    const b = badge(t(ok ? "detected" : "missing"), ok ? "ok" : "");
    const line = row(mono(label), b);
    root.append(line);
    line.title = Array.isArray(data) ? data.join("\n") : data?.path ?? data?.version ?? "";
  }
}
function replayPanel(signal: AbortSignal, path: string, target?: string) {
  const list = el("div", "replay-list"), report = stack();
  report.setAttribute("role", "status");
  const recover = btn("recoverPartial", async () => {
    report.replaceChildren(muted(t("loading")));
    try {
      // The managed server owns the recording directory and skips active writers.
      const result = await api.request<RecoveryReport>(path + "/replay/recover", { method: "POST", signal });
      const { recovered, skipped, errors } = result;
      report.replaceChildren(
        badge(t("recoveryResult", { n: recovered.length, skip: skipped, errors: errors.length }),
          errors.length || skipped ? "amber" : "ok"),
        ...recovered.map(r => row(mono(r.name), r.incomplete &&
          muted(t("lostTail", { size: byteSize(r.discarded_tail_bytes) })))),
        ...errors.map(r => el("span", "bad mono", r.name + " · " + r.error)),
      );
      await refresh();
    } catch (e) {
      if (!signal.aborted) report.replaceChildren(el("span", "bad", roundError(e)));
    }
  }, "primary");
  const recovery = target ? row(recover, muted(t("recoverTarget", { name: target }))) :
    muted(t("recoverOffline"));
  recovery.hidden = true;
  function render(item: LocalReplay) {
    const visual = item.kind === "visual";
    const details = [visual ? replaySummary(item) : byteSize(item.size_bytes)];
    if (item.markers_count != null) {
      details.push(t(item.markers_count === 1 ? "oneMarker" : "markers", { n: item.markers_count }));
    }
    const [label, tone] = replayBadge(item);
    const summary = row(badge(label, tone), mono(item.path), muted(details.join(" · ")));
    const output = stack();
    output.setAttribute("role", "status");
    if (item.error) output.append(muted(item.error));
    if (!visual) {
      summary.append(btn("verifyReplay", async () => {
        output.replaceChildren(badge(t("verifyingReplay"), "amber"));
        try {
          const result = await api.request<Verification>("dev/replays/verify", {
            method: "POST", body: { path: item.path }, signal, allowFailure: true,
          });
          const state = result.timed_out ? "verifyTimeout" : result.passed ? "verifyPass" : "verifyFail";
          output.replaceChildren(row(badge(t(state), result.passed ? "ok" : "bad"),
            mono(result.elapsed_ms + " ms · " + t("exitCode", { n: result.exit_code }))));
          const text = [result.stdout, result.stderr].filter(Boolean).join("\n");
          if (text) output.append(el("pre", "", text));
        } catch (e) {
          if (!signal.aborted) output.replaceChildren(el("span", "bad", String(e)));
        }
      }));
    }
    return el("div", "detail", summary, output);
  }
  let version = 0;
  async function refresh() {
    const request = ++version;
    recovery.hidden = true;
    list.replaceChildren(muted(t("loading")));
    try {
      const items = await api.request<LocalReplay[]>("dev/replays", { signal, wrap: "replays" });
      if (request !== version) return;
      recovery.hidden = !items.some(item => item.status === "partial");
      list.replaceChildren(...items.map(render));
      if (!items.length) list.append(muted(t("none")));
    } catch (e) {
      if (!signal.aborted && request === version) list.replaceChildren(muted(String(e)));
    }
  }
  run(refresh);
  return panel("replays", recovery, report, list, btn("refresh", refresh));
}
export function developer(ctx: Context) {
  const { signal } = ctx, target = select(ctx.instances.map((i) => [i.id, i.name]), ctx.selected);
  target.onchange = () => ctx.navigate("developer", target.value);
  if (ctx.embedded) ctx.root.append(row(field("selectInstance", target)));
  else ctx.root.append(row(el("h1", "", t("developer")), field("selectInstance", target)));
  const columns = el("div", "dev-grid"), tools = stack();
  const path = "instances/" + encodeURIComponent(ctx.selected);
  ctx.root.append(columns);
  if (!ctx.selected) columns.append(panel("newInstance", muted(t("emptyFleet")), imports(ctx)));
  else {
    const query = { instance: ctx.selected, instance_id: ctx.selected },
      body = { instance_id: ctx.selected };
    const hot = stack(), prof = stack(), status = badge(t("waiting"));
    let updating = false;
    async function refreshHot() {
      const h = await api.request<Hot>("dev/hot-reload", { signal, query, wrap: "status" });
      const metrics = el("div", "stat-grid");
      for (
        const k of [
          "watched_files",
          "reload_count",
          "failed_reload_count",
          "rsc_rev",
          "skin_rev",
          "client_rev",
          "last_reload_ms",
          "total_procs_reloaded",
          "total_assets_reloaded",
        ] as const
      ) {
        metrics.append(el("div", "stat", muted(t(k)), mono(h[k])));
      }
      hot.replaceChildren(
        row(
          badge(t(h.enabled ? "enabled" : "disabled"), "ok"),
          muted(t("watch") + " · " + t(h.watch ? "enabled" : "disabled")),
        ),
        metrics,
      );
      for (
        const [key, values] of [["changes", h.last_changed_files], ["procs", h.recompiled_procs], [
          "errors",
          h.errors,
        ]] as const
      ) {
        hot.append(
          el(
            "div",
            "detail",
            muted(t(key)),
            el(
              "pre",
              "",
              values?.length
                ? values.map((v) => typeof v === "string" ? v : JSON.stringify(v)).join("\n")
                : t("none"),
            ),
          ),
        );
      }
    }
    async function statusPoll() {
      const s = await api.request<Profile>("dev/profile/status", { signal, query, wrap: "status" });
      status.textContent = t(s.active ? "sampling" : "idle");
      if (s.phases_ms && !prof.childElementCount) prof.append(profileReport(s));
    }
    const stop = (format: string) =>
      api.request<Profile & { traceEvents?: unknown[] }>("dev/profile/stop", {
        method: "POST",
        query: { format },
        body,
        signal,
        wrap: format === "json" ? "summary" : "trace",
      });
    columns.append(
      panel(
        "hot",
        hot,
        btn("reload", async () => {
          await api.request("dev/hot-reload", { method: "POST", body, signal });
          await refreshHot();
          toast(t("reload") + " · " + t("done"));
        }, "primary"),
      ),
      panel(
        "profile",
        status,
        row(
          btn("sample", async () => {
            await api.request("dev/profile/start", {
              method: "POST",
              body: { ...body, max_ticks: 600, max_seconds: 60 },
              signal,
            });
            await statusPoll();
          }),
          btn("analyze", async () => {
            const p = await stop("json");
            prof.replaceChildren(profileReport(p));
            await statusPoll();
          }),
          btn("trace", async () => {
            const trace = await stop("chrome");
            const url = URL.createObjectURL(
              new Blob([JSON.stringify(trace)], { type: "application/json" }),
            );
            const a = el("a");
            a.href = url;
            a.download = "dmrun-trace.json";
            a.click();
            setTimeout(() => URL.revokeObjectURL(url), 1000);
            await statusPoll();
          }),
        ),
        prof,
      ),
    );
    async function update() {
      if (updating) return;
      updating = true;
      try {
        const results = await Promise.allSettled([refreshHot(), statusPoll()]);
        if (!signal.aborted && results[0].status === "rejected") {
          hot.replaceChildren(muted(String(results[0].reason)));
        }
        if (!signal.aborted && results[1].status === "rejected") status.textContent = t("missing");
      } finally {
        updating = false;
      }
    }
    run(update);
    poll(signal, 5000, update);
  }
  const running = ctx.instances.find(i => i.id === ctx.selected && i.runtime.state === "running");
  if (running) columns.append(blackbox(path, signal));
  columns.append(
    replayPanel(signal, path, running?.name),
    lab(signal),
    panel(
      "tools",
      tools,
      btn("vscode", () =>
        copy(JSON.stringify(
          {
            "dmrun.studioUrl": location.protocol === "file:"
              ? "http://127.0.0.1:8400"
              : location.origin,
            "dmrun.lspPath": "dmrun-lsp",
            "dmrun.defines": ["CBT"],
          },
          null,
          2,
        ))),
    ),
  );
  run(() => toolchain(tools, signal));
}
