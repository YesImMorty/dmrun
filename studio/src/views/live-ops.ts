import {
  action, api, badge, btn, confirmModal, disclosure, el, grid, input, modal, mono, muted,
  numeric, panel, poll, row, run, stack, t, toast,
} from "../tools-host";
import type { Context } from "../context";
import type { ConfigBackup, Instance, OnlinePlayer, Profile } from "../types";
import { byteSize } from "../replays";

const LO_COPY: Record<string, [string, string]> = {
  playersTitle: ["在线玩家实时列表", "Live Online Players"],
  playersEmpty: ["当前暂无在线玩家（或服务器尚未就绪）。", "No players currently online (or server not ready)."],
  playersSearch: ["搜索 ckey / 角色名 / 类型…", "Search ckey / mob / type…"],
  playersCount: ["{n} 人在线", "{n} online"],
  inspectMob: ["查看变量 (VV)", "Inspect VV"],
  quickTitle: ["快捷回合与世界管理", "Quick Round & World Controls"],
  reboot: ["优雅重启回合", "Graceful Reboot"],
  rebootConfirm: ["确定通知游戏服执行优雅重启（/admin/reboot）吗？当前回合将平滑重启。", "Trigger graceful world reboot (/admin/reboot)? The current round will restart."],
  armUpgrade: ["武装回合末热升级", "Arm Round-End Upgrade"],
  armConfirm: ["确定武装回合末升级（/admin/arm-upgrade）吗？本局结束时服务器将自动切换新版本。", "Arm round-end upgrade (/admin/arm-upgrade)? The server will upgrade on round end."],
  prewarmNext: ["立即预热下一局", "Prewarm Next Round"],
  captureIncident: ["立即捕获性能事故包", "Capture Incident"],
  snapshotName: ["快照名称（可选）", "Snapshot name (optional)"],
  snapshotSave: ["保存世界快照", "Save Snapshot"],
  snapshotRestore: ["恢复世界快照", "Restore Snapshot"],
  snapshotRestoreConfirm: ["确定从快照「{name}」恢复世界状态吗？当前未保存状态会被覆盖。", "Restore world state from snapshot '{name}'? Current unsaved state will be replaced."],
  profilerTitle: ["实时性能分析器 (Profiler)", "Live Performance Profiler"],
  profTicks: ["采样 Tick 数", "Max ticks"],
  profSecs: ["采样秒数", "Max seconds"],
  profStart: ["开始采样", "Start Profiling"],
  profStop: ["停止并查看热点", "Stop & Inspect"],
  profChrome: ["停止并导出 Chrome Trace", "Stop & Export Chrome Trace"],
  profIdle: ["未在采样", "Idle"],
  profActive: ["采样中…", "Profiling…"],
  vvTitle: ["实时变量检查器 (View Variables)", "Live View Variables (VV)"],
  vvTileBtn: ["查看格内对象", "Inspect Tile"],
  vvObjBtn: ["查看对象 ID", "Inspect Object"],
  vvFilter: ["筛选变量名 / 值…", "Filter var name / value…"],
  vvSave: ["修改", "Set"],
  vvConfirm: ["确定将对象 #{id} 的变量 {key} 修改为 {val} 吗？", "Set var {key} on object #{id} to {val}?"],
  vvSaved: ["已更新变量 {key}", "Updated var {key}"],
  vvEmpty: ["输入坐标 (x, y, z)、对象 ID，或从上方玩家列表点击「查看变量」。", "Enter coordinates (x, y, z), an object ID, or click 'Inspect VV' on an online player."],
  backupsTitle: ["配置文件历史备份与回滚", "Config Backup History & Restore"],
  backupsEmpty: ["暂无配置备份记录（每次通过服主台保存配置文件时会自动生成原子备份）。", "No config backups yet (automatic backups are created on every config save)."],
  preview: ["预览", "Preview"],
  restore: ["一键恢复", "Restore"],
  restoreConfirm: ["确定用备份 {name} 覆盖恢复 {target} 吗？恢复前会自动再留一份当前配置备份。", "Restore {target} from backup {name}? Current config will be backed up first."],
  restored: ["已恢复 {path}", "Restored {path}"],
  unavailable: ["服务器未响应或接口未就绪：{msg}", "Server unavailable or endpoint not ready: {msg}"],
};

