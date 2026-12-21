import type { Context } from "../context";
import { presets } from "../context";
import { t } from "../i18n";
import {
  action,
  badge,
  btn,
  disclosure,
  el,
  field,
  modal,
  mono,
  muted,
  poll,
  row,
  select,
  stack,
  toast,
  toggle,
} from "../ui";
import type { Instance, PlatformUpdateInfo } from "../types";
import { api, withBridgeToken } from "../api";
import { live, needsReview } from "./release";

export const personas = ["operator", "developer", "atelier"] as const;

export function fleetCard(i: Instance, open: () => void) {
  const b = action("", open, "fleet-card");
  const tele = live(i.runtime);
  const metaParts = [
    i.branch,
    i.runtime.git_commit?.slice(0, 7) ?? "—",
    ":" + i.http_port,
    tele && Number.isFinite(tele.tick_lag_ms) ? tele.tick_lag_ms.toFixed(0) + "ms" : "",
  ].filter(Boolean);
  b.append(
    el("span", "dot " + (i.runtime.state === "running" && tele?.ready !== false && tele ? "live" : "")),
    stack(
      row(
        el("strong", "", i.name),
        needsReview(i.runtime) && badge(t("interrupted"), "amber"),
      ),
      mono(metaParts.join(" · ")),
    ),
    el("span", "fleet-count", mono(tele?.players ?? "—"), muted(t("players"))),
  );
  return b;
}

export function imports(ctx: Context) {
  return stack(
    ...Object.keys(presets).map((key, i) => {
      const b = action("", () => ctx.create(key), "template");
      b.append(
        el("span", "template-icon", ["⌘", "◇", "+"][i]),
        stack(
          el("strong", "", t(key)),
          mono(
            presets[key].repo.replace("https://github.com/", "").replace(".git", "") ||
              t("templateDesc"),
          ),
        ),
        el("span", "arrow", "↗"),
      );
      return b;
    }),
  );
}

export function overview(ctx: Context) {
  const counts = [mono(""), mono("")];
  function totals(fleet: Instance[]) {
    const running = fleet.filter((i) => i.runtime.state === "running");
    const unknown = fleet.some((i) => needsReview(i.runtime) || i.runtime.state === "deploying");
    counts[0].textContent = unknown ? "—" : String(running.length).padStart(2, "0");
    counts[1].textContent = unknown || running.some((i) => !live(i.runtime))
      ? "—"
      : String(running.reduce((n, i) => n + live(i.runtime)!.players, 0)).padStart(2, "0");
  }
  totals(ctx.instances);

  const health = badge(t(api.demo ? "demo" : "health"), api.demo ? "amber" : "ok");
  health.title = [t(api.demo ? "demo" : "health"), ctx.info.version, ctx.info.workspace_root]
    .filter(Boolean).join(" · ");

  const hero = el(
    "section",
    "hero",
    el(
      "div",
      "hero-content",
      el(
        "div",
        "hero-copy",
        row(health),
        el("h1", "", t("hero")),
        el("p", "", t("deck")),
      ),
      el(
        "div",
        "hero-right",
        el(
          "div",
          "hero-stats",
          ...["runningCount", "players"].map((key, i) =>
            el("div", "hero-stat", el("b", "", counts[i]), el("span", "", t(key)))
          ),
        ),
        ctx.can("manage_instances") && action("＋ " + t("newServer"), () => ctx.create(), "primary"),
      ),
    ),
  );

  const allowedPersonas = personas.filter((k) =>
    k === "developer" ? ctx.can("use_developer") : k === "atelier" ? ctx.can("use_atelier") : true
  );
  const cards = el(
    "div",
    "persona-grid",
    ...allowedPersonas.map((key) => {
      const b = action("", () => ctx.navigate(key), "persona");
      const img = el("img");
      img.src = withBridgeToken("./assets/persona-" + key + ".svg");
      img.alt = "";
      b.append(
        img,
        el(
          "div",
          "persona-copy",
          row(el("h3", "", t(key)), el("span", "arrow", "↗")),
          muted(t(key + "Desc")),
        ),
      );
      return b;
    }),
  );

  const records = stack();
  const fleet = el(
    "section",
    "overview-panel stack",
    row(el("h2", "", t("fleet")), btn("openFleet", () => ctx.navigate("operator"), "text-btn")),
    records,
  );

  function update(items: Instance[]) {
    totals(items);
    records.replaceChildren(
      ...items.map((i) => fleetCard(i, () => ctx.navigate("operator", i.id))),
    );
    if (!items.length) {
      records.append(muted(t("emptyFleet")));
      if (ctx.can("manage_instances")) records.append(imports(ctx));
    }
  }
  update(ctx.instances);
  poll(ctx.signal, 5000, async () => {
    const items = await ctx.sampleFleet();
    if (!items) return;
    if (!records.contains(document.activeElement)) update(items);
    else totals(items);
  });

  const hasPlatformUpdate = !api.demo && Boolean(ctx.info.platform_update?.configured);
  const rightCol = hasPlatformUpdate
    ? platformUpdatePanel(ctx)
    : ctx.can("manage_instances") && ctx.instances.length > 0
    ? el("section", "overview-panel stack", el("h2", "", t("templates")), imports(ctx))
    : false;

  ctx.root.append(
    hero,
    cards,
    el(
      "div",
      rightCol ? "overview-bottom" : "overview-bottom single-col",
      fleet,
      rightCol,
    ),
  );
}

