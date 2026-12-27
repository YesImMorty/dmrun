import {
  api,
  badge,
  btn,
  copy,
  el,
  field,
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
import type { Hot, LocalReplay, Profile, RecoveryReport, Verification } from "../types";
import { blackbox, phaseChart, roundError } from "./blackbox";
import { byteSize, replayBadge, replaySummary } from "../replays";

export function profileReport(p: Profile) {
  const { total, bar, labels } = phaseChart(p.phases_ms);
  const ticks = typeof p.ticks === "object" ? p.ticks.count : p.ticks;
  const report = stack(mono((ticks ?? 0) + " ticks · " + total.toFixed(2) + " ms"), bar, labels);
  for (
    const [key, items] of [["top_procs", p.top_procs], ["top_natives", p.top_natives]] as const
  ) {
    if (!items?.length) continue;
    report.append(el("h4", "mono", t(key)));
    for (const r of [...items].sort((a, b) => b.share_pct - a.share_pct)) {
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

export async function loadToolchain(signal: AbortSignal) {
  const tools = await api.request<
    Record<string, { available?: boolean; path?: string; version?: string } | string[]>
  >("dev/toolchain", { signal, wrap: "toolchain" });
  return [
    ["dmrun-lsp", "dmrun_lsp"],
    ["dmrun-dap", "dmrun_dap"],
    ["dmrun-pack", "dmrun_pack"],
    ["./dm", "dm_cli"],
  ].map(([label, key]) => {
    const data = tools[key] ?? tools[label];
    return {
      label,
      ok: !!(Array.isArray(data) ? data.length > 0 : data?.available),
      detail: Array.isArray(data) ? data.join("\n") : data?.path ?? data?.version ?? "",
    };
  });
}

async function toolchain(root: HTMLElement, signal: AbortSignal) {
  const tools = await loadToolchain(signal);
  root.replaceChildren(...tools.map(({ label, ok, detail }) => {
    const b = badge(`${label} · ${t(ok ? "detected" : "missing")}`, ok ? "ok" : "");
    b.title = detail;
    return b;
  }));
}

export const copyEditorSettings = () =>
  copy(
    JSON.stringify(
      {
        "dmrun.studioUrl": location.protocol === "file:"
          ? "http://127.0.0.1:8400"
          : location.origin,
        "dmrun.lspPath": "dmrun-lsp",
        "dmrun.defines": ["CBT"],
      },
      null,
      2,
    ),
  );

function replayPanel(signal: AbortSignal, path: string, target?: string) {
  const { refresh, recovery, report, list } = replaysPart(signal, path, target);
  const p = panel("", el("div", "row panel-head", el("h3", "", t("replays")), btn("refresh", refresh, "text-btn")), recovery, report, list);
  p.classList.add("span-full");
  return p;
}

export function replaysPart(signal: AbortSignal, path: string, target?: string) {
  const list = el("div", "replay-list"), report = stack();
  report.setAttribute("role", "status");
  const recover = btn("recoverPartial", async () => {
    report.replaceChildren(muted(t("loading")));
    try {
      const result = await api.request<RecoveryReport>(path + "/replay/recover", { method: "POST", signal });
      const { recovered, skipped, errors } = result;
      report.replaceChildren(
        badge(
          t("recoveryResult", { n: recovered.length, skip: skipped, errors: errors.length }),
          errors.length || skipped ? "amber" : "ok",
        ),
        ...recovered.map((r) =>
          row(
            mono(r.name),
            r.incomplete && muted(t("lostTail", { size: byteSize(r.discarded_tail_bytes) })),
          )
        ),
        ...errors.map((r) => el("span", "bad mono", r.name + " · " + r.error)),
      );
      await refresh();
    } catch (e) {
      if (!signal.aborted) report.replaceChildren(el("span", "bad", roundError(e)));
    }
  }, "primary");
  const recovery = target
    ? row(recover, muted(t("recoverTarget", { name: target })))
    : muted(t("recoverOffline"));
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
            method: "POST",
            body: { path: item.path },
            signal,
            allowFailure: true,
          });
          const state = result.timed_out ? "verifyTimeout" : result.passed ? "verifyPass" : "verifyFail";
          output.replaceChildren(
            row(
              badge(t(state), result.passed ? "ok" : "bad"),
              mono(result.elapsed_ms + " ms · " + t("exitCode", { n: result.exit_code })),
            ),
          );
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
      recovery.hidden = !items.some((item) => item.status === "partial");
      list.replaceChildren(...items.map(render));
      if (!items.length) list.append(muted(t("none")));
    } catch (e) {
      if (!signal.aborted && request === version) list.replaceChildren(muted(String(e)));
    }
  }
  run(refresh);
  return { refresh, recovery, report, list };
}

interface RoundView {
  hot: (status: Hot | string) => void;
  sampling: (active?: boolean) => void;
  /** A status that comes with numbers only fills an empty report */
  profile: (report: Profile, fresh: boolean) => void;
}

