import { studioPath } from "../paths.ts";
import { api } from "../api";
import type { Context } from "../context";
import type { ConfigFile, Instance } from "../types";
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
import { computeLineDiff } from "../pixel-core";
import { standardConfigs } from "../samples";
import { hotInterval, joinDiskMib, splitDiskMib, whole } from "../setting-values.ts";

addMessages(`build_command|构建命令（每行一个参数）|Build command (one argument per line)|構建命令（每行一個參數）|ビルドコマンド（1行に1引数）|빌드 명령 (한 줄에 인수 하나)|Команда сборки (по аргументу на строку)|Comando de compilación (un argumento por línea)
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
  const resetters: (() => void)[] = [];
  let onDirtyCheck = () => {};

  function text(key: keyof Instance, type = "text") {
    const port = key.endsWith("_port"), initVal = String(i[key] ?? "");
    const filePath = key === "dme_path" || key === "worktree_dir";
    const startVal = filePath ? studioPath(initVal) : initVal;
    const n = port ? numeric(startVal, 1, 65535) : input(startVal, type);
    n.required = ["name", "http_port", "dme_path", "bind_addr"].includes(key);
    getters[key] = () => port ? (n.value ? n.valueAsNumber : null) : filePath ? studioPath(n.value) : n.value;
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
    build = area((i.build_command ?? []).join("\n"));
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
    grid(
      ...([
        "server_name",
        "server_desc",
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
      for (const s of ["admin_token", "webhook_secret", "extra_env", "extra_args", "build_command", "worktree_dir"]) {
        delete body[s];
      }
    }
    for (const key of Object.keys(body)) {
      if (JSON.stringify(body[key]) === JSON.stringify(initial[key])) delete body[key];
    }
    return body;
  }

  let saving = false;
  function syncDirty() {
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
      await api.request(path, { method: "PUT", body });
      initial = values();
      syncDirty();
      await ctx.refresh();
      toast(t("saved"));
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
  if (ctx.can("read_configs")) run(() => configFiles(ctx, path, root, signal));

  return {
    hasUnsaved: () => !settings.hidden && Object.keys(diffBody()).length > 0,
  };
}

async function configFiles(ctx: Context, path: string, root: HTMLElement, signal: AbortSignal) {
  const files = await listConfigs(path, signal);
  const picker = select(configNames(files).map((p) => [p, p])), { body, load } = configEditor(ctx, path, files, signal);
  root.append(panel("files", field("file", picker), body));
  picker.onchange = () => run(() => load(picker.value));
  await load(picker.value);
}

export interface ConfigName {
  path: string;
  exists?: boolean;
}

export const listConfigs = (path: string, signal: AbortSignal) =>
  api.request<ConfigName[]>(path + "/configs", { signal, wrap: "files" });

export const configNames = (files: ConfigName[]) => [...new Set([...standardConfigs, ...files.map((f) => f.path)])];

export function configEditor(ctx: Context, path: string, files: ConfigName[], signal: AbortSignal, drafts = new Map<string, string>()) {
  const body = stack();
  const canEdit = ctx.can("edit_configs");
  let seq = 0;
  async function load(file: string) {
    const n = ++seq;
    body.replaceChildren(muted(t("loading")));
    const known = files.find((f) => f.path === file);
    const source = (!known || known.exists === false)
      ? { raw: "", entries: [], format: file.endsWith(".json") ? "json" : "ss13_txt" }
      : await api.request<ConfigFile>(path + "/configs/file", {
        query: { path: file },
        wrap: "file",
        signal,
      });
    if (n !== seq || signal.aborted) return;
    const draft = () => canEdit ? (drafts.get(file) ?? source.raw) : source.raw;
    const edit = (next: string) => {
      if (!canEdit) return;
      next === source.raw ? drafts.delete(file) : drafts.set(file, next);
    };
    let mode = "visual";
    const editor = stack(), tabs = el("div"), filterIn = input("", "search");
    filterIn.placeholder = t("search") + "…";
    filterIn.style.maxWidth = "260px";

    function applyFilter() {
      const q = filterIn.value.trim().toLowerCase();
      for (const child of editor.children) {
        if (!(child instanceof HTMLElement)) continue;
        const txt = (child.dataset.cfgKey || child.textContent || "").toLowerCase();
        child.hidden = Boolean(q) && !txt.includes(q);
      }
    }
    filterIn.oninput = applyFilter;

    function draw(key: string) {
      mode = key;
      tabs.replaceChildren(segment(["visual", "raw"], mode, draw));
      filterIn.hidden = mode === "raw";
      editor.replaceChildren();
      if (mode === "raw") {
        const raw = area(draft());
        raw.setAttribute("aria-label", t("raw"));
        raw.style.minHeight = "260px";
        raw.readOnly = !canEdit;
        if (canEdit) {
          raw.oninput = () => {
            edit(raw.value);
          };
        }
        editor.append(raw);
        return;
      }
      if (source.format === "json") {
        let record: Record<string, unknown>;
        try {
          record = JSON.parse(draft() || "{}");
          if (!record || typeof record !== "object" || Array.isArray(record)) throw Error();
        } catch {
          draw("raw");
          return;
        }
        for (const [k, v] of Object.entries(record)) {
          const control = input(typeof v === "string" ? v : JSON.stringify(v));
          control.readOnly = !canEdit;
          if (canEdit) {
            control.oninput = () => {
              try {
                record[k] = typeof v === "string" ? control.value : JSON.parse(control.value);
                control.setCustomValidity("");
                edit(JSON.stringify(record, null, 2) + "\n");
              } catch {
                control.setCustomValidity(t("invalid"));
              }
            };
          }
          const rowField = field(k, control);
          rowField.dataset.cfgKey = k;
          editor.append(rowField);
        }
        if (!Object.keys(record).length) draw("raw");
        else applyFilter();
      } else {
        const lines = draft().split("\n");
        for (let idx = 0; idx < lines.length; idx++) {
          const match = /^(\s*)([^#\s]\S*)(\s*)(.*)$/.exec(lines[idx]);
          if (!match) continue;
          const control = input(match[4]);
          control.readOnly = !canEdit;
          if (canEdit) {
            control.oninput = () => {
              lines[idx] = match[1] + match[2] +
                (control.value ? (match[3] || " ") + control.value : "");
              edit(lines.join("\n"));
            };
          }
          const rowField = field(match[2], control);
          rowField.dataset.cfgKey = match[2] + " " + match[4];
          editor.append(rowField);
        }
        if (!editor.children.length) draw("raw");
        else applyFilter();
      }
    }

    body.replaceChildren(
      row(tabs, filterIn),
      editor,
      ...(canEdit
        ? [btn("previewDiff", () => {
          for (const control of editor.querySelectorAll("input")) {
            if (!control.reportValidity()) return;
          }
          const diff = computeLineDiff(source.raw, draft());
          const pre = el(
            "pre",
            "diff",
            ...diff.map((l) =>
              el(
                "div",
                l.kind,
                (l.kind === "add" ? "+" : l.kind === "remove" ? "-" : " ") + " " + l.text,
              )
            ),
          );
          const d = modal(
            "previewDiff",
            pre,
            muted(t("backupHint")),
            btn("save", async () => {
              const result = await api.request<{ backup_path?: string }>(path + "/configs/file", {
                method: "PUT",
                body: { path: file, raw: draft() },
                wrap: "result",
                signal,
              });
              d.close();
              toast(result.backup_path ? t("backup", { path: result.backup_path }) : t("saved"));
              if (!known) files.push({ path: file, exists: true });
              else known.exists = true;
              drafts.delete(file);
              await load(file);
            }, "primary"),
          );
        }, "primary")]
        : []),
    );
    draw(mode);
  }
  return { body, load };
}
