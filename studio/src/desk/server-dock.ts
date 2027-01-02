import type { CommunityConflict } from "../community-conflicts";
import type { Context } from "../context";
import { clock as clockIn, nextPull, type ServerStatus } from "../server-state";
import type { Hot, Instance, Merge, Sync } from "../types";
import { action, api, area, copy, el, host, input, numeric, run, select, t, toast } from "../tools-host";
import { applyHot, applyReplay } from "../views/rounds";
import { icon } from "./icons";
import { clampSize } from "./layout";
import { sash } from "./sash";
import { locked } from "./server-choice";
import type { ServerDesk } from "./server";
import {
  access, byondHubInfo, canEditSource, detectCommunityConflicts, type Form, formOf, type MergeEdit, type Part,
  resolveCommunityConflicts, saveEdits, savePlan, SECTIONS, type SectionId, type ServerEdits, type Setting, SETTINGS,
  WATCH_CLIENT,
} from "./server-settings";

interface DockOptions {
  ctx: Context;
  instance: Instance;
  path: string;
  desk: ServerDesk;
  edits: ServerEdits;
  sync: () => Promise<Sync>;
}
interface Control {
  setting: Setting;
  row: HTMLElement;
  show: (value: unknown) => void;
  read: () => unknown;
  fields: () => HTMLInputElement[];
}
interface Section {
  root: HTMLElement;
  body: HTMLElement;
  note: HTMLElement;
  name: string;
  open: boolean;
  draw: () => void;
}

const FOLDED: readonly SectionId[] = ["hot", "recordings", "network", "byond_hub", "ss14", "runtime", "community"];
const lastSync = new Map<string, Sync>();
export const clearLastSync = () => lastSync.clear();
const clock = (ms?: number) => clockIn(document.documentElement.lang, ms);
const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);
type PullMode = "manual" | "poll" | "webhook" | "webhook_poll";
const PULL_MODES: readonly PullMode[] = ["webhook", "poll", "webhook_poll", "manual"];

function savedPullMode(id: string): PullMode | null {
  try {
    const raw = localStorage.getItem("dmrun_studio_pull_mode_" + id);
    return raw && PULL_MODES.includes(raw as PullMode) ? (raw as PullMode) : null;
  } catch {
    return null;
  }
}

function rememberPullMode(id: string, mode: PullMode) {
  try {
    localStorage.setItem("dmrun_studio_pull_mode_" + id, mode);
  } catch {
    /* ignore storage errors */
  }
}

