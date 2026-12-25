import {
  action, api, badge, btn, buildApiUrl, confirmModal, copy, disclosure, el, grid, HttpError, input, mono,
  muted, numeric, panel, row, run, select, stack, t, toast, toggle, withBridgeToken,
} from "../tools-host";
import { hotInterval, joinDiskMib, splitDiskMib, whole } from "../setting-values.ts";
import { byteSize, replayLinks, replaySummary, standbyKey } from "../replays";
import type { Hot, Instance, Recording, ReplayArchive, ReplayConfig, ReplayStorage, Telemetry } from "../types";
import { blackbox, roundError } from "./blackbox";

const RT_COPY: Record<string, [string, string]> = {
  replaySettings: ["整局回放配置", "Full-round replay settings"],
  replayHz: ["采样频率 (Hz，1–100)", "Sample rate (Hz, 1–100)"],
  replayKeyframeSecs: ["关键帧间隔 (秒)", "Keyframe interval (s)"],
  replayMaxDisk: ["磁盘配额（0 = 不限制）", "Disk quota (0 = unlimited)"],
  replayMaxRounds: ["最大保留回合数（0 = 不限制）", "Max archived rounds (0 = unlimited)"],
  hotWatchIntervalMs: ["轮询间隔 (ms，250–10000)", "Poll interval (ms, 250–10000)"],
  saveReplayConfig: ["保存并实时生效", "Save & apply live"],
  replayConfigSaved: ["回放配置已保存并实时生效", "Replay settings saved & applied"],
  replayStorage: ["回放存储占用", "Replay storage usage"],
  storageSummary: [
    "已用 {used} / 配额 {quota} · {archives} 局归档 · 录制中 {pending} · 磁盘可用 {free}",
    "Used {used} / {quota} · {archives} rounds · active {pending} · disk free {free}",
  ],
  storageSummaryNoQuota: [
    "已用 {used}（不限配额） · {archives} 局归档 · 录制中 {pending} · 磁盘可用 {free}",
    "Used {used} (unlimited) · {archives} rounds · active {pending} · disk free {free}",
  ],
  chatMessages: ["{n} 条聊天", "{n} chat"],
  statSnapshots: ["{n} 次状态栏", "{n} stats"],
  deleteReplay: ["删除回放", "Delete replay"],
  confirmDeleteReplay: ["确定永久删除回放存档 {id} 吗？", "Permanently delete replay archive {id}?"],
  replayDeleted: ["已删除回放 {id}", "Deleted replay {id}"],
  unpublishedBadge: ["未公开", "Private"],
  recoveredBadge: ["恢复档", "Recovered"],
  adminTrackBadge: ["管理轨", "Admin"],
  exportClipBtn: ["导出视频", "Export clip"],
  recoveredStoragePart: [" · 恢复档 {count} 个 ({size})", " · {count} recovered ({size})"],
  unlimited: ["不限制", "Unlimited"],
  hotReloadConfig: ["热更新配置（服主台）", "Hot-reload configuration"],
  hotWatchAuto: ["自动监听文件变更", "Auto-watch source files"],
  hotWatchClient: ["监听网页前端资源", "Watch web client assets"],
  saveHotReload: ["保存热更新配置", "Save & apply hot-reload"],
  hotReloadSaved: ["热更新配置已保存并实时生效", "Hot-reload configuration updated"],
  reloadClientNow: ["热刷新网页客户端", "Reload web client"],
  hotReloadDisabledHint: [
    "实例启动未开启热更新；请勾选「启用热更新」并重启实例后热生效。",
    "Hot reload was disabled at boot; enable it and restart to activate live reload.",
  ],
  waitingVote: ["等待地图投票…", "Waiting for map vote…"],
  standbyRoundEndHint: ["穿梭机返航 / 回合结束自动预热", "Auto-prewarms on shuttle / round-end"],
  standbyReasonShuttle: ["穿梭机返航触发", "Shuttle departure"],
  standbyReasonVoted: ["投票选图完成触发", "Map vote finalized"],
  standbyReasonCountdown: ["回合结束倒计时触发", "Round-end countdown"],
  standbyReasonChanged: ["地图变更自动重预热", "Re-warming after map change"],
  standbyReasonManual: ["手动触发", "Manual"],
};

