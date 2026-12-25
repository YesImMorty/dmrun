import type { Instance } from "../types.ts";
import type { Can, ServerAction, ServerStatus } from "../server-state.ts";

export type PowerChoice = "restart" | "stop" | "prepare" | "cancel" | "armUpgrade" | "reboot" | "remove";
export type Tone = "ok" | "warn" | "bad" | "off" | "lost";
export interface MainChoice {
  action: Extract<ServerAction, "start" | "deploy" | "cancel">;
  label: string;
}

export function mainChoice({ allowed, review, prepared }: ServerStatus): MainChoice | undefined {
  if (allowed.start) return { action: "start", label: review ? "reviewStart" : prepared ? "activateOffline" : "start" };
  if (allowed.deploy) return { action: "deploy", label: "deploy" };
  if (allowed.cancel) return { action: "cancel", label: "srv_do_cancel" };
}

export function powerChoices(status: ServerStatus, can: Can): PowerChoice[] {
  const { allowed } = status, settled = !locked(status);
  const list: PowerChoice[] = [];
  if (allowed.restart) list.push("restart", "stop");
  if (allowed.prepare) list.push("prepare");
  if (allowed.cancel && mainChoice(status)?.action !== "cancel") list.push("cancel");
  if (settled && status.running && can("operate_instance")) list.push("armUpgrade", "reboot");
  if (settled && can("manage_instances")) list.push("remove");
  return list;
}

/** Everything except the console waits until the deployment or the review is over */
export const locked = ({ review, switching, prepared }: ServerStatus) => review || switching || prepared;

export function serverTone({ runtime: { state, deployment } }: Instance, status: ServerStatus): Tone {
  if (status.review || state === "crashed") return "bad";
  if (status.switching) return "warn";
  if (!status.running) return deployment?.phase === "failed" ? "bad" : "off";
  return status.fresh ? status.fresh.ready ? "ok" : "warn" : "lost";
}
