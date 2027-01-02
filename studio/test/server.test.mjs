import assert from "node:assert/strict";
import test from "node:test";
import { locked, mainChoice, powerChoices, serverTone } from "../src/desk/server-choice.ts";
import {
  access, byondHubInfo, detectCommunityConflicts, formOf, hasDock, resolveCommunityConflicts, saveEdits, savePlan,
  ServerEdits, SETTINGS,
} from "../src/desk/server-settings.ts";
import { TabList } from "../src/desk/tabs.ts";
import { serverStatus } from "../src/server-state.ts";

const VIEW = ["view_fleet", "view_replays", "view_incidents", "view_players"];
const ROLES = {
  owner: undefined,
  operator: [...VIEW, "operate_instance", "manage_git", "manage_replays", "manage_hot_reload"],
  developer: [...VIEW, "manage_hot_reload", "read_configs"],
  viewer: VIEW,
};
const can = (role) => (permission) => !ROLES[role] || ROLES[role].includes(permission);
const server = (runtime = {}, more = {}) => ({
  id: "a", name: "A", repo_url: "https://example.org/a.git", worktree_dir: null, branch: "master", auto_pull_interval_mins: 15, auto_deploy_mode: "round_end",
  webhook_secret: "s", http_port: 8400, bind_addr: "127.0.0.1", dme_path: "a.dme", defines: ["X"], extra_args: [], extra_env: { A: "1" },
  server_tags: [], replay_enabled: true, replay_max_disk_mib: 4096, replay_max_rounds: 50, hot_reload_watch: true, build_command: [], build_triggers: [],
  test_merges: [{ pr_number: 5, title: "Five", enabled: true, last_status: "merged", last_message: "" }],
  runtime: { state: "running", telemetry: { online: true, ready: true, players: 1, sampled_at_ms: Date.now() }, last_pull_at_ms: 1, ...runtime }, ...more,
});
const choices = (instance, role) => {
  const status = serverStatus(instance, can(role));
  return [mainChoice(instance, status, can(role))?.label, ...powerChoices(instance, status, can(role))].join();
};

test("the main action and the power menu follow the state and the role", () => {
  const stopped = server({ state: "stopped" });
  const waiting = server({ pending_deploy: true, deployment: { phase: "waiting" } });
  const prepared = server({ state: "stopped", deployment: { phase: "prepared_offline" } });
  const review = server({ state: "orphaned" });
  assert.equal(choices(server(), "owner"), "deploy,restart,stop,armUpgrade,reboot,remove");
  assert.equal(choices(server(), "operator"), "deploy,restart,stop,armUpgrade,reboot");
  assert.equal(choices(stopped, "owner"), "start,prepare,remove");
  assert.equal(choices(waiting, "operator"), "srv_do_cancel,restart,stop,armUpgrade,reboot");
  assert.equal(choices(prepared, "owner"), "activateOffline,cancel");
  assert.equal(choices(review, "owner"), "reviewStart");
  assert.equal(choices(server({ state: "deploying" }), "owner"), "");
  assert.equal(choices(server({}, { external_managed: true }), "owner"), ",armUpgrade,reboot,remove");
  for (const role of ["developer", "viewer"]) for (const item of [server(), stopped, waiting, prepared, review]) assert.equal(choices(item, role), "");
});

test("a server that was never synced offers the sync first and keeps the start", () => {
  const fresh = { state: "stopped", last_pull_at_ms: undefined };
  const noGit = (permission) => permission !== "manage_git";
  assert.equal(choices(server(fresh), "owner"), "sync,start,prepare,remove");
  assert.equal(choices(server(fresh), "operator"), "sync,start,prepare");
  assert.equal(choices(server(fresh), "viewer"), "");
  assert.equal(mainChoice(server(fresh), serverStatus(server(fresh), noGit), noGit).label, "start");
  for (const item of [server({ ...fresh, git_commit: "8b27a4f" }), server(fresh, { worktree_dir: "/srv/station" }), server(fresh, { repo_url: "" })]) {
    assert.match(choices(item, "owner"), /^start,/);
  }
  assert.equal(choices(server({ state: "orphaned", last_pull_at_ms: undefined }), "owner"), "reviewStart");
});