export function lo(key: string, params?: Record<string, string | number>) {
  const flat = api.desk && t("lo_" + key, params);
  if (flat && flat !== "lo_" + key) return flat;
  const pair = LO_COPY[key];
  if (!pair) return t(key, params);
  const zh = (document.documentElement.lang || "").toLowerCase().startsWith("zh");
  const raw = zh ? pair[0] : pair[1];
  return params
    ? raw.replace(/\{(\w+)\}/g, (m, k) => String(params[k] ?? m))
    : raw;
}

function fmtDate(ms?: number) {
  if (!ms) return "—";
  try {
    return new Date(ms).toLocaleString();
  } catch {
    return String(ms);
  }
}

function extractPlayers(raw: unknown): OnlinePlayer[] {
  if (Array.isArray(raw)) return raw as OnlinePlayer[];
  if (raw && typeof raw === "object") {
    const obj = raw as Record<string, unknown>;
    if (Array.isArray(obj.clients)) return obj.clients as OnlinePlayer[];
    if (Array.isArray(obj.players)) return obj.players as OnlinePlayer[];
    if (obj.data && typeof obj.data === "object") return extractPlayers(obj.data);
  }
  return [];
}

export function liveOps(ctx: Context, instance: Instance, path: string, signal: AbortSignal) {
  const wrap = el("div", "live-grid");
  const canOperate = ctx.can("operate_instance"), canCapture = ctx.can("capture_incidents"), canVv = ctx.can("inspect_vv");
  const variables = canVv ? variablesPart(path, signal, ctx.can("edit_vv")) : undefined;

  if (canOperate || canCapture) {
    const order = (key: RoundOrder, cls = "") => action(lo(key), roundOrder(path, signal, key), cls);
    const quickRow = row();
    if (canOperate) quickRow.append(order("armUpgrade", "primary"), order("prewarmNext"), order("reboot", "danger"));
    if (canCapture) quickRow.append(order("captureIncident"));
    const quickPanel = panel(
      "",
      el("div", "row panel-head", el("h3", "", lo("quickTitle")), canOperate ? snapshotRow(path, signal) : ""),
      quickRow,
    );
    quickPanel.classList.add("span-full");
    wrap.append(quickPanel);
  }

  if (ctx.can("view_players")) {
    const countBadge = badge("0", "ok");
    const { search, list, refresh } = playersPart(path, signal, ({ player: p, mobId, pos }) =>
      el(
        "div",
        "live-player-row",
        row(
          el("strong", "", String(p.key || p.ckey || "—")),
          p.ckey && p.key && p.ckey !== p.key ? mono(String(p.ckey)) : "",
          p.mob_name ? badge(String(p.mob_name)) : "",
          pos ? mono(pos) : "",
          variables && mobId > 0
            ? action(lo("inspectMob"), () => variables.load(mobId), "text-btn")
            : "",
        ),
        p.mob_type ? muted(String(p.mob_type)) : "",
      ), (n) => countBadge.textContent = n === undefined ? "—" : lo("playersCount", { n }));
    wrap.append(
      panel(
        "",
        el("div", "row panel-head", row(el("h3", "", lo("playersTitle")), countBadge), btn("refresh", refresh, "text-btn")),
        search,
        list,
      ),
    );
  }

  if (ctx.can("use_profiler")) {
    const { status, refresh, limits, buttons, result } = profilerPart(instance, path, signal);
    wrap.append(
      panel(
        "",
        el("div", "row panel-head", row(el("h3", "", lo("profilerTitle")), status), btn("refresh", refresh, "text-btn")),
        limits,
        buttons,
        result,
      ),
    );
  }

  if (variables) {
    const vvPanel = panel("", el("h3", "", lo("vvTitle")), variables.controls, variables.result);
    vvPanel.classList.add("span-full");
    wrap.append(vvPanel);
  }

  if (ctx.can("read_configs")) {
    const { list, refresh } = backupsPart(path, signal, ctx.can("edit_configs"), (n) =>
      summaryEl.textContent = `${lo("backupsTitle")}${n ? ` (${n})` : ""}`);
    const backupBox = disclosure(
      lo("backupsTitle"),
      false,
      row(btn("refresh", refresh, "text-btn")),
      list,
    );
    backupBox.classList.add("span-full");
    const summaryEl = backupBox.querySelector("summary")!;
    wrap.append(backupBox);
  }

  return wrap;
}

