import type { DemoTransport } from "./api.ts";
import type { ConfigEntry, Hot, Instance, Profile } from "./types.ts";
import { presets } from "./context.ts";
import { snippets, standardConfigs } from "./samples.ts";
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
    lenient: true,
    fast_init: true,
    no_cache: false,
    hot_reload: true,
    hot_reload_watch: true,
    defines: ["CBT"],
    auth_mode: "legacy",
    server_name: name,
    server_desc: "",
    server_region: "APAC",
    server_tags: ["SS13"],
    public_url: "",
    hub_url: "",
    hub_public_key: "",
    admin_token: "",
    auto_restart: true,
    extra_args: [],
    extra_env: {},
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
let serial = 1;
function telemetry(i: Instance) {
  const secs = Math.floor((Date.now() - (i.runtime.started_at_ms ?? Date.now())) / 1000),
    online = i.runtime.state === "running";
  i.runtime.telemetry = {
    online,
    ready: online,
    phase: online ? "playing" : "offline",
    players: online ? 26 + Math.round(3 * Math.sin(secs / 33)) : 0,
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
    const id = String(query.instance ?? b.instance_id ?? flagship.id);
    if (!sessions.has(id)) sessions.set(id, { hot: structuredClone(hotDefault), active: false });
    const session = sessions.get(id)!;
    if (path.endsWith("toolchain")) {
      return Object.fromEntries(
        ["dmrun-lsp", "dmrun-dap", "dmrun-pack", "./dm", "BYOND 516", ".dmreplay"].map(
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
    if (path === "dev/repro") {
      const i = Object.values(snippets).indexOf(String(b.code).trim());
      const out = ["42", "Engineering", "1,1,1"][i];
      return {
        ok: i >= 0,
        matched: i >= 0,
        byond_available: true,
        dmrun_stdout: out ?? "",
        byond_stdout: out ?? "",
        dmrun_ms: 7,
        byond_ms: 42,
        error: i < 0 ? t("sampleOnly") : undefined,
      };
    }
  }
  const [, id, ...suffix] = path.split("/"), op = suffix.join("/");
  const i = fleet.find((i) => i.id === decodeURIComponent(id));
  if (!i) throw Error(t("missing"));
  if (!op) {
    if (method === "DELETE") fleet.splice(fleet.indexOf(i), 1);
    else if (method === "PUT") Object.assign(i, b);
    return i;
  }
  if (["start", "restart", "stop"].includes(op)) {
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
  } else if (op === "configs") return standardConfigs.map((path) => ({ path, exists: true }));
  else if (op === "configs/file") {
    const file = String(query.path ?? b.path), key = id + "/" + file, json = file.endsWith(".json");
    const raw = String(b.raw ?? configs.get(key) ?? defaults[standardConfigs.indexOf(file)] ?? "");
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