test("the lamp and the lock tell the state", () => {
  const tone = (instance) => serverTone(instance, serverStatus(instance, () => true));
  const lock = (runtime) => locked(serverStatus(server(runtime), () => true));
  assert.equal(tone(server()), "ok");
  assert.equal(tone(server({ telemetry: undefined })), "lost");
  assert.equal(tone(server({ state: "starting" })), "warn");
  assert.equal(tone(server({ state: "stopped" })), "off");
  assert.equal(tone(server({ state: "crashed" })), "bad");
  assert.equal(tone(server({ state: "orphaned" })), "bad");
  assert.deepEqual([lock({}), lock({ state: "starting" }), lock({ state: "orphaned" })], [false, true, true]);
});

test("a server tab is kept, takes the empty tab and goes with its server", () => {
  const list = new TabList();
  list.showServer();
  assert.equal(list.showServer("a").server, "a");
  list.showServer("b");
  assert.equal(list.tabs.length, 3);
  const again = TabList.parse(String(list));
  assert.deepEqual(again.tabs, list.tabs);
  assert.equal(again.active.server, "b");
  assert.equal(again.syncServers(["a", "b"]), true);
  assert.equal(again.syncServers(["a"]), false);
  assert.deepEqual(again.tabs.map((tab) => tab.server), [undefined, "a"]);
  assert.equal(again.showServer("a"), again.tabs[1]);
});

test("a fresh status changes only what was not edited", () => {
  const edits = new ServerEdits(), old = server(), base = formOf(old);
  edits.put("branch", "test", base);
  edits.put("http_port", "8401", base);
  edits.put("http_port", "8400", base);
  assert.deepEqual([...edits.form], [["branch", "test"]]);
  const next = server({}, { branch: "other", http_port: 9000 }), fresh = formOf(next);
  edits.settle(fresh, next);
  assert.equal(edits.value("branch", fresh), "test");
  assert.equal(edits.value("http_port", fresh), "9000");
  const saved = server({}, { branch: "test" });
  edits.settle(formOf(saved), saved);
  assert.equal(edits.unsaved, false);
});

test("a test merge change is kept once and can be taken back", () => {
  const edits = new ServerEdits(), instance = server();
  edits.merge(5, { kind: "set", enabled: false }, instance);
  edits.merge(5, { kind: "set", enabled: true }, instance);
  assert.equal(edits.count, 0);
  edits.merge(5, { kind: "remove" }, instance);
  edits.merge(6, { kind: "add", title: "Six", enabled: true }, instance);
  edits.merge(5, { kind: "add", title: "Five", enabled: false }, instance);
  assert.deepEqual(savePlan(instance, edits, formOf(instance), () => true).merges, [
    { pr: 5, method: "PATCH", body: { enabled: false } },
    { pr: 6, method: "POST", body: { pr_number: 6, title: "Six", enabled: true } },
  ]);
});

test("only changed settings that the role may change are sent", () => {
  const edits = new ServerEdits(), instance = server({}, { build_command: ["make"] }), base = formOf(instance);
  edits.put("repo_url", "https://example.org/b.git", base);
  edits.put("branch", "b", base);
  edits.put("admin_token", "secret", base);
  edits.put("replay_max_rounds", "0", base);
  edits.put("replay_max_disk_mib", ["2", "GiB"], base);
  const plan = savePlan(instance, edits, base, can("operator"));
  assert.deepEqual(plan.settings, { replay_max_disk_mib: 2048, replay_max_rounds: 0 });
  assert.equal(plan.replay.max_rounds, 0);
  assert.deepEqual(Object.keys(savePlan(instance, edits, base, can("owner")).settings).sort(),
    ["admin_token", "branch", "replay_max_disk_mib", "replay_max_rounds", "repo_url"]);
  assert.equal(savePlan(server({ state: "stopped" }), edits, base, can("owner")).replay, undefined);
  const secret = SETTINGS.find(({ key }) => key === "webhook_secret");
  assert.equal(access(secret, instance, can("operator")), "hide");
  const triggers = SETTINGS.find(({ key }) => key === "build_triggers");
  assert.equal(access(triggers, instance, can("operator")), "hide");
  assert.equal(access(triggers, instance, can("owner")), "edit");
  assert.deepEqual(Object.keys(ROLES).map((role) => hasDock(can(role))), [true, true, false, false]);
});

