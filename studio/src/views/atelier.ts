import { api } from "../api";
import type { Context } from "../context";
import { t } from "../i18n";
import { btn, el, field, input, muted, run, scoped, segment, stack } from "../ui";
import { createDmi, dmiEditor } from "./dmi";
import { dmm, gags } from "./inspectors";

let current = "dmi";
const last: Record<string, string> = {};
export function atelier(ctx: Context) {
  if (ctx.initialTool) current = ctx.initialTool;
  const tabs = el("div", ctx.embedded ? "embed-subtabs" : ""), work = el("div", "atelier-layout");
  if (!ctx.embedded) ctx.root.append(el("h1", "", t("atelier")));
  ctx.root.append(tabs, work);
  let section = scoped(ctx.signal);
  function show(key: string) {
    section.abort();
    section = scoped(ctx.signal);
    current = key;
    const signal = section.signal;
    tabs.replaceChildren(segment(["dmi", "gags", "dmm"], key, show));
    const rail = el("aside", "rail stack"),
      editor = el("div", "atelier-editor stack"),
      tree = stack(),
      q = input("", "search");
    work.replaceChildren(rail, editor);
    rail.append(el("h3", "", t("paths")), field("search", q), tree);
    let asset = scoped(section.signal), sequence = 0, chosen = "", timer = 0;
    function open(path: string) {
      asset.abort();
      asset = scoped(section.signal);
      editor.replaceChildren();
      chosen = last[key] = path;
      for (const b of tree.querySelectorAll("button")) {
        b.classList.toggle("current", b.dataset.path === path);
      }
      run(() => ({ dmi: dmiEditor, gags, dmm }[key]!)(ctx, editor, path, asset.signal));
    }
    async function load() {
      const seq = ++sequence;
      const route = key === "dmi" ? "dmi/tree" : key + "/list",
        files = await api.request<{ name: string; path: string }[]>("atelier/" + route, {
          query: { q: q.value, limit: 500 },
          wrap: key === "gags" ? "configs" : "files",
          signal,
        });
      if (seq !== sequence || signal.aborted) return;
      tree.replaceChildren(...files.map((f) => {
        const b = btn(f.name, () => open(f.path), "file-choice");
        b.title = f.path;
        b.dataset.path = f.path;
        b.classList.toggle("current", f.path === chosen);
        return b;
      }));
      if (!files.length) {
        tree.append(muted(t("noAssets")));
        return;
      }
      if (!chosen) open(files.find((f) => f.path === last[key])?.path ?? files[0].path);
    }
    if (key === "dmi") {
      rail.append(btn("newDmi", () =>
        createDmi(async (path) => {
          q.value = "";
          await load();
          open(path);
        }, section.signal)));
    }
    q.oninput = () => {
      clearTimeout(timer);
      sequence++;
      timer = window.setTimeout(() => run(load), 150);
    };
    section.signal.addEventListener("abort", () => clearTimeout(timer), { once: true });
    run(load);
  }
  show(current);
}
