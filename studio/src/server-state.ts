import type { Instance, Runtime, Telemetry } from "./types.ts";

export type Can = (permission: string) => boolean;
export type ServerAction = "start" | "stop" | "restart" | "deploy" | "prepare" | "cancel" | "prewarm" | "rollback" | "game";
export interface ServerStatus {
  running: boolean;
  switching: boolean;
  review: boolean;
  prepared: boolean;
  fresh?: Telemetry;
  allowed: Record<ServerAction, boolean>;
}

const RUNNING = ["starting", "running", "deploying", "stopping"];
const SWITCHING = ["draining", "verifying", "opening", "switching", "recovering"];

export function serverStatus(instance: Instance, can: Can): ServerStatus {
  const rt = instance.runtime, phase = rt.deployment?.phase ?? "";
  const running = RUNNING.includes(rt.state), fresh = live(rt), review = needsReview(rt), prepared = phase === "prepared_offline";
  const switching = running && rt.state !== "running" || SWITCHING.includes(phase);
  const operate = !instance.external_managed && can("operate_instance"), settled = !review && !switching;
  const lifecycle = operate && running && settled;
  return {
    running, switching, review, prepared, fresh,
    allowed: {
      start: operate && !running && !switching,
      stop: lifecycle,
      restart: lifecycle,
      deploy: lifecycle && !rt.pending_deploy,
      prepare: operate && !running && settled && !prepared && !!instance.repo_url,
      cancel: operate && settled && (prepared || rt.pending_deploy && phase === "waiting"),
      prewarm: operate && settled && !prepared && instance.no_cache !== true,
      rollback: can("manage_git") && settled && !prepared,
      game: !!fresh?.ready,
    },
  };
}

export function needsReview(rt: Runtime) {
  return rt.state === "orphaned" || rt.deployment?.phase === "interrupted" ||
    rt.deployment?.blocked === "rollback_blocked";
}

export function live(rt: Runtime, now = Date.now()) {
  const sample = rt.telemetry;
  if (
    needsReview(rt) || !sample || sample.online !== true ||
    !Number.isSafeInteger(sample.sampled_at_ms) || sample.sampled_at_ms <= 0
  ) return;
  const age = now - sample.sampled_at_ms;
  if (!Number.isSafeInteger(sample.players) || sample.players < 0 || age > 15000 || age < -30000) return;
  return sample;
}

export function blockedKey(rt: Runtime, tele = live(rt)): string | undefined {
  const d = rt.deployment;
  const blocked = (tele?.save_warnings ?? 0) > 0
    ? "volatile_saves"
    : !tele && d?.phase === "waiting" && ["players", "confirming", "handshake"].includes(d.blocked ?? "")
    ? "probe_missing"
    : d?.blocked;
  return blocked === "players"
    ? "occupied"
    : /^(busy|changed|expired)$/.test(blocked ?? "")
    ? "drain_deferred"
    : blocked === "probe_missing"
    ? "outdated"
    : blocked;
}

export function nextPull({ runtime: rt, auto_pull_interval_mins: mins }: Instance) {
  return rt.next_pull_at_ms ?? (rt.last_pull_at_ms && mins ? rt.last_pull_at_ms + mins * 60000 : undefined);
}

export function clock(language: string, ms?: number) {
  if (!ms || !Number.isFinite(ms)) return "—";
  const d = new Date(ms);
  return d.toDateString() === new Date().toDateString()
    ? d.toLocaleTimeString(language)
    : d.toLocaleString(language, { dateStyle: "short", timeStyle: "short" });
}