export function settingsDock({ ctx, instance, path, desk, edits, sync }: DockOptions) {
  const { can, signal } = ctx, { saveInstance, tags, withBrowse } = host.services;
  let shown = instance, hot: Hot | undefined, base = formOf(instance), blocked = false, drawnMerges = "";
  let rememberedMins = Math.max(1, instance.auto_pull_interval_mins || 15);
  let pullMode: PullMode = inferPullMode(instance.id, instance.auto_pull_interval_mins);
  const controls = new Map<string, Control>();
  const sections = Object.fromEntries(SECTIONS.map((id) => [id, section(id)])) as Record<SectionId, Section>;

  const search = input("", "search");
  search.placeholder = t("srv_findSetting");
  search.setAttribute("aria-label", search.placeholder);
  search.oninput = filter;
  const nothing = el("p", "dk-empty", t("dk_nothingFound"));
  const synced = el("span", ""), next = el("span", ""), result = el("div", "dk-srv-sync");
  const syncRow = line("lastPull", el("span", "dk-row dk-srv-between", synced, iconAction("refresh", t("sync"), syncNow, t("sync"))));
  const nextRow = line("nextPull", next);
  const pullModeSelect = select(PULL_MODES.map((m) => [m, t("srv_pullMode_" + m)] as const), pullMode);
  const pullModeRow = line("srv_f_pull_mode", pullModeSelect);
  const hubDockBadge = el("div", "dk-srv-hub-bar");
  const hubStatusRow = el("div", "dk-srv-hub-status");
  hubStatusRow.dataset.find = "byond hub";
  sections.byond_hub.body.append(hubStatusRow);
  const communityConflictBox = el("div", "dk-srv-warn");
  communityConflictBox.dataset.find = "community conflict server_name extra_args extra_env";
  communityConflictBox.setAttribute("role", "alert");
  communityConflictBox.hidden = true;
  sections.community.body.append(communityConflictBox);
  const merges = el("div", "dk-list dk-merges"), addMerge = mergeForm();
  for (const setting of [...SETTINGS, WATCH_CLIENT]) {
    const control = build(setting);
    controls.set(setting.key, control);
    if (setting.key === "auto_pull_interval_mins") sections.repository.body.append(pullModeRow);
    sections[setting.section].body.append(control.row);
  }
  pullModeSelect.onchange = () => {
    const nextMode = pullModeSelect.value as PullMode;
    pullMode = nextMode;
    rememberPullMode(shown.id, nextMode);
    const pollCtrl = controls.get("auto_pull_interval_mins");
    const curMins = Number(edits.value("auto_pull_interval_mins", base) ?? 0) || 0;
    if (curMins > 0) rememberedMins = curMins;
    if (nextMode === "manual" || nextMode === "webhook") {
      edits.put("auto_pull_interval_mins", "0", base);
      pollCtrl?.show("0");
    } else if (curMins <= 0) {
      const targetMins = String(nextMode === "webhook_poll" ? Math.max(rememberedMins, 60) : (rememberedMins || 15));
      edits.put("auto_pull_interval_mins", targetMins, base);
      pollCtrl?.show(targetMins);
    }
    if (nextMode === "webhook" || nextMode === "webhook_poll") {
      toggleSection("webhook", true);
    }
    redraw();
  };
  sections.repository.body.append(syncRow, nextRow, result);
  if (instance.external_managed) sections.repository.body.append(el("p", "dk-srv-hint", t("externalGitHint")));
  if (instance.external_managed) sections.start.body.append(el("p", "dk-srv-hint", t("systemdManagedRestart", { unit: instance.systemd_unit || "systemd" })));
  sections.merges.body.append(merges, addMerge);
  sections.webhook.body.prepend(address());
  sections.webhook.body.append(el("p", "dk-srv-hint", t("srv_webhookHint")));

  const state = el("p", "dk-srv-saved"), discard = el("button", "dk-btn", t("discardChanges")), save = el("button", "dk-btn primary", t("dk_save"));
  discard.type = save.type = "button";
  discard.onclick = () => {
    edits.discard();
    showAll();
  };
  save.onclick = () => run(saveAll);
  state.setAttribute("role", "status");
  const fields = el("div", "dk-insp-scroll", ...SECTIONS.map((id) => sections[id].root), nothing);
  const fold = iconAction("dockRight", t("dk_foldPanel"), () => open(false));
  const panel = el("div", "dk-srv-dock",
    el("header", "dk-dock-tabs", el("span", "dk-dock-tab", icon("sliders", 14), el("b", "dk-cut", t("srv_settings"))), el("span", "dk-gap"), fold),
    hubDockBadge,
    el("div", "dk-insp-find", el("label", "dk-in", icon("search", 14), search)), fields,
    el("footer", "dk-srv-foot", state, discard, save));
  const rail = el("div", "dk-rail", iconAction("sliders", t("srv_settings"), () => open(true)));
  const root = el("aside", "dk-dock dk-dock-right", panel, rail);
  root.setAttribute("aria-label", t("srv_settings"));
  const bar = sash("column", () => root.getBoundingClientRect().width, (value) => desk.saveLayout({ right: clampSize("right", value) }), () => open(false), -1);

  window.addEventListener("keydown", (e) => {
    if (!(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey || e.key.toLowerCase() !== "s" || document.querySelector("dialog[open]")) return;
    e.preventDefault();
    if (edits.count + edits.pending.size) run(saveAll);
  }, { signal });
  window.addEventListener("dmrun-desk-layout", () => {
    for (const id of SECTIONS) sections[id].open = startsOpen(id);
    open(desk.layout.rightOpen);
    filter();
  }, { signal });

  showAll();
  open(desk.layout.rightOpen);
  return { nodes: [bar, root], update, redraw, sync: syncNow };

  function open(on: boolean) {
    if (desk.layout.rightOpen !== on) desk.saveLayout({ rightOpen: on });
    root.classList.toggle("dk-folded", !on);
    panel.hidden = bar.hidden = !on;
  }

  function update(current: Instance | undefined, status: ServerStatus, known?: Hot) {
    blocked = !current || locked(status);
    if (current) {
      shown = current;
      if (current.runtime.state !== "running") edits.form.delete("watch_client");
      hot = known;
      rebase(formOf(current, hot));
    }
    redraw();
  }

  // Only what nobody edits here follows the server
  function rebase(fresh: Form) {
    const old = base;
    base = fresh;
    edits.settle(base, shown);
    for (const [key, { show }] of controls) {
      if (key in base && !edits.form.has(key) && !same(base[key], old[key])) show(base[key]);
    }
  }

  function inferPullMode(id: string, mins: number): PullMode {
    const pref = savedPullMode(id);
    if (mins > 0) return pref === "webhook_poll" ? "webhook_poll" : "poll";
    return pref === "webhook" ? "webhook" : "manual";
  }

  function showAll() {
    for (const [key, { show }] of controls) if (key in base) show(edits.value(key, base));
    const curMins = Number(edits.value("auto_pull_interval_mins", base) ?? 0) || 0;
    if (curMins > 0) rememberedMins = curMins;
    pullMode = inferPullMode(shown.id, curMins);
    pullModeSelect.value = pullMode;
    redraw();
  }

  function redraw() {
    const curMins = Number(edits.value("auto_pull_interval_mins", base) ?? 0) || 0;
    if (curMins > 0) {
      rememberedMins = curMins;
      if (pullMode === "manual") pullMode = "poll";
      else if (pullMode === "webhook") pullMode = "webhook_poll";
    } else if (!edits.form.has("auto_pull_interval_mins")) {
      pullMode = inferPullMode(shown.id, 0);
    } else if (pullMode === "poll") {
      pullMode = "manual";
    } else if (pullMode === "webhook_poll") {
      pullMode = "webhook";
    }
    pullModeSelect.value = pullMode;
    const showPollInterval = pullMode === "poll" || pullMode === "webhook_poll";

    const pullSetting = controls.get("auto_pull_interval_mins")?.setting;
    const pullRight = pullSetting ? access(pullSetting, shown, can) : "hide";
    pullModeRow.hidden = pullRight === "hide";
    pullModeSelect.disabled = pullRight === "read";

    const clearHubPwChecked = Boolean(edits.value("clear_byond_hub_password", base));
    for (const [key, { setting, row, fields }] of controls) {
      const right = key === "watch_client" ? key in base && can("manage_hot_reload") ? "edit" : "hide" : access(setting, shown, can);
      const hideClearPw = key === "clear_byond_hub_password" && !shown.byond_hub_password_configured;
      row.hidden = right === "hide" || hideClearPw || (key === "auto_pull_interval_mins" && !showPollInterval);
      row.classList.toggle("ch", edits.form.has(key));
      const buttons = setting.kind === "folder" ? row.querySelectorAll("button") : [];
      for (const field of [...fields(), ...buttons]) {
        field.disabled = right === "read" || (key === "byond_hub_password" && clearHubPwChecked);
      }
      if (key === "byond_hub_password") {
        const pwField = fields()[0];
        if (pwField) {
          pwField.placeholder = t(shown.byond_hub_password_configured ? "srv_byondHub_pwConfigured" : "srv_byondHub_pwUnset");
        }
      }
    }
    drawByondHub();
    drawSs14();
    drawCommunityConflicts();
    drawSync();
    drawMerges();
    filter();
    fields.inert = blocked || edits.saving;
    addMerge.hidden = !canEditSource(shown, can);
    drawFoot();
  }

  function drawByondHub() {
    const info = byondHubInfo(shown);
    sections.byond_hub.note.textContent = info ? t(info.stateKey) : "";
    sections.byond_hub.note.className = "dk-count" + (info?.tone ? " " + info.tone : "");
    if (!info) {
      hubDockBadge.hidden = true;
      hubDockBadge.replaceChildren();
      hubStatusRow.hidden = true;
      hubStatusRow.replaceChildren();
      return;
    }
    const pill = () => el("span", "dk-srv-hub-pill" + (info.tone ? " " + info.tone : ""), t(info.stateKey));
    const details: string[] = [];
    if (info.hub) details.push(info.hub);
    if (info.live && typeof info.heartbeatAgeSecs === "number") {
      details.push(t("srv_byondHub_heartbeat", { n: info.heartbeatAgeSecs }));
    }
    if (info.error) details.push(info.error);
    hubDockBadge.hidden = false;
    hubDockBadge.replaceChildren(
      el("span", "dk-var-name", t("srv_byondHub_status")),
      pill(),
      ...(info.hub ? [el("span", "dk-cut mono", info.hub)] : []),
    );
    hubDockBadge.title = details.join(" · ");
    hubStatusRow.hidden = false;
    hubStatusRow.replaceChildren(
      pill(),
      ...(details.length ? [el("span", "dk-srv-hint" + (info.error ? " bad" : ""), details.join(" · "))] : []),
    );
  }

  function drawSs14() {
    const ss14Port = shown.ss14_port;
    if (typeof ss14Port === "number" && ss14Port > 0) {
      const hubs = shown.ss14_hub_urls?.filter((u) => u.trim()).length ?? 0;
      sections.ss14.note.textContent = hubs > 0 ? `:${ss14Port} · Hub` : `:${ss14Port}`;
      sections.ss14.note.className = "dk-count" + (shown.runtime.state === "running" ? " ok" : "");
    } else {
      sections.ss14.note.textContent = "";
      sections.ss14.note.className = "dk-count";
    }
  }

  function drawCommunityConflicts() {
    const rawArgs = String(edits.value("extra_args", base) ?? "");
    const curArgs = rawArgs.split("\n").map((line) => line.trim()).filter(Boolean);
    const rawEnv = (edits.value("extra_env", base) as [string, string][] | undefined) ?? [];
    const curEnv = Object.fromEntries(rawEnv.filter(([k]) => String(k).trim()));
    const curCommunity = {
      server_name: String(edits.value("server_name", base) ?? ""),
      server_desc: String(edits.value("server_desc", base) ?? ""),
      server_codebase: String(edits.value("server_codebase", base) ?? ""),
      server_region: String(edits.value("server_region", base) ?? ""),
      server_tags: (edits.value("server_tags", base) as string[] | undefined) ?? [],
    };
    const conflicts = detectCommunityConflicts(curArgs, curEnv, curCommunity);
    if (!conflicts.length) {
      sections.community.note.textContent = "";
      sections.community.note.className = "dk-count";
      communityConflictBox.hidden = true;
      communityConflictBox.replaceChildren();
      return;
    }
    sections.community.note.textContent = t("srv_communityConflictBadge", { n: conflicts.length });
    sections.community.note.className = "dk-count amber";
    const nodes: HTMLElement[] = [el("b", "dk-srv-warn-title", t("srv_communityConflictTitle"))];
    const cli = conflicts.find((c) => c.kind === "cliServerName");
    if (cli) {
      nodes.push(el("p", "dk-srv-warn-line", t("srv_communityConflictCli", { value: cli.value || '""' })));
    }
    const activeEnv = conflicts
      .filter((c): c is Extract<CommunityConflict, { kind: "env" }> => c.kind === "env" && c.effect === "active")
      .map((c) => c.key);
    const shadowedEnv = conflicts
      .filter((c): c is Extract<CommunityConflict, { kind: "env" }> => c.kind === "env" && c.effect === "shadowed")
      .map((c) => c.key);
    if (activeEnv.length) {
      nodes.push(el("p", "dk-srv-warn-line", t("srv_communityConflictEnvActive", { keys: activeEnv.join(", ") })));
    }
    if (shadowedEnv.length) {
      nodes.push(el("p", "dk-srv-warn-line", t("srv_communityConflictEnvShadowed", { keys: shadowedEnv.join(", ") })));
    }
    if (can("manage_instances")) {
      const cleanBtn = action(t("srv_communityConflictClean"), () => {
        const resolved = resolveCommunityConflicts(curArgs, curEnv, curCommunity);
        const nextArgs = resolved.extraArgs.join("\n");
        const nextEnv = Object.entries(resolved.extraEnv);
        edits.put("extra_args", nextArgs, base);
        controls.get("extra_args")?.show(nextArgs);
        edits.put("extra_env", nextEnv, base);
        controls.get("extra_env")?.show(nextEnv);
        if (resolved.server_codebase !== undefined) {
          edits.put("server_codebase", resolved.server_codebase, base);
          controls.get("server_codebase")?.show(resolved.server_codebase);
        }
        redraw();
      }, "dk-btn");
      cleanBtn.dataset.cleanCommunityConflicts = "true";
      nodes.push(cleanBtn);
    }
    communityConflictBox.hidden = false;
    communityConflictBox.replaceChildren(...nodes);
  }

  function drawFoot() {
    const { count, pending, failed, saving } = edits, parts = [...failed.keys()].map((part) => t("srv_part_" + part)).join(", ");
    const lost = (["settings", "merges"] as Part[]).some((part) => failed.has(part));
    const lines = saving ? [t("srv_saving")]
      : lost ? [t("srv_notSaved", { parts }), ...failed.values()]
      : pending.size ? [t("srv_notApplied", { parts: [...pending].map((part) => t("srv_part_" + part)).join(", ") }), ...failed.values()]
      : [count ? t("srv_unsaved", { n: count }) : t("srv_saved")];
    if (blocked && count) lines.push(t("srv_locked"));
    else if (count && shown.runtime.pending_deploy) lines.push(t("srv_saveCancels"));
    state.classList.toggle("bad", !saving && failed.size > 0);
    state.classList.toggle("amber", !saving && !failed.size && count > 0);
    const text = lines.join("\n");
    if (state.textContent !== text) state.textContent = text;
    discard.disabled = saving || !count;
    save.disabled = saving || blocked || !(count + pending.size);
  }

  async function saveAll() {
    if (edits.saving || blocked) return;
    const wrong = [...controls.values()].find((control) => edits.form.has(control.setting.key) && control.fields().some((field) => !field.checkValidity()));
    if (wrong) {
      search.value = "";
      filter();
      toggleSection(wrong.setting.section, true);
      wrong.fields().find((field) => !field.reportValidity());
      return;
    }
    const saved = await saveEdits(savePlan(shown, edits, base, can, hot), edits, {
      settings: (body) => saveInstance(path, body),
      merge: ({ pr, method, body }) => api.request(`${path}/test-merges${method === "POST" ? "" : "/" + pr}`, { method, body }),
      replay: (config) => applyReplay(path, config),
      hot: (config) => applyHot(path, config),
    });
    if (hot && "watch_client" in saved) hot.watch_client = saved.watch_client as boolean;
    base = { ...base, ...saved };
    if ("byond_hub_password" in saved) controls.get("byond_hub_password")?.show("");
    if ("clear_byond_hub_password" in saved) {
      controls.get("clear_byond_hub_password")?.show(false);
      controls.get("byond_hub_password")?.show("");
    }
    const saveRes = edits.lastSaveResult;
    if (!edits.failed.has("settings") && saveRes) {
      if (saveRes.branding_sync?.applied && !saveRes.restart_required) {
        toast(t("srv_savedLive"));
      } else if (saveRes.restart_required) {
        toast(t("srv_savedRestart"));
      }
    }
    if (!signal.aborted) await ctx.refresh();
  }

  function section(id: SectionId): Section {
    const name = t("srv_sec_" + id), note = el("span", "dk-count"), body = el("div", "dk-srv-fields");
    const head = el("button", "dk-sec-head", el("span", "dk-srv-arrow"), el("b", "dk-cut", name), note);
    head.type = "button";
    const root = el("section", "dk-sec", el("header", "", head), body);
    const item: Section = { root, body, note, name: name.toLowerCase(), open: startsOpen(id), draw };
    head.onclick = () => toggleSection(id, !item.open);
    return item;

    function draw() {
      const shown = item.open || !!search.value.trim();
      head.setAttribute("aria-expanded", String(shown));
      head.firstElementChild!.replaceChildren(icon(shown ? "down" : "right", 12));
      body.hidden = !shown;
    }
  }

  function startsOpen(id: SectionId) {
    return desk.layout.sections["server:" + id] ?? !FOLDED.includes(id);
  }

  function toggleSection(id: SectionId, on: boolean) {
    sections[id].open = on;
    desk.saveLayout({ sections: { ...desk.layout.sections, ["server:" + id]: on } });
    sections[id].draw();
  }

  function filter() {
    const wanted = search.value.trim().toLowerCase();
    const showWebhook = pullMode === "webhook" || pullMode === "webhook_poll";
    let any = false;
    for (const id of SECTIONS) {
      const { root, body, name, draw } = sections[id], whole = !wanted || name.includes(wanted);
      if (id === "webhook" && !wanted && !showWebhook) {
        root.hidden = true;
        continue;
      }
      let some = false;
      for (const row of body.children as HTMLCollectionOf<HTMLElement>) {
        const hit = whole || !!row.dataset.find?.includes(wanted);
        row.classList.toggle("dk-miss", !hit);
        some ||= hit && !row.hidden && row.childNodes.length > 0;
      }
      root.hidden = !some;
      any ||= some;
      draw();
    }
    nothing.hidden = any;
  }

  function build(setting: Setting): Control {
    const { key, kind, min, max, step, required, options } = setting;
    const name = t("srv_f_" + key);
    const put = (value: unknown) => edits.put(key, value, base);
    const control = (row: HTMLElement, show: Control["show"], read: Control["read"], fields: Control["fields"]): Control => {
      row.dataset.find = name.toLowerCase();
      return { setting, row, show, read, fields };
    };
    if (kind === "check") {
      const box = input("", "checkbox");
      box.className = "dk-check";
      box.onchange = () => {
        if (key === "clear_byond_hub_password" && box.checked) {
          edits.put("byond_hub_password", "", base);
          controls.get("byond_hub_password")?.show("");
        }
        put(box.checked);
      };
      return control(line("srv_f_" + key, box, true), (value) => box.checked = Boolean(value), () => box.checked, () => [box]);
    }
    if (kind === "choice") {
      const list = options!.filter((option) => key !== "auto_deploy_mode" || !instance.external_managed || option === "hot_reload" || option === "manual");
      const label = (option: string) =>
        key === "auth_mode" ? option
        : key === "byond_hub_visibility" ? t("srv_byondVis_" + option)
        : key === "ss14_auth" ? t("srv_ss14Auth_" + option)
        : t(option);
      const pick = select(list.map((option) => [option, label(option)] as const));
      pick.onchange = () => put(pick.value);
      return control(line("srv_f_" + key, pick), (value) => pick.value = String(value), () => pick.value, () => []);
    }
    if (kind === "tags") {
      const holder = el("div", "dk-srv-tags");
      let value: string[] = [];
      const show = (next: unknown) => {
        const node = tags(value = next as string[], (list) => put(value = list));
        if (key === "ss14_tags") {
          const entry = node.querySelector("input");
          if (entry) entry.placeholder = "lang:zh, region:asia_e, rp:med";
        }
        holder.replaceChildren(node);
      };
      return control(long(name, holder), show, () => value, () => []);
    }
    if (kind === "lines") {
      const text = area("");
      if (key === "ss14_hub_urls") text.placeholder = "https://hub.spacestation14.com/";
      text.oninput = () => put(text.value);
      text.setAttribute("aria-label", name);
      return control(long(name, text), (value) => {
        text.value = String(value);
        text.rows = Math.min(8, Math.max(2, text.value.split("\n").length));
      }, () => text.value, () => []);
    }
    if (kind === "env") return environment(name, control, put);
    if (kind === "disk") {
      const size = numeric("", 0), unit = select([["GiB", "GiB"], ["MiB", "MiB"]]);
      const read = () => [size.value, unit.value];
      size.step = "any";
      size.setAttribute("aria-label", name);
      size.oninput = unit.onchange = () => put(read());
      return control(line("srv_f_" + key, el("span", "dk-row", size, unit)), (value) => [size.value, unit.value] = value as [string, string], read, () => [size]);
    }
    const field = kind === "number" ? numeric("", min ?? 0, max) : input("", kind === "secret" ? "password" : "text");
    field.required = Boolean(required);
    field.spellcheck = false;
    field.autocomplete = "off";
    if (step) field.step = String(step);
    if (key === "byond_hub") field.placeholder = "Exadv1.SpaceStation13";
    else if (key === "byond_hub_address") field.placeholder = "host:port";
    else if (key === "ss14_port") field.placeholder = "12121";
    else if (key === "ss14_client_pack") field.placeholder = "Content.Client.zip";
    else if (key === "ss14_public_address") field.placeholder = "ss14://play.example.org:1212";
    else if (key === "server_codebase") field.placeholder = "TianGuan13 / tgstation / NovaSector";
    field.oninput = () => {
      if (key === "byond_hub_password" && field.value) {
        edits.put("clear_byond_hub_password", false, base);
        controls.get("clear_byond_hub_password")?.show(false);
      }
      put(field.value);
    };
    field.setAttribute("aria-label", name);
    const box = kind === "secret" ? secret(field, key === "webhook_secret")
      : kind === "file" ? withBrowse(ctx, field, "file", ["dme"])
      : kind === "folder" ? withBrowse(ctx, field, "folder") : field;
    const wide = kind === "file" || kind === "folder" || key === "public_url" || key === "hub_url" || key === "hub_public_key"
      || key === "server_desc" || key === "server_codebase" || key === "byond_hub" || key === "byond_hub_address"
      || key === "byond_hub_password" || key === "ss14_client_pack" || key === "ss14_public_address" || key === "ss14_desc";
    return control(wide ? long(name, box) : line("srv_f_" + key, box, kind !== "secret"), (value) => {
      field.value = String(value);
      if (kind !== "secret") field.title = field.value;
    }, () => field.value, () => [field]);
  }

  function environment(name: string, control: (...parts: [HTMLElement, Control["show"], Control["read"], Control["fields"]]) => Control, put: (value: unknown) => void) {
    const rows = el("div", "dk-srv-env");
    const read = () => [...rows.children].map((row) => [...row.querySelectorAll("input")].map((field) => field.value));
    const add = (key = "", value = "") => {
      const pair = [input(key), input(value)];
      pair.forEach((field, i) => {
        field.setAttribute("aria-label", t(i ? "value" : "key"));
        field.placeholder = t(i ? "value" : "key");
        field.spellcheck = false;
        field.oninput = () => put(read());
      });
      const row = el("div", "dk-row", ...pair, iconAction("trash", t("remove"), () => {
        row.remove();
        put(read());
      }));
      rows.append(row);
      return pair[0];
    };
    const more = iconAction("plus", t("srv_addVariable"), () => add().focus());
    return control(long(name, rows, more), (value) => {
      rows.replaceChildren();
      for (const [key, text] of value as [string, string][]) add(key, text);
    }, read, () => []);
  }

  function secret(field: HTMLInputElement, copies: boolean) {
    if (!copies) return field;
    const eye = iconAction("eye", t("reveal"), () => {
      field.type = field.type === "password" ? "text" : "password";
      eye.setAttribute("aria-pressed", String(field.type === "text"));
    });
    return el("span", "dk-in dk-val", field, eye, iconAction("copy", t("copy"), () => copy(field.value)));
  }

  function address() {
    const url = new URL(instance.webhook_path || path, location.protocol === "file:" ? "http://127.0.0.1:8400" : location.origin).href;
    const field = input(url), name = t("srv_f_webhook");
    field.readOnly = true;
    field.title = url;
    field.setAttribute("aria-label", name);
    const row = long(name, field, iconAction("copy", t("copy"), () => copy(url)));
    row.dataset.find = name.toLowerCase();
    return row;
  }

  function line(label: string, control: HTMLElement, labels = false) {
    const name = el("span", "dk-var-name", t(label));
    const row = el(labels ? "label" : "div", "dk-fl", name, control);
    row.dataset.find = name.textContent!.toLowerCase();
    return row as HTMLElement;
  }

  function long(name: string, control: HTMLElement, extra?: HTMLElement) {
    return el("div", "dk-long", el("span", "dk-var-name", name), extra, control);
  }

  async function syncNow() {
    const session = api.session;
    const out = await sync();
    if (signal.aborted || session !== api.session) return;
    lastSync.set(instance.id, out);
    redraw();
  }

  function drawSync() {
    const { runtime: rt } = shown, last = lastSync.get(shown.id), next_ = shown.auto_pull_interval_mins ? nextPull(shown) : undefined;
    synced.textContent = rt.last_pull_at_ms ? clock(rt.last_pull_at_ms) : t("srv_never");
    next.textContent = clock(next_);
    nextRow.hidden = !next_;
    syncRow.querySelector("button")!.hidden = !can("manage_git");
    if (!last) {
      delete result.dataset.shown;
      result.replaceChildren();
      return;
    }
    if (result.dataset.shown === JSON.stringify(last)) return;
    result.dataset.shown = JSON.stringify(last);
    const files = last.changed_files ?? [], short = (commit?: string) => commit?.slice(0, 8) ?? "-";
    result.replaceChildren(
      el("p", last.has_conflicts ? "bad" : "", [last.has_conflicts && t("conflict"), last.message].filter(Boolean).join(". ") || t("done")),
      el("p", "mono", `${short(last.previous_commit)} -> ${short(last.commit)}`),
      ...(!files.length ? [] : [el("details", "", el("summary", "", t("srv_changedFiles", { n: files.length })), ...files.map((file) => el("div", "mono", file)))]),
    );
  }

  function drawMerges() {
    const known = shown.test_merges ?? [], may = canEditSource(shown, can);
    const next = JSON.stringify([known, [...edits.merges], may]);
    if (next === drawnMerges) return;
    drawnMerges = next;
    const merged = known.filter((merge) => merge.enabled && merge.last_status === "merged").length;
    sections.merges.note.textContent = merged ? t("srv_merged", { n: merged }) : "";
    const added = [...edits.merges].flatMap(([pr, edit]) => edit.kind === "add" && !known.some((merge) => merge.pr_number === pr)
      ? [{ pr_number: pr, title: edit.title, enabled: edit.enabled, last_status: "", last_message: "" }] : []);
    const focused = merges.contains(document.activeElement) && document.activeElement!.getAttribute("aria-label");
    merges.replaceChildren(...[...known, ...added].flatMap((merge) => mergeRow(merge, edits.merges.get(merge.pr_number), may)));
    if (focused) [...merges.querySelectorAll("input")].find((box) => box.getAttribute("aria-label") === focused)?.focus();
  }

  function mergeRow(merge: Merge, edit: MergeEdit | undefined, may: boolean) {
    const { pr_number: pr, title, last_status: status } = merge, gone = edit?.kind === "remove";
    const box = input("", "checkbox");
    box.className = "dk-check";
    box.checked = edit && edit.kind !== "remove" ? edit.enabled : merge.enabled;
    box.disabled = !may || gone;
    box.setAttribute("aria-label", `${t("enabled")} #${pr}`);
    box.onchange = () => edits.merge(pr, edit?.kind === "add" ? { ...edit, enabled: box.checked } : { kind: "set", enabled: box.checked }, shown);
    const drop = gone ? iconAction("reset", t("srv_keep"), () => edits.merge(pr, undefined, shown))
      : iconAction("trash", t("remove"), () => edits.merge(pr, edit?.kind === "add" ? undefined : { kind: "remove" }, shown));
    const row = el("div", "dk-merge" + (gone ? " gone" : "") + (edit ? " ch" : ""), box, el("span", "dk-count", "#" + pr), el("span", "dk-cut", title),
      status && status !== "merged" && el("span", status === "conflict" ? "bad" : "dk-note", t(status)), may && drop);
    row.title = [title, status && t(status), merge.commit_sha].filter(Boolean).join("\n");
    return [row, ...(merge.last_message ? [el("p", "dk-srv-hint" + (status === "conflict" ? " bad" : ""), merge.last_message)] : [])];
  }

  function mergeForm() {
    const pr = numeric("", 1), title = input();
    pr.required = true;
    pr.step = "1";
    pr.placeholder = t("pr");
    title.placeholder = t("srv_prTitle");
    pr.setAttribute("aria-label", t("pr"));
    title.setAttribute("aria-label", t("prTitle"));
    const add = el("button", "dk-ib", icon("plus"));
    add.type = "submit";
    add.title = t("addPr");
    add.setAttribute("aria-label", add.title);
    const form = el("form", "dk-merge-add", pr, title, add);
    form.onsubmit = (e) => {
      e.preventDefault();
      edits.merge(pr.valueAsNumber, { kind: "add", title: title.value, enabled: true }, shown);
      form.reset();
      pr.focus();
    };
    return form;
  }
}

function iconAction(name: string, title: string, act: () => unknown, text = "") {
  const node = action("", act, text ? "dk-btn" : "dk-ib");
  node.append(icon(name, 14), text);
  node.title = title;
  node.setAttribute("aria-label", title);
  return node;
}
