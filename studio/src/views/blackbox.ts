import {
  action, api, badge, btn, el, HttpError, input, mono, muted, panel, poll, row, run, stack, t, toast,
} from "../tools-host";
import type { Incident, IncidentDetail, Profile } from "../types";
import { hotProcedures } from "../replays";

export function phaseChart(phases: Profile["phases_ms"]) {
  let total = 0;
  const bar = el("div", "phase-bar"), labels = row();
  Object.entries(phases ?? {}).forEach(([key, value], i) => {
    const ms = typeof value === "number" ? value : value.total_ms;
    const part = el("i", "phase-" + i), label = key + " " + ms + " ms";
    total += ms;
    // Shares below 1 in total would leave a part of the bar empty
    part.style.flex = String(ms * 1000);
    part.title = label;
    bar.append(part);
    labels.append(el("span", "phase-label phase-" + i, label));
  });
  return { total, bar, labels };
}

export function roundError(error: unknown) {
  if (error instanceof HttpError && error.status === 404) return t("unsupportedRound");
  return error instanceof Error ? error.message : t("error");
}

const ms = (value: number) => +value.toFixed(3);

function breakdown(data: IncidentDetail) {
  const { ticks, heap_summary: heap } = data;
  const history = stack(), phase = stack();
  if (ticks?.length) {
    const slider = input("", "range");
    slider.setAttribute("aria-label", t("tickHistory"));
    slider.min = "0";
    slider.max = String(ticks.length - 1);
    slider.value = slider.max;
    function draw() {
      const tick = ticks[slider.valueAsNumber];
      const { bar, labels } = phaseChart({
        VM: ms(tick.vm_ms), GC: ms(tick.gc_ms), View: ms(tick.view_ms), Input: ms(tick.input_ms),
      });
      const label = t("roundTick", { n: tick.tick });
      slider.setAttribute("aria-valuetext", label);
      phase.replaceChildren(row(badge(label), labels), bar);
    }
    slider.oninput = draw;
    draw();
    history.append(phase);
    if (ticks.length > 1) history.append(el("label", "tick-history", muted(t("tickHistory")), slider));
  } else history.append(muted(t("missing")));
  const procs = hotProcedures(data.stacks_folded);
  return stack(
    history,
    el("h4", "", t("hotProcedures") + " · stacks.folded"),
    procs.length ? el("div", "hot-procs", ...procs.map(([name, value]) =>
      row(mono(name), muted(value / 1000 + " ms")))) : muted(t("emptyStacks")),
    el("h4", "", t("heapSummary")),
    heap ? row(badge(t("objectsCount", { n: heap.total_objs })), badge(t("listsCount", { n: heap.live_lists })),
      muted(t("gcQueue", { pending: heap.gc_pending, active: heap.gc_collecting }))) : muted(t("missing")),
    heap?.top_types?.length ? row(...heap.top_types.slice(0, 5).map(([name, n]) => mono(name + " × " + n))) : null,
  );
}

export function blackbox(path: string, signal: AbortSignal) {
  const { capture, refresh, list, details } = incidentsPart(path, signal);
  return panel(
    "",
    el("div", "row panel-head", el("h3", "", t("blackbox")), row(capture, btn("refresh", refresh, "text-btn"))),
    list,
    details,
  );
}

export function incidentsPart(path: string, signal: AbortSignal, counted?: (n?: number) => void) {
  const base = path + "/incidents";
  const list = el("div", "replay-list", muted(t("loading"))), details = stack();
  details.setAttribute("aria-live", "polite");
  let selection = 0, version = 0, previous = "";
  let selected = "";
  function render(item: Incident) {
    const time = new Date(item.captured_unix_ms).toLocaleString();
    const button = action("", async () => {
      const request = ++selection;
      list.querySelector('[aria-expanded="true"]')?.setAttribute("aria-expanded", "false");
      if (selected === item.id) {
        selected = "";
        details.replaceChildren();
        return;
      }
      selected = item.id;
      button.setAttribute("aria-expanded", "true");
      details.replaceChildren(muted(t("loading")));
      try {
        if (!/^[a-zA-Z0-9_-]{1,128}$/.test(item.id)) throw Error(t("invalid"));
        const data = await api.request<IncidentDetail>(base + "/" + item.id, { signal, wrap: "incident" });
        if (request === selection) details.replaceChildren(breakdown(data));
      } catch (e) {
        if (!signal.aborted && request === selection) {
          details.replaceChildren(muted(e instanceof HttpError && e.status === 404 ? t("incidentGone") : roundError(e)));
        }
      }
    }, "incident");
    button.setAttribute("aria-expanded", String(selected === item.id));
    const spike = badge(ms(item.spike_ms) + " / " + ms(item.budget_ms) + " ms", item.spike_ms > item.budget_ms ? "amber" : "");
    spike.title = t("spikeBudget");
    button.append(mono(time), mono(t("roundTick", { n: item.tick })), spike,
      el("span", "", item.trigger_reason), muted(t("clientsCount", { n: item.client_count })));
    return button;
  }
  async function refresh() {
    const request = ++version;
    try {
      const items = await api.request<Incident[]>(base, { signal, wrap: "incidents" });
      if (request !== version) return;
      if (!Array.isArray(items)) throw Error(t("missing"));
      capture.hidden = false;
      counted?.(items.length);
      const next = items.map(item => item.id).join(",") || "empty";
      if (previous === next) return;
      if (selected && !items.some(item => item.id === selected)) {
        ++selection;
        selected = "";
        details.replaceChildren();
      }
      items.sort((a, b) => b.captured_unix_ms - a.captured_unix_ms);
      list.replaceChildren(...items.map(render));
      if (!items.length) list.append(muted(t("none")));
      previous = next;
    } catch (error) {
      if (request !== version || signal.aborted) return;
      previous = "";
      counted?.();
      capture.hidden = error instanceof HttpError && error.status === 404;
      list.replaceChildren(muted(roundError(error)));
    }
  }
  const capture = btn("captureBlackbox", async () => {
    try {
      await api.request(base + "/capture", { signal, method: "POST" });
      toast(t("roundQueued"));
      // A 202 queues the next tick. Allow the incident worker time to publish it.
      await new Promise(resolve => setTimeout(resolve, 500));
      if (!signal.aborted) await refresh();
    } catch (error) {
      if (!signal.aborted) {
        toast(error instanceof HttpError && error.status === 503 ? t("captureUnavailable") : roundError(error), true);
      }
    }
  }, "primary");
  run(refresh);
  poll(signal, 15000, async () => { if (!capture.hidden) await refresh(); });
  return { capture, refresh, list, details };
}
