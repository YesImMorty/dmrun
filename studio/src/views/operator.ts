import { studioPath } from "../paths.ts";
import { api, HttpError } from "../api";
import type { Context } from "../context";
import type { Instance, Sync } from "../types";
import { loadTools } from "../load-tools";
import { t } from "../i18n";
import {
  badge,
  btn,
  copy,
  disclosure,
  el,
  field,
  form,
  grid,
  input,
  modal,
  mono,
  muted,
  numeric,
  panel,
  poll,
  row,
  run,
  scoped,
  segment,
  select,
  stack,
  toast,
  toggle,
} from "../ui";
import { fleetCard, imports } from "./overview";
import { withBrowse } from "../browse";
import { consoleView } from "./console";
import { drawRelease, live, needsReview } from "./release";

const recent = new Map<string, Sync>();
let active = "liveOps";

function createWithBrowse(ctx: Context, preset?: string) {
  ctx.create(preset);
  const ins = document.querySelector("dialog.dialog[open]:last-of-type")?.querySelectorAll("input");
  if (!ins || ins.length !== 5 || ins[2].type !== "text") return;
  withBrowse(ctx, ins[2], "folder");
  withBrowse(ctx, ins[4], "file", ["dme"]);
}

export function operator(ctx: Context) {
  const multi = ctx.instances.length > 1;
  const rail = el(
    "aside",
    "rail stack",
    row(el("h2", "", t("fleet")), ctx.can("manage_instances") && btn("newInstance", () => createWithBrowse(ctx), "text-btn")),
  );
  const fleet = stack();
  rail.append(fleet);
  function redraw(items: Instance[]) {
    if (fleet.contains(document.activeElement)) return;
    fleet.replaceChildren(...items.map((item) => {
      const card = fleetCard(item, () => ctx.navigate("operator", item.id));
      card.classList.toggle("current", item.id === ctx.selected);
      return card;
    }));
  }
  redraw(ctx.instances);
  rail.hidden = !multi;

  const content = stack();
  ctx.root.append(el("div", multi ? "work-layout" : "work-layout single", rail, content));

  const i = ctx.instances.find((item) => item.id === ctx.selected);
  if (!i) {
    content.append(panel("newInstance", muted(t("emptyFleet")), imports({ ...ctx, create: (p) => createWithBrowse(ctx, p) })));
    return;
  }

  const path = "instances/" + encodeURIComponent(i.id);
  const state = badge("");
  const extBadge = i.external_managed
    ? badge(t("externalManaged") + (i.systemd_unit ? " · " + i.systemd_unit.replace(/\.service$/, "") : ""))
    : "";
  if (extBadge && i.systemd_unit) extBadge.title = i.systemd_unit;

  const game = el("a", "button primary", t("game") + (ctx.embedded ? "" : " ↗"));
  game.href = i.public_url?.trim() || ("http://127.0.0.1:" + i.http_port + "/");
  if (ctx.embedded && parent !== window) {
    game.onclick = (e) => {
      e.preventDefault();
      parent.postMessage({ type: "dmrun-studio-launch-game", address: game.href, title: i.name }, location.origin);
    };
  } else {
    game.target = "_blank";
    game.rel = "noopener noreferrer";
  }

  let suspended = false, review = false, switching = false, prepared = false;
  async function command(suffix: string, body?: object) {
    if (suspended) throw Error(t("noProbe"));
    if (switching || review && suffix !== "start") throw Error(t("interrupted"));
    let result: Sync;
    try {
      result = await api.request<Sync>(path + "/" + suffix, {
        method: "POST",
        body,
        allowFailure: suffix === "git/sync",
      });
    } catch (e) {
      if (suffix !== "deploy-round-end" || !(e instanceof HttpError) || e.status !== 404) throw e;
      result = await api.request<Sync>(path + "/deploy", {
        method: "POST",
        body: { mode: "round_end" },
      });
    }
    if (suffix === "git/sync" && result.ok === false && !result.has_conflicts) {
      throw Error(result.message || result.error || t("error"));
    }
    if (suffix.startsWith("git/")) recent.set(i!.id, result);
    await ctx.refresh();
    toast(result?.message || t("done"));
  }

  function ask(key: string) {
    const problem = el("p", "bad");
    problem.hidden = true;
    problem.setAttribute("role", "alert");
    const recovery = key === "start";
    const confirm = modal(
      recovery ? "reviewStart" : key,
      el("p", "", t(recovery ? "reviewConfirm" : "confirmAction")),
      problem,
      row(
        btn("cancel", () => confirm.close()),
        btn("confirm", async () => {
          try {
            await command(key);
            confirm.close();
          } catch (error) {
            problem.hidden = false;
            problem.textContent = error instanceof Error ? error.message : t("error");
          }
        }, recovery ? "primary" : "danger"),
      ),
    );
    ctx.signal.addEventListener("abort", () => confirm.close(), { once: true });
  }

  const start = btn("start", () => review ? ask("start") : command("start"), "primary");
  const stop = btn("stop", () => ask("stop"), "danger");
  const restart = btn("restart", () => ask("restart"));
  const deploy = btn("deploy", () => command("deploy-round-end"), "primary");
  const cancel = btn("cancelDeploy", () => command("cancel-deploy"));
  const prepare = btn("prepareOffline", () => command("deploy", { mode: "manual" }));
  const prewarm = btn("prewarm", () => command("prewarm"));
  const rollback = btn("rollback", () => command("git/rollback", {}));
  const addInst = !multi && ctx.can("manage_instances")
    ? btn("newInstance", () => createWithBrowse(ctx), "text-btn")
    : "";

  const actions = row(start, deploy, prepare, cancel, prewarm, rollback, game, restart, stop, addInst);
  actions.classList.add("instance-actions");
  const headerBar = el("div", "op-header", el("div", "op-title", el("h1", "", i.name), state, extBadge), actions);

  const telemetry = el("section", "release");
  const warning = el("div", "badge amber", t("noProbe"), btn("refresh", refreshStatus));
  warning.setAttribute("role", "alert");
  const tabs = el("div"), body = stack();
  let latestFresh: ReturnType<typeof live>;
  let controls: ReturnType<typeof import("./rounds").roundControls> | undefined;
  let settingsGuard: { hasUnsaved: () => boolean } | undefined;

  content.append(headerBar, warning, telemetry, tabs, body);

  function showStatus(current?: Instance) {
    suspended = !current;
    if (warning.hidden === suspended) warning.hidden = !suspended;
    body.inert = tabs.inert = actions.inert = suspended;
    telemetry.hidden = actions.hidden = suspended;
    const rt = current?.runtime;
    const running = !!rt && ["starting", "running", "deploying", "stopping"].includes(rt.state);
    const fresh = rt && live(rt);
    latestFresh = fresh;
    review = !!rt && needsReview(rt);
    prepared = rt?.deployment?.phase === "prepared_offline";
    switching = !!rt && (
      ["starting", "deploying", "stopping"].includes(rt.state) ||
      ["draining", "verifying", "opening", "switching", "recovering"].includes(rt.deployment?.phase ?? "")
    );
    body.inert = suspended || (review || switching || prepared) && active !== "console";
    if (active === "roundControls" && controls && rt?.state === "running" && !review && !switching) {
      controls.update(fresh);
    }
    state.className = "badge " + (rt?.state === "running" && fresh?.ready && !switching ? "ok" : "amber");
    state.textContent = t(rt && (rt.state !== "running" || fresh) ? rt.state : "outdated");
    if (!current || !rt) {
      fleet.replaceChildren();
      return;
    }
    const isExt = Boolean(current.external_managed);
    const canOp = ctx.can("operate_instance");
    const canGit = ctx.can("manage_git");
    start.hidden = isExt || !canOp || running || switching;
    start.textContent = t(review ? "reviewStart" : prepared ? "activateOffline" : "start");
    stop.hidden = restart.hidden = isExt || !canOp || !running || review || switching;
    deploy.hidden = isExt || !canOp || !running || review || switching || rt.pending_deploy;
    prepare.hidden = isExt || !canOp || running || switching || prepared || review || !current.repo_url;
    cancel.hidden = isExt || !canOp || review || switching ||
      !(prepared || rt.pending_deploy && rt.deployment?.phase === "waiting");
    prewarm.hidden = isExt || !canOp || review || switching || prepared || current.no_cache === true;
    rollback.hidden = !canGit || review || switching || prepared;
    game.hidden = !fresh?.ready;
    drawRelease(telemetry, current);
  }

  async function refreshStatus() {
    const items = await ctx.sampleFleet();
    if (ctx.signal.aborted) return;
    if (items) redraw(items);
    showStatus(items?.find((item) => item.id === i!.id));
  }
  showStatus(i);
  poll(ctx.signal, 3500, refreshStatus);

  let zone = scoped(ctx.signal);
  const availTabs = [
    "liveOps",
    "roundControls",
    "console",
    ...(ctx.can("read_configs") || ctx.can("manage_git") ? ["engine"] : []),
    ...(ctx.can("manage_git") || ctx.can("operate_instance") ? ["git"] : []),
  ];
  if (!availTabs.includes(active)) active = availTabs[0];

  function requestSwitch(key: string) {
    if (key === active) return;
    if (active === "engine" && settingsGuard?.hasUnsaved()) {
      const d = modal(
        "confirm",
        el("p", "confirm-modal-msg", t("unsavedConfirm")),
        el(
          "div",
          "row confirm-modal-actions",
          btn("cancel", () => d.close()),
          btn("discardChanges", () => {
            d.close();
            settingsGuard = undefined;
            show(key);
          }, "danger"),
        ),
      );
      d.classList.add("confirm-modal");
      return;
    }
    show(key);
  }

  function show(key: string) {
    if (!availTabs.includes(key)) key = availTabs[0];
    zone.abort();
    zone = scoped(ctx.signal);
    controls = undefined;
    settingsGuard = undefined;
    active = key;
    body.inert = suspended || (review || switching || prepared) && key !== "console";
    tabs.replaceChildren(segment(availTabs, key, requestSwitch));
    body.replaceChildren();
    if (key === "git") git(ctx, i!, path, body, command);
    else if (key === "roundControls") {
      const signal = zone.signal;
      body.replaceChildren(muted(t("loading")));
      run(async () => {
        try {
          const tools = await loadTools();
          if (signal.aborted) return;
          controls = tools.roundControls(path, game.href, signal, {
            instance: i!,
            embedded: ctx.embedded,
            can: ctx.can,
            onInstanceUpdated: ctx.refresh,
          });
          body.replaceChildren(controls.card);
          controls.update(latestFresh);
        } catch (error) {
          if (!signal.aborted) body.replaceChildren(muted(String(error)));
        }
      });
    } else if (key === "liveOps") {
      const signal = zone.signal;
      body.replaceChildren(muted(t("loading")));
      run(async () => {
        try {
          const tools = await loadTools();
          if (signal.aborted) return;
          body.replaceChildren(tools.liveOps(ctx, i!, path, signal));
        } catch (error) {
          if (!signal.aborted) body.replaceChildren(muted(String(error)));
        }
      });
    } else if (key === "engine") {
      const signal = zone.signal;
      body.replaceChildren(muted(t("loading")));
      run(async () => {
        try {
          const tools = await loadTools();
          if (signal.aborted) return;
          body.replaceChildren();
          settingsGuard = tools.configuration(ctx, i!, path, body, signal);
        } catch (error) {
          if (!signal.aborted) body.replaceChildren(muted(String(error)));
        }
      });
    } else {
      run(() => consoleView(i!, path, body, zone.signal));
    }
  }
  show(active);
}