/** Hot reload and profiler of one server, drawn by the page that uses them */
export function roundTools(instance: string, signal: AbortSignal, view: RoundView) {
  const query = { instance, instance_id: instance }, body = { instance_id: instance };
  let updating = false;
  run(update);
  poll(signal, 5000, update);
  return { reload, sample, analyze, trace };

  async function reload() {
    await api.request("dev/hot-reload", { method: "POST", body, signal });
    await refreshHot();
    toast(t("reload") + " · " + t("done"));
  }

  async function sample() {
    await api.request("dev/profile/start", {
      method: "POST",
      body: { ...body, max_ticks: 600, max_seconds: 60 },
      signal,
    });
    await statusPoll();
  }

  async function analyze() {
    view.profile(await stop("json"), true);
    await statusPoll();
  }

  async function trace() {
    const data = await stop("chrome");
    const url = URL.createObjectURL(new Blob([JSON.stringify(data)], { type: "application/json" }));
    const a = el("a");
    a.href = url;
    a.download = "dmrun-trace.json";
    a.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
    await statusPoll();
  }

  async function update() {
    if (updating) return;
    updating = true;
    try {
      const [hot, status] = await Promise.allSettled([refreshHot(), statusPoll()]);
      if (signal.aborted) return;
      if (hot.status === "rejected") view.hot(String(hot.reason));
      if (status.status === "rejected") view.sampling();
    } finally {
      updating = false;
    }
  }

  async function refreshHot() {
    view.hot(await api.request<Hot>("dev/hot-reload", { signal, query, wrap: "status" }));
  }

  async function statusPoll() {
    const s = await api.request<Profile>("dev/profile/status", { signal, query, wrap: "status" });
    view.sampling(!!s.active);
    if (s.phases_ms) view.profile(s, false);
  }

  function stop(format: string) {
    return api.request<Profile & { traceEvents?: unknown[] }>("dev/profile/stop", {
      method: "POST",
      query: { format },
      body,
      signal,
      wrap: format === "json" ? "summary" : "trace",
    });
  }
}

export function developer(ctx: Context) {
  const { signal } = ctx;
  const target = select(ctx.instances.map((i) => [i.id, i.name]), ctx.selected);
  target.onchange = () => ctx.navigate("developer", target.value);
  const targetWrap = ctx.instances.length > 1
    ? field("selectInstance", target)
    : ctx.instances.length === 1
    ? badge(ctx.instances[0].name, "ok")
    : "";
  if (ctx.embedded) {
    if (targetWrap) ctx.root.append(row(targetWrap));
  } else {
    ctx.root.append(row(el("h1", "", t("developer")), targetWrap));
  }

  const columns = el("div", "dev-grid");
  const path = "instances/" + encodeURIComponent(ctx.selected);
  ctx.root.append(columns);

  if (!ctx.selected) {
    columns.append(panel("newInstance", muted(t("emptyFleet")), imports(ctx)));
  } else {
    const hot = stack(), prof = stack(), status = badge(t("waiting")), hotState = badge(t("waiting"));
    const { reload, sample, analyze, trace } = roundTools(ctx.selected, signal, {
      hot: (h) => typeof h === "string" ? hot.replaceChildren(muted(h)) : drawHot(h),
      sampling(active) {
        if (active === undefined) return void (status.textContent = t("missing"));
        status.className = "badge " + (active ? "amber" : "ok");
        status.textContent = t(active ? "sampling" : "idle");
      },
      profile(report, fresh) {
        if (fresh || !prof.childElementCount) prof.replaceChildren(profileReport(report));
      },
    });

    function drawHot(h: Hot) {
      hotState.className = "badge " + (h.enabled ? "ok" : "");
      hotState.textContent = t(h.enabled ? "enabled" : "disabled") + " · " + t("watch") + " " +
        t(h.watch ? "enabled" : "disabled");
      const metrics = el("div", "stat-grid");
      for (
        const k of [
          "watched_files",
          "reload_count",
          "failed_reload_count",
          "last_reload_ms",
          "total_procs_reloaded",
          "total_assets_reloaded",
        ] as const
      ) {
        metrics.append(el("div", "stat", muted(t(k)), mono(h[k] ?? 0)));
      }
      const revs = muted(`rsc#${h.rsc_rev ?? 0} · skin#${h.skin_rev ?? 0} · client#${h.client_rev ?? 0}`);
      hot.replaceChildren(metrics, revs);
      for (
        const [key, values] of [
          ["changes", h.last_changed_files],
          ["procs", h.recompiled_procs],
          ["errors", h.errors],
        ] as const
      ) {
        if (!values?.length) continue;
        hot.append(
          el(
            "div",
            "detail",
            muted(t(key)),
            el(
              "pre",
              key === "errors" ? "diagnostic" : "",
              values.map((v) => typeof v === "string" ? v : JSON.stringify(v)).join("\n"),
            ),
          ),
        );
      }
    }

    columns.append(
      panel(
        "",
        el(
          "div",
          "row panel-head",
          row(el("h3", "", t("hot")), hotState),
          btn("reload", reload, "primary"),
        ),
        hot,
      ),
      panel(
        "",
        el(
          "div",
          "row panel-head",
          row(el("h3", "", t("profile")), status),
        ),
        row(
          btn("sample", sample, "primary"),
          btn("analyze", analyze),
          btn("trace", trace),
        ),
        prof,
      ),
    );
  }

  const running = ctx.instances.find((i) => i.id === ctx.selected && i.runtime.state === "running");
  if (running) {
    const bb = blackbox(path, signal);
    bb.classList.add("span-full");
    columns.append(bb);
  }
  columns.append(replayPanel(signal, path, running?.name));

  const pills = el("div", "toolchain-pills", muted(t("loading")));
  ctx.root.append(
    el(
      "div",
      "toolchain-bar",
      row(el("strong", "", t("tools")), pills),
      btn("vscode", copyEditorSettings),
    ),
  );
  run(() => toolchain(pills, signal));
}