const ORDERS = {
  armUpgrade: { route: "/arm-upgrade", ask: "armConfirm", danger: false },
  prewarmNext: { route: "/prewarm-next-round", ask: "", danger: false },
  reboot: { route: "/reboot", ask: "rebootConfirm", danger: true },
  captureIncident: { route: "/incidents/capture", ask: "", danger: false },
};
export type RoundOrder = keyof typeof ORDERS;

export function roundOrder(path: string, signal: AbortSignal, key: RoundOrder) {
  const { route, ask, danger } = ORDERS[key];
  return async () => {
    if (ask && !await confirmModal(lo(ask), { danger, signal })) return;
    await api.request(path + route, { method: "POST", signal });
    toast(t("done"));
  };
}

export function snapshotRow(path: string, signal: AbortSignal) {
  const snapIn = input("manual");
  snapIn.placeholder = lo("snapshotName");
  snapIn.style.maxWidth = "170px";
  return row(
    snapIn,
    action(lo("snapshotSave"), async () => {
      await api.request(path + "/snapshot/save", {
        method: "POST",
        body: { name: snapIn.value.trim() || "manual" },
        signal,
      });
      toast(t("done"));
    }),
    action(lo("snapshotRestore"), async () => {
      const name = snapIn.value.trim() || "manual";
      if (!await confirmModal(lo("snapshotRestoreConfirm", { name }), { danger: true, signal })) return;
      await api.request(path + "/snapshot/restore", {
        method: "POST",
        body: { name },
        signal,
      });
      toast(t("done"));
    }, "danger"),
  );
}

interface PlayerRow {
  player: OnlinePlayer;
  mobId: number;
  pos: string;
}

export function playersPart(
  path: string, signal: AbortSignal, draw: (item: PlayerRow) => HTMLElement, counted: (n?: number) => void,
) {
  const search = input("", "search");
  search.placeholder = lo("playersSearch");
  const list = el("div", "stack vv-list");
  let cached: OnlinePlayer[] = [];

  function renderPlayers() {
    const q = search.value.trim().toLowerCase();
    const filtered = q
      ? cached.filter((p) =>
        [p.ckey, p.key, p.mob_name, p.mob_type]
          .some((v) => String(v ?? "").toLowerCase().includes(q))
      )
      : cached;
    counted(cached.length);
    if (!filtered.length) {
      list.replaceChildren(muted(lo("playersEmpty")));
      return;
    }
    list.replaceChildren(
      ...filtered.map((p) => {
        const mobId = typeof p.mob_id === "number" ? p.mob_id : Number(p.mob_id ?? 0);
        const pos = p.x != null && p.y != null ? `(${p.x}, ${p.y}, ${p.z ?? 1})` : "";
        return draw({ player: p, mobId, pos });
      }),
    );
  }

  async function refresh() {
    try {
      const res = await api.request<unknown>(path + "/players", { signal });
      if (signal.aborted) return;
      cached = extractPlayers(res);
      renderPlayers();
    } catch (e) {
      if (signal.aborted) return;
      counted();
      list.replaceChildren(muted(lo("unavailable", { msg: e instanceof Error ? e.message : String(e) })));
    }
  }

  search.oninput = renderPlayers;
  run(refresh);
  poll(signal, 8000, refresh);
  return { search, list, refresh };
}

