import { studioPath } from "../paths.ts";
import type { Can } from "../server-state.ts";
import { hotInterval, joinDiskMib, splitDiskMib, whole } from "../setting-values.ts";
import type { Hot, Instance, ReplayConfig, SaveInstanceResult } from "../types.ts";
export {
  COMMUNITY_CONFLICT_ENV_KEYS,
  detectCommunityConflicts,
  resolveCommunityConflicts,
  type CommunityConflict,
  type CommunityConflictEnvKey,
  type CommunityFormFields,
  type ResolvedCommunityConflicts,
} from "../community-conflicts.ts";

export const SECTIONS = [
  "repository", "deployment", "merges", "webhook", "start", "hot", "recordings", "network", "byond_hub", "ss14", "runtime", "community",
] as const;
export type SectionId = typeof SECTIONS[number];
export interface Setting {
  key: string;
  section: SectionId;
  kind: "text" | "file" | "folder" | "secret" | "number" | "disk" | "check" | "choice" | "tags" | "lines" | "env";
  /** Who may change it, a setting for the owner is not even shown to others */
  right?: "policy" | "address" | "branch" | "owner";
  options?: readonly string[];
  required?: boolean;
  min?: number;
  max?: number;
  step?: number;
  initial?: unknown;
}

const one = (section: SectionId, key: string, kind: Setting["kind"], more: Partial<Setting> = {}): Setting => ({ key, section, kind, ...more });
const port = { min: 1, max: 65535 };

export const SETTINGS: readonly Setting[] = [
  one("repository", "repo_url", "folder", { right: "address" }),
  one("repository", "branch", "text", { right: "branch" }),
  one("repository", "auto_pull_interval_mins", "number", { right: "policy", min: 0, step: 1 }),
  one("deployment", "auto_deploy_mode", "choice", { right: "policy", options: ["hot_reload", "round_end", "immediate", "manual"] }),
  one("webhook", "webhook_secret", "secret", { right: "owner" }),
  one("start", "auto_start", "check"),
  one("start", "auto_restart", "check"),
  one("hot", "hot_reload", "check"),
  one("hot", "hot_reload_watch", "check"),
  one("hot", "hot_reload_interval_ms", "number", { min: 250, max: 10000, step: 50, initial: 500 }),
  one("recordings", "replay_enabled", "check", { initial: true }),
  one("recordings", "replay_publish", "check", { initial: true }),
  one("recordings", "replay_include_chat", "check", { initial: true }),
  one("recordings", "replay_include_statpanel", "check", { initial: true }),
  one("recordings", "replay_record_hz", "number", { min: 1, max: 100, step: 1, initial: 2 }),
  one("recordings", "replay_keyframe_secs", "number", { min: 1, step: 1, initial: 180 }),
  one("recordings", "replay_max_disk_mib", "disk", { min: 0, initial: 4096 }),
  one("recordings", "replay_max_rounds", "number", { min: 0, step: 1, initial: 50 }),
  one("network", "bind_addr", "text", { required: true }),
  one("network", "http_port", "number", { ...port, required: true }),
  one("network", "byond_native_port", "number", port),
  one("network", "byond_topic_port", "number", port),
  one("network", "public_url", "text"),
  one("byond_hub", "byond_hub", "text", { right: "owner" }),
  one("byond_hub", "byond_hub_visibility", "choice", { right: "owner", options: ["auto", "visible", "hidden"], initial: "auto" }),
  one("byond_hub", "byond_hub_address", "text", { right: "owner" }),
  one("byond_hub", "byond_hub_password", "secret", { right: "owner" }),
  one("byond_hub", "clear_byond_hub_password", "check", { right: "owner", initial: false }),
  one("ss14", "ss14_port", "number", { ...port, right: "owner" }),
  one("ss14", "ss14_auth", "choice", { right: "owner", options: ["optional", "required", "disabled"], initial: "optional" }),
  one("ss14", "ss14_client_pack", "text", { right: "owner" }),
  one("ss14", "ss14_public_address", "text", { right: "owner" }),
  one("ss14", "ss14_hub_urls", "lines", { right: "owner" }),
  one("ss14", "ss14_tags", "tags", { right: "owner" }),
  one("ss14", "ss14_desc", "text", { right: "owner" }),
  one("runtime", "name", "text", { required: true }),
  one("runtime", "dme_path", "file", { required: true }),
  one("runtime", "worktree_dir", "folder", { right: "owner" }),
  one("runtime", "lenient", "check"),
  one("runtime", "fast_init", "check"),
  one("runtime", "no_cache", "check"),
  one("runtime", "auth_mode", "choice", { options: ["legacy", "pubkey", "email", "email-verify", "sso"] }),
  one("runtime", "defines", "tags"),
  one("runtime", "extra_args", "lines", { right: "owner" }),
  one("runtime", "build_command", "lines", { right: "owner" }),
  one("runtime", "build_triggers", "lines", { right: "owner" }),
  one("runtime", "extra_env", "env", { right: "owner" }),
  one("community", "server_name", "text"),
  one("community", "server_desc", "text"),
  one("community", "server_codebase", "text"),
  one("community", "server_region", "text"),
  one("community", "server_tags", "tags"),
  one("community", "hub_url", "text"),
  one("community", "hub_public_key", "text"),
  one("community", "admin_token", "secret", { right: "owner" }),
];
export const WATCH_CLIENT = one("hot", "watch_client", "check");
const BY_KEY = new Map([...SETTINGS, WATCH_CLIENT].map((setting) => [setting.key, setting]));

