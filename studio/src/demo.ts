import type { DemoTransport } from "./api.ts";
import type { ConfigEntry, Hot, Incident, Instance, Profile } from "./types.ts";
import { presets } from "./context.ts";
import { standardConfigs } from "./samples.ts";
import { demoAtelier } from "./demo-atelier.ts";
import { t } from "./i18n.ts";

function instance(id: string, name: string): Instance {
  return {
    id,
    name,
    repo_url: presets.nova.repo,
    branch: "master",
    dme_path: "tgstation.dme",
    worktree_dir: null,
    auto_pull_interval_mins: 15,
    auto_deploy_mode: "round_end",
    webhook_secret: "preview-hook-" + id,
    http_port: 8390,
    bind_addr: "127.0.0.1",
    byond_native_port: 8392,
    byond_topic_port: 8392,
    byond_hub: "Exadv1.SpaceStation13",
    byond_hub_visibility: "auto",
    byond_hub_password_configured: true,
    byond_hub_address: null,
    ss14_port: 12121,
    ss14_client_pack: "data/ss14/Content.Client.zip",
    ss14_auth: "optional",
    ss14_public_address: "ss14://play.example.org:12121",
    ss14_hub_urls: ["https://hub.spacestation14.com/"],
    ss14_tags: ["lang:zh", "region:asia_e", "rp:med"],
    ss14_desc: "Classic SS13 running on DMRun",
    lenient: true,
    fast_init: true,
    no_cache: false,
    hot_reload: true,
    hot_reload_watch: true,
    defines: ["CBT"],
    auth_mode: "legacy",
    server_name: name,
    server_desc: "",
    server_codebase: "NovaSector",
    server_region: "APAC",
    server_tags: ["SS13"],
    public_url: "",
    hub_url: "",
    hub_public_key: "",
    admin_token: "",
    auto_start: true,
    auto_restart: true,
    extra_args: [],
    extra_env: {},
    build_command: [],
    build_triggers: [],
    test_merges: [],
    resolved_worktree_dir: "worktrees/" + id,
    webhook_path: "/api/v1/instances/" + id + "/webhook",
    runtime: {
      state: "stopped",
      git_commit: "8b27a4f",
      previous_commit: "a65d7bc",
      git_dirty: false,
      pending_deploy: false,
      crash_count: 0,
    },
  };
}
const flagship = instance("nova-sector", "NovaSector");
flagship.runtime.state = "running";
flagship.runtime.started_at_ms = Date.now() - 7_240_000;
flagship.runtime.last_pull_at_ms = Date.now() - 260_000;
flagship.runtime.deployment = { phase: "active", last_success_ms: flagship.runtime.started_at_ms,
  active_sha256: "abc4a1bdef", previous_sha256: "9c616ff240", rollback_count: 0 };
flagship.test_merges.push({
  pr_number: 516,
  title: "Engineering shuttle lighting",
  enabled: true,
  commit_sha: "2dc8a91",
  last_status: "merged",
  last_message: "Fast-forward",
});
const fleet = [flagship];
const recording = new Map<string, number>(), standby = new Set<string>();
const archive = { round_id: "42", map_name: "MetaStation", duration_ms: 3820000,
  size_bytes: 34078720, markers_count: 3, kind: "visual", status: "final", path: "data/replays/42.dmrec" };
const partial = { kind: "visual", status: "partial", round_id: "43", map_name: "Delta",
  size_bytes: 131072, path: "data/replays/.pending/43.dmrec.partial" };
const recovered = { ...partial, status: "recovered", path: "data/replays/.recovered/43.recovered.dmrec",
  name: "43.recovered.dmrec", duration_ms: 25000 };
