import type { Context } from "../context";
import { presets } from "../context";
import { t } from "../i18n";
import { action, badge, btn, el, mono, muted, poll, row, stack } from "../ui";
import type { Instance } from "../types";
import { api, withBridgeToken } from "../api";
import { live, needsReview } from "./release";
export const personas = ["operator", "developer", "atelier"] as const;
export function fleetCard(i: Instance, open: () => void) {
  const b = action("", open, "fleet-card");
  const tele = live(i.runtime);
  b.append(
    el("span", "dot " + (i.runtime.state === "running" && tele?.ready !== false && tele ? "live" : "")),
    stack(
      el("strong", "", i.name),
      needsReview(i.runtime) && badge(t("interrupted"), "amber"),
      mono(i.branch + " · " + (i.runtime.git_commit?.slice(0, 7) ?? "—") + " · :" + i.http_port),
    ),
    el("span", "fleet-count", mono(tele?.players), muted(t("players"))),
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
    const running = fleet.filter(i => i.runtime.state === "running");
    const unknown = fleet.some(i => needsReview(i.runtime) || i.runtime.state === "deploying");
    counts[0].textContent = unknown ? "—" : String(running.length).padStart(2, "0");
    counts[1].textContent = unknown || running.some(i => !live(i.runtime)) ? "—" :
      String(running.reduce((n, i) => n + live(i.runtime)!.players, 0)).padStart(2, "0");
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
      health,
      el("h1", "", t("hero")),
      el("p", "", t("deck")),
      ctx.can("manage_instances") && action("＋ " + t("newServer"), () => ctx.create(), "primary"),
      el(
        "div",
        "hero-stats",
        ...["runningCount", "players"].map((key, i) =>
          row(el("b", "", counts[i]), el("span", "", t(key)))
        ),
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
  const fleet = el(
    "section",
    "overview-panel",
    row(el("h2", "", t("fleet")), btn("openFleet", () => ctx.navigate("operator"), "text-btn")),
    stack(),
  );
  const records = fleet.lastElementChild!;
  function update(items: Instance[]) {
    totals(items);
    records.replaceChildren(
      ...items.map((i) => fleetCard(i, () => ctx.navigate("operator", i.id))),
    );
    if (!items.length) records.append(muted(t("emptyFleet")));
  }
  update(ctx.instances);
  poll(ctx.signal, 5000, async () => {
    const items = await ctx.sampleFleet();
    if (!items) return;
    if (!records.contains(document.activeElement)) update(items);
    else totals(items);
  });
  ctx.root.append(
    hero,
    el("section", "workspace-section", el("h2", "section-title", t("workspaces")), cards),
    el(
      "div",
      "overview-bottom",
      fleet,
      ctx.can("manage_instances") && el("section", "overview-panel", el("h2", "", t("templates")), imports(ctx)),
    ),
  );
}
