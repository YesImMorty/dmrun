import { studioPath } from "../paths.ts";
import { api } from "../api";
import { type CommunityConflict, detectCommunityConflicts, resolveCommunityConflicts } from "../community-conflicts.ts";
import type { Context } from "../context";
import type { Instance, SaveInstanceResult } from "../types";
import { addMessages, t } from "../i18n";
import {
  action,
  area,
  badge,
  btn,
  disclosure,
  el,
  field,
  grid,
  input,
  modal,
  muted,
  numeric,
  panel,
  row,
  run,
  segment,
  select,
  stack,
  toast,
  toggle,
} from "../ui";
import { withBrowse } from "../browse";
import { loadTools } from "../load-tools";
import { hotInterval, joinDiskMib, splitDiskMib, whole } from "../setting-values.ts";

addMessages(`build_command|构建命令（每行一个参数）|Build command (one argument per line)|構建命令（每行一個參數）|ビルドコマンド（1行に1引数）|빌드 명령 (한 줄에 인수 하나)|Команда сборки (по аргументу на строку)|Comando de compilación (un argumento por línea)
build_triggers|构建触发路径（每行一条，留空则每次变更均构建）|Build trigger paths (one per line, empty = always)|建構觸發路徑（每行一條，留空則每次變更皆建構）|ビルド対象パス（1行に1件、空なら毎回実行）|빌드 트리거 경로 (한 줄에 하나, 비어 있으면 항상 실행)|Пути запуска сборки (по одному на строку, пусто — всегда)|Rutas de compilación (una por línea, vacío = siempre)
build_failed|构建失败|Build failed|構建失敗|ビルド失敗|빌드 실패|Сборка не удалась|Error de compilación`);

export function tags(values: string[], change: (values: string[]) => void) {
  const list = [...values], chips = row(), entry = input();
  function display() {
    chips.replaceChildren(...list.map((v, i) => {
      const b = action(v + " ×", () => {
        list.splice(i, 1);
        change([...list]);
        display();
      }, "chip");
      b.title = t("remove");
      return b;
    }));
  }
  const add = () => {
    const value = entry.value.trim();
    if (value && !list.includes(value)) {
      list.push(value);
      change([...list]);
    }
    entry.value = "";
    display();
  };
  entry.onkeydown = (e) => {
    if (e.key === "Enter" || e.key === ",") {
      e.preventDefault();
      add();
    }
  };
  entry.onblur = add;
  display();
  return stack(chips, el("div", "row tag-entry", entry, btn("add", add)));
}