function git(
  ctx: Context,
  i: Instance,
  path: string,
  root: HTMLElement,
  command: (suffix: string, body?: object) => Promise<void>,
) {
  const repo = input(i.repo_url),
    branch = input(i.branch),
    interval = select(
      [0, 1, 5, 15, 30, 60, 360].map(
        (n) => [
          String(n),
          n === 0 ? t("manual") : n < 60 ? t("minutes", { n }) : t("hours", { n: n / 60 }),
        ],
      ),
      String(i.auto_pull_interval_mins),
    );
  const modeOptions = i.external_managed
    ? (["hot_reload", "manual"] as const)
    : (["hot_reload", "round_end", "immediate", "manual"] as const);
  const initialMode = i.external_managed && i.auto_deploy_mode !== "manual"
    ? "hot_reload"
    : i.auto_deploy_mode;
  const mode = select(modeOptions, initialMode),
    secret = input(i.webhook_secret, "password");
  const hook = new URL(
    i.webhook_path || path,
    location.protocol === "file:" ? "http://127.0.0.1:8400" : location.origin,
  ).href;
  const hookInput = input(hook);
  hookInput.readOnly = true;

  const policyForm = form("savePolicy", [
    i.external_managed ? el("div", "info-callout", t("externalGitHint")) : false,
    grid(
      field("repo_url", withBrowse(ctx, repo, "folder")),
      field("branch", branch),
      field("interval", interval),
      field("deployMode", mode),
    ),
    disclosure(
      t("webhook"),
      false,
      field("webhook", row(hookInput, btn("copy", () => copy(hook)))),
      ...(ctx.can("manage_instances")
        ? [field(
          "secret",
          row(
            secret,
            btn("reveal", () => {
              secret.type = secret.type === "password" ? "text" : "password";
            }),
            btn("copy", () => copy(secret.value)),
          ),
        )]
        : []),
    ),
  ], async () => {
    const body: Record<string, unknown> = {
      repo_url: studioPath(repo.value),
      branch: branch.value,
      auto_pull_interval_mins: Number(interval.value),
      auto_deploy_mode: mode.value,
    };
    if (ctx.can("manage_instances")) body.webhook_secret = secret.value;
    try {
      await api.request(path, { method: "PUT", body });
    } catch (e) {
      if (body.auto_deploy_mode === "hot_reload" && e instanceof HttpError && e.status === 400) {
        body.auto_deploy_mode = "round_end";
        await api.request(path, { method: "PUT", body });
      } else {
        throw e;
      }
    }
    await ctx.refresh();
    toast(t("saved"));
  });
  policyForm.querySelector(".actions")?.append(btn("sync", () => command("git/sync")));

  root.append(panel("policy", policyForm));

  const pr = numeric("", 1);
  pr.required = true;
  const title = input();
  const merges = i.test_merges ?? [];
  const mergeItems: (Node | string)[] = [
    form("addPr", [grid(field("pr", pr), field("prTitle", title))], async () => {
      await api.request(path + "/test-merges", {
        method: "POST",
        body: { pr_number: pr.valueAsNumber, title: title.value, enabled: true },
      });
      await ctx.refresh();
    }),
  ];

  for (const m of merges) {
    const endpoint = path + "/test-merges/" + m.pr_number;
    const enabled = toggle("enabled", m.enabled);
    enabled.querySelector("input")!.onchange = () =>
      run(async () => {
        const check = enabled.querySelector("input")!;
        check.disabled = true;
        try {
          await api.request(endpoint, { method: "PATCH", body: { enabled: check.checked } });
          await ctx.refresh();
        } catch (e) {
          check.checked = m.enabled;
          throw e;
        } finally {
          check.disabled = false;
        }
      });
    mergeItems.push(
      el(
        "div",
        "record",
        row(
          mono("#" + m.pr_number),
          el("strong", "", m.title),
          badge(t(m.last_status), m.last_status === "conflict" ? "bad" : "ok"),
          mono(m.commit_sha?.slice(0, 7)),
          enabled,
          btn("remove", async () => {
            await api.request(endpoint, { method: "DELETE" });
            await ctx.refresh();
          }, "text-btn"),
        ),
        m.last_message ? muted(m.last_message) : "",
      ),
    );
  }

  const last = recent.get(i.id);
  root.append(
    disclosure(`${t("merges")}${merges.length ? ` (${merges.length})` : ""}`, merges.length > 0, ...mergeItems),
    panel(
      "syncResult",
      row(
        mono(
          (last?.previous_commit ?? i.runtime.previous_commit ?? "—").slice(0, 9) + " → " +
            (last?.commit ?? i.runtime.git_commit ?? "—").slice(0, 9),
        ),
        last?.has_conflicts && badge(t("conflict"), "bad"),
        last?.message && muted(last.message),
      ),
      ...(last?.changed_files ?? []).map(mono),
    ),
  );

  if (ctx.can("manage_instances")) {
    root.append(
      btn("remove", () => {
        const d = modal(
          "remove",
          el("p", "", t("confirmDelete", { name: i.name })),
          row(
            btn("cancel", () => d.close()),
            btn("confirm", async () => {
              await api.request(path, { method: "DELETE" });
              d.close();
              await ctx.refresh();
            }, "danger"),
          ),
        );
      }, "danger"),
    );
  }
}
