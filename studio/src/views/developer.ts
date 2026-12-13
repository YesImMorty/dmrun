import { api } from "../api";
import type { Context } from "../context";
import type { Hot, Profile, ProfileRow, Repro } from "../types";
import { t } from "../i18n";
import {
  area,
  badge,
  btn,
  copy,
  el,
  field,
  grid,
  mono,
  muted,
  panel,
  poll,
  row,
  run,
  select,
  stack,
  toast,
} from "../ui";
import { computeLineDiff } from "../pixel-core";
import { snippets } from "../samples";
import { imports } from "./overview";

function profileReport(p: Profile) {
  const phases = Object.entries(p.phases_ms ?? {}),
    total = phases.reduce((n, [, v]) => n + (typeof v === "number" ? v : v.total_ms), 0);
  const bar = el("div", "phase-bar"), labels = row();
  phases.forEach(([key, value], i) => {
    const ms = typeof value === "number" ? value : value.total_ms,
      part = el("i", "phase-" + i),
      label = key + " " + ms + " ms";
    part.style.flex = String(ms);
    part.title = label;
    bar.append(part);
    labels.append(el("span", "phase-label phase-" + i, label));
  });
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
      [".dmreplay", "replay_files"],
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
export function developer(ctx: Context) {
  const { signal } = ctx, target = select(ctx.instances.map((i) => [i.id, i.name]), ctx.selected);
  target.onchange = () => ctx.navigate("developer", target.value);
  if (ctx.embedded) ctx.root.append(row(field("selectInstance", target)));
  else ctx.root.append(row(el("h1", "", t("developer")), field("selectInstance", target)));
  const columns = el("div", "dev-grid"), tools = stack();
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
  columns.append(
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
