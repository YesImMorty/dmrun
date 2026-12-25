import { api, buildSseUrl } from "../api";
import { t } from "../i18n";
import type { Instance, Telemetry } from "../types";
import { badge, btn, copy, el, field, input, mono, muted, panel, poll, row, select, svg } from "../ui";

function chart(key: string, values: number[], unit: string) {
  const peak = Math.max(...values, 1) * 1.15,
    points = values.map((v, i) =>
      [240 * i / Math.max(1, values.length - 1), 52 - v / peak * 50].join(",")
    ).join(" ");
  const graph = svg("svg", { viewBox: "0 0 240 56", preserveAspectRatio: "none", "aria-hidden": "true" },
    svg("polygon", { points: "0,56 " + points + " 240,56", fill: "currentColor", opacity: ".14" }),
    svg("polyline", { points, fill: "none", stroke: "currentColor", "stroke-width": "2" }),
  );
  return el("div", "metric", muted(t(key)), mono((values.at(-1) ?? "—") + (unit ? " " + unit : "")), graph);
}

interface Log {
  seq?: number;
  ts?: number | string;
  ts_ms?: number;
  stream?: string;
  text?: string;
  line?: string;
}

export interface ConsoleParts {
  connection: HTMLElement;
  filter: HTMLSelectElement;
  levelFilter: HTMLSelectElement;
  search: HTMLInputElement;
  pause: HTMLButtonElement;
  copyAll: HTMLButtonElement;
  clear: HTMLButtonElement;
  metrics: HTMLElement;
  output: HTMLElement;
}

function formatUptime(secs: number) {
  const s = Math.max(0, Math.floor(secs));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  return h > 0 ? `${h}h ${m}m` : m > 0 ? `${m}m ${s % 60}s` : `${s}s`;
}

