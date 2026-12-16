import { studioPath } from "../paths.ts";
import type { Context } from "../context";
import type { ConfigFile, Instance } from "../types";
import { api } from "../api";
import { t } from "../i18n";
import {
  action,
  area,
  btn,
  el,
  field,
  form,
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
import { computeLineDiff } from "../pixel-core";
import { standardConfigs } from "../samples";

function tags(values: string[], change: (values: string[]) => void) {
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
  return stack(chips, row(entry, btn("add", add)));
}
export function withBrowse(
  ctx: Context,
  n: HTMLInputElement,
  kind: "file" | "folder",
  extensions?: string[],
) {
  if (api.demo || (ctx.info as { local_picker?: boolean }).local_picker === false) return n;
  const b = btn("browse", async () => {
    try {
      const r = await api.request<{
        cancelled?: boolean;
        path?: string;
        relative_path?: string | null;
        in_workspace?: boolean;
      }>("system/pick-path", { method: "POST", body: { kind, extensions } });
      if (!r.cancelled && r.path) {
        n.value = studioPath(kind === "file" && r.in_workspace && r.relative_path ? r.relative_path : r.path);
      }
    } catch (e) {
      const s = (e as { status?: number }).status;
      if (s === 403 || s === 501) {
        b.hidden = true;
        toast(t("pickerUnavailable"), true);
      } else throw e;
    }
  });
  const r = row();
  n.before(r);
  r.append(n, b);
  return r;
}

export function configuration(
  ctx: Context,
  i: Instance,
  path: string,
  root: HTMLElement,
  signal: AbortSignal,
) {
  const getters: Record<string, () => unknown> = {};
  function text(key: keyof Instance, type = "text") {
    const port = key.endsWith("_port"), value = String(i[key] ?? "");
    const filePath = key === "dme_path" || key === "worktree_dir";
    const n = port ? numeric(value, 1, 65535) : input(filePath ? studioPath(value) : value, type);
    n.required = ["name", "http_port", "dme_path", "bind_addr"].includes(key);
    getters[key] = () => port ? (n.value ? n.valueAsNumber : null) : filePath ? studioPath(n.value) : n.value;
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
    const check = toggle(
      labelKey ?? (key === "auto_restart" ? key : "flag_" + key),
      Boolean(i[key] ?? defaultVal),
    );
    getters[key] = () => check.querySelector("input")!.checked;
    return check;
  }
  function tagField(key: "defines" | "server_tags") {
    let value = i[key];
    getters[key] = () => value;
    return field(
      key,
      tags(value, (next) => {
        value = next;
      }),
    );
  }
  const auth = select(["legacy", "pubkey", "email", "email-verify", "sso"], i.auth_mode),
    hotInterval = select(
      [250, 500, 1000, 2000, 5000].map((n) => [String(n), n + " ms"] as const),
      String(i.hot_reload_interval_ms ?? 500),
    ),
    extra = area(i.extra_args.join("\n"));
  getters.hot_reload_interval_ms = () => Number(hotInterval.value) || 500;
  const env = stack();
  function envRow(k = "", v = "") {
    const a = input(k), b = input(v);
    a.setAttribute("aria-label", t("key"));
    b.setAttribute("aria-label", t("value"));
    const r = row(a, b, btn("remove", () => r.remove()));
    env.append(r);
  }
  Object.entries(i.extra_env).forEach(([k, v]) => envRow(k, v));
  const settings=form("save", [
    panel(
      "network",
      grid(
        ...([
          "name",
          "dme_path",
          "worktree_dir",
          "bind_addr",
          "http_port",
          "byond_native_port",
          "byond_topic_port",
          "public_url",
        ] as const).map((k) => text(k)),
      ),
    ),
    panel(
      "runtime",
      row(
        ...([
          "lenient",
          "fast_init",
          "hot_reload",
          "hot_reload_watch",
          "no_cache",
          "auto_restart",
        ] as const).map((k) => flag(k)),
      ),
      row(
        flag("replay_enabled", "replayEnabled", true),
        flag("replay_publish", "replayPublish", true),
        flag("replay_include_chat", "replayIncludeChat", true),
        flag("replay_include_statpanel", "replayIncludeStatpanel", true),
      ),
      tagField("defines"),
      grid(
        field("auth_mode", auth),
        field("hotWatchInterval", hotInterval),
        field("extra_args", extra),
      ),
      el("h4", "", t("extra_env")),
      env,
      btn("add", () => envRow()),
    ),
    panel(
      "community",
      grid(
        ...([
          "server_name",
          "server_desc",
          "server_region",
          "hub_url",
          "hub_public_key",
          "admin_token",
        ] as const).map((k) => text(k, k === "admin_token" ? "password" : "text")),
        tagField("server_tags"),
      ),
    ),
  ], async () => {
    const body = values();
    if (!ctx.can("manage_instances")) {
      for (const s of ["admin_token", "webhook_secret", "extra_env", "extra_args", "worktree_dir"]) {
        delete body[s];
      }
    }
    // Narrow patches allow a stopped legacy instance to repair a port conflict
    // and avoid sending unchanged settings from a stale page.
    for (const key of Object.keys(body)) if (JSON.stringify(body[key]) === JSON.stringify(initial[key])) delete body[key];
    if(Object.keys(body).length) await api.request(path, { method: "PUT", body });
    await ctx.refresh();
    toast(t("saved"));
  });
  if (!ctx.can("manage_git")) settings.hidden = true;
  function values(){
    const body = Object.fromEntries(Object.entries(getters).map(([k, get]) => [k, get()]));
    body.auth_mode = auth.value;
    body.extra_args = extra.value.split("\n").filter(Boolean);
    body.extra_env = Object.fromEntries(
      Array.from(env.children).map((r) => Array.from(r.querySelectorAll("input"), (n) => n.value))
        .filter(([key]) => key),
    );
    return body;
  }
  const initial = values();
  root.append(settings);
  if (ctx.can("read_configs")) run(() => configFiles(ctx, path, root, signal));
}
async function configFiles(ctx: Context, path: string, root: HTMLElement, signal: AbortSignal) {
  const files = await api.request<{ path: string; exists?: boolean }[]>(path + "/configs", {
    signal,
    wrap: "files",
  });
  const options = [...new Set([...standardConfigs, ...files.map((f) => f.path)])];
  const picker = select(options.map((p) => [p, p])), body = stack();
  root.append(panel("files", field("file", picker), body));
  let seq = 0;
  async function load() {
    const n = ++seq, file = picker.value;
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
    let draft = source.raw, mode = "visual";
    const editor = stack(), tabs = el("div");
    function draw(key: string) {
      mode = key;
      tabs.replaceChildren(segment(["visual", "raw"], mode, draw));
      editor.replaceChildren();
      if (mode === "raw") {
        const raw = area(draft);
        raw.setAttribute("aria-label", t("raw"));
        raw.oninput = () => {
          draft = raw.value;
        };
        editor.append(raw);
        return;
      }
      if (source.format === "json") {
        let record: Record<string, unknown>;
        try {
          record = JSON.parse(draft || "{}");
          if (!record || typeof record !== "object" || Array.isArray(record)) throw Error();
        } catch {
          draw("raw");
          return;
        }
        for (const [k, v] of Object.entries(record)) {
          const control = input(typeof v === "string" ? v : JSON.stringify(v));
          control.oninput = () => {
            try {
              record[k] = typeof v === "string" ? control.value : JSON.parse(control.value);
              control.setCustomValidity("");
              draft = JSON.stringify(record, null, 2) + "\n";
            } catch {
              control.setCustomValidity(t("invalid"));
            }
          };
          editor.append(field(k, control));
        }
        if (!Object.keys(record).length) draw("raw");
      } else {
        const lines = draft.split("\n");
        for (let n = 0; n < lines.length; n++) {
          const match = /^(\s*)([^#\s]\S*)(\s*)(.*)$/.exec(lines[n]);
          if (!match) continue;
          const control = input(match[4]);
          control.oninput = () => {
            lines[n] = match[1] + match[2] +
              (control.value ? (match[3] || " ") + control.value : "");
            draft = lines.join("\n");
          };
          editor.append(field(match[2], control));
        }
        if (!editor.children.length) draw("raw");
      }
    }
    body.replaceChildren(
      tabs,
      editor,
      ...(ctx.can("edit_configs") ? [btn("previewDiff", () => {
        for (const control of editor.querySelectorAll("input")) {
          if (!control.reportValidity()) return;
        }
        const diff = computeLineDiff(source.raw, draft);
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
              body: { path: file, raw: draft },
              wrap: "result",
              signal,
            });
            d.close();
            toast(result.backup_path ? t("backup", { path: result.backup_path }) : t("saved"));
            if (!known) files.push({ path: file, exists: true });
            else known.exists = true;
            await load();
          }, "primary"),
        );
      })] : []),
    );
    draw(mode);
  }
  picker.onchange = () => run(load);
  await load();
}
