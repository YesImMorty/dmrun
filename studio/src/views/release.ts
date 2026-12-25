import type { Instance } from "../types";
import { language, t } from "../i18n";
import { blockedKey, clock, live, needsReview, nextPull } from "../server-state";
import { badge, el, mono, muted, row } from "../ui";

const time = (ms?: number) => clock(language, ms);

function revision(label: string, git?: string, sha?: string) {
  const cell = el("span", "revision", muted(t(label)), mono(git?.slice(0, 8) ?? "—"));
  cell.title = [git, sha ? "SHA-256: " + sha : ""].filter(Boolean).join("\n");
  return cell;
}

export function drawRelease(root: HTMLElement, instance: Instance) {
  const rt = instance.runtime, d = rt.deployment, tele = live(rt);
  const warning = (tele?.save_warnings ?? 0) > 0;
  const review = needsReview(rt);
  const phase = d?.phase === "waiting" ? "pendingDeploy" : d?.phase;
  const blocked = blockedKey(rt, tele);

  const title = row(
    el("h3", "", t("release")),
    phase && badge(t(phase), /failed|interrupted/.test(phase) ? "bad" : blocked ? "amber" : "ok"),
    blocked && el(
      "span",
      warning ? "bad" : "muted",
      t(blocked),
    ),
    tele && badge(t("players") + " · " + tele.players, "ok"),
    tele && warning && badge(t("saveWarnings") + " · " + tele.save_warnings, "bad"),
    tele && Boolean(tele.runtime_errors) && badge(t("errorsSinceBoot") + " · " + tele.runtime_errors, "amber"),
    !tele && rt.state === "running" && !review && blocked !== "outdated" && badge(t("outdated"), "amber"),
    tele && muted(t("sampleAt") + " · " + time(tele.sampled_at_ms)),
  );

  const next = nextPull(instance);

  const revItems = [
    revision("currentVer", rt.git_commit, d?.active_sha256),
    d?.candidate_commit ? revision("candidateVer", d.candidate_commit, d.candidate_sha256) : false,
    rt.previous_commit ? revision("previousVer", rt.previous_commit, d?.previous_sha256) : false,
  ].filter(Boolean) as HTMLElement[];

  const revStrip = el(
    "div",
    "revisions",
    ...revItems,
    el(
      "span",
      "release-foot",
      d?.last_success_ms ? muted(t("lastOK") + " · " + time(d.last_success_ms)) : false,
      rt.last_pull_at_ms ? muted(t("lastPull") + " · " + time(rt.last_pull_at_ms)) : false,
      instance.auto_pull_interval_mins && next ? muted(t("nextPull") + " · " + time(next)) : false,
    ),
  );

  root.replaceChildren(title, revStrip);

  if (review || phase === "prepared_offline") {
    const note = el("div", "release-guidance", t(review ? "reviewGuide" : "preparedGuide"));
    note.setAttribute("role", "status");
    root.append(note);
    if (!review && instance.no_cache) root.append(muted(t("noCacheNotice")));
  }

  const round = tele?.round;
  if (!round) return;

  const tracks = el("div", "round-windows");
  for (const key of ["fast_init", "first", "second", "steady"] as const) {
    const w = round[key], label = key === "first" ? "0–60 s" : key === "second" ? "60–120 s" : t(key);
    const ticks = w?.ticks > 0 && [w.ticks, w.overruns, w.max_ms, w.input_wait_ms].every(Number.isFinite)
      ? w.ticks
      : 0;
    const bar = el("meter");
    bar.max = ticks || 1;
    bar.value = ticks ? w.overruns : 0;
    bar.setAttribute("aria-label", label + " · " + t("overBudget"));
    tracks.append(
      el(
        "div",
        "window" + (bar.value ? " slow" : ""),
        row(el("strong", "", label), mono(ticks ? w.overruns + "/" + ticks : "—")),
        bar,
        muted(
          (ticks ? w.max_ms.toFixed(1) + "ms" : "—") +
            (ticks ? " · in " + w.input_wait_ms.toFixed(1) + "ms" : ""),
        ),
      ),
    );
  }
  root.append(
    row(
      el("h4", "", t("roundHealth")),
      muted(t("overBudget") + " / Tick"),
      round.first_view_ms > 0 && muted(t("firstView") + " · " + Math.round(round.first_view_ms) + " ms"),
    ),
    tracks,
  );
}
