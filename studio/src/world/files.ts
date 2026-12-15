import { studioPath } from "../paths.ts";
import {
  action,
  api,
  area,
  confirmModal,
  copy,
  el,
  field,
  form,
  grid,
  input,
  modal,
  muted,
  numeric,
  row,
  select,
  t,
} from "../tools-host";
import type { MapSummary } from "../types";
import { type Crop, Plan, type Source, station } from "./model";
import { cropPicker } from "./crop-picker";
import { draft, MAX_DRAFT, restore } from "./draft";
import { projectArchive, standaloneMap } from "./project";
import { tr } from "./copy";

export function download(name: string, contents: Blob | string) {
  const url = URL.createObjectURL(
    typeof contents === "string" ? new Blob([contents], { type: "application/octet-stream" }) : contents,
  );
  const anchor = el("a");
  anchor.download = name;
  anchor.href = url;
  document.body.append(anchor);
  anchor.click();
  anchor.remove();
  setTimeout(() => URL.revokeObjectURL(url), 60000);
}
const filename = (plan: Plan) => plan.source?.path.split(/[\\/]/).at(-1)?.replace(/\.dmm$/i, "") ?? "station";
export const downloadDraft = (plan: Plan) => download(filename(plan) + ".draft.json", draft(plan));

// A body-level toast is inert behind a modal. Keep failure and recovery
// actions in the same dialog even if the Studio server disappears.
function feedback() {
  const note = el("div", "wb-feedback");
  note.hidden = true;
  note.tabIndex = -1;
  note.setAttribute("role", "alert");
  const show = async (fn: () => unknown) => {
    note.hidden = true;
    try {
      await fn();
    } catch (e) {
      if (!note.isConnected || (e as Error).name === "AbortError") return;
      const message = (e as Error).message;
      note.textContent = tr(message || "error");
      note.hidden = false;
      note.focus();
    }
  };
  return { note, show };
}
async function exportMap(plan: Plan, signal: AbortSignal) {
  if (api.demo) return standaloneMap(plan);
  const response = await fetch("/api/v1/atelier/dmm/export", {
    method: "POST",
    cache: "no-store",
    credentials: "same-origin",
    signal,
    body: JSON.stringify(plan.export()),
    headers: {
      "Content-Type": "application/json",
      Accept: "application/octet-stream",
      ...(api.token && { Authorization: "Bearer " + api.token }),
      ...(api.bridgeToken && { "X-DMRun-Token": api.bridgeToken }),
    },
  });
  signal.throwIfAborted();
  if (response.status === 401) api.onUnauthorized();
  if (response.status === 409) throw Error(tr("conflict"));
  if (!response.ok) {
    throw Error((await response.json().catch(() => ({}))).error ?? "HTTP " + response.status);
  }
  if (!response.headers.get("content-type")?.match(/application\/octet-stream|text\/plain/)) {
    throw Error(t("error"));
  }
  return await response.blob();
}
export function dialog(name: string, signal: AbortSignal, ...children: (Node | string)[]) {
  const d = modal(tr(name), ...children);
  d.classList.add("wb-dialog");
  const close = () => d.close();
  signal.addEventListener("abort", close, { once: true });
  d.addEventListener("close", () => signal.removeEventListener("abort", close), { once: true });
  return d;
}
export function files(
  signal: AbortSignal,
  get: () => Plan,
  replace: (plan: Plan) => void,
  update: () => void,
) {
  let loadVersion = 0;
  const allowed = async () => !get().dirty || confirmModal(tr("discard"), { danger: true, signal });
  async function region(crop: Crop) {
    if (api.demo) throw Error(tr("openMap"));
    return api.request<Source>("atelier/dmm/region", { method: "POST", body: crop, signal });
  }
  async function adopt(plan: Plan, d?: HTMLDialogElement) {
    if (signal.aborted || (d && !d.open) || !(await allowed())) return;
    if (signal.aborted || (d && !d.open)) return;
    loadVersion++;
    d?.close();
    replace(plan);
  }
  function send() {
    const plan = get(), rev = plan.revision;
    const { note, show } = feedback();
    const saved = action(tr("received"), () => {
      plan.savedAt(rev);
      update();
      d.close();
    }, "primary");
    const done = row(muted(tr("verify")), saved);
    done.hidden = true;
    const d = dialog(
      "export",
      signal,
      note,
      muted(tr("draftHint")),
      action(tr("copyDraft"), () =>
        show(async () => {
          await copy(draft(plan), d);
          done.hidden = false;
          saved.focus();
        })),
      action(tr("draft") + "  ·  JSON", () =>
        show(() => {
          downloadDraft(plan);
          done.hidden = false;
          saved.focus();
        })),
      muted(tr("intact")),
      muted(tr("paths")),
      action(tr("mapCopy"), () =>
        show(async () => {
          const data = await exportMap(plan, signal);
          if (!d.open || signal.aborted) return;
          download(filename(plan) + "-edit.dmm", data);
          done.hidden = false;
          saved.focus();
        })),
      muted(tr("samplePack")),
      action(tr("playPack") + "  ·  ZIP", () =>
        show(() => {
          download("station.zip", projectArchive(plan));
          d.close();
        }), "primary"),
      done,
    );
  }
  function create() {
    const w = numeric(23, 1, 128), h = numeric(15, 1, 128);
    w.required = h.required = true;
    const { note, show } = feedback();
    const d = dialog(
      "untitled",
      signal,
      note,
      form(
        tr("new"),
        [grid(field(tr("width"), w), field(tr("height"), h)), muted(tr("invalid_size"))],
        () => {
          return show(() => adopt(new Plan(w.valueAsNumber, h.valueAsNumber), d));
        },
      ),
      action(tr("demoStation"), () => adopt(station(), d)),
    );
  }
  async function openCrop(crop: Crop, d?: HTMLDialogElement, current = () => true) {
    const ticket = ++loadVersion;
    const stale = () => signal.aborted || ticket !== loadVersion || !current();
    const source = await region(crop).catch((e) => {
      if (!stale()) throw e;
    });
    if (!source || stale()) return;
    await adopt(new Plan(crop.width, crop.height, source), d);
  }
  function open() {
    const { note, show } = feedback();
    const file = input("", "file");
    file.accept = ".json";
    const body = el("div", "stack");
    const paste = area("");
    paste.maxLength = MAX_DRAFT;
    const entry = el(
      "details",
      "",
      el("summary", "", tr("pasteDraft")),
      field("JSON", paste),
      action(tr("resume"), () =>
        show(async () => {
          const ticket = ++loadVersion;
          const plan = await restore(paste.value, region);
          if (ticket === loadVersion) await adopt(plan, d);
        })),
    );
    const d = dialog(
      "openMap",
      signal,
      note,
      field(tr("resume") + " · JSON", file),
      entry,
      muted(tr("draftHint")),
      body,
    );
    file.onchange = () =>
      show(async () => {
        const f = file.files?.[0];
        if (!f) return;
        file.value = "";
        if (f.size > MAX_DRAFT) throw Error("invalid_draft");
        const ticket = ++loadVersion;
        const plan = await restore(await f.text(), region);
        if (ticket === loadVersion) await adopt(plan, d);
      });
    if (api.demo) return;
    const path = input(), q = input("", "search"), options = select([]);
    let queryVersion = 0, infoVersion = 0, timer = 0;
    // A new map, level or rectangle supersedes an in-flight open. Its reply
    // must neither replace the plan nor enable an unverified selection.
    let selection = 0, searched: Crop | undefined;
    const openButton = el("button", "primary", tr("openMap"));
    openButton.type = "submit";
    openButton.disabled = true;
    const change = (ready: boolean) => {
      selection++;
      openButton.disabled = !ready;
    };
    const picker = cropPicker((z) => show(() => update(z)), () => change(true));
    const update = async (level = 0, restore?: Crop): Promise<void> => {
      path.value = studioPath(path.value);
      const name = path.value, n = ++infoVersion;
      change(false);
      picker.busy(!level);
      if (!name) return;
      const s = await api.request<MapSummary>("atelier/dmm/summary", {
        query: { path: name, z: level },
        wrap: "summary",
        signal,
      });
      if (n !== infoVersion || path.value !== name || !d.open) return;
      // A removed floor must not leave an empty Z selector or a stale crop.
      if (level && !s.z_levels.includes(level)) return update();
      searched = undefined;
      picker.show(s, restore);
    };
    const list = async () => {
      const n = ++queryVersion;
      const files = await api.request<{ path: string }[]>("atelier/dmm/list", {
        query: { q: q.value, limit: 500 },
        wrap: "files",
        signal,
      });
      if (n !== queryVersion || !d.open) return;
      options.replaceChildren(...files.map((f) => new Option(f.path, f.path)));
      // Clearing a search keeps the current path. Do not display the first
      // result above the preview of a different file (or a manual path).
      if (!q.value && path.value) options.value = path.value;
      else path.value = options.value;
      const same = searched?.path === path.value ? searched : undefined;
      await update(same?.z, same);
    };
    const cancelList = () => {
      clearTimeout(timer);
      queryVersion++;
    };
    options.onchange = () => {
      cancelList();
      searched = undefined;
      path.value = options.value;
      show(update);
    };
    q.oninput = () => {
      // Enter submits the form even during the debounce. Invalidate both the
      // previous preview and any in-flight summary before queuing a new list.
      if (!openButton.disabled && controls.checkValidity()) searched = picker.values(path.value);
      change(false);
      infoVersion++;
      picker.busy(true);
      cancelList();
      timer = window.setTimeout(() => show(list), 220);
    };
    path.required = true;
    path.onchange = () => show(update);
    d.addEventListener("close", () => {
      cancelList();
      infoVersion++;
    }, { once: true });
    const controls = el(
      "form",
      "stack",
      grid(field("search", q), field(tr("mapFile"), options)),
      field("path", path),
      picker.root,
      muted(tr("noChange") + " · " + tr("invalid_size")),
      el("div", "actions", openButton),
    );
    controls.onsubmit = async (e) => {
      e.preventDefault();
      if (openButton.disabled) return;
      const version = selection;
      const current = () => d.open && version === selection;
      openButton.disabled = true;
      await show(() => openCrop(picker.values(studioPath(path.value)), d, current));
      if (current()) openButton.disabled = false;
    };
    path.oninput = () => {
      cancelList();
      searched = undefined;
      options.value = studioPath(path.value);
      change(false);
      picker.busy(true);
      infoVersion++;
    };
    d.classList.add("wb-open");
    body.append(controls);
    show(list);
  }
  return { open, send, create, openCrop };
}