export async function consoleView(
  instance: Instance,
  path: string,
  root: HTMLElement,
  signal: AbortSignal,
  place?: (parts: ConsoleParts) => void,
) {
  signal.throwIfAborted();
  const filter = select(["all", "stdout", "build", "runtime.log"]),
    levelFilter = select(["all", "ERROR", "WARN", "INFO"]),
    search = input("", "search"),
    output = el("div", "log-output"),
    metrics = el("div", "metric-grid"),
    connection = badge(t("connecting"));
  search.placeholder = t("search") + "…";
  let paused = false;
  const pause = btn("pause", () => {
    paused = !paused;
    pause.textContent = t(paused ? "resume" : "pause");
    pause.classList.toggle("selected", paused);
    if (!paused) schedule(true);
  });
  const times: number[] = [], players: number[] = [];
  const logs: (Log & { id: number; message: string })[] = [];
  const sequences = new Set<number>();
  const clock = new Intl.DateTimeFormat(undefined, { timeStyle: "medium" });
  let nextId = 0, rendered = 0, rebuild = false;
  let frame: number | undefined, metricsFrame: number | undefined;
  let latest: Telemetry | undefined;
  signal.addEventListener("abort", () => {
    if (frame !== undefined) cancelAnimationFrame(frame);
    if (metricsFrame !== undefined) cancelAnimationFrame(metricsFrame);
  }, { once: true });

  function update(tele?: Telemetry) {
    if (signal.aborted) return;
    latest = tele;
    if (metricsFrame === undefined) {
      metricsFrame = requestAnimationFrame(() => {
        metricsFrame = undefined;
        drawMetrics(latest);
      });
    }
  }

  function drawMetrics(tele?: Telemetry) {
    if (!tele || !Number.isFinite(tele.tick_lag_ms)) {
      metrics.replaceChildren(muted(t("outdated")));
      return;
    }
    times.push(tele.tick_lag_ms);
    players.push(tele.players);
    if (times.length > 60) {
      times.shift();
      players.shift();
    }
    metrics.replaceChildren(
      chart("tickMs", times, "ms"),
      chart("players", players, ""),
      el(
        "div",
        "metric",
        muted(t("phase")),
        mono(tele.phase),
        muted(t("uptime") + " · " + formatUptime(tele.uptime_secs)),
      ),
    );
  }

  function schedule(reset = false) {
    if (signal.aborted || (paused && !reset)) return;
    rebuild ||= reset;
    if (frame === undefined) frame = requestAnimationFrame(draw);
  }

  function classify(msg: string) {
    return /error|fatal|exception/i.test(msg) ? "ERROR" : /warn/i.test(msg) ? "WARN" : "INFO";
  }

  function draw() {
    frame = undefined;
    if (paused && !rebuild) return;
    const first = logs[0]?.id ?? nextId;
    if (rebuild || rendered <= first) {
      output.replaceChildren();
      rendered = first;
      rebuild = false;
    } else {
      while (output.firstElementChild && Number(output.firstElementChild.getAttribute("data-log-id")) < first) {
        output.firstElementChild.remove();
      }
    }
    const query = search.value.toLowerCase(), stream = filter.value, wantLevel = levelFilter.value;
    const batch = document.createDocumentFragment();
    for (let i = rendered - first; i < logs.length; i++) {
      const log = logs[i], msg = log.message;
      if (stream !== "all" && stream !== log.stream) continue;
      const level = classify(msg);
      if (wantLevel !== "all" && level !== wantLevel) continue;
      if (query && !msg.toLowerCase().includes(query)) continue;
      const date = new Date(log.ts_ms ?? log.ts ?? Date.now());
      const lineCls = level === "ERROR" ? "log-line log-error" : level === "WARN" ? "log-line log-warn" : "log-line";
      const line = el(
        "div",
        lineCls,
        mono(Number.isFinite(date.getTime()) ? clock.format(date) : "—"),
        badge(t(level), level === "ERROR" ? "bad" : level === "WARN" ? "amber" : "ok"),
        mono(log.stream),
        el("span", "", msg),
      );
      line.dataset.logId = String(log.id);
      batch.append(line);
    }
    rendered = nextId;
    output.append(batch);
    if (!paused) output.scrollTop = Number.MAX_SAFE_INTEGER;
  }

  function add(value: Log | string, source = "stdout") {
    const line = typeof value === "string" ? { line: value, stream: source } : value;
    if (line.seq !== undefined) {
      if (sequences.has(line.seq)) return;
      sequences.add(line.seq);
    }
    const message = String(line.line ?? line.text ?? "");
    logs.push({
      id: nextId++,
      seq: line.seq,
      ts: line.ts_ms ?? line.ts ?? Date.now(),
      stream: line.stream ?? source,
      message: message.length > 16384 ? message.slice(0, 16383) + "…" : message,
    });
    if (logs.length > 500) {
      const removed = logs.shift()!;
      if (removed.seq !== undefined) sequences.delete(removed.seq);
    }
    schedule();
  }

  search.oninput = () => schedule(true);
  levelFilter.onchange = () => schedule(true);

  const copyAll = btn("copyLogs", () => copy(logs.map((l) => l.message).join("\n")));
  const clear = btn("clear", () => {
    logs.length = 0;
    sequences.clear();
    schedule(true);
  });
  if (place) place({ connection, filter, levelFilter, search, pause, copyAll, clear, metrics, output });
  else {
    root.append(metrics, panel("logs", el(
      "div",
      "row log-toolbar",
      row(connection, field("stream", filter), field("levelFilter", levelFilter), search),
      row(pause, copyAll, clear),
    ), output));
  }
  update(instance.runtime.telemetry);

  let previous: string[] = [], reading = false;
  async function readRuntime() {
    if (api.demo || reading || filter.value === "stdout" || filter.value === "build") return;
    reading = true;
    try {
      const lines = await api.request<string[]>(path + "/logs", {
        query: { tail: 200, source: "runtime" },
        signal,
        wrap: "lines",
      });
      const tail = lines.slice(-200).map((line) => line.slice(0, 16385));
      let shared = Math.min(previous.length, tail.length);
      while (shared) {
        const offset = previous.length - shared;
        let i = 0;
        while (i < shared && previous[offset + i] === tail[i]) i++;
        if (i === shared) break;
        shared--;
      }
      for (let i = shared; i < tail.length; i++) add(tail[i], "runtime.log");
      previous = tail;
    } catch {
      /* runtime.log is optional, including before first boot. */
    } finally {
      reading = false;
    }
  }

  filter.onchange = () => {
    schedule(true);
    void readRuntime();
  };

  if (api.demo) {
    const initial = await api.request<Log[]>(path + "/logs", { signal });
    initial.forEach((l) => add(l));
    connection.textContent = t("demo");
    connection.className = "badge amber";
    poll(signal, 2500, async () => {
      const next = (await api.request<Instance[]>("instances", { signal })).find((i) => i.id === instance.id);
      update(next?.runtime.telemetry);
      if (next?.runtime.state === "running") {
        add("[tick] " + next.runtime.telemetry?.tick + " · " + next.runtime.telemetry?.tick_lag_ms + " ms");
      }
    });
    return;
  }

  void readRuntime();
  poll(signal, 4000, readRuntime);
  const sse = new EventSource(buildSseUrl(instance.id, api.token));
  signal.addEventListener("abort", () => {
    sse.onmessage = sse.onopen = sse.onerror = null;
    sse.close();
  }, { once: true });

  function message(event: MessageEvent<string>) {
    let entry = event.data;
    try {
      const parsed = JSON.parse(entry);
      if (parsed?.line !== undefined || parsed?.text !== undefined) entry = parsed;
    } catch { /* Plain-text SSE. */ }
    add(entry);
  }

  sse.onmessage = message;
  sse.addEventListener("log", message, { signal });
  sse.addEventListener("telemetry", (event) => {
    try {
      const v = JSON.parse(event.data);
      update(v.telemetry ?? (v.sampled_at_ms ? v : undefined));
    } catch { /* Ignore incomplete events. */ }
  }, { signal });
  sse.onopen = () => {
    connection.textContent = t("online");
    connection.className = "badge ok";
  };
  sse.onerror = () => {
    connection.textContent = t(sse.readyState === EventSource.CLOSED ? "offline" : "connecting");
    connection.className = "badge amber";
    update();
  };
}