test("a part that fails keeps its edits and says why", async () => {
  const edits = new ServerEdits(), instance = server(), base = formOf(instance), sent = [];
  edits.put("branch", "b", base);
  edits.merge(5, { kind: "remove" }, instance);
  edits.merge(6, { kind: "add", title: "", enabled: true }, instance);
  const send = (fail) => ({
    settings: async () => fail.includes("settings") ? Promise.reject(Error("busy")) : sent.push("settings"),
    merge: async ({ pr }) => fail.includes(pr) ? Promise.reject(Error("no such pull request")) : sent.push(pr),
    replay: async () => fail.includes("replay") ? Promise.reject(Error("offline")) : sent.push("replay"),
    hot: async () => sent.push("hot"),
  });
  assert.deepEqual(await saveEdits(savePlan(instance, edits, base, () => true), edits, send([6])), { branch: "b" });
  assert.deepEqual(sent, ["settings", 5]);
  assert.deepEqual([...edits.failed], [["merges", "#6: no such pull request"]]);
  assert.deepEqual([...edits.merges.keys()], [6]);
  assert.equal(edits.form.size, 0);

  edits.put("replay_max_rounds", "9", base);
  await saveEdits(savePlan(instance, edits, base, () => true), edits, send(["settings", 6]));
  assert.deepEqual([...edits.failed.keys()], ["settings", "merges"]);
  assert.equal(edits.value("replay_max_rounds", base), "9");
  assert.deepEqual(sent, ["settings", 5]);

  await saveEdits(savePlan(instance, edits, base, () => true), edits, send(["replay"]));
  assert.equal(edits.count, 0);
  assert.deepEqual([...edits.pending], ["replay"]);
  await saveEdits(savePlan(instance, edits, base, () => true), edits, send([]));
  assert.equal(edits.pending.size + edits.failed.size, 0);
  assert.equal(edits.saving, false);
});

test("what is typed while saving stays unsaved", async () => {
  const edits = new ServerEdits(), instance = server(), base = formOf(instance);
  edits.put("branch", "b", base);
  await saveEdits(savePlan(instance, edits, base, () => true), edits, {
    settings: async () => edits.put("branch", "c", base), merge: async () => {}, replay: async () => {}, hot: async () => {},
  });
  assert.equal(edits.form.get("branch"), "c");
});

