import { studioPath } from "../paths.ts";
import {
  api,
  btn,
  el,
  field,
  input,
  muted,
  run,
  scoped,
  segment,
  stack,
  t,
} from "../tools-host";
import type { Context } from "../context";
import { createDmi } from "../sprites/create";
import { dmiEditor, files } from "./dmi";
import { dmm, gags } from "./inspectors";

import { sprites } from "../load-sprites";
import { world } from "../load-world";
import type { Crop } from "../world/model";

let current = "world";
const last: Record<string, string> = {};
export function atelier(ctx: Context) {
  if (ctx.initialTool) current = ctx.initialTool;
  if (ctx.desk && current === "dmi") {
    const { desk } = ctx;
    const opened = (path: string) => desk.opened(last.dmi = path);
    return run(() => sprites({ ...ctx, desk: { ...desk, opened } }, files));
  }
  const tabs = el("div", ctx.embedded ? "embed-subtabs" : ""), work = el("div", "atelier-layout");
  const heading = !ctx.embedded ? el("h1", "", t("atelier")) : null;
  if (ctx.desk) ctx.root.append(work);
  else ctx.root.append(el("div","atelier-top row", heading, tabs), work);
  let section = scoped(ctx.signal);
  window.addEventListener("dmrun-studio-lang-changed", () => {
    if (heading) heading.textContent = t("atelier");
    tabs.replaceChildren(segment(["world", "dmm", "dmi", "gags"], current, show));
  }, { signal: ctx.signal });
  function show(key: string, crop?: Crop) {
    section.abort();
    section = scoped(ctx.signal);
    current = key;
    const signal = section.signal;
    tabs.replaceChildren(segment(["world", "dmm", "dmi", "gags"], key, show));
    work.className=key==="world" ? "world-root" : "atelier-layout";
    if (key==="world") {
      run(()=>world(work,signal,crop));
      return;
    }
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
      ctx.desk?.opened(path);
      for (const b of tree.querySelectorAll("button")) {
        b.classList.toggle("current", b.dataset.path === path);
      }
      run(() => key==="dmm" ? dmm(ctx,editor,path,asset.signal,crop=>ctx.desk ? ctx.desk.openMap(crop) : show("world",crop))
        : (key==="dmi" ? dmiEditor : gags)(ctx,editor,path,asset.signal));
    }
    async function load() {
      const seq = ++sequence;
      const route = key === "dmi" ? "dmi/tree" : key + "/list",
        files = await api.request<{ name: string; path: string }[]>("atelier/" + route, {
          query: { q: studioPath(q.value), limit: 500 },
          wrap: key === "gags" ? "configs" : "files",
          signal,
        });
      if (seq !== sequence || signal.aborted) return;
      for (const file of files) file.path = studioPath(file.path);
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
      if (!chosen) open(ctx.desk?.path ?? files.find((f) => f.path === last[key])?.path ?? files[0].path);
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
