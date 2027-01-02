import { api, HttpError } from "../api";
import type { Context } from "../context";
import type { Instance, SaveInstanceResult, Sync } from "../types";
import { t } from "../i18n";
import { btn, el, modal, row, toast } from "../ui";
import { withBrowse } from "../browse";

export const recentSync = new Map<string, Sync>();

export function serverCommands(ctx: Context, id: string, path: string, blocked: (suffix: string) => string | false) {
  async function command(suffix: string, body?: object) {
    const problem = blocked(suffix);
    if (problem) throw Error(t(problem));
    const session = api.session;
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
    if (suffix.startsWith("git/") && session === api.session) recentSync.set(id, result);
    await ctx.refresh();
    toast(result?.message || t("done"));
    return result;
  }

  function ask(key: string, body?: object, text?: string) {
    const problem = el("p", "bad");
    problem.hidden = true;
    problem.setAttribute("role", "alert");
    const recovery = key === "start";
    const confirm = modal(
      recovery ? "reviewStart" : key,
      el("p", "", text ?? t(recovery ? "reviewConfirm" : "confirmAction")),
      problem,
      row(
        btn("cancel", () => confirm.close()),
        btn("confirm", async () => {
          try {
            await command(body ? "git/" + key : key, body);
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

  return { command, ask };
}

export function gameLink(ctx: Context, i: Instance, cls = "button primary", ...label: (Node | string)[]) {
  const game = el("a", cls, ...label);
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
  return game;
}

export async function saveInstance(path: string, body: Record<string, unknown>): Promise<SaveInstanceResult> {
  try {
    return await api.request<SaveInstanceResult>(path, { method: "PUT", body });
  } catch (e) {
    if (body.auto_deploy_mode === "hot_reload" && e instanceof HttpError && e.status === 400) {
      body.auto_deploy_mode = "round_end";
      return await api.request<SaveInstanceResult>(path, { method: "PUT", body });
    } else {
      throw e;
    }
  }
}

export function removeServer(ctx: Context, name: string, path: string) {
  const d = modal(
    "remove",
    el("p", "", t("confirmDelete", { name })),
    row(
      btn("cancel", () => d.close()),
      btn("confirm", async () => {
        await api.request(path, { method: "DELETE" });
        d.close();
        await ctx.refresh();
      }, "danger"),
    ),
  );
}

export function createWithBrowse(ctx: Context, preset?: string) {
  ctx.create(preset);
  const ins = document.querySelector("dialog.dialog[open]:last-of-type")?.querySelectorAll("input");
  if (!ins || ins.length !== 5 || ins[2].type !== "text") return;
  withBrowse(ctx, ins[2], "folder");
  withBrowse(ctx, ins[4], "file", ["dme"]);
}