test("BYOND Hub settings preserve or clear write-only passwords, gate RBAC, and summarize live status", async () => {
  const inst = server(
    {
      state: "running",
      telemetry: {
        online: true,
        ready: true,
        players: 7,
        sampled_at_ms: Date.now(),
        byond_hub: {
          enabled: true,
          hub: "Exadv1.SpaceStation13",
          visibility: "visible",
          address: "play.example:8382",
          registered: true,
          password_configured: true,
          last_heartbeat_age_secs: 12,
          last_error: null,
          status_text: "Round Active",
          players: 7,
        },
      },
    },
    {
      byond_hub: "Exadv1.SpaceStation13",
      byond_hub_visibility: "auto",
      byond_hub_password_configured: true,
      byond_hub_address: "play.example:8382",
    },
  );
  const base = formOf(inst);
  assert.equal(base.byond_hub, "Exadv1.SpaceStation13");
  assert.equal(base.byond_hub_visibility, "auto");
  assert.equal(base.byond_hub_password, "");
  assert.equal(base.clear_byond_hub_password, false);

  // All BYOND Hub fields are owner-only (hidden from operator).
  for (const key of ["byond_hub", "byond_hub_visibility", "byond_hub_address", "byond_hub_password", "clear_byond_hub_password"]) {
    const setting = SETTINGS.find((s) => s.key === key);
    assert.ok(setting, key);
    assert.equal(access(setting, inst, can("operator")), "hide", key);
    assert.equal(access(setting, inst, can("owner")), "edit", key);
  }

  // Editing hub path alone omits byond_hub_password so existing password is preserved.
  const edits = new ServerEdits();
  edits.put("byond_hub", "  Exadv1/NewHub  ", base);
  const preservePlan = savePlan(inst, edits, base, can("owner"));
  assert.deepEqual(preservePlan.settings, { byond_hub: "Exadv1/NewHub" });

  // Setting a new password sends it once and resets the saved baseline to "" (write-only).
  edits.put("byond_hub_password", "FreshSecret!", base);
  const setPlan = savePlan(inst, edits, base, can("owner"));
  assert.deepEqual(setPlan.settings, { byond_hub: "Exadv1/NewHub", byond_hub_password: "FreshSecret!" });
  const payloads = [];
  const saved = await saveEdits(setPlan, edits, {
    settings: async (body) => { payloads.push(body); },
    merge: async () => {},
    replay: async () => {},
    hot: async () => {},
  });
  assert.equal(saved.byond_hub_password, "");
  assert.equal(edits.form.size, 0);
  assert.deepEqual(payloads[0], { byond_hub: "Exadv1/NewHub", byond_hub_password: "FreshSecret!" });

  // Checking clear_byond_hub_password sends { clear_byond_hub_password: true } and omits byond_hub_password.
  edits.put("byond_hub_password", "IgnoredWhenClearing", base);
  edits.put("clear_byond_hub_password", true, base);
  const clearPlan = savePlan(inst, edits, base, can("owner"));
  assert.deepEqual(clearPlan.settings, { clear_byond_hub_password: true });
  const clearedSaved = await saveEdits(clearPlan, edits, {
    settings: async (body) => { payloads.push(body); },
    merge: async () => {},
    replay: async () => {},
    hot: async () => {},
  });
  assert.equal(clearedSaved.clear_byond_hub_password, false);
  assert.equal(edits.form.size, 0);

  // Live BYOND Hub status summaries cover registered, error, hidden, pending, configured, and unset.
  assert.deepEqual(byondHubInfo(inst), {
    tone: "ok",
    stateKey: "srv_byondHub_registered",
    hub: "Exadv1.SpaceStation13",
    address: "play.example:8382",
    heartbeatAgeSecs: 12,
    live: true,
  });
  const errInst = server({
    state: "running",
    telemetry: {
      online: true,
      ready: true,
      players: 0,
      sampled_at_ms: Date.now(),
      byond_hub: {
        enabled: true,
        hub: "Exadv1.SpaceStation13",
        visibility: "visible",
        address: "",
        registered: false,
        password_configured: false,
        last_heartbeat_age_secs: null,
        last_error: "Hub declined listing request",
        status_text: "",
        players: 0,
      },
    },
  }, { byond_hub: "Exadv1.SpaceStation13" });
  assert.equal(byondHubInfo(errInst)?.tone, "bad");
  assert.equal(byondHubInfo(errInst)?.stateKey, "srv_byondHub_error");
  assert.equal(byondHubInfo(errInst)?.error, "Hub declined listing request");

  const hiddenInst = server({ state: "stopped", telemetry: undefined }, { byond_hub: "Exadv1.SpaceStation13", byond_hub_visibility: "hidden" });
  assert.equal(byondHubInfo(hiddenInst)?.stateKey, "srv_byondHub_hidden");

  assert.equal(byondHubInfo(server({ state: "stopped", telemetry: undefined })), undefined);
});