function rt(key: string, params?: Record<string, string | number>) {
  const flat = api.desk && t("rt_" + key, params);
  if (flat && flat !== "rt_" + key) return flat;
  const pair = RT_COPY[key];
  if (!pair) return t(key, params);
  const zh = (document.documentElement.lang || "").toLowerCase().startsWith("zh");
  const raw = zh ? pair[0] : pair[1];
  return params
    ? raw.replace(/\{(\w+)\}/g, (m, k) => String(params[k] ?? m))
    : raw;
}

function rField(key: string, control: HTMLElement) {
  return el("label", "field", el("span", "", rt(key)), control);
}

function rToggle(key: string, value: boolean, onChange?: (checked: boolean) => void) {
  const n = input("", "checkbox");
  n.checked = value;
  n.onchange = () => onChange?.(n.checked);
  return el("label", "check", n, rt(key));
}

function rBtn(key: string, cb: () => unknown, cls = "") {
  return action(rt(key), cb, cls);
}

export interface RoundControlsOptions {
  instance?: Instance;
  embedded?: boolean;
  can?: (perm: string) => boolean;
  onInstanceUpdated?: () => Promise<void>;
  onArchives?: (count: number) => void;
  onHot?: (status?: Hot) => void;
}

function setSelectValue(sel: HTMLSelectElement, val: string) {
  sel.value = val;
  sel.dispatchEvent(new Event("change", { bubbles: false }));
}

function setCheckbox(wrap: HTMLElement, checked: boolean) {
  const box = wrap.querySelector("input");
  if (box) box.checked = checked;
}

function getCheckbox(wrap: HTMLElement): boolean {
  return Boolean(wrap.querySelector("input")?.checked);
}

function formatDuration(ms?: number) {
  if (!ms || ms < 1000) return "";
  const s = Math.floor(ms / 1000);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const sec = s % 60;
  return h > 0
    ? `${h}:${String(m).padStart(2, "0")}:${String(sec).padStart(2, "0")}`
    : `${m}:${String(sec).padStart(2, "0")}`;
}

export function roundControls(
  path: string,
  game: string,
  signal: AbortSignal,
  opts: RoundControlsOptions = {},
) {
  const { standby, recording, archives, storage, replaySettings, hotReload, refresh, update } = roundParts(path, game, signal, opts);
  const canHot = (opts.can ?? (() => true))("manage_hot_reload");
  const card = stack(
    panel(
      "roundControls",
      stack(standby, recording),
      storage,
      row(el("h4", "", t("archives")), btn("refresh", refresh, "text-btn")),
      archives,
      replaySettings,
    ),
    el("div", canHot ? "rounds-grid" : "stack", hotReload.panel, blackbox(path, signal)),
  );
  return { card, update };
}

