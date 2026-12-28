import assert from "node:assert/strict";
import test from "node:test";
import { locked, mainChoice, powerChoices, serverTone } from "../src/desk/server-choice.ts";
import { access, formOf, hasDock, saveEdits, savePlan, ServerEdits, SETTINGS } from "../src/desk/server-settings.ts";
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