export type Access = "edit" | "read" | "hide";
export type Form = Record<string, unknown>;
export type MergeEdit = { kind: "add"; title: string; enabled: boolean } | { kind: "set"; enabled: boolean } | { kind: "remove" };
export type Part = "settings" | "merges" | "replay" | "hot";
export interface MergeCall {
  pr: number;
  method: "POST" | "PATCH" | "DELETE";
  body?: object;
}
export interface SavePlan {
  settings?: Form;
  merges: MergeCall[];
  replay?: Omit<ReplayConfig, "dir" | "mode">;
  hot?: { watch: boolean; watch_client?: boolean; interval_ms: number };
}
export interface Send {
  settings(body: Form): Promise<unknown>;
  merge(call: MergeCall): Promise<unknown>;
  replay(config: NonNullable<SavePlan["replay"]>): Promise<unknown>;
  hot(config: NonNullable<SavePlan["hot"]>): Promise<unknown>;
}

export interface ByondHubSummary {
  tone: "ok" | "amber" | "bad" | "";
  stateKey: string;
  hub: string;
  address: string;
  heartbeatAgeSecs?: number | null;
  error?: string | null;
  live: boolean;
}

export function byondHubInfo(instance: Instance): ByondHubSummary | undefined {
  const live = instance.runtime.telemetry?.byond_hub ?? instance.runtime.telemetry?.raw_status?.byond_hub;
  const running = instance.runtime.state === "running";
  const cfgHub = (instance.byond_hub ?? "").trim();
  const hub = (live?.hub || cfgHub).trim();
  const address = (live?.address || instance.byond_hub_address || "").trim();
  if (running && live) {
    if (live.last_error) {
      return { tone: "bad", stateKey: "srv_byondHub_error", hub, address, heartbeatAgeSecs: live.last_heartbeat_age_secs, error: live.last_error, live: true };
    }
    if (live.registered) {
      return { tone: "ok", stateKey: "srv_byondHub_registered", hub, address, heartbeatAgeSecs: live.last_heartbeat_age_secs, live: true };
    }
    if (live.enabled) {
      const hidden = live.visibility === "hidden";
      return { tone: hidden ? "" : "amber", stateKey: hidden ? "srv_byondHub_hidden" : "srv_byondHub_pending", hub, address, heartbeatAgeSecs: live.last_heartbeat_age_secs, live: true };
    }
    if (!cfgHub) return undefined;
  }
  if (!cfgHub) return undefined;
  const hidden = instance.byond_hub_visibility === "hidden";
  return { tone: "", stateKey: hidden ? "srv_byondHub_hidden" : "srv_byondHub_configured", hub: cfgHub, address, live: false };
}

export const hasDock = (can: Can) => can("manage_git") || can("operate_instance");

export function access({ right }: Setting, instance: Instance, can: Can): Access {
  if (right === "policy") return "edit";
  if (right === "address") return can("manage_instances") ? "edit" : "read";
  if (right === "branch") return canEditSource(instance, can) ? "edit" : "read";
  if (right === "owner") return can("manage_instances") ? "edit" : "hide";
  return can("manage_git") ? "edit" : "hide";
}

export const canEditSource = (instance: Instance, can: Can) => can("manage_instances") || !instance.build_command?.length;

export function formOf(instance: Instance, hot?: Hot): Form {
  const form = Object.fromEntries(SETTINGS.map((setting) => [setting.key, toForm(setting, instance)]));
  return typeof hot?.watch_client === "boolean" ? { ...form, watch_client: hot.watch_client } : form;
}

function toForm({ key, kind, initial }: Setting, instance: Instance): unknown {
  if (key === "byond_hub_password") return "";
  if (key === "clear_byond_hub_password") return false;
  const value = instance[key as keyof Instance] ?? initial;
  if (kind === "check") return Boolean(value);
  if (kind === "disk") return splitDiskMib(value as number);
  if (kind === "tags") return [...value as string[] ?? []];
  if (kind === "lines") return (value as string[] ?? []).join("\n");
  if (kind === "env") return Object.entries(value ?? {});
  if (kind === "file" && key === "dme_path" || key === "worktree_dir") return studioPath(String(value ?? ""));
  if (key === "auto_deploy_mode" && instance.external_managed && value !== "manual") return "hot_reload";
  return String(value ?? "");
}