export function roundParts(
  path: string,
  game: string,
  signal: AbortSignal,
  opts: RoundControlsOptions = {},
) {
  const inst = opts.instance;
  const can = opts.can ?? (() => true);
  const canOperate = can("operate_instance");
  const canOpReplay = can("operate_replays");
  const canManageReplay = can("manage_replays");
  const canHot = can("manage_hot_reload");
  const warm = badge(""), warmMeta = muted(""), recording = badge(t("waiting")), stats = mono(""), label = input();
  label.placeholder = t("bookmarkName");
  label.setAttribute("aria-label", label.placeholder);
  label.maxLength = 120;
  const archives = el("div", "replay-list", muted(t("loading")));
  let fallbackRecovered: ReplayArchive[] = [];

  // --- Storage Usage Meter ---
  const storageFill = el("div", "storage-fill");
  storageFill.style.width = "0%";
  const storageSummary = muted(t("waiting"));
  const storageDir = mono("");
  const storageMeter = el(
    "div",
    "storage-meter",
    row(el("strong", "", rt("replayStorage")), storageDir),
    el("div", "storage-bar", storageFill),
    storageSummary,
  );
  storageMeter.hidden = true;

  function renderStorage(st?: ReplayStorage | null) {
    if (!st) {
      storageMeter.hidden = true;
      return;
    }
    storageMeter.hidden = false;
    storageDir.textContent = st.dir || "data/replays";
    const quotaBytes = st.max_disk_mib > 0 ? st.max_disk_mib * 1024 * 1024 : 0;
    const pct = quotaBytes > 0 ? Math.min(100, Math.round((st.total_bytes / quotaBytes) * 100)) : 0;
    storageFill.style.width = (quotaBytes > 0 ? Math.max(pct, st.total_bytes > 0 ? 2 : 0) : 0) + "%";
    storageFill.className = "storage-fill" + (pct >= 90 ? " full" : pct >= 70 ? " warn" : "");
    const free = st.disk_available_bytes != null ? byteSize(st.disk_available_bytes) : "—";
    const pending = st.pending_bytes > 0 ? byteSize(st.pending_bytes) : "0 B";
    const recPart = st.recovered_count > 0
      ? rt("recoveredStoragePart", { count: st.recovered_count, size: byteSize(st.recovered_bytes) })
      : "";
    storageSummary.textContent = (quotaBytes > 0
      ? rt("storageSummary", {
        used: byteSize(st.total_bytes),
        quota: byteSize(quotaBytes),
        archives: st.archive_count,
        pending,
        free,
      })
      : rt("storageSummaryNoQuota", {
        used: byteSize(st.total_bytes),
        archives: st.archive_count,
        pending,
        free,
      })) + recPart;
    recoverBtn.hidden = st.pending_count === 0;
  }

  // --- Full-Round Replay Configuration Controls ---
  let replayDirty = false;
  const markReplayDirty = () => { replayDirty = true; };
  const cfgEnabled = toggle("replayEnabled", inst?.replay_enabled ?? true, markReplayDirty);
  const cfgPublish = toggle("replayPublish", inst?.replay_publish ?? true, markReplayDirty);
  const cfgChat = toggle("replayIncludeChat", inst?.replay_include_chat ?? true, markReplayDirty);
  const cfgStat = toggle("replayIncludeStatpanel", inst?.replay_include_statpanel ?? true, markReplayDirty);
  const cfgHz = numeric(inst?.replay_record_hz ?? 2, 1, 100);
  cfgHz.step = "1";
  const cfgKf = numeric(inst?.replay_keyframe_secs ?? 180, 1);
  cfgKf.step = "1";
  const [initDiskVal, initDiskUnit] = splitDiskMib(inst?.replay_max_disk_mib ?? 4096);
  const cfgDiskVal = numeric(initDiskVal, 0);
  cfgDiskVal.step = "any";
  const cfgDiskUnit = select([["GiB", "GiB"], ["MiB", "MiB"]], initDiskUnit);
  const cfgDisk = row(cfgDiskVal, cfgDiskUnit);
  const cfgRounds = numeric(inst?.replay_max_rounds ?? 50, 0);
  cfgRounds.step = "1";
  for (const ctrl of [cfgHz, cfgKf, cfgDiskVal, cfgRounds]) {
    ctrl.addEventListener("input", markReplayDirty);
    ctrl.addEventListener("change", markReplayDirty);
  }
  cfgDiskUnit.addEventListener("change", markReplayDirty);
  function syncReplayConfigFromServer(cfg?: ReplayConfig | null) {
    if (!cfg || replayDirty) return;
    setCheckbox(cfgEnabled, cfg.enabled);
    setCheckbox(cfgPublish, cfg.publish_after_round_end);
    setCheckbox(cfgChat, cfg.include_chat);
    setCheckbox(cfgStat, cfg.include_statpanel);
    cfgHz.value = String(cfg.record_hz);
    cfgKf.value = String(cfg.keyframe_secs);
    const [dv, du] = splitDiskMib(cfg.max_disk_mib);
    cfgDiskVal.value = dv;
    setSelectValue(cfgDiskUnit, du);
    cfgRounds.value = String(cfg.max_rounds);
    replayDirty = false;
  }

  const saveReplayBtn = rBtn("saveReplayConfig", async () => {
    const enabled = getCheckbox(cfgEnabled);
    const publish = getCheckbox(cfgPublish);
    const includeChat = getCheckbox(cfgChat);
    const includeStat = getCheckbox(cfgStat);
    const hz = whole(cfgHz.value, 2, 1, 100);
    const kf = whole(cfgKf.value, 180, 1);
    const diskMib = joinDiskMib(cfgDiskVal.value, cfgDiskUnit.value);
    const rounds = whole(cfgRounds.value, 0);
    cfgHz.value = String(hz);
    cfgKf.value = String(kf);
    cfgRounds.value = String(rounds);
    await api.request(path, {
      method: "PUT",
      signal,
      body: {
        replay_enabled: enabled,
        replay_publish: publish,
        replay_include_chat: includeChat,
        replay_include_statpanel: includeStat,
        replay_record_hz: hz,
        replay_keyframe_secs: kf,
        replay_max_disk_mib: diskMib,
        replay_max_rounds: rounds,
      },
    });
    await applyReplay(path, {
      enabled,
      publish_after_round_end: publish,
      include_chat: includeChat,
      include_statpanel: includeStat,
      record_hz: hz,
      keyframe_secs: kf,
      max_disk_mib: diskMib,
      max_rounds: rounds,
    }, signal);
    replayDirty = false;
    await opts.onInstanceUpdated?.();
    toast(rt("replayConfigSaved"));
    await Promise.allSettled([status(), list()]);
  }, "primary");

  const replaySettingsBox = disclosure(
    rt("replaySettings"),
    false,
    el("div", "toggle-row", cfgEnabled, cfgPublish, cfgChat, cfgStat),
    grid(
      rField("replayHz", cfgHz),
      rField("replayKeyframeSecs", cfgKf),
      rField("replayMaxDisk", cfgDisk),
      rField("replayMaxRounds", cfgRounds),
    ),
    row(saveReplayBtn),
  );

  // --- Hot-Reload Configuration Panel (in Operator Console) ---
  let hotDirty = false;
  let hotLastPoll = 0;
  let hotPolling = false;
  let hotEnabledLive = Boolean(inst?.hot_reload ?? true);
  const markHotDirty = () => { hotDirty = true; };
  const hotBadge = badge(t("waiting"));
  const hotMetrics = mono("");
  const hotHint = muted(rt("hotReloadDisabledHint"));
  hotHint.hidden = true;
  const hotDiag = el("pre", "diagnostic");
  hotDiag.hidden = true;
  const hrBootEnabled = toggle("flag_hot_reload", inst?.hot_reload ?? true, markHotDirty);
  const hrWatch = rToggle("hotWatchAuto", inst?.hot_reload_watch ?? true, markHotDirty);
  const hrWatchClient = rToggle("hotWatchClient", true, markHotDirty);
  const hrInterval = numeric(inst?.hot_reload_interval_ms ?? 500, 250, 10000);
  hrInterval.step = "50";
  hrInterval.addEventListener("input", markHotDirty);
  hrInterval.addEventListener("change", markHotDirty);

  async function refreshHot() {
    if (hotPolling || signal.aborted) return;
    hotPolling = true;
    hotLastPoll = Date.now();
    try {
      const h = await api.request<Hot>(path + "/hot-reload/status", { signal });
      if (signal.aborted) return;
      hotEnabledLive = Boolean(h.enabled);
      opts.onHot?.(h);
      hotBadge.className = "badge " + (h.enabled ? (h.watch ? "ok" : "amber") : "");
      hotBadge.textContent = h.enabled
        ? t("enabled") + " · " + t("watch") + " " + t(h.watch ? "enabled" : "disabled")
        : t("disabled");
      hotHint.hidden = h.enabled;
      const watched = Array.isArray(h.watched_files) ? h.watched_files.length : h.watched_files ?? 0;
      hotMetrics.textContent = [
        t("watched_files") + " " + watched,
        t("reload_count") + " " + (h.reload_count ?? 0),
        h.failed_reload_count ? t("failed_reload_count") + " " + h.failed_reload_count : "",
        h.last_reload_ms != null ? t("last_reload_ms") + " " + h.last_reload_ms + " ms" : "",
        "rsc#" + (h.rsc_rev ?? 0) + " · client#" + (h.client_rev ?? 0),
      ].filter(Boolean).join(" · ");
      if (!hotDirty && h.enabled) {
        setCheckbox(hrWatch, Boolean(h.watch));
        if (typeof h.watch_client === "boolean") setCheckbox(hrWatchClient, h.watch_client);
        const ms = h.configured_interval_ms ?? h.interval_ms;
        if (typeof ms === "number" && ms > 0) {
          hrInterval.value = String(ms);
        }
        hotDirty = false;
      }
      const errs = (h.errors ?? []).map(v => typeof v === "string" ? v : JSON.stringify(v)).filter(Boolean);
      hotDiag.hidden = !errs.length;
      hotDiag.textContent = errs.join("\n");
      reloadNowBtn.hidden = reloadClientBtn.hidden = !h.enabled;
    } catch {
      if (signal.aborted) return;
      opts.onHot?.();
      hotBadge.className = "badge";
      hotBadge.textContent = t("stopped");
      hotMetrics.textContent = "";
      hotDiag.hidden = true;
      reloadNowBtn.hidden = reloadClientBtn.hidden = true;
    } finally {
      hotPolling = false;
    }
  }

  const saveHotBtn = rBtn("saveHotReload", async () => {
    const bootEnabled = getCheckbox(hrBootEnabled);
    const watch = getCheckbox(hrWatch);
    const watchClient = getCheckbox(hrWatchClient);
    const intervalMs = hotInterval(hrInterval.value);
    hrInterval.value = String(intervalMs);
    await api.request(path, {
      method: "PUT",
      signal,
      body: {
        hot_reload: bootEnabled,
        hot_reload_watch: watch,
        hot_reload_interval_ms: intervalMs,
      },
    });
    if (hotEnabledLive) await applyHot(path, { watch, watch_client: watchClient, interval_ms: intervalMs }, signal);
    hotDirty = false;
    await opts.onInstanceUpdated?.();
    toast(rt("hotReloadSaved"));
    await refreshHot();
  }, "primary");

  const reloadNowBtn = btn("reload", async () => {
    await api.request(path + "/hot-reload/trigger", { method: "POST", signal, body: {} });
    toast(t("reload") + " · " + t("done"));
    await refreshHot();
  });
  const reloadClientBtn = rBtn("reloadClientNow", async () => {
    await api.request(path + "/hot-reload/reload-client", { method: "POST", signal });
    toast(rt("reloadClientNow") + " · " + t("done"));
    await refreshHot();
  });
  reloadNowBtn.hidden = reloadClientBtn.hidden = true;

  const hotReloadPanel = el(
    "section",
    "panel stack",
    el("h3", "", rt("hotReloadConfig")),
    row(hotBadge, hotMetrics),
    hotHint,
    el("div", "toggle-row", hrBootEnabled, hrWatch, hrWatchClient),
    grid(rField("hotWatchIntervalMs", hrInterval)),
    row(saveHotBtn, reloadNowBtn, reloadClientBtn),
    hotDiag,
  );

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
      let items: ReplayArchive[] | undefined;
      try {
        const adminResp = await api.request<{
          items?: ReplayArchive[];
          storage?: ReplayStorage;
          config?: ReplayConfig;
        }>(path + "/replay/archives", { signal });
        if (request !== listing) return;
        items = adminResp.items;
        if (adminResp.storage) renderStorage(adminResp.storage);
        if (adminResp.config) syncReplayConfigFromServer(adminResp.config);
      } catch (err) {
        if (!(err instanceof HttpError) || ![404, 405].includes(err.status)) throw err;
        const response = await api.request<ReplayArchive[] | { items: ReplayArchive[] }>(
          path + "/replays", { signal, wrap: "replays" },
        );
        if (request !== listing) return;
        items = Array.isArray(response) ? response : response.items;
      }
      if (!Array.isArray(items)) throw Error(t("missing"));
      // Merge any legacy `status.recovered` entries not already returned by `list_archives`.
      const seenIds = new Set(
        items.map(it => String(it.id ?? it.round_id ?? it.filename ?? "").replace(/\.dmrec$/, "")),
      );
      const merged: ReplayArchive[] = [...items];
      for (const rec of fallbackRecovered) {
        const rid = String(rec.id ?? rec.filename ?? "").replace(/\.dmrec$/, "");
        if (rid && !seenIds.has(rid)) {
          seenIds.add(rid);
          merged.push({ ...rec, id: rid, recovered: true, published: false });
        }
      }
      archives.replaceChildren(...merged.map(item => {
        const archiveId = String(item.id ?? item.round_id ?? item.filename ?? "").replace(/\.dmrec$/, "");
        const isRecovered = Boolean(item.recovered || archiveId.endsWith(".recovered"));
        const links = replayLinks(game, item);
        const published = !isRecovered && item.published !== false;
        const adminFileUrl = withBridgeToken(
          buildApiUrl(
            path + "/replay/archives/" + encodeURIComponent(archiveId) + "/file",
            api.token ? { token: api.token } : undefined,
          ),
        );
        const downloadHref = published ? links.download : adminFileUrl;
        const download = el("a", "button", t("downloadReplay"));
        download.href = downloadHref;
        download.download = item.filename || archiveId + ".dmrec";
        const watch = el("a", "button", t("watchReplay"));
        watch.href = published ? links.watch : adminFileUrl;
        let exportClip: HTMLAnchorElement | "" = "";
        if (published || (opts.embedded && parent !== window)) {
          const exp = el("a", "button", rt("exportClipBtn"));
          if (opts.embedded && parent !== window) {
            exp.href = published ? links.watch : adminFileUrl;
            exp.onclick = e => {
              e.preventDefault();
              const fileUrl = published ? links.download : new URL(adminFileUrl, location.href).href;
              parent.postMessage({
                type: "dmrun-studio-open-replay",
                url: fileUrl,
                assetBase: game,
                title: item.map_name || archiveId,
                export: true,
              }, location.origin);
            };
          } else {
            const expUrl = new URL(links.watch);
            expUrl.searchParams.set("export", "1");
            exp.href = expUrl.href;
            exp.target = "_blank";
            exp.rel = "noopener noreferrer";
          }
          exportClip = exp;
        }
        if (opts.embedded && parent !== window) {
          watch.onclick = e => {
            e.preventDefault();
            const fileUrl = published ? links.download : new URL(adminFileUrl, location.href).href;
            parent.postMessage({
              type: "dmrun-studio-open-replay",
              url: fileUrl,
              assetBase: game,
              title: item.map_name || archiveId,
            }, location.origin);
          };
        } else {
          watch.target = "_blank";
          watch.rel = "noopener noreferrer";
          if (!published) watch.hidden = true;
        }
        download.target = "_blank";
        download.rel = "noopener noreferrer";
        const delBtn = canManageReplay ? btn("remove", async () => {
          const confirmed = await confirmModal(rt("confirmDeleteReplay", { id: archiveId }), {
            title: "remove",
            danger: true,
            signal,
          });
          if (!confirmed) return;
          const res = await api.request<{ storage?: ReplayStorage }>(path + "/replay/delete", {
            method: "POST",
            signal,
            body: { id: archiveId },
          });
          if (res.storage) renderStorage(res.storage);
          fallbackRecovered = fallbackRecovered.filter(
            r => String(r.id ?? r.filename ?? "").replace(/\.dmrec$/, "") !== archiveId,
          );
          toast(rt("replayDeleted", { id: archiveId }));
          await list();
        }, "danger") : "";
        return row(
          mono(archiveId),
          isRecovered && badge(rt("recoveredBadge"), "amber"),
          !published && !isRecovered && badge(rt("unpublishedBadge"), "amber"),
          item.admin_track && badge(rt("adminTrackBadge"), ""),
          muted(replaySummary(item)),
          watch,
          exportClip,
          download,
          published && btn("copyReplay", () => copy(links.watch), "text-btn"),
          delBtn,
        );
      }));
      if (!merged.length) archives.append(muted(t("none")));
      opts.onArchives?.(merged.length);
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
      fallbackRecovered = (data.recovered ?? []).map(item => ({
        ...item,
        id: String(item.name ?? item.id ?? "").replace(/\.dmrec$/, ""),
        filename: item.name ?? item.filename,
        recovered: true,
        published: false,
      }));
      recording.className = "badge " + (on ? "ok" : "");
      recording.textContent = t(on ? "recording" : "idle");
      const ticks = data.ticks ?? data.total_ticks;
      const bytes = data.bytes ?? data.bytes_written ?? data.size_bytes;
      const dur = formatDuration(data.duration_ms);
      stats.textContent = [
        ticks != null ? ticks + " ticks" : roundTick != null ? t("roundTick", { n: roundTick }) : "— ticks",
        dur,
        bytes == null ? "— B" : byteSize(bytes),
        data.chat_count ? rt("chatMessages", { n: data.chat_count }) : "",
        data.stat_snapshots ? rt("statSnapshots", { n: data.stat_snapshots }) : "",
        data.dropped && t("replayDropped", { n: data.dropped }),
      ].filter(Boolean).join(" · ");
      toggleRecord.hidden = !canOpReplay;
      toggleRecord.textContent = t(on ? "stopReplay" : "startReplay");
      bookmarks.hidden = !on || !canOpReplay;
      if (data.config) syncReplayConfigFromServer(data.config);
      if (data.storage) renderStorage(data.storage);
    } catch (e) {
      if (request !== version || signal.aborted) return;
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
    busy = standbyRow.inert = recordRow.inert = true;
    ++version;
    try {
      const result = await api.request<{ message?: string }>(path + "/" + action,
        { method: "POST", signal, body });
      if (body) label.value = "";
      if (action === "replay/stop" || action === "replay/recover") run(list);
      toast(result.message || t("roundQueued"));
      // The server queues recording commands for the next simulation tick.
      if (action === "replay/start" || action === "replay/stop") {
        await new Promise(resolve => setTimeout(resolve, 250));
      }
    } catch (e) {
      if (!signal.aborted) toast(message(e), true);
    } finally {
      if (!signal.aborted) await status();
      busy = standbyRow.inert = recordRow.inert = false;
    }
  }
  const toggleRecord = btn("startReplay", () => send(bookmarks.hidden ? "replay/start" : "replay/stop"));
  const recoverBtn = btn("recoverPartial", () => send("replay/recover"));
  recoverBtn.hidden = true;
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
  replaySettingsBox.hidden = !canManageReplay;
  hotReloadPanel.hidden = !canHot;
  const standbyRow = row(
    muted(t("standby")), warm, warmMeta, canOperate && btn("warmNext", () => send("prewarm-next-round"), "primary"),
  );
  const recordRow = row(muted(t("liveReplay")), recording, stats, toggleRecord, canManageReplay && recoverBtn, bookmarks);
  function update(sample?: Telemetry) {
    const raw = sample?.raw_status;
    const obj = typeof raw?.warm_standby === "object" && raw.warm_standby ? raw.warm_standby : undefined;
    const bytes = raw?.warm_standby_bytes ?? obj?.bytes;
    roundTick = sample?.tick;
    const state = standbyKey(raw);
    warm.textContent = rt(state) + (bytes ? " · " + byteSize(bytes) : "");
    warm.className = "badge " + (state === "warming" || state === "waitingVote" ? "amber" : /ready/i.test(state) ? "ok" : "");
    const reasonMap: Record<string, string> = {
      shuttle_escape: rt("standbyReasonShuttle"),
      shuttle_map_voted: rt("standbyReasonVoted"),
      round_end_countdown: rt("standbyReasonCountdown"),
      map_changed: rt("standbyReasonChanged"),
      manual: rt("standbyReasonManual"),
    };
    const metaParts = [
      obj?.map_name ? `🗺 ${obj.map_name}` : "",
      obj?.reason ? (reasonMap[obj.reason] ?? obj.reason) : (obj?.mode === "round-end" && state === "idle" ? rt("standbyRoundEndHint") : ""),
      obj?.build_ms && /ready/i.test(state) ? `${(obj.build_ms / 1000).toFixed(1)}s` : "",
      obj?.swaps_total ? `×${obj.swaps_total}` : "",
      obj?.last_error ? `⚠ ${obj.last_error}` : "",
    ].filter(Boolean);
    warmMeta.textContent = metaParts.join(" · ");
    if (!busy && !polling) run(status);
    if (Date.now() - lastList > 30000) run(list);
    if (Date.now() - hotLastPoll > 5000) run(refreshHot);
  }
  return {
    standby: standbyRow,
    recording: recordRow,
    archives,
    storage: storageMeter,
    replaySettings: replaySettingsBox,
    hotReload: {
      panel: hotReloadPanel, state: hotBadge, metrics: hotMetrics, hint: hotHint, errors: hotDiag,
      buttons: [reloadNowBtn, reloadClientBtn],
    },
    refresh: list,
    update,
  };
}

export async function applyReplay(path: string, config: Omit<ReplayConfig, "dir" | "mode">, signal?: AbortSignal) {
  await applyLive(path + "/replay/config", { ...config, apply_now: true }, signal);
}

export async function applyHot(path: string, config: { watch: boolean; watch_client?: boolean; interval_ms: number }, signal?: AbortSignal) {
  await applyLive(path + "/hot-reload/config", config, signal);
}

async function applyLive(route: string, body: object, signal?: AbortSignal) {
  try {
    await api.request(route, { method: "POST", signal, body });
  } catch (e) {
    // Instance may be stopped; persisted config will apply on next start.
    if (!(e instanceof HttpError) || ![404, 409, 502, 503].includes(e.status)) throw e;
  }
}
