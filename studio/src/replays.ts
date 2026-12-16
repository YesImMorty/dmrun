import type { LocalReplay, ReplayArchive, RoundStatus } from "./types.ts";

export function replayBadge(item: LocalReplay) {
  if (item.status === "partial") return [".dmrec.partial", "amber"] as const;
  if (item.status === "recovered") return [".recovered.dmrec", "ok"] as const;
  return [item.kind === "visual" ? ".dmrec" : ".dmreplay", ""] as const;
}

// A folded sample belongs to its leaf only. Sum the same proc across callers.
export function hotProcedures(folded = "") {
  const totals = new Map<string, number>();
  for (const line of folded.split("\n")) {
    const sample = line.trimEnd(), split = sample.lastIndexOf(" ");
    if (split < 1) continue;
    const frames = sample.slice(0, split).split(";");
    const name = frames.at(-1)!.trim();
    if (!name || name === "(vm_overhead)" || (frames[0] === "tick" && frames.length <= 2)) continue;
    const weight = Number(sample.slice(split + 1));
    if (weight > 0 && Number.isFinite(weight)) totals.set(name, (totals.get(name) ?? 0) + weight);
  }
  return [...totals].sort((a, b) => b[1] - a[1]).slice(0, 8);
}

export function standbyKey(status?: RoundStatus) {
  const value = status?.next_round_standby ?? status?.warm_standby ?? status?.warmStandby ??
    status?.prewarm_next_round ?? status?.next_round ?? status?.warm_standby_state;
  const state = typeof value === "object" && value ?
    value.state ?? value.status ?? value.ready : value;
  // Prometheus dmrun_warm_standby_state distinguishes a snapshot from a parked world.
  if (typeof state === "number") {
    return ["idle", "warming", "snapshotReady", "liveReady", "waitingVote"][state] ?? "missing";
  }
  if (state === "waiting_vote") return "waitingVote";
  if (state === "snapshot") return "snapshotReady";
  if (state === "ready") return "liveReady";
  return state === true ? "ready" : state === false ? "idle" : state || "missing";
}

export function byteSize(bytes?: number) {
  if (bytes == null) return "—";
  if (bytes < 1024) return bytes + " B";
  const unit = bytes < 1048576 ? 1 : bytes < 1073741824 ? 2 : 3;
  return (bytes / 1024 ** unit).toFixed(1) + ["", " KiB", " MiB", " GiB"][unit];
}

export function replaySummary(item: ReplayArchive) {
  const s = Math.floor((item.duration_ms ?? 0) / 1000);
  const duration = item.duration_ms == null ? "" :
    Math.floor(s / 60) + ":" + String(s % 60).padStart(2, "0");
  return [item.map_name || item.header?.map_name || item.world_name || item.header?.world_name,
    duration, byteSize(item.size_bytes ?? item.byte_len)]
    .filter(Boolean).join(" · ");
}

// These are public game links. Never append Studio or native bridge credentials.
export function replayLinks(base: string, archive: ReplayArchive) {
  const id = encodeURIComponent(archive.id ?? archive.round_id ?? archive.filename ?? "");
  const baseUrl = new URL(base);
  if (!baseUrl.pathname.endsWith("/")) baseUrl.pathname += "/";
  const baseHref = baseUrl.href;
  const origin = baseUrl.origin;
  function local(value: string | undefined, fallback: string) {
    if (value) {
      try {
        // Backend-supplied root-relative paths ("/?replay=...", "/api/replays/...") must stay
        // under reverse-proxy subpaths (e.g. "https://host/play/") instead of escaping to "/".
        const candidate =
          value.startsWith("/") &&
          !value.startsWith("//") &&
          baseUrl.pathname !== "/" &&
          !value.startsWith(baseUrl.pathname)
            ? value.slice(1)
            : value;
        const url = new URL(candidate, baseHref);
        if (url.origin === origin && !url.username && !url.password &&
          /^https?:$/.test(url.protocol)) return url.href;
      } catch { /* use the instance route */ }
    }
    return new URL(fallback, baseHref).href;
  }
  return {
    download: local(archive.download_url || (archive.path?.startsWith("/api/replays/") ?
      archive.path : undefined), "api/replays/" + id + "/file"),
    watch: local(archive.watch_url, "?replay=" + id),
  };
}