export function profilerPart(instance: Instance, path: string, signal: AbortSignal) {
  const status = badge(lo("profIdle"));
  const ticksIn = numeric(200, 1, 10000);
  const secsIn = numeric(15, 1, 300);
  const result = stack();

  async function refresh() {
    try {
      const res = await api.request<Profile>(path + "/profile/status", { signal });
      if (signal.aborted) return;
      status.textContent = lo(res.active ? "profActive" : "profIdle");
      status.className = "badge " + (res.active ? "amber" : "ok");
    } catch {
      status.textContent = "—";
    }
  }

  function renderProfile(p: Profile) {
    const items: HTMLElement[] = [];
    if (p.ticks && typeof p.ticks === "object") {
      items.push(mono(`Ticks: ${p.ticks.count} · Mean: ${Number(p.ticks.mean_ms ?? 0).toFixed(2)} ms`));
    }
    if (p.phases_ms && typeof p.phases_ms === "object") {
      const chips = Object.entries(p.phases_ms).map(([k, v]) => {
        const ms = typeof v === "number" ? v : v.total_ms;
        const pct = typeof v === "object" && v.pct != null ? ` (${v.pct.toFixed(1)}%)` : "";
        return badge(`${k}: ${Number(ms ?? 0).toFixed(1)}ms${pct}`);
      });
      items.push(row(...chips));
    }
    if (p.top_procs?.length) {
      for (const r of p.top_procs.slice(0, 20)) {
        items.push(
          el(
            "div",
            "vv-row",
            mono(r.name),
            mono(`${r.calls}× · ${Number(r.total_ms ?? 0).toFixed(2)} ms (${Number(r.share_pct ?? 0).toFixed(1)}%)`),
          ),
        );
      }
    }
    result.replaceChildren(...(items.length ? items : [muted(t("done"))]));
  }

  const limits = grid(
    el("label", "field", el("span", "", lo("profTicks")), ticksIn),
    el("label", "field", el("span", "", lo("profSecs")), secsIn),
  );
  const buttons = row(
    action(lo("profStart"), async () => {
      await api.request(path + "/profile/start", {
        method: "POST",
        body: {
          max_ticks: ticksIn.valueAsNumber || 200,
          max_seconds: secsIn.valueAsNumber || 15,
        },
        signal,
      });
      toast(t("done"));
      await refresh();
    }, "primary"),
    action(lo("profStop"), async () => {
      const res = await api.request<Profile>(path + "/profile/stop", {
        method: "POST",
        body: { format: "json" },
        signal,
      });
      renderProfile(res);
      await refresh();
    }),
    action(lo("profChrome"), async () => {
      const res = await api.request<unknown>(path + "/profile/stop", {
        method: "POST",
        body: { format: "chrome" },
        signal,
      });
      const text = typeof res === "string" ? res : JSON.stringify(res);
      const blob = new Blob([text], { type: "application/json" });
      const url = URL.createObjectURL(blob);
      const a = el("a");
      a.href = url;
      a.download = `${instance.id}-profile-trace.json`;
      a.click();
      setTimeout(() => URL.revokeObjectURL(url), 5000);
      toast(t("done"));
      await refresh();
    }),
  );
  run(refresh);
  return { status, refresh, limits, buttons, result };
}

