import { api, buildSseUrl } from "../api";
import { t } from "../i18n";
import type { Instance, Telemetry } from "../types";
import { badge, btn, el, field, input, mono, muted, panel, poll, row, select } from "../ui";

function chart(key: string, values: number[], unit: string) {
  const ns = "http://www.w3.org/2000/svg", svg = document.createElementNS(ns, "svg");
  svg.setAttribute("viewBox", "0 0 240 56");
  svg.setAttribute("preserveAspectRatio", "none");
  svg.setAttribute("aria-hidden", "true");
  const peak = Math.max(...values, 1) * 1.15,
    points = values.map((v, i) =>
      [240 * i / Math.max(1, values.length - 1), 52 - v / peak * 50].join(",")
    ).join(" ");
  const fill = document.createElementNS(ns, "polygon");
  fill.setAttribute("points", "0,56 " + points + " 240,56");
  fill.setAttribute("fill", "currentColor");
  fill.setAttribute("opacity", ".14");
  const line = document.createElementNS(ns, "polyline");
  line.setAttribute("points", points);
  line.setAttribute("fill", "none");
  line.setAttribute("stroke", "currentColor");
  line.setAttribute("stroke-width", "2");
  svg.append(fill, line);
  return el("div", "metric", muted(t(key)), mono((values.at(-1) ?? "—") + " " + unit), svg);
}
interface Log {
  seq?: number;
  ts?: number | string;
  ts_ms?: number;
  stream?: string;
  text?: string;
  line?: string;
}
export async function consoleView(
  instance: Instance,
  path: string,
  root: HTMLElement,
  signal: AbortSignal,
) {
  signal.throwIfAborted();
  const filter = select(["all", "stdout", "runtime.log"]),
    search = input("", "search"),
    output = el("div", "log-output"),
    metrics = el("div", "metric-grid"),
    connection = badge(t("connecting"));
  let paused = false;
  const pause = btn("pause", () => {
    paused = !paused;
    pause.textContent = t(paused ? "resume" : "pause");
    if (!paused) output.scrollTop = output.scrollHeight;
  });
  const logs: Log[] = [], times: number[] = [], players: number[] = [];
  function update(tele?: Telemetry) {
    if (!tele) return;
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
        muted(t("uptime") + " · " + Math.floor(tele.uptime_secs) + " s"),
      ),
    );
  }
  function draw() {
    const before = output.scrollTop;
    output.replaceChildren(
      ...logs.filter((l) =>
        (filter.value === "all" || filter.value === l.stream) &&
        (l.line ?? l.text ?? "").toLowerCase().includes(search.value.toLowerCase())
      ).map((l) => {
        const msg = l.line ?? l.text ?? "",
          level = /error|fatal|exception/i.test(msg)
            ? "ERROR"
            : /warn/i.test(msg)
            ? "WARN"
            : "INFO";
        return el(
          "div",
          "log-line",
          mono(new Date(l.ts_ms ?? l.ts ?? Date.now()).toLocaleTimeString()),
          badge(t(level), level === "ERROR" ? "bad" : level === "WARN" ? "amber" : "ok"),
          mono(l.stream),
          el("span", "", msg),
        );
      }),
    );
    output.scrollTop = paused ? before : output.scrollHeight;
  }
  function add(value: Log | string, source = "stdout") {
    const line = typeof value === "string" ? { line: value, stream: source } : value;
    if (line.seq !== undefined && logs.some((x) => x.seq === line.seq)) return;
    logs.push(line);
    if (logs.length > 500) logs.shift();
  }
  search.oninput = draw;
  root.append(
    metrics,
    panel(
      "logs",
      row(
        connection,
        field("stream", filter),
        field("search", search),
        pause,
        btn("clear", () => {
          logs.length = 0;
          draw();
        }),
      ),
      output,
    ),
  );
  update(instance.runtime.telemetry);
  let previous: string[] = [], reading = false;
  async function readRuntime() {
    if (api.demo || reading || filter.value === "stdout") return;
    reading = true;
    try {
      const lines = await api.request<string[]>(path + "/logs", {
        query: { tail: 200, source: "runtime" },
        signal,
        wrap: "lines",
      });
      let shared = Math.min(previous.length, lines.length);
      while (
        shared &&
        !lines.slice(0, shared).every((line, i) => line === previous[previous.length - shared + i])
      ) shared--;
      lines.slice(shared).forEach((line) => add(line, "runtime.log"));
      previous = lines;
      draw();
    } catch {
      /* runtime.log is optional, including before first boot. */
    } finally {
      reading = false;
    }
  }
  filter.onchange = () => {
    draw();
    void readRuntime();
  };
  if (api.demo) {
    const initial = await api.request<Log[]>(path + "/logs", { signal });
    initial.forEach((l) => add(l));
    draw();
    connection.textContent = t("demo");
    poll(signal, 2500, async () => {
      const next = (await api.request<Instance[]>("instances")).find((i) => i.id === instance.id);
      update(next?.runtime.telemetry);
      if (next?.runtime.state === "running") {
        add(
          "[tick] " + next.runtime.telemetry?.tick + " · " + next.runtime.telemetry?.tick_lag_ms +
            " ms",
        );
        draw();
      }
    });
    return;
  }
  void readRuntime();
  poll(signal, 4000, readRuntime);
  const sse = new EventSource(buildSseUrl(instance.id, api.token));
  signal.addEventListener("abort", () => sse.close(), { once: true });
  function message(event: MessageEvent<string>) {
    let entry = event.data;
    try {
      const parsed = JSON.parse(entry);
      if (parsed?.line !== undefined || parsed?.text !== undefined) entry = parsed;
    } catch { /* Plain-text SSE. */ }
    add(entry);
    draw();
  }
  sse.onmessage = message;
  sse.addEventListener("log", message);
  sse.addEventListener("telemetry", (event) => {
    try {
      const v = JSON.parse(event.data);
      update(v.telemetry ?? (v.sampled_at_ms ? v : undefined));
    } catch { /* Ignore incomplete events. */ }
  });
  sse.onopen = () => {
    connection.textContent = t("online");
  };
  sse.onerror = () => {
    connection.textContent = t("connecting");
  };
}