test("SS14 hosting & Hub settings enforce owner RBAC, parse lists, and clear port cleanly", () => {
  const inst = server({}, {
    ss14_port: 12121,
    ss14_client_pack: "data/ss14/Content.Client.zip",
    ss14_auth: "required",
    ss14_public_address: "ss14://play.example.org:12121",
    ss14_hub_urls: ["https://hub.spacestation14.com/"],
    ss14_tags: ["lang:zh", "region:asia_e"],
    ss14_desc: "Classic SS13 on DMRun",
  });
  const base = formOf(inst);
  assert.equal(base.ss14_port, "12121");
  assert.equal(base.ss14_auth, "required");
  assert.equal(base.ss14_client_pack, "data/ss14/Content.Client.zip");
  assert.equal(base.ss14_public_address, "ss14://play.example.org:12121");
  assert.equal(base.ss14_hub_urls, "https://hub.spacestation14.com/");
  assert.deepEqual(base.ss14_tags, ["lang:zh", "region:asia_e"]);
  assert.equal(base.ss14_desc, "Classic SS13 on DMRun");

  const ss14Keys = [
    "ss14_port", "ss14_auth", "ss14_client_pack", "ss14_public_address",
    "ss14_hub_urls", "ss14_tags", "ss14_desc",
  ];
  for (const key of ss14Keys) {
    const setting = SETTINGS.find((s) => s.key === key);
    assert.ok(setting, key);
    assert.equal(setting.section, "ss14", key);
    assert.equal(access(setting, inst, can("operator")), "hide", key);
    assert.equal(access(setting, inst, can("owner")), "edit", key);
  }

  const edits = new ServerEdits();
  edits.put("ss14_port", "", base);
  edits.put("ss14_auth", "disabled", base);
  edits.put("ss14_client_pack", "  /srv/ss14/Content.Client.zip  ", base);
  edits.put("ss14_public_address", "  ss14s://play.example.org:12121  ", base);
  edits.put("ss14_hub_urls", "https://hub.spacestation14.com/\nhttps://hub2.example/, ", base);
  edits.put("ss14_tags", ["lang:zh, rp:med", "region:asia_e"], base);
  edits.put("ss14_desc", "  Updated desc  ", base);
  const plan = savePlan(inst, edits, base, can("owner"));
  assert.deepEqual(plan.settings, {
    ss14_port: null,
    ss14_auth: "disabled",
    ss14_client_pack: "/srv/ss14/Content.Client.zip",
    ss14_public_address: "ss14s://play.example.org:12121",
    ss14_hub_urls: ["https://hub.spacestation14.com/", "https://hub2.example/"],
    ss14_tags: ["lang:zh", "rp:med", "region:asia_e"],
    ss14_desc: "Updated desc",
  });
});