function confirmAction(titleKey: string, text: string, onConfirm: () => Promise<void>) {
  const d = modal(
    titleKey,
    muted(text),
    el(
      "div",
      "actions",
      btn("cancel", () => d.close()),
      btn("confirm", async () => {
        await onConfirm();
        d.close();
      }, "primary"),
    ),
  );
}

function fmtShortVer(x?: { id?: string; commit?: string; version?: string } | null) {
  if (!x) return "—";
  const sha = x.commit ? x.commit.slice(0, 7) : "";
  return x.id ? (sha && !x.id.includes(sha) ? `${x.id} (${sha})` : x.id) : (x.version || sha || "—");
}

function fmtTs(ms?: number | null) {
  if (!ms) return "—";
  try {
    return new Date(ms).toLocaleTimeString();
  } catch {
    return "—";
  }
}

function platformUpdatePanel(ctx: Context) {
  const section = el("section", "overview-panel stack");
  const isOwner = ctx.can("manage_access");
  let current: PlatformUpdateInfo = ctx.info.platform_update!;
  const body = stack();
  section.append(body);

  async function refreshStatus() {
    const res = await api.request<{ platform_update?: PlatformUpdateInfo }>("studio/platform-update", {
      signal: ctx.signal,
    });
    if (res?.platform_update) {
      current = res.platform_update;
      ctx.info.platform_update = current;
      draw();
    }
  }

  async function savePolicy(patch: Record<string, unknown>) {
    const res = await api.request<{ platform_update?: PlatformUpdateInfo }>("studio/platform-update/config", {
      method: "PUT",
      body: patch,
    });
    if (res?.platform_update) {
      current = res.platform_update;
      ctx.info.platform_update = current;
      toast(t("saved"), false);
      draw();
    }
  }

  async function trigger(path: string, payload: Record<string, unknown>) {
    const res = await api.request<{ platform_update?: PlatformUpdateInfo; queued?: boolean }>(path, {
      method: "POST",
      body: payload,
    });
    if (res?.platform_update) {
      current = res.platform_update;
      ctx.info.platform_update = current;
    }
    toast(res?.queued ? t("platformUpdateQueued") : t("done"), false);
    draw();
  }

  function draw() {
    const pu = current;
    const web = pu.targets.web_client;
    const eng = pu.targets.engine;

    const statusBadge = pu.busy
      ? badge(`${t("platformUpdating")} (${pu.phase})`, "amber")
      : pu.last_error
      ? badge(t("error"), "bad")
      : pu.update_available
      ? badge(t("platformHasUpdate"), "amber")
      : badge(t("platformUpToDate"), "ok");

    const head = row(
      el("h2", "", t("platformUpdateTitle")),
      statusBadge,
      muted(t("platformLastCheck", { time: fmtTs(pu.last_check_ms) })),
    );

    const items = stack();

    const webStatus = !web.configured
      ? badge(t("platformNotConfigured"), "")
      : web.update_available
      ? badge(t("platformHasUpdate"), "amber")
      : badge(t("platformUpToDate"), "ok");
    items.append(
      el(
        "div",
        "pu-item",
        row(
          el("strong", "", t("platformWebClient")),
          webStatus,
          mono(`${fmtShortVer(web.installed)} → ${fmtShortVer(web.available)}`),
        ),
        row(
          isOwner && web.configured && !pu.busy && action(
            t("platformApplyWeb"),
            () => trigger("studio/platform-update/apply", { target: "web_client", async: true }),
            web.update_available ? "primary" : "",
          ),
          isOwner && web.can_rollback && !pu.busy && action(
            t("platformRollback"),
            () => confirmAction(
              "platformRollback",
              t("platformRollbackWebConfirm"),
              () => trigger("studio/platform-update/rollback", { target: "web_client" }),
            ),
            "text-btn",
          ),
        ),
      ),
    );

    const engStatus = !eng.configured
      ? badge(t("platformNotConfigured"), "")
      : eng.update_available
      ? badge(t("platformHasUpdate"), "amber")
      : badge(t("platformUpToDate"), "ok");
    const activeBase = eng.game_active_target?.split(/[\\/]/).pop() ?? "";
    items.append(
      el(
        "div",
        "pu-item",
        row(
          el("strong", "", t("platformEngine")),
          engStatus,
          mono(
            `${fmtShortVer(eng.installed) !== "—" ? fmtShortVer(eng.installed) : (activeBase || "—")} → ${fmtShortVer(eng.available)}`,
          ),
        ),
        row(
          isOwner && eng.configured && !pu.busy && action(
            t("platformApplyEngine"),
            () => trigger("studio/platform-update/apply", { target: "engine", async: true }),
            eng.update_available ? "primary" : "",
          ),
          isOwner && eng.can_rollback && !pu.busy && action(
            t("platformRollback"),
            () => confirmAction(
              "platformRollback",
              t("platformRollbackEngineConfirm"),
              () => trigger("studio/platform-update/rollback", { target: "engine" }),
            ),
            "text-btn",
          ),
        ),
      ),
    );
    if (eng.configured) items.append(muted(t("platformEngineNote")));

    const controls: (Node | string | false)[] = [];
    if (isOwner) {
      const chSel = select(
        [
          ["off", t("platformChannelOff")],
          ["main", t("platformChannelMain")],
          ["stable", t("platformChannelStable")],
        ],
        pu.channel,
      );
      chSel.onchange = () => void savePolicy({ channel: chSel.value });

      const pollOpts: [string, string][] = [
        ["0", t("platformPollManual")],
        ["60", "60 s"],
        ["120", "120 s"],
        ["300", "300 s"],
        ["600", "600 s"],
      ];
      if (!pollOpts.some(([v]) => v === String(pu.poll_interval_secs))) {
        pollOpts.push([String(pu.poll_interval_secs), `${pu.poll_interval_secs} s`]);
      }
      const pollSel = select(pollOpts, String(pu.poll_interval_secs));
      pollSel.onchange = () => void savePolicy({ poll_interval_secs: Number(pollSel.value) });

      controls.push(
        el(
          "div",
          "stack pu-controls",
          row(
            field("platformUpdateChannel", chSel),
            field("platformPollInterval", pollSel),
            !pu.busy && action(
              t("platformUpdateCheck"),
              () => trigger("studio/platform-update/check", { apply: false, async: false }),
            ),
            !pu.busy && (web.update_available || eng.update_available) && action(
              t("platformUpdateApplyAll"),
              () => trigger("studio/platform-update/apply", { target: "all", async: true }),
              "primary",
            ),
          ),
          el(
            "div",
            "toggle-row",
            web.configured && toggle("platformAutoWeb", pu.auto_apply_web_client, (checked) =>
              void savePolicy({ auto_apply_web_client: checked }),
            ),
            eng.configured && toggle("platformAutoEngine", pu.auto_apply_engine, (checked) =>
              void savePolicy({ auto_apply_engine: checked }),
            ),
          ),
        ),
      );
    }

    const errLine = pu.last_error ? badge(pu.last_error, "bad") : false;
    const detailLine = pu.busy && pu.detail ? muted(pu.detail) : false;

    const historyBox = pu.history?.length
      ? disclosure(
        `${t("platformHistory")} (${pu.history.length})`,
        false,
        ...pu.history.slice(0, 6).map((ev) =>
          row(
            badge(ev.ok ? "OK" : "ERR", ev.ok ? "ok" : "bad"),
            mono(fmtTs(ev.ts_ms)),
            mono(`${ev.kind}/${ev.target}`),
            muted(ev.message),
          )
        ),
      )
      : false;

    const nodes: (Node | string)[] = [head, items];
    for (const c of controls) if (c) nodes.push(c);
    if (detailLine) nodes.push(detailLine);
    if (errLine) nodes.push(errLine);
    if (historyBox) nodes.push(historyBox);
    body.replaceChildren(...nodes);
  }

  draw();
  poll(ctx.signal, 3000, async () => {
    if (!section.contains(document.activeElement) || current.busy) {
      try {
        await refreshStatus();
      } catch {
        /* ignore transient poll error */
      }
    }
  });
  return section;
}