let rescued = false;
const incidents = new Map<string, Incident[]>([[flagship.id, [{
  id: "1", captured_unix_ms: Date.now() - 45000, tick: 139800, spike_ms: 99, budget_ms: 50,
  trigger_reason: "lag_spike", client_count: 26,
}]]]);
let serial = 1;
function telemetry(i: Instance) {
  const secs = Math.floor((Date.now() - (i.runtime.started_at_ms ?? Date.now())) / 1000),
    online = i.runtime.state === "running",
    players = online ? 26 + Math.round(3 * Math.sin(secs / 33)) : 0,
    hub = (i.byond_hub ?? "").trim(),
    vis = i.byond_hub_visibility === "hidden" ? "hidden" : "visible",
    registered = online && !!hub && vis === "visible",
    byond_hub = {
      enabled: !!hub,
      hub,
      visibility: vis,
      address: i.byond_hub_address ?? "",
      registered,
      password_configured: !!i.byond_hub_password_configured,
      last_heartbeat_age_secs: registered ? secs % 30 : null,
      last_error: null,
      status_text: online ? `Players: ${players}` : "",
      players,
    };
  i.runtime.telemetry = {
    raw_status: { next_round_standby: standby.has(i.id), byond_hub },
    byond_hub,
    online,
    ready: online,
    phase: online ? "playing" : "offline",
    players,
    tick: online ? secs * 20 : 0,
    tick_lag_ms: online ? +(12.5 + 2 * Math.sin(secs / 8)).toFixed(2) : 0,
    uptime_secs: online ? secs : 0,
    boot: 1,
    world_name: i.name,
    sampled_at_ms: Date.now(),
    save_warnings: 0,
    runtime_errors: 0,
    round: online ? {
      first_view_ms: 870,
      fast_init: {ticks: 42, overruns: 1, max_ms: 56, input_wait_ms: 0},
      first: {ticks: 1200, overruns: 6, max_ms: 62, input_wait_ms: 26},
      second: {ticks: 1200, overruns: 0, max_ms: 20, input_wait_ms: 7},
      steady: {ticks: 122500, overruns: 0, max_ms: 13.4, input_wait_ms: 6.5},
    } : undefined,
  };
}
const configs = new Map<string, string>();
const defaults = [
  '{\n  "defines": ["CBT"],\n  "hot_reload": true\n}\n',
  "SERVERNAME NovaSector\nALLOW_WEBCLIENT\n",
  "VOTE_DELAY 60\n",
  "preview_admin = Host\n",
  "Welcome aboard NovaSector.\n",
];
const folders = new Map<string, { files: Set<string>; folders: Set<string> }>();
function demoFolder(id: string) {
  if (!folders.has(id)) folders.set(id, { files: new Set(standardConfigs), folders: new Set(["config/title_music"]) });
  return folders.get(id)!;
}
const demoText = (id: string, file: string) =>
  configs.get(id + "/" + file) ?? defaults[standardConfigs.indexOf(file)] ?? "";