export function toBody({ key, kind, min, max, initial }: Setting, form: unknown): unknown {
  if (kind === "disk") return joinDiskMib(...form as [string, string]);
  if (key === "ss14_hub_urls") {
    return String(form ?? "").split(/[\n,]+/).map((line) => line.trim()).filter(Boolean);
  }
  if (key === "ss14_tags") {
    return (form as string[] ?? []).flatMap((item) => String(item).split(",")).map((tag) => tag.trim()).filter(Boolean);
  }
  if (kind === "lines") return (form as string).split("\n").filter((line) => line.trim());
  if (kind === "env") return Object.fromEntries((form as [string, string][]).filter(([name]) => name));
  if (kind === "file" || kind === "folder") return studioPath(form as string);
  if (
    key === "byond_hub" || key === "byond_hub_address"
    || key === "ss14_client_pack" || key === "ss14_public_address" || key === "ss14_desc"
    || key === "server_codebase"
  ) {
    return String(form ?? "").trim();
  }
  if (kind !== "number") return form;
  if (key.endsWith("_port")) return form ? Number(form) : null;
  return key === "hot_reload_interval_ms" ? hotInterval(form) : whole(form, min ? Number(initial) : 0, min, max);
}

const equal = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

/** Unsaved work on one server. Only differences are kept, so a fresh status can never undo them */
export class ServerEdits {
  readonly form = new Map<string, unknown>();
  readonly merges = new Map<number, MergeEdit>();
  readonly files: Map<string, string>;
  /** Saved, but the running server did not take it yet */
  readonly pending = new Set<"replay" | "hot">();
  readonly failed = new Map<Part, string>();
  lastSaveResult?: SaveInstanceResult;
  saving = false;
  changed: () => void;

  constructor(changed: () => void = () => {}) {
    this.changed = changed;
    this.files = new Drafts(() => this.changed());
  }

  get count(): number {
    return this.form.size + this.merges.size;
  }

  get unsaved(): boolean {
    return this.count + this.files.size > 0;
  }

  put(key: string, value: unknown, base: Form): void {
    const setting = BY_KEY.get(key)!;
    if (equal(toBody(setting, value), toBody(setting, base[key]))) this.form.delete(key);
    else this.form.set(key, value);
    this.changed();
  }

  value(key: string, base: Form): unknown {
    return this.form.has(key) ? this.form.get(key) : base[key];
  }

  merge(pr: number, edit: MergeEdit | undefined, instance: Instance): void {
    const known = instance.test_merges?.find((item) => item.pr_number === pr);
    const same = !edit || (edit.kind === "add" ? false : !known || edit.kind === "set" && edit.enabled === known.enabled);
    if (same) this.merges.delete(pr);
    else if (edit) this.merges.set(pr, edit.kind === "add" && known ? { kind: "set", enabled: edit.enabled } : edit);
    if (known && edit?.kind === "add" && known.enabled === edit.enabled) this.merges.delete(pr);
    this.changed();
  }

  /** Drops what someone else has already saved the same way */
  settle(base: Form, instance: Instance): void {
    const before = this.count;
    for (const [key, value] of this.form) {
      const setting = BY_KEY.get(key)!;
      if (key in base && equal(toBody(setting, value), toBody(setting, base[key]))) this.form.delete(key);
    }
    for (const [pr, edit] of this.merges) {
      const known = instance.test_merges?.find((item) => item.pr_number === pr);
      if (known ? edit.kind !== "remove" && edit.enabled === known.enabled : edit.kind !== "add") this.merges.delete(pr);
    }
    if (this.count !== before) this.changed();
  }

  discard(): void {
    this.form.clear();
    this.merges.clear();
    this.failed.clear();
    this.lastSaveResult = undefined;
    this.changed();
  }
}

class Drafts extends Map<string, string> {
  private readonly told: () => void;
  constructor(told: () => void) {
    super();
    this.told = told;
  }
  set(key: string, value: string): this {
    super.set(key, value);
    this.told();
    return this;
  }
  delete(key: string): boolean {
    const had = super.delete(key);
    if (had) this.told();
    return had;
  }
}