export function variablesPart(path: string, signal: AbortSignal, canEditVv: boolean) {
  const xIn = numeric(1, 1, 999);
  const yIn = numeric(1, 1, 999);
  const zIn = numeric(1, 1, 64);
  const oidIn = numeric("", 1, 999999999);
  const filterIn = input("", "search");
  filterIn.placeholder = lo("vvFilter");
  const result = el("div", "stack vv-list", muted(lo("vvEmpty")));
  let lastObjId = 0;
  let lastVars: { key: string; value: string }[] = [];
  let lastObjHeader = "";

  function renderVars() {
    const q = filterIn.value.trim().toLowerCase();
    const rows = q
      ? lastVars.filter((v) => v.key.toLowerCase().includes(q) || v.value.toLowerCase().includes(q))
      : lastVars;
    result.replaceChildren(
      el("div", "row", el("strong", "", lastObjHeader), mono(`${rows.length}/${lastVars.length}`)),
      ...rows.slice(0, 120).map((v) => {
        if (!canEditVv) {
          return el("div", "vv-row", mono(v.key), mono(v.value));
        }
        const valIn = input(v.value);
        return el(
          "div",
          "vv-row vv-row-edit",
          mono(v.key),
          valIn,
          action(lo("vvSave"), async () => {
            if (!await confirmModal(lo("vvConfirm", { id: lastObjId, key: v.key, val: valIn.value }), { signal })) return;
            await api.request(path + "/vv/set", {
              method: "POST",
              body: { id: lastObjId, key: v.key, value: valIn.value },
              signal,
            });
            v.value = valIn.value;
            toast(lo("vvSaved", { key: v.key }));
          }),
        );
      }),
    );
  }

  async function load(id: number) {
    oidIn.value = String(id);
    result.replaceChildren(muted(t("loading")));
    const res = await api.request<Record<string, unknown>>(path + "/vv/obj", {
      query: { id },
      signal,
    });
    if (signal.aborted) return;
    lastObjId = id;
    const obj = (res.obj && typeof res.obj === "object" ? res.obj : res) as Record<string, unknown>;
    lastObjHeader = `#${id} ${String(obj.type ?? obj.path ?? "")} ${String(obj.name ?? "")}`.trim();
    const rawVars = obj.vars;
    if (Array.isArray(rawVars)) {
      lastVars = rawVars.map((item) => {
        if (Array.isArray(item)) return { key: String(item[0] ?? ""), value: String(item[1] ?? "") };
        const o = item as Record<string, unknown>;
        return { key: String(o.key ?? o.name ?? ""), value: String(o.value ?? "") };
      });
    } else if (rawVars && typeof rawVars === "object") {
      lastVars = Object.entries(rawVars as Record<string, unknown>).map(([k, v]) => ({
        key: k,
        value: typeof v === "string" ? v : JSON.stringify(v),
      }));
    } else {
      lastVars = [];
    }
    renderVars();
    result.scrollIntoView({ behavior: "smooth", block: "nearest" });
  }

  filterIn.oninput = () => {
    if (lastObjId > 0) renderVars();
  };

  const xField = el("label", "field vv-coord", el("span", "", "X"), xIn);
  const yField = el("label", "field vv-coord", el("span", "", "Y"), yIn);
  const zField = el("label", "field vv-coord", el("span", "", "Z"), zIn);
  const oidField = el("label", "field vv-oid", el("span", "", "Object ID"), oidIn);
  const srchWrap = el("div", "vv-search", filterIn);

  const controls = el(
    "div",
    "vv-controls",
    xField,
    yField,
    zField,
    action(lo("vvTileBtn"), async () => {
      result.replaceChildren(muted(t("loading")));
      const res = await api.request<Record<string, unknown>>(path + "/vv/tile", {
        query: { x: xIn.valueAsNumber || 1, y: yIn.valueAsNumber || 1, z: zIn.valueAsNumber || 1 },
        signal,
      });
      if (signal.aborted) return;
      const list: Record<string, unknown>[] = [];
      for (const key of ["turf", "area"]) {
        if (res[key] && typeof res[key] === "object") list.push(res[key] as Record<string, unknown>);
      }
      for (const key of ["contents", "atoms", "objs", "mobs", "items"]) {
        if (Array.isArray(res[key])) {
          for (const item of res[key] as Record<string, unknown>[]) list.push(item);
        }
      }
      if (!list.length) {
        result.replaceChildren(mono(JSON.stringify(res, null, 2)));
        return;
      }
      result.replaceChildren(
        ...list.map((item) => {
          const oid = Number(item.id ?? item.ref_id ?? 0);
          return el(
            "div",
            "record",
            row(
              mono(`#${oid}`),
              el("strong", "", String(item.name ?? "")),
              mono(String(item.type ?? item.path ?? "")),
              oid > 0 ? action(lo("vvObjBtn"), () => load(oid), "text-btn") : "",
            ),
          );
        }),
      );
    }),
    oidField,
    action(lo("vvObjBtn"), () => {
      if (oidIn.valueAsNumber > 0) return load(oidIn.valueAsNumber);
    }, "primary"),
    srchWrap,
  );
  return { controls, result, load };
}

export function backupsPart(path: string, signal: AbortSignal, canEditCfg: boolean, counted: (n: number) => void, restored = () => {}) {
  const list = stack(muted(t("loading")));

  async function refresh() {
    const res = await api.request<{ backups: ConfigBackup[] }>(path + "/configs/backups", { signal });
    if (signal.aborted) return;
    const items = res.backups ?? [];
    counted(items.length);
    if (!items.length) {
      list.replaceChildren(muted(lo("backupsEmpty")));
      return;
    }
    list.replaceChildren(
      ...items.slice(0, 40).map((b) =>
        el(
          "div",
          "record",
          row(
            el("strong", "", b.target_path || b.name),
            mono(byteSize(b.size_bytes)),
            muted(fmtDate(b.modified_ms)),
          ),
          row(
            mono(b.name),
            action(lo("preview"), async () => {
              const data = await api.request<{ target_path: string; raw: string }>(
                path + "/configs/backups/read",
                { query: { name: b.name }, signal },
              );
              const pre = el("pre", "diff", data.raw);
              const d = modal(data.target_path || b.name, pre, btn("cancel", () => d.close()));
            }),
            canEditCfg
              ? action(lo("restore"), async () => {
                const target = b.target_path || b.name;
                if (!await confirmModal(lo("restoreConfirm", { name: b.name, target }), { danger: true, signal })) return;
                const saved = await api.request<{ path: string }>(path + "/configs/backups/restore", {
                  method: "POST",
                  body: { name: b.name },
                  signal,
                });
                toast(lo("restored", { path: saved.path || target }));
                restored();
                await refresh();
              }, "primary")
              : "",
          ),
        )
      ),
    );
  }

  run(refresh);
  return { list, refresh };
}
