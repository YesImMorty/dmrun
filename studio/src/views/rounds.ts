import {
  api, badge, btn, copy, el, HttpError, input, mono, muted, panel, row, run, stack, t, toast,
} from "../tools-host";
import { byteSize, replayLinks, replaySummary, standbyKey } from "../replays";
import type { Recording, ReplayArchive, Telemetry } from "../types";
import { blackbox, roundError } from "./blackbox";

export function roundControls(path: string, game: string, signal: AbortSignal) {
  const warm = badge(""), recording = badge(t("waiting")), stats = mono(""), label = input();
  label.placeholder = t("bookmarkName");
  label.setAttribute("aria-label", label.placeholder);
  label.maxLength = 120;
  const archives = el("div", "replay-list", muted(t("loading")));
  const recovered = el("div", "replay-list");
  recovered.hidden = true;
  function message(e: unknown) {
    if (e instanceof Error && e.message === "warm standby disabled") return t("standbyDisabled");
    return roundError(e);
  }
  let version = 0, listing = 0, busy = false, polling = false, lastList = 0;
  let roundTick: number | undefined;
  async function list() {
    const request = ++listing;
    lastList = Date.now();
    try {
      const response = await api.request<ReplayArchive[] | { items: ReplayArchive[] }>(
        path + "/replays", { signal, wrap: "replays" },
      );
      if (request !== listing) return;
      const items = Array.isArray(response) ? response : response.items;
      if (!Array.isArray(items)) throw Error(t("missing"));
      archives.replaceChildren(...items.map(item => {
        const links = replayLinks(game, item);
        const download = el("a", "button", t("downloadReplay"));
        download.href = links.download;
        download.download = item.filename || (item.id ?? item.round_id) + ".dmrec";
        const watch = el("a", "button", t("watchReplay"));
        watch.href = links.watch;
        for (const a of [download, watch]) {
          a.target = "_blank";
          a.rel = "noopener noreferrer";
        }
        return row(mono(item.round_id ?? item.id ?? item.filename),
          muted(replaySummary(item)), download, watch, btn("copyReplay", () => copy(download.href), "text-btn"));
      }));
      if (!items.length) archives.append(muted(t("none")));
    } catch (e) {
      if (request === listing && !signal.aborted) {
        archives.replaceChildren(muted(e instanceof HttpError && e.status === 404 ?
          t("unpublished") : message(e)));
      }
    }
  }
  async function status() {
    const request = ++version;
    polling = true;
    try {
      const data = await api.request<Recording>(path + "/replay/status", { signal });
      if (request !== version) return;
      if (typeof data.recording !== "boolean") throw Error(t("missing"));
      const on = data.recording;
      recovered.hidden = !data.recovered?.length;
      recovered.replaceChildren(...(data.recovered ?? []).map(item =>
        row(badge(".recovered.dmrec", "ok"), mono(item.name), muted(replaySummary(item)))));
      recording.className = "badge " + (on ? "ok" : "");
      recording.textContent = t(on ? "recording" : "idle");
      const ticks = data.ticks ?? data.total_ticks;
      const bytes = data.bytes ?? data.bytes_written ?? data.size_bytes;
      stats.textContent = [
        ticks != null ? ticks + " ticks" : roundTick != null ? t("roundTick", { n: roundTick }) : "— ticks",
        bytes == null ? "— B" : byteSize(bytes),
        data.dropped && t("replayDropped", { n: data.dropped }),
      ].filter(Boolean).join(" · ");
      toggleRecord.hidden = false;
      toggleRecord.textContent = t(on ? "stopReplay" : "startReplay");
      bookmarks.hidden = !on;
    } catch (e) {
      if (request !== version || signal.aborted) return;
      recovered.hidden = true;
      recording.className = "muted";
      recording.textContent = message(e);
      stats.textContent = "";
      toggleRecord.hidden = bookmarks.hidden = true;
    } finally {
      if (request === version) polling = false;
    }
  }
  async function send(action: string, body?: object) {
    if (busy) return;
    busy = controls.inert = true;
    ++version;
    try {
      const result = await api.request<{ message?: string }>(path + "/" + action,
        { method: "POST", signal, body });
      if (body) label.value = "";
      if (action === "replay/stop") run(list);
      toast(result.message || t("roundQueued"));
      // The server queues recording commands for the next simulation tick.
      if (action === "replay/start" || action === "replay/stop") {
        await new Promise(resolve => setTimeout(resolve, 250));
      }
    } catch (e) {
      if (!signal.aborted) toast(message(e), true);
    } finally {
      if (!signal.aborted) await status();
      busy = controls.inert = false;
    }
  }
  const toggleRecord = btn("startReplay", () => send(bookmarks.hidden ? "replay/start" : "replay/stop"));
  const add = btn("addBookmark", () => {
    if (label.value.trim()) return send("replay/bookmark", { label: label.value.trim() });
    label.focus();
  });
  label.onkeydown = e => {
    if (e.key === "Enter" && !e.isComposing) add.click();
  };
  const bookmarks = row(label, add);
  bookmarks.classList.add("bookmark");
  toggleRecord.hidden = bookmarks.hidden = true;
  const controls = stack(
    row(muted(t("standby")), warm, btn("warmNext", () => send("prewarm-next-round"), "primary")),
    row(muted(t("liveReplay")), recording, stats, toggleRecord, bookmarks),
  );
  const card = stack(panel("roundControls", controls,
    row(el("h4", "", t("archives")), btn("refresh", list, "text-btn")), recovered, archives),
    blackbox(path, signal));
  function update(sample?: Telemetry) {
    const bytes = sample?.raw_status?.warm_standby_bytes;
    roundTick = sample?.tick;
    const state = standbyKey(sample?.raw_status);
    warm.textContent = t(state) + (bytes ? " · " + byteSize(bytes) : "");
    warm.className = "badge " + (state === "warming" ? "amber" : /ready/i.test(state) ? "ok" : "");
    if (!busy && !polling) run(status);
    if (Date.now() - lastList > 30000) run(list);
  }
  return { card, update };
}
