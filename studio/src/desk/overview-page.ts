import type { Context } from "../context";
import { live, serverStatus } from "../server-state";
import { api, el, host, poll, t } from "../tools-host";
import type { Instance } from "../types";
import { deskButton } from "./buttons";
import { icon } from "./icons";
import { bar } from "./page-frame";
import { serverTone } from "./server-choice";

export function overviewPage(ctx: Context) {
  const { can, root, signal } = ctx, { imports, createWithBrowse, platformUpdatePanel } = host.services;
  const list = el("div", "dk-acc-rows"), totals = el("p", "dk-srv-line"), create = (preset?: string) => createWithBrowse(ctx, preset);
  const add = can("manage_instances") && deskButton("plus", t("srv_new"), () => create(), "dk-btn primary");
  const update = !api.demo && ctx.info.platform_update?.configured && platformUpdatePanel(ctx);
  root.classList.add("dk-srv");
  root.append(el("div", "dk-srv-main", el("header", "dk-srv-head", icon("home", 16), el("h1", "", t("dk_overviewPage")), totals, add),
    el("div", "dk-home",
      el("section", "dk-srv-col", bar(t("dk_servers")), el("div", "dk-acc-row dk-acc-head dk-home-row",
        ...["", "pg_name", "srv_state", "srv_tab_players", "branch", "srv_commit", "pg_port"].map((key) => el("span", "dk-cut", key && t(key)))), list),
      (update || can("manage_instances")) && el("div", "dk-home-side", update,
        can("manage_instances") && el("section", "dk-srv-part", bar(t("pg_templates")), imports({ ...ctx, create }))))));
  draw(ctx.instances);
  poll(signal, 5000, async () => {
    const items = await ctx.sampleFleet();
    if (items) draw(items);
  });

  function draw(items: Instance[]) {
    const running = items.filter((item) => item.runtime.state === "running");
    totals.textContent = items.length ? t("pg_running", { n: running.length, all: items.length, players: running.reduce((n, item) => n + (live(item.runtime)?.players ?? 0), 0) }) : "";
    const focused = [...list.children].indexOf(document.activeElement!);
    list.replaceChildren(...items.map(row));
    if (!items.length) list.append(el("p", "dk-empty", t("srv_none")));
    (list.children[focused] as HTMLElement | undefined)?.focus();
  }

  function row(item: Instance) {
    const { runtime: rt } = item, status = serverStatus(item, can);
    const button = el("button", "dk-acc-row dk-home-row", el("span", "dk-lamp " + serverTone(item, status)), el("b", "dk-cut", item.name),
      el("span", "dk-cut", t(status.review ? "interrupted" : rt.state)), el("span", "", live(rt)?.players ?? "-"), el("span", "dk-cut", item.branch),
      el("span", "mono", rt.git_commit?.slice(0, 8) ?? "-"), el("span", "", item.http_port));
    button.type = "button";
    button.onclick = () => ctx.navigate("operator", item.id);
    return button;
  }
}