test("server_codebase setting, community conflict detection/resolution, and saveEdits live-sync propagation", async () => {
  const inst = server({}, {
    server_name: "Alpha Station",
    server_desc: "",
    server_codebase: "TianGuan13",
    server_region: "CN",
    server_tags: ["MRP"],
  });
  const cbSetting = SETTINGS.find((s) => s.key === "server_codebase");
  assert.ok(cbSetting);
  assert.equal(cbSetting.section, "community");
  assert.equal(access(cbSetting, inst, can("operator")), "edit");
  assert.equal(access(cbSetting, inst, can("viewer")), "hide");

  const base = formOf(inst);
  assert.equal(base.server_codebase, "TianGuan13");
  const edits = new ServerEdits();
  edits.put("server_codebase", "  NovaSector  ", base);
  const plan = savePlan(inst, edits, base, can("operator"));
  assert.deepEqual(plan.settings, { server_codebase: "NovaSector" });

  // saveEdits preserves return value shape while propagating branding_sync & restart_required via lastSaveResult.
  const saved = await saveEdits(plan, edits, {
    settings: async () => ({
      ok: true,
      branding_sync: { attempted: true, applied: true },
      restart_required: false,
    }),
    merge: async () => {},
    replay: async () => {},
    hot: async () => {},
  });
  assert.deepEqual(saved, { server_codebase: "  NovaSector  " });
  assert.deepEqual(edits.lastSaveResult, {
    ok: true,
    branding_sync: { attempted: true, applied: true },
    restart_required: false,
  });

  edits.put("defines", ["CBT"], base);
  await saveEdits(savePlan(inst, edits, base, can("owner")), edits, {
    settings: async () => ({
      ok: true,
      branding_sync: { attempted: false, applied: false },
      restart_required: true,
    }),
    merge: async () => {},
    replay: async () => {},
    hot: async () => {},
  });
  assert.equal(edits.lastSaveResult?.restart_required, true);
  edits.discard();
  assert.equal(edits.lastSaveResult, undefined);

  // Conflict detection distinguishes CLI --server-name, active vs shadowed env keys, and ignores non-conflicting keys.
  const conflicts = detectCommunityConflicts(
    ["--behind-proxy", "--server-name", "CLI Override", "--lenient"],
    {
      DMRUN_SERVER_NAME: "Env Name",
      DMRUN_SERVER_TAGLINE: "Active Tagline",
      DMRUN_SERVER_CODEBASE: "LegacyCodebase",
      DMRUN_SERVER_TAGS: "env-tag",
      DMRUN_SERVER_REGION: "US",
      DMRUN_SERVER_LANGUAGE: "zh-CN",
      DMRUN_SERVER_BANNER_URL: "https://cdn.example/b.png",
      CUSTOM_FLAG: "1",
    },
    {
      server_name: "Alpha Station",
      server_desc: "",
      server_codebase: "",
      server_region: "CN",
      server_tags: ["MRP"],
    },
  );
  assert.deepEqual(conflicts, [
    { kind: "cliServerName", value: "CLI Override" },
    { kind: "env", key: "DMRUN_SERVER_NAME", value: "Env Name", effect: "shadowed", field: "server_name" },
    { kind: "env", key: "DMRUN_SERVER_TAGLINE", value: "Active Tagline", effect: "active", field: "server_desc" },
    { kind: "env", key: "DMRUN_SERVER_CODEBASE", value: "LegacyCodebase", effect: "active", field: "server_codebase" },
    { kind: "env", key: "DMRUN_SERVER_TAGS", value: "env-tag", effect: "shadowed", field: "server_tags" },
    { kind: "env", key: "DMRUN_SERVER_REGION", value: "US", effect: "shadowed", field: "server_region" },
  ]);

  // Also detects --server-name=Value syntax.
  const eqConflicts = detectCommunityConflicts(["--server-name=Inline Name"], {}, {});
  assert.deepEqual(eqConflicts, [{ kind: "cliServerName", value: "Inline Name" }]);

  // Resolution strips --server-name (both forms), promotes DMRUN_SERVER_CODEBASE when empty,
  // removes conflicting env keys, and preserves non-conflicting args & env vars.
  const resolved = resolveCommunityConflicts(
    ["--behind-proxy", "--server-name", "CLI Override", "--server-name=Second", "--lenient"],
    {
      DMRUN_SERVER_NAME: "Env Name",
      DMRUN_SERVER_TAGLINE: "Active Tagline",
      DMRUN_SERVER_DESC: "Old Desc",
      DMRUN_SERVER_CODEBASE: "  TianGuan13  ",
      DMRUN_SERVER_TAGS: "env-tag",
      DMRUN_SERVER_REGION: "US",
      DMRUN_SERVER_LANGUAGE: "zh-CN",
      CUSTOM_FLAG: "1",
    },
    { server_name: "Alpha Station", server_codebase: "" },
  );
  assert.deepEqual(resolved, {
    extraArgs: ["--behind-proxy", "--lenient"],
    extraEnv: { DMRUN_SERVER_LANGUAGE: "zh-CN", CUSTOM_FLAG: "1" },
    server_codebase: "TianGuan13",
  });

  // When server_codebase is already non-empty, DMRUN_SERVER_CODEBASE is removed without overwriting it.
  const resolvedKeep = resolveCommunityConflicts(
    [],
    { DMRUN_SERVER_CODEBASE: "OldBase" },
    { server_codebase: "CurrentBase" },
  );
  assert.deepEqual(resolvedKeep, { extraArgs: [], extraEnv: {} });
  assert.equal("server_codebase" in resolvedKeep, false);
});
