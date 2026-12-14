import type { Instance, Runtime } from "../types";
import { language, t } from "../i18n";
import { badge, el, mono, muted, row } from "../ui";

export function needsReview(rt: Runtime) {
  return rt.state === "orphaned" || rt.deployment?.phase === "interrupted" ||
    rt.deployment?.blocked === "rollback_blocked";
}

export function live(rt: Runtime, now = Date.now()) {
  const sample = rt.telemetry;
  if (needsReview(rt) || !sample || sample.online !== true ||
      !Number.isSafeInteger(sample.sampled_at_ms) || sample.sampled_at_ms <= 0) return;
  const age = now - sample.sampled_at_ms;
  if (!Number.isSafeInteger(sample.players) || sample.players < 0 || age > 15000 || age < -30000) return;
  return sample;
}

function time(ms?: number) {
  if (!ms || !Number.isFinite(ms)) return "—";
  const d = new Date(ms);
  return d.toDateString() === new Date().toDateString() ? d.toLocaleTimeString(language)
    : d.toLocaleString(language, { dateStyle: "short", timeStyle: "short" });
}

function revision(label: string, git?: string, sha?: string) {
  const cell = el("div", "revision", muted(t(label)), mono(git?.slice(0, 9)),
    sha && muted("SHA-256 · " + sha.slice(0, 10)));
  cell.title = [git, sha].filter(Boolean).join("\n");
  return cell;
}

export function drawRelease(root: HTMLElement, instance: Instance) {
  const rt = instance.runtime, d = rt.deployment, tele = live(rt);
  const warning = (tele?.save_warnings ?? 0) > 0;
  const review = needsReview(rt);
  const phase = d?.phase === "waiting" ? "pendingDeploy" : d?.phase;
  const blocked = warning ? "volatile_saves" :
    !tele && d?.phase === "waiting" && ["players","confirming","handshake"].includes(d.blocked ?? "") ? "probe_missing" : d?.blocked;
  const rev = el("div", "revisions",
    revision("currentVer", rt.git_commit, d?.active_sha256),
    revision("candidateVer", d?.candidate_commit, d?.candidate_sha256),
    revision("previousVer", rt.previous_commit, d?.previous_sha256));
  const title = row(el("h3", "", t("release")),
    phase && badge(t(phase), /failed|interrupted/.test(phase) ? "bad" : blocked ? "amber" : "ok"),
    blocked && el("span", warning ? "bad" : "muted",
      t(blocked === "players" ? "occupied" : /^(busy|changed|expired)$/.test(blocked) ? "drain_deferred" :
        blocked === "probe_missing" ? "outdated" : blocked)));
  const next = rt.next_pull_at_ms ?? (rt.last_pull_at_ms && instance.auto_pull_interval_mins
    ? rt.last_pull_at_ms + instance.auto_pull_interval_mins * 60000 : undefined);
  root.replaceChildren(title, rev, el("div", "release-foot",
    muted(t("lastOK") + " · " + time(d?.last_success_ms)),
    muted(t("lastPull") + " · " + time(rt.last_pull_at_ms)),
    !!instance.auto_pull_interval_mins && muted(t("nextPull") + " · " + time(next))));
  if (review || phase === "prepared_offline") {
    const note = el("div", "release-guidance", t(review ? "reviewGuide" : "preparedGuide"));
    note.setAttribute("role", "status");
    root.append(note);
    if (!review && instance.no_cache) root.append(muted(t("noCacheNotice")));
  }
  if (!tele) {
    if (rt.state === "running" && !review && blocked !== "probe_missing") root.append(badge(t("outdated"), "amber"));
    return;
  }
  const round = tele.round;
  const stats = row(
    badge(t("players") + " · " + tele.players, "ok"),
    badge(t("saveWarnings") + " · " + (tele.save_warnings ?? "—"), warning ? "bad" : ""),
    badge(t("errorsSinceBoot") + " · " + (tele.runtime_errors ?? "—"), tele.runtime_errors ? "amber" : ""),
    muted(t("sampleAt") + " · " + time(tele.sampled_at_ms)));
  root.append(stats);
  if (!round) return;
  const tracks = el("div", "round-windows");
  for (const key of ["fast_init", "first", "second", "steady"] as const) {
    const w = round[key], title = key === "first" ? "0–60 s" : key === "second" ? "60–120 s" : t(key);
    const ticks = w?.ticks > 0 && [w.ticks,w.overruns,w.max_ms,w.input_wait_ms].every(Number.isFinite) ? w.ticks : 0;
    const bar = el("meter");
    bar.max = ticks || 1;
    bar.value = ticks ? w.overruns : 0;
    bar.setAttribute("aria-label", title + " · " + t("overBudget"));
    tracks.append(el("div", "window" + (bar.value ? " slow" : ""),
      el("strong", "", title), mono(ticks ? w.overruns + " / " + ticks : "—"), bar,
      muted(t("slowest") + " · " + (ticks ? w.max_ms.toFixed(1) + " ms" : "—")),
      muted(t("maxInput") + " · " + (ticks ? w.input_wait_ms.toFixed(1) + " ms" : "—"))));
  }
  root.append(row(el("h3", "", t("roundHealth")), muted(t("overBudget") + " / Tick"),
    round.first_view_ms > 0 && muted(t("firstView") + " · " + Math.round(round.first_view_ms) + " ms")), tracks);
}
