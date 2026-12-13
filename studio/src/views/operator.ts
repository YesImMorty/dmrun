import { api, HttpError } from "../api";
import type { Context } from "../context";
import type { Instance, Sync } from "../types";
import { t } from "../i18n";
import {
  badge,
  btn,
  copy,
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
import { configuration } from "./settings";
import { consoleView } from "./console";

const recent = new Map<string, Sync>();
let active = "git";
export function operator(ctx: Context) {
  const rail = el(
    "aside",
    "rail stack",
    row(el("h2", "", t("fleet")), btn("newInstance", () => ctx.create(), "text-btn")),
  );
  for (const i of ctx.instances) {
    const card = fleetCard(i, () => ctx.navigate("operator", i.id));
    card.classList.toggle("current", i.id === ctx.selected);
    rail.append(card);
  }
  const content = stack();
  ctx.root.append(el("div", "work-layout", rail, content));
  const i = ctx.instances.find((i) => i.id === ctx.selected);
  if (!i) {
    content.append(panel("newInstance", muted(t("emptyFleet")), imports(ctx)));
    return;
  }
  const path = "instances/" + encodeURIComponent(i.id);
  const title = row(
    el("h1", "", i.name),
    badge(t(i.runtime.state), i.runtime.state === "running" ? "ok" : ""),
    i.runtime.pending_deploy && badge(t("pendingDeploy"), "amber"),
  );
  const game = el("a", "button", t("game") + (ctx.embedded ? "" : " ↗"));
  game.href = "http://127.0.0.1:" + i.http_port + "/";
  if (ctx.embedded && parent !== window) {
    game.onclick = (e) => {
      e.preventDefault();
      parent.postMessage({ type: "dmrun-studio-launch-game", address: game.href, title: i.name }, location.origin);
    };
  } else {
    game.target = "_blank";
    game.rel = "noopener noreferrer";
  }
  async function command(suffix: string, body?: object) {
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
  const actions = row(
    ...[
      ["start", "start"],
      ["stop", "stop"],
      ["restart", "restart"],
      ["deploy", "deploy-round-end"],
      ["prewarm", "prewarm"],
      ["rollback", "git/rollback"],
    ].map(([key, route]) =>
      btn(
        key,
        () => command(route, route === "git/rollback" ? {} : undefined),
        key === "start" ? "primary" : "",
      )
    ),
    game,
  );
  const tabs = el("div"), body = stack();
  content.append(title, actions, tabs, body);
  let zone = scoped(ctx.signal);
  function show(key: string) {
    zone.abort();
    zone = scoped(ctx.signal);
    active = key;
    tabs.replaceChildren(segment(["git", "engine", "console"], key, show));
    body.replaceChildren();
    if (key === "git") git(ctx, i!, path, body, command);
    else if (key === "engine") configuration(ctx, i!, path, body, zone.signal);
    else run(() => consoleView(i!, path, body, zone.signal));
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
  const repo = input(i.repo_url, "url"),
    branch = input(i.branch),
    interval = select(
      [0, 5, 15, 30, 60, 360].map(
        (n) => [
          String(n),
          n === 0 ? t("manual") : n < 60 ? t("minutes", { n }) : t("hours", { n: n / 60 }),
        ],
      ),
      String(i.auto_pull_interval_mins),
    );
  const mode = select(["manual", "round_end", "immediate"], i.auto_deploy_mode),
    secret = input(i.webhook_secret, "password");
  const hook = new URL(
    i.webhook_path || path,
    location.protocol === "file:" ? "http://127.0.0.1:8400" : location.origin,
  ).href;
  const hookInput = input(hook);
  hookInput.readOnly = true;
  root.append(
    panel(
      "policy",
      form("savePolicy", [
        grid(
          field("repo_url", repo),
          field("branch", branch),
          field("interval", interval),
          field("deployMode", mode),
        ),
        field(
          "webhook",
          row(hookInput, btn("copy", () => copy(hook))),
        ),
        field(
          "secret",
          row(
            secret,
            btn("reveal", () => {
              secret.type = secret.type === "password" ? "text" : "password";
            }),
            btn("copy", () => copy(secret.value)),
          ),
        ),
      ], async () => {
        await api.request(path, {
          method: "PUT",
          body: {
            repo_url: repo.value,
            branch: branch.value,
            auto_pull_interval_mins: Number(interval.value),
            auto_deploy_mode: mode.value,
            webhook_secret: secret.value,
          },
        });
        await ctx.refresh();
        toast(t("saved"));
      }),
      btn("sync", () => command("git/sync")),
    ),
  );
  const pr = numeric("", 1);
  pr.required = true;
  const title = input();
  const mergePanel = panel(
    "merges",
    form("addPr", [grid(field("pr", pr), field("prTitle", title))], async () => {
      await api.request(path + "/test-merges", {
        method: "POST",
        body: { pr_number: pr.valueAsNumber, title: title.value, enabled: true },
      });
      await ctx.refresh();
    }),
  );
  for (const m of i.test_merges) {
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
    mergePanel.append(
      el(
        "div",
        "record",
        row(
          mono("#" + m.pr_number),
          el("strong", "", m.title),
          badge(t(m.last_status), m.last_status === "conflict" ? "bad" : "ok"),
          mono(m.commit_sha?.slice(0, 7)),
        ),
        muted(m.last_message),
        row(
          enabled,
          btn("remove", async () => {
            await api.request(endpoint, { method: "DELETE" });
            await ctx.refresh();
          }),
        ),
      ),
    );
  }
  const last = recent.get(i.id);
  root.append(
    mergePanel,
    panel(
      "syncResult",
      mono(
        (last?.previous_commit ?? i.runtime.previous_commit ?? "—") + " → " +
          (last?.commit ?? i.runtime.git_commit ?? "—"),
      ),
      last?.has_conflicts && badge(t("conflict"), "bad"),
      last?.message && muted(last.message),
      ...(last?.changed_files ?? []).map(mono),
      btn("rollback", () => command("git/rollback", {})),
    ),
  );
  root.append(btn("remove", () => {
    const d = modal(
      "remove",
      el("p", "", t("confirmDelete", { name: i.name })),
      btn("confirm", async () => {
        await api.request(path, { method: "DELETE" });
        d.close();
        await ctx.refresh();
      }, "danger"),
    );
  }, "danger"));
}