function entries(raw: string, json: boolean): ConfigEntry[] {
  if (json) {
    return Object.entries(JSON.parse(raw)).map(([key, v], i) => ({
      line: i + 1,
      key,
      value: typeof v === "string" ? v : JSON.stringify(v),
      kind: typeof v,
      comment: "",
    }));
  }
  return raw.trimEnd().split("\n").map((line, i) => {
    const [key, ...rest] = line.split(/\s+/);
    return {
      line: i + 1,
      key,
      value: rest.join(" "),
      kind: !key ? "blank" : key.startsWith("#") ? "comment" : "string",
      comment: line.slice(1),
    };
  });
}
const hotDefault: Hot = {
  enabled: true,
  watch: true,
  watch_client: true,
  interval_ms: 500,
  configured_interval_ms: 500,
  watched_files: 148,
  rsc_rev: 12,
  skin_rev: 3,
  client_rev: 7,
  reload_count: 6,
  failed_reload_count: 0,
  last_reload_ms: 18,
  last_changed_files: ["code/modules/shuttle/engine.dm"],
  recompiled_procs: ["/obj/machinery/shuttle/engine/process"],
  total_procs_reloaded: 14,
  total_assets_reloaded: 3,
  errors: [],
};
const sessions = new Map<string, { hot: Hot; active: boolean }>();
const profile: Profile = {
  ticks: { count: 120, mean_ms: 12.8 },
  phases_ms: { vm: 71, gc: 8, view: 16, input: 4, hot_reload: 1 },
  top_procs: [{
    name: "/datum/controller/master/Loop",
    calls: 120,
    self_ms: 520,
    total_ms: 780,
    share_pct: 54,
  }, {
    name: "/datum/controller/subsystem/atmos/fire",
    calls: 60,
    self_ms: 310,
    total_ms: 385,
    share_pct: 32,
  }],
  top_natives: [{ name: "view", calls: 2160, total_ms: 48, share_pct: 62 }, {
    name: "get_dist",
    calls: 5490,
    total_ms: 16,
    share_pct: 21,
  }],
};
export const demoTransport: DemoTransport = (path, { method = "GET", query = {}, body = {} }) => {
  const b = body as Record<string, unknown>;
  if (path.startsWith("atelier/")) return demoAtelier(path.slice(8), query, b);
  if (path === "instances") {
    if (method === "POST") {
      const i = Object.assign(instance("preview-" + (++serial), String(b.name)), b);
      fleet.push(i);
      return i;
    }
    fleet.forEach(telemetry);
    return structuredClone(fleet);
  }
  if (path.startsWith("dev/")) {
    if (path === "dev/replays") return [archive, rescued ? recovered : partial,
      { kind: "deterministic", status: "final", path: "audit.dmreplay", size_bytes: 2048 }];
    if (path === "dev/replays/verify") {
      return { passed: true, elapsed_ms: 47, exit_code: 0, stderr: "[demo] 40 checkpoints" };
    }
    const id = String(query.instance ?? b.instance_id ?? flagship.id);
    if (!sessions.has(id)) sessions.set(id, { hot: structuredClone(hotDefault), active: false });
    const session = sessions.get(id)!;
    if (path.endsWith("toolchain")) {
      return Object.fromEntries(
        ["dmrun-lsp", "dmrun-dap", "dmrun-pack", "./dm"].map(
          (k) => [k, { available: true }],
        ),
      );
    }
    if (path.endsWith("hot-reload")) {
      if (method === "POST") {
        session.hot.reload_count++;
        session.hot.total_procs_reloaded++;
        session.hot.rsc_rev++;
      }
      return session.hot;
    }
    if (path.endsWith("/start")) session.active = true;
    if (path.endsWith("/stop")) session.active = false;
    if (query.format === "chrome") {
      return { traceEvents: [{ ph: "X", name: "world.tick", pid: 1, tid: 1, ts: 0, dur: 12800 }] };
    }
    if (path.includes("/profile/")) return { ...profile, active: session.active };
  }
  const [, id, ...suffix] = path.split("/"), op = suffix.join("/");
  const i = fleet.find((i) => i.id === decodeURIComponent(id));
  if (!i) throw Error(t("missing"));
  if (suffix[0] === "incidents") {
    const list = incidents.get(id) ?? [];
    if (!suffix[1]) return list.slice();
    if (suffix[1] === "capture" && method === "POST") {
      list.unshift({ id: String(++serial), captured_unix_ms: Date.now(), tick: i.runtime.telemetry?.tick ?? 0,
        spike_ms: 99, budget_ms: 50, trigger_reason: "manual", client_count: 26 });
      incidents.set(id, list);
      return { ok: true };
    }
    const item = list.find(r => r.id === suffix[1]);
    if (!item) throw Error(t("missing"));
    return { manifest: item, ticks: [
      { tick: item.tick - 1, vm_ms: 22, gc_ms: 1, view_ms: 9, input_ms: 0 },
      { tick: item.tick, vm_ms: 71, gc_ms: 8, view_ms: 16, input_ms: 4 },
    ], heap_summary: { total_objs: 24910, live_lists: 1506, gc_pending: 47, gc_collecting: 9,
      top_types: [["/turf/open/floor", 10481], ["/obj/item", 3245]] },
      stacks_folded: "tick;vm;/mob/Life 52000\ntick;vm;/datum/controller/subsystem/atmos/fire 19000" };
  }
  if (op === "replay/recover" && method === "POST") {
    const found = !rescued && i === flagship;
    if (found) rescued = true;
    return { recovered: found ? [{ name: recovered.name, incomplete: true, discarded_tail_bytes: 38 }] : [],
      skipped: 0, errors: [] };
  }
  if (op === "replays") return [archive];
  if (/^replay\/(archives|config|delete)$/.test(op)) {
    const c = (i as unknown as { _rc?: Record<string, unknown> })._rc ??= {
      enabled: true, record_hz: 5, keyframe_secs: 15, max_disk_mib: 4096, max_rounds: 50,
      publish_after_round_end: true, include_chat: true, include_statpanel: true,
    };
    if (op === "replay/config" && method === "POST") Object.assign(c, b);
    const storage = { archive_count: 1, archive_bytes: archive.size_bytes, pending_count: 0, pending_bytes: 0,
      total_bytes: archive.size_bytes, max_disk_mib: c.max_disk_mib, max_rounds: c.max_rounds, disk_available_bytes: 336e9 };
    return op === "replay/archives" ? { items: [{ ...archive, published: c.publish_after_round_end }], storage, config: c }
      : op === "replay/delete" ? { deleted: true, id: b.id, storage }
      : { recording: recording.has(id), ticks: 0, bytes: 0, config: c, storage };
  }
  if (op.startsWith("hot-reload/")) {
    const s = sessions.get(id) ?? (sessions.set(id, { hot: structuredClone(hotDefault), active: false }), sessions.get(id)!);
    if (op === "hot-reload/config" && method === "POST") Object.assign(s.hot, b);
    else if (op === "hot-reload/trigger") s.hot.reload_count++;
    else if (op === "hot-reload/reload-client") s.hot.client_rev++;
    return { ...s.hot, enabled: i.hot_reload };
  }
  if (op === "prewarm-next-round") standby.add(id);
  if (op === "replay/start") recording.set(id, Date.now());
  if (op === "replay/stop") recording.delete(id);
  if (op === "replay/status") {
    const ticks = Math.floor((Date.now() - (recording.get(id) ?? Date.now())) / 50);
    return { recording: recording.has(id), ticks, bytes: ticks * 128,
      recovered: rescued && i === flagship ? [recovered] : [] };
  }
  if (!op) {
    if (method === "DELETE") fleet.splice(fleet.indexOf(i), 1);
    else if (method === "PUT" || method === "PATCH") {
      const { byond_hub_password, clear_byond_hub_password, ...rest } = b;
      if (clear_byond_hub_password === true || byond_hub_password === "" || byond_hub_password === null) {
        i.byond_hub_password_configured = false;
      } else if (typeof byond_hub_password === "string" && byond_hub_password.length > 0) {
        i.byond_hub_password_configured = true;
      }
      Object.assign(i, rest);
    }
    return i;
  }
  if (["start", "restart", "stop"].includes(op)) {
    standby.delete(id);
    recording.delete(id);
    const d = i.runtime.deployment;
    if (op === "start" && d?.phase === "prepared_offline") {
      i.runtime.previous_commit = i.runtime.git_commit;
      i.runtime.git_commit = d.candidate_commit;
      i.runtime.deployment = {...d, phase: "active", candidate_commit: undefined, last_success_ms: Date.now()};
    }
    i.runtime.state = op === "stop" ? "stopped" : "running";
    i.runtime.started_at_ms = Date.now();
    i.runtime.pending_deploy = false;
  } else if (op === "deploy" && i.runtime.state === "stopped" && b.mode === "manual") {
    i.runtime.deployment = {rollback_count:0, ...i.runtime.deployment,
      phase:"prepared_offline", blocked:undefined, candidate_commit:"f41d313"};
  } else if (op === "deploy-round-end" || op === "cancel-deploy") {
    const pending = op === "deploy-round-end";
    i.runtime.pending_deploy = pending;
    i.runtime.deployment = { rollback_count: 0, ...i.runtime.deployment,
      phase: pending ? "waiting" : "cancelled", blocked: pending ? "players" : undefined,
      candidate_commit: pending ? "f41d313" : undefined };
  }
  else if (op === "git/sync" || op === "git/rollback") {
    const rt = i.runtime, prev = rt.git_commit;
    rt.git_commit = op.endsWith("sync")
      ? (++serial * 745693).toString(16).padStart(7, "0")
      : rt.previous_commit;
    rt.previous_commit = prev;
    rt.last_pull_at_ms = Date.now();
    i.test_merges.filter((p) => p.enabled).forEach((p) => {
      p.last_status = "merged";
      p.commit_sha = rt.git_commit;
    });
    return {
      commit: rt.git_commit,
      previous_commit: prev,
      branch: i.branch,
      changed_files: ["code/world.dm"],
      message: t("done"),
      has_conflicts: false,
    };
  } else if (op.startsWith("test-merges")) {
    const n = Number(suffix[1] ?? b.pr_number), pr = i.test_merges.find((p) => p.pr_number === n);
    if (method === "DELETE" && pr) i.test_merges.splice(i.test_merges.indexOf(pr), 1);
    else if (method === "PATCH" && pr) Object.assign(pr, b);
    else if (pr) throw Error(t("duplicate"));
    else {i.test_merges.push({
        pr_number: n,
        title: String(b.title ?? ""),
        enabled: true,
        last_status: "pending",
        last_message: "",
      });}
  } else if (op === "configs") {
    const { files, folders } = demoFolder(id);
    return {
      files: [...files].map((path) => ({ path, exists: true, writable: true, size_bytes: new Blob([demoText(id, path)]).size })),
      folders: [...folders],
    };
  } else if (op === "configs/folder") {
    demoFolder(id).folders[method === "DELETE" ? "delete" : "add"](String(query.path));
    return { ok: true };
  } else if (op === "configs/upload") {
    demoFolder(id).files.add(String(query.path));
    return { ok: true };
  } else if (op === "configs/download") return new Blob([demoText(id, String(query.path))]);
  else if (op === "configs/file" && method === "DELETE") {
    demoFolder(id).files.delete(String(query.path));
    return { ok: true };
  } else if (op === "configs/file") {
    const file = String(query.path ?? b.path), key = id + "/" + file, json = file.endsWith(".json");
    const raw = String(b.raw ?? demoText(id, file));
    const payload = {
      path: file,
      raw,
      entries: entries(raw, json),
      format: json ? "json" : "ss13_txt",
      size_bytes: new TextEncoder().encode(raw).length,
      modified_ms: Date.now(),
    };
    if (method === "PUT") {
      configs.set(key, raw);
      demoFolder(id).files.add(file);
      return { ...payload, backup_path: "backups/" + key + ".bak" };
    }
    return payload;
  } else if (op === "logs") {
    return [{ ts: Date.now(), stream: "stdout", line: "[world] NovaSector station initialized" }, {
      ts: Date.now(),
      stream: "runtime.log",
      line: "[INFO] Round controller ready",
    }];
  }
  return i;
};