export function configuration(
  ctx: Context,
  i: Instance,
  path: string,
  root: HTMLElement,
  signal: AbortSignal,
) {
  const getters: Record<string, () => unknown> = {};
  const inputs: Partial<Record<keyof Instance, HTMLInputElement>> = {};
  const resetters: (() => void)[] = [];
  let onDirtyCheck = () => {};

  function text(key: keyof Instance, type = "text") {
    const port = key.endsWith("_port"), initVal = String(i[key] ?? "");
    const filePath = key === "dme_path" || key === "worktree_dir";
    const startVal = filePath ? studioPath(initVal) : initVal;
    const n = port ? numeric(startVal, 1, 65535) : input(startVal, type);
    if (key === "server_codebase") n.placeholder = "TianGuan13 / tgstation / NovaSector";
    n.required = ["name", "http_port", "dme_path", "bind_addr"].includes(key);
    inputs[key] = n;
    getters[key] = () => port ? (n.value ? n.valueAsNumber : null) : filePath ? studioPath(n.value) : key === "server_codebase" ? n.value.trim() : n.value;
    resetters.push(() => { n.value = startVal; });
    return field(
      key,
      key === "dme_path"
        ? withBrowse(ctx, n, "file", ["dme"])
        : key === "worktree_dir"
        ? withBrowse(ctx, n, "folder")
        : n,
    );
  }

  function flag(key: keyof Instance, labelKey?: string, defaultVal = false) {
    const startVal = Boolean(i[key] ?? defaultVal);
    const check = toggle(
      labelKey ?? (key === "auto_restart" || key === "auto_start" ? key : "flag_" + key),
      startVal,
      () => onDirtyCheck(),
    );
    const box = check.querySelector("input")!;
    getters[key] = () => box.checked;
    resetters.push(() => { box.checked = startVal; });
    if (key === "auto_restart" && i.external_managed) {
      return el(
        "span",
        "ext-flag-wrap",
        check,
        badge(t("systemdManagedRestart", { unit: i.systemd_unit || "systemd" }), "ok"),
      );
    }
    return check;
  }

  function tagField(key: "defines" | "server_tags") {
    let value = [...i[key]];
    const holder = el("div");
    const renderTags = () => {
      holder.replaceChildren(
        tags(value, (next) => {
          value = next;
          onDirtyCheck();
        }),
      );
    };
    renderTags();
    getters[key] = () => value;
    resetters.push(() => {
      value = [...i[key]];
      renderTags();
    });
    return field(key, holder);
  }

  const [initDisk, initUnit] = splitDiskMib(i.replay_max_disk_mib ?? 4096);
  const auth = select(["legacy", "pubkey", "email", "email-verify", "sso"], i.auth_mode),
    hotMs = numeric(i.hot_reload_interval_ms ?? 500, 250, 10000),
    diskVal = numeric(initDisk, 0),
    diskUnit = select([["GiB", "GiB"], ["MiB", "MiB"]], initUnit),
    maxRounds = numeric(i.replay_max_rounds ?? 50, 0),
    extra = area(i.extra_args.join("\n")),
    build = area((i.build_command ?? []).join("\n")),
    buildTriggers = area((i.build_triggers ?? []).join("\n"));
  hotMs.step = "50";
  diskVal.step = "any";
  maxRounds.step = "1";
  getters.hot_reload_interval_ms = () => hotInterval(hotMs.value);
  getters.replay_max_disk_mib = () => joinDiskMib(diskVal.value, diskUnit.value);
  getters.replay_max_rounds = () => whole(maxRounds.value, 0);
  resetters.push(() => {
    auth.value = i.auth_mode;
    auth.dispatchEvent(new Event("change"));
    hotMs.value = String(i.hot_reload_interval_ms ?? 500);
    diskVal.value = initDisk;
    diskUnit.value = initUnit;
    diskUnit.dispatchEvent(new Event("change"));
    maxRounds.value = String(i.replay_max_rounds ?? 50);
    extra.value = i.extra_args.join("\n");
    build.value = (i.build_command ?? []).join("\n");
    buildTriggers.value = (i.build_triggers ?? []).join("\n");
  });

  const env = stack();
  function envRow(k = "", v = "") {
    const a = input(k), b = input(v);
    a.setAttribute("aria-label", t("key"));
    b.setAttribute("aria-label", t("value"));
    const r = row(a, b, btn("remove", () => {
      r.remove();
      onDirtyCheck();
    }));
    env.append(r);
  }
  function loadEnv() {
    env.replaceChildren();
    Object.entries(i.extra_env).forEach(([k, v]) => envRow(k, v));
  }
  loadEnv();
  resetters.push(loadEnv);

  const extBanner = i.external_managed
    ? el("div", "info-callout", t("externalRuntimeNote", { unit: i.systemd_unit || "systemd" }))
    : false;

  const runtimePanel = panel(
    "runtime",
    extBanner,
    el(
      "div",
      "toggle-row",
      ...([
        "lenient",
        "fast_init",
        "hot_reload",
        "hot_reload_watch",
        "no_cache",
        "auto_start",
        "auto_restart",
      ] as const).map((k) => flag(k)),
    ),
    el(
      "div",
      "toggle-row",
      flag("replay_enabled", "replayEnabled", true),
      flag("replay_publish", "replayPublish", true),
      flag("replay_include_chat", "replayIncludeChat", true),
      flag("replay_include_statpanel", "replayIncludeStatpanel", true),
    ),
    grid(
      field("auth_mode", auth),
      field("hotWatchInterval", hotMs),
      field("replayMaxDisk", row(diskVal, diskUnit)),
      field("replayMaxRounds", maxRounds),
      text("bind_addr"),
      text("http_port"),
    ),
    tagField("defines"),
  );

  const canManage = ctx.can("manage_instances");
  const communityConflictBox = el("div", "warn-callout");
  communityConflictBox.setAttribute("role", "alert");
  communityConflictBox.hidden = true;
  const advancedBox = disclosure(
    t("advancedSettings"),
    false,
    el("h4", "", t("network")),
    grid(
      ...([
        "name",
        "dme_path",
        ...(canManage ? (["worktree_dir"] as const) : []),
        "byond_native_port",
        "byond_topic_port",
        "public_url",
      ] as const).map((k) => text(k)),
    ),
    el("h4", "", t("community")),
    communityConflictBox,
    grid(
      ...([
        "server_name",
        "server_desc",
        "server_codebase",
        "server_region",
        "hub_url",
        "hub_public_key",
        ...(canManage ? (["admin_token"] as const) : []),
      ] as const).map((k) => text(k, k === "admin_token" ? "password" : "text")),
      tagField("server_tags"),
    ),
    ...(canManage
      ? [
        field("extra_args", extra),
        field("build_command", build),
        field("build_triggers", buildTriggers),
        el("h4", "", t("extra_env")),
        env,
        btn("add", () => {
          envRow();
          onDirtyCheck();
        }),
      ]
      : []),
  );

  const saveLabel = el("span", "save-bar-label");
  const discardBtn = btn("discardChanges", () => {
    resetters.forEach((fn) => fn());
    onDirtyCheck();
  });
  const submitBtn = el("button", "primary", t("save"));
  submitBtn.type = "submit";
  const saveBar = el(
    "div",
    "save-bar",
    saveLabel,
    row(discardBtn, submitBtn),
  );
  saveBar.hidden = true;

  const settings = el("form", "stack settings-form", runtimePanel, advancedBox, saveBar);
  if (!ctx.can("manage_git")) settings.hidden = true;

  function values() {
    const body = Object.fromEntries(Object.entries(getters).map(([k, get]) => [k, get()]));
    body.auth_mode = auth.value;
    body.extra_args = extra.value.split("\n").filter(Boolean);
    body.build_command = build.value.split("\n").filter((line) => line.trim());
    body.build_triggers = buildTriggers.value.split("\n").map((line) => line.trim()).filter(Boolean);
    body.extra_env = Object.fromEntries(
      Array.from(env.children)
        .map((r) => Array.from(r.querySelectorAll("input"), (n) => n.value))
        .filter(([key]) => key),
    );
    return body;
  }

  let initial = values();

  function diffBody() {
    const body = values();
    if (!ctx.can("manage_instances")) {
      for (const s of ["admin_token", "webhook_secret", "extra_env", "extra_args", "build_command", "build_triggers", "worktree_dir"]) {
        delete body[s];
      }
    }
    for (const key of Object.keys(body)) {
      if (JSON.stringify(body[key]) === JSON.stringify(initial[key])) delete body[key];
    }
    return body;
  }

  let saving = false;
  function syncCommunityConflicts() {
    const curArgs = extra.value.split("\n").map((line) => line.trim()).filter(Boolean);
    const curEnv = Object.fromEntries(
      Array.from(env.children)
        .map((r) => Array.from(r.querySelectorAll("input"), (n) => n.value))
        .filter(([key]) => key.trim()),
    );
    const curCommunity = {
      server_name: String(getters.server_name?.() ?? ""),
      server_desc: String(getters.server_desc?.() ?? ""),
      server_codebase: String(getters.server_codebase?.() ?? ""),
      server_region: String(getters.server_region?.() ?? ""),
      server_tags: (getters.server_tags?.() as string[] | undefined) ?? [],
    };
    const conflicts = detectCommunityConflicts(curArgs, curEnv, curCommunity);
    if (!conflicts.length) {
      communityConflictBox.hidden = true;
      communityConflictBox.replaceChildren();
      return;
    }
    const nodes: HTMLElement[] = [el("strong", "", t("communityConflictTitle"))];
    const cli = conflicts.find((c) => c.kind === "cliServerName");
    if (cli) {
      nodes.push(el("p", "", t("communityConflictCli", { value: cli.value || '""' })));
    }
    const activeEnv = conflicts
      .filter((c): c is Extract<CommunityConflict, { kind: "env" }> => c.kind === "env" && c.effect === "active")
      .map((c) => c.key);
    const shadowedEnv = conflicts
      .filter((c): c is Extract<CommunityConflict, { kind: "env" }> => c.kind === "env" && c.effect === "shadowed")
      .map((c) => c.key);
    if (activeEnv.length) {
      nodes.push(el("p", "", t("communityConflictEnvActive", { keys: activeEnv.join(", ") })));
    }
    if (shadowedEnv.length) {
      nodes.push(el("p", "", t("communityConflictEnvShadowed", { keys: shadowedEnv.join(", ") })));
    }
    if (canManage) {
      const cleanBtn = btn("communityConflictClean", () => {
        const resolved = resolveCommunityConflicts(curArgs, curEnv, curCommunity);
        extra.value = resolved.extraArgs.join("\n");
        env.replaceChildren();
        Object.entries(resolved.extraEnv).forEach(([k, v]) => envRow(k, v));
        if (resolved.server_codebase !== undefined && inputs.server_codebase) {
          inputs.server_codebase.value = resolved.server_codebase;
        }
        syncDirty();
      });
      cleanBtn.dataset.cleanCommunityConflicts = "true";
      nodes.push(cleanBtn);
    }
    communityConflictBox.hidden = false;
    communityConflictBox.replaceChildren(...nodes);
  }
  function syncDirty() {
    syncCommunityConflicts();
    const count = Object.keys(diffBody()).length;
    saveBar.hidden = count === 0;
    if (count > 0) {
      saveLabel.replaceChildren(
        el("span", "save-bar-dot"),
        t("unsavedCount", { n: count }),
      );
    }
  }
  onDirtyCheck = syncDirty;
  syncCommunityConflicts();

  settings.addEventListener("input", syncDirty);
  settings.addEventListener("change", syncDirty);

  async function saveChanges() {
    if (saving || settings.hidden) return;
    if (!settings.reportValidity()) return;
    const body = diffBody();
    if (!Object.keys(body).length) {
      syncDirty();
      return;
    }
    saving = true;
    submitBtn.disabled = discardBtn.disabled = true;
    try {
      const res = await api.request<SaveInstanceResult>(path, { method: "PUT", body });
      initial = values();
      syncDirty();
      await ctx.refresh();
      if (res?.branding_sync?.applied && !res?.restart_required) {
        toast(t("savedLive"));
      } else if (res?.restart_required) {
        toast(t("savedRestart"));
      } else {
        toast(t("saved"));
      }
    } catch (e) {
      toast(e instanceof Error ? e.message : String(e), true);
    } finally {
      saving = false;
      submitBtn.disabled = discardBtn.disabled = false;
    }
  }

  settings.onsubmit = (e) => {
    e.preventDefault();
    void saveChanges();
  };

  window.addEventListener(
    "keydown",
    (e) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s" && !settings.hidden && Object.keys(diffBody()).length) {
        e.preventDefault();
        void saveChanges();
      }
    },
    { signal },
  );

  root.append(settings);
  if (ctx.can("read_configs")) {
    const place = panel("files", muted(t("loading")));
    const seen = new IntersectionObserver((entries) => {
      if (!entries.some((entry) => entry.isIntersecting)) return;
      seen.disconnect();
      run(async () => {
        const { configPanel } = await loadTools();
        if (!signal.aborted) place.replaceWith(configPanel(ctx, path, signal));
      });
    });
    root.append(place);
    seen.observe(place);
    signal.addEventListener("abort", () => seen.disconnect(), { once: true });
  }

  return {
    hasUnsaved: () => !settings.hidden && Object.keys(diffBody()).length > 0,
  };
}