export function savePlan(instance: Instance, edits: ServerEdits, base: Form, can: Can, hot?: Hot): SavePlan {
  const plan: SavePlan = { merges: [] };
  const allowed = SETTINGS.filter((setting) => edits.form.has(setting.key) && access(setting, instance, can) === "edit");
  if (allowed.length) {
    const body: Form = {};
    const clearingHubPw = allowed.some(({ key }) => key === "clear_byond_hub_password")
      && Boolean(edits.form.get("clear_byond_hub_password"));
    for (const setting of allowed) {
      if (setting.key === "clear_byond_hub_password") {
        if (clearingHubPw) body.clear_byond_hub_password = true;
        continue;
      }
      if (setting.key === "byond_hub_password") {
        const pw = String(edits.form.get(setting.key) ?? "");
        if (!clearingHubPw && pw.length > 0) body.byond_hub_password = pw;
        continue;
      }
      body[setting.key] = toBody(setting, edits.form.get(setting.key));
    }
    if (Object.keys(body).length) plan.settings = body;
  }
  if (canEditSource(instance, can)) {
    for (const [pr, edit] of edits.merges) {
      plan.merges.push(edit.kind === "remove" ? { pr, method: "DELETE" }
        : edit.kind === "set" ? { pr, method: "PATCH", body: { enabled: edit.enabled } }
        : { pr, method: "POST", body: { pr_number: pr, title: edit.title, enabled: edit.enabled } });
    }
  }
  const value = <T>(key: string) => toBody(BY_KEY.get(key)!, edits.value(key, base)) as T;
  const touched = (section: SectionId) => allowed.some((setting) => setting.section === section);
  const running = instance.runtime.state === "running";
  if (running && can("manage_replays") && (touched("recordings") || edits.pending.has("replay"))) {
    plan.replay = {
      enabled: value("replay_enabled"), publish_after_round_end: value("replay_publish"), include_chat: value("replay_include_chat"),
      include_statpanel: value("replay_include_statpanel"), record_hz: value("replay_record_hz"),
      keyframe_secs: value("replay_keyframe_secs"), max_disk_mib: value("replay_max_disk_mib"), max_rounds: value("replay_max_rounds"),
    };
  }
  const watch = allowed.some(({ key }) => key === "hot_reload_watch" || key === "hot_reload_interval_ms") || edits.form.has("watch_client");
  if (running && hot?.enabled && can("manage_hot_reload") && (watch || edits.pending.has("hot"))) {
    plan.hot = { watch: value("hot_reload_watch"), interval_ms: value("hot_reload_interval_ms") };
    if (typeof hot.watch_client === "boolean") plan.hot.watch_client = value("watch_client");
  }
  return plan;
}

/** Sends every part, a part that fails keeps its edits. Returns the values that are saved now */
export async function saveEdits(plan: SavePlan, edits: ServerEdits, send: Send): Promise<Form> {
  const saved: Form = {}, sent = new Map(edits.form);
  edits.failed.clear();
  edits.lastSaveResult = undefined;
  edits.saving = true;
  edits.changed();
  const attempt = async (part: Part, work: () => Promise<unknown>, note = "") => {
    try {
      await work();
      return true;
    } catch (error) {
      const text = note + (error instanceof Error ? error.message : String(error));
      edits.failed.set(part, [edits.failed.get(part), text].filter(Boolean).join("\n"));
      return false;
    }
  };
  const done = (key: string) => {
    saved[key] = sent.get(key);
    if (equal(edits.form.get(key), sent.get(key))) edits.form.delete(key);
  };
  try {
    const { settings } = plan;
    let settingsResult: SaveInstanceResult | undefined;
    const kept = !settings || await attempt("settings", async () => {
      const res = await send.settings(settings);
      if (res && typeof res === "object") settingsResult = res as SaveInstanceResult;
    });
    if (settings && kept) {
      edits.lastSaveResult = settingsResult;
      Object.keys(settings).forEach(done);
      // Never retain write-only BYOND Hub secrets or clear toggles in form baselines.
      if ("byond_hub_password" in settings) saved.byond_hub_password = "";
      if ("clear_byond_hub_password" in settings) {
        saved.clear_byond_hub_password = false;
        if (equal(edits.form.get("byond_hub_password"), sent.get("byond_hub_password"))) {
          edits.form.delete("byond_hub_password");
        }
      }
      // A server without hot deployment stores another mode than the one that was asked for
      if ("auto_deploy_mode" in settings) saved.auto_deploy_mode = settings.auto_deploy_mode;
    }
    for (const call of plan.merges) {
      const edit = edits.merges.get(call.pr);
      if (await attempt("merges", () => send.merge(call), `#${call.pr}: `) && edits.merges.get(call.pr) === edit) edits.merges.delete(call.pr);
    }
    const { replay, hot } = plan;
    if (kept && replay) edits.pending[await attempt("replay", () => send.replay(replay)) ? "delete" : "add"]("replay");
    if (kept && hot) {
      const applied = await attempt("hot", () => send.hot(hot));
      edits.pending[applied ? "delete" : "add"]("hot");
      if (applied && "watch_client" in hot && sent.has("watch_client")) done("watch_client");
    }
  } finally {
    edits.saving = false;
    edits.changed();
  }
  return saved;
}
