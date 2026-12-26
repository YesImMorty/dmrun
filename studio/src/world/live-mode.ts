import { el, input, modal, mono, muted, row, toast } from "../tools-host";
import { tr } from "./copy";
import {
  buildLiveClientUrl, isEmbeddedInNativeApp, isUnreachableRemoteLoopback, type LiveSessionPhase, type LiveVvVarEntry,
} from "./live-api";
import { classicText, liveText } from "./live-copy";
import { externalLink } from "./live-frame";
import { openPullDialog } from "./live-pull";
import type { LiveQuestion, LiveSession, LiveView } from "./live-session";
import { inferAtomKind } from "./map-doc";

export { buildLiveClientUrl, isRemoteStudioOrigin, isUnreachableRemoteLoopback, resolveLiveClientDisplayUrl } from "./live-api";

export class LiveMappingController implements LiveView {
  readonly barEl: HTMLElement;
  readonly splitPaneEl: HTMLElement;
  readonly splitResizerEl: HTMLElement;
  readonly vvPanelEl: HTMLElement;
  readonly text = classicText;

  private barOpen = false;
  private logsExpanded = false;
  private attachToken = "";
  private checkpointName = "";
  private varFilter = "";

  // Kept between polls, so they can be updated without a flicker
  private renderedPhase: LiveSessionPhase | null = null;
  private statusPillEl: HTMLElement | null = null;
  private pushBtnEl: HTMLButtonElement | null = null;
  private bootPillEl: HTMLElement | null = null;
  private bootTailEl: HTMLElement | null = null;
  private bootLogsEl: HTMLElement | null = null;
  private headEl = el("div", "wb-insp-head wb-vv-head");
  private atomsEl = el("div", "wb-vv-atoms-sec");
  private varsEl = el("div", "wb-vv-vars-sec");

  constructor(private live: LiveSession, private signal: AbortSignal) {
    live.view = this;
    this.barEl = el("div", "wb-live-bar");
    this.barEl.hidden = true;

    const { frame } = live;
    frame.tabLink.title = tr("liveOpenTab");
    frame.frame.setAttribute("title", tr("liveWebGpuView"));
    const reloadBtn = el("button", "wb-icon-mini", "↻");
    reloadBtn.type = "button";
    reloadBtn.title = tr("liveReloadView");
    reloadBtn.onclick = () => frame.reload(() => live.gameOpen);
    const closeSplitBtn = el("button", "wb-icon-mini", "×");
    closeSplitBtn.type = "button";
    closeSplitBtn.title = tr("liveSplitClose");
    closeSplitBtn.onclick = () => live.showGame(false);
    const splitHead = el(
      "div",
      "wb-live-split-head",
      el("span", "wb-live-split-title", tr("liveWebGpuView")),
      frame.address,
      el("div", "wb-live-split-acts", reloadBtn, frame.tabLink, closeSplitBtn),
    );
    this.splitPaneEl = el("section", "wb-live-split", splitHead, frame.notice, frame.frame);
    this.splitPaneEl.hidden = true;
    this.splitResizerEl = el("div", "wb2-resizer wb-live-split-resizer");
    this.splitResizerEl.hidden = true;
    this.wireSplitResizer();
    this.vvPanelEl = el("div", "wb-vv-panel", this.headEl, this.atomsEl, this.varsEl);
    this.drawControls();
    this.drawObjects();
  }

  get isOpen(): boolean {
    return this.barOpen;
  }

  toggleBar(): void {
    this.barOpen = !this.barOpen;
    this.barEl.hidden = !this.barOpen;
    if (this.barOpen) this.live.look();
    this.drawControls();
    this.live.cb.onStateChanged();
  }

  private openBar(): void {
    if (!this.barOpen) this.toggleBar();
  }

  open(): void {
    if (this.barOpen) return;
    this.barOpen = true;
    this.barEl.hidden = false;
    this.drawControls();
    this.live.cb.onStateChanged();
  }

  refreshLocale(): void {
    this.drawControls();
    this.drawObjects();
  }

  documentChanged(): void {
    this.live.documentChanged();
    if (this.barOpen && this.live.ready) this.drawControls();
  }

  drawBoot(): void {
    if (this.bootPillEl) this.bootPillEl.textContent = this.bootText();
  }

  private bootText(): string {
    return `${tr("liveBooting")} (${this.live.bootSeconds}s)`;
  }

  drawGame(): void {
    this.splitPaneEl.hidden = this.splitResizerEl.hidden = !this.live.gameOpen;
  }

  drawPlayers(changed: boolean): void {
    if (!changed && !this.live.playersOpen) return;
    this.drawControls(false);
    this.drawObjects();
  }

  askForPlayer(): void {
    this.drawControls();
  }

  ended(): void {
    toast(this.text("stopped"));
  }

  private launch(): Promise<void> {
    this.logsExpanded = true;
    return this.live.startManaged();
  }

  private async saveCheckpoint(): Promise<void> {
    if (!(await this.live.saveCheckpoint(this.checkpointName))) return;
    this.checkpointName = "";
    this.drawControls();
  }

  ask(question: LiveQuestion): Promise<boolean> {
    if (question.do !== "pause" && question.do !== "step") return Promise.resolve(true);
    const { live } = this;
    const targetLabel = live.instanceName || live.instanceId || live.url || liveText("在线服务器", "Live Server");
    const onlineCount = live.clients.length;
    const actionLabel = question.do === "step"
      ? liveText(`单步推进 (+${question.ticks} tick 并进入暂停)`, `Step (+${question.ticks} tick & pause)`)
      : liveText("暂停世界仿真", "Pause world simulation");

    return new Promise<boolean>((resolve) => {
      let settled = false;
      const done = (ok: boolean) => {
        if (settled) return;
        settled = true;
        resolve(ok);
      };
      const cancelBtn = el("button", "wb-live-btn", liveText("取消", "Cancel"));
      cancelBtn.type = "button";
      const confirmBtn = el("button", "wb-live-btn danger", liveText("确认暂停该服务器", "Confirm Pause Server"));
      confirmBtn.type = "button";

      const desc = el(
        "p",
        "",
        liveText(
          `即将对当前挂载的在线服务器「${targetLabel}」执行「${actionLabel}」。暂停后整个世界的 tick 会立即冻结，所有在线玩家（当前已知 ${onlineCount} 人）会停止响应，新玩家也无法进服，直到您手动点击「继续」恢复！`,
          `You are about to run "${actionLabel}" on attached live server "${targetLabel}". Pausing immediately freezes all world ticks (${onlineCount} connected clients) and blocks new player logins until you click Resume!`,
        ),
      );
      const hint = muted(
        liveText(
          "如果只是想推送地图修改、查看变量或拉取区块，无需暂停服务器，直接操作即可。",
          "Tip: Pushing map patches, inspecting variables (VV), or pulling tiles does NOT require pausing the server.",
        ),
      );
      const d = modal(
        liveText("⚠ 确认暂停在线服务器？", "⚠ Pause Attached Live Server?"),
        el("div", "stack", desc, hint, row(cancelBtn, confirmBtn)),
      );
      d.classList.add("wb-dialog");
      cancelBtn.onclick = () => {
        done(false);
        d.close();
      };
      confirmBtn.onclick = () => {
        done(true);
        d.close();
      };
      d.addEventListener("close", () => done(false), { once: true });
    });
  }

  drawControls(rebuild = true): void {
    const { live } = this;
    // Preserve input/select focus during background 1.5s status polls when phase hasn't changed
    if (!rebuild && this.renderedPhase === live.phase) {
      const activeEl = document.activeElement;
      const focusedInside = activeEl !== null && this.barEl.contains(activeEl) &&
        (activeEl instanceof HTMLInputElement || activeEl instanceof HTMLSelectElement);
      if (live.phase === "ready" && focusedInside && this.statusPillEl) {
        const statusText = (live.paused ? tr("livePausedStatus") : tr("liveRunningStatus"))
          .replace("{tick}", String(live.tick));
        this.statusPillEl.textContent = statusText;
        this.statusPillEl.className = `wb-live-pill ${live.paused ? "is-paused" : "is-running"} mono`;
        if (this.pushBtnEl) {
          const dirtyCount = live.cb.getDoc().totalChangedTiles;
          const pushLabel = dirtyCount > 0 ? `${tr("livePushMap")} (${dirtyCount})` : tr("livePushMap");
          this.pushBtnEl.textContent = "↑ " + pushLabel;
        }
        return;
      }
      if (live.phase === "booting" && this.bootTailEl) {
        if (this.bootPillEl) {
          this.bootPillEl.textContent = this.bootText();
        }
        this.bootTailEl.textContent = live.logs[live.logs.length - 1] ?? "";
        if (this.bootLogsEl) {
          this.bootLogsEl.textContent = live.logs.length ? live.logs.join("\n") : tr("liveBootingWait");
          this.bootLogsEl.scrollTop = this.bootLogsEl.scrollHeight;
        }
        return;
      }
    }

    this.renderedPhase = live.phase;
    this.statusPillEl = null;
    this.pushBtnEl = null;
    this.bootPillEl = null;
    this.bootTailEl = null;
    this.bootLogsEl = null;
    this.barEl.dataset.phase = live.phase;

    if (live.phase === "idle") {
      const hasLinked = live.instances.length > 0;
      const linkedControls: (Node | null)[] = [];
      if (hasLinked) {
        if (live.instances.length > 1) {
          const instSel = el("select", "wb-live-snap-sel mono");
          for (const inst of live.instances) {
            instSel.add(new Option(inst.name || inst.id, inst.id));
          }
          instSel.value = live.wantedInstance || live.instances[0].id;
          instSel.onchange = () => {
            live.wantedInstance = instSel.value;
          };
          linkedControls.push(instSel);
        }
        const activeInst = live.instances.find((i) => i.id === live.wantedInstance)
          ?? live.instances[0];
        const linkLabel = live.instances.length === 1 && activeInst?.name
          ? `${tr("liveLinkStudioBtn")}: ${activeInst.name}`
          : tr("liveLinkStudioBtn");
        const linkBtn = el("button", "wb-live-btn primary", linkLabel);
        linkBtn.type = "button";
        linkBtn.title = tr("liveLinkStudioTip");
        linkBtn.disabled = live.busy;
        linkBtn.onclick = () => void live.attachInstance(activeInst?.id);
        linkedControls.push(linkBtn, el("span", "wb2-sep"));
      }

      const startBtn = el("button", `wb-live-btn ${hasLinked ? "" : "primary"}`, tr("liveLaunchManaged"));
      startBtn.type = "button";
      startBtn.disabled = live.busy;
      startBtn.onclick = () => void this.launch();

      const urlInp = input(live.address, "text");
      urlInp.className = "wb-live-url-inp mono";
      urlInp.placeholder = "http://127.0.0.1:8380";
      urlInp.oninput = () => {
        live.address = urlInp.value;
      };

      const tokInp = input(this.attachToken, "password");
      tokInp.className = "wb-live-tok-inp mono";
      tokInp.placeholder = tr("liveAdminTokenOpt");
      tokInp.oninput = () => {
        this.attachToken = tokInp.value;
      };

      const attachBtn = el("button", "wb-live-btn", tr("liveAttachBtn"));
      attachBtn.type = "button";
      attachBtn.disabled = live.busy;
      attachBtn.onclick = () => void live.attachAddress(live.address, this.attachToken);

      urlInp.onkeydown = tokInp.onkeydown = (e) => {
        if (e.key === "Enter") {
          e.preventDefault();
          void live.attachAddress(live.address, this.attachToken);
        }
      };

      const closeBtn = el("button", "wb-icon-mini", "×");
      closeBtn.type = "button";
      closeBtn.title = tr("close");
      closeBtn.onclick = () => {
        this.barOpen = false;
        this.barEl.hidden = true;
        live.cb.onStateChanged();
      };

      const dmeHint = live.cb.getIndex()?.dme;
      const hintChip = dmeHint
        ? el("span", "wb-live-dme-hint mono", dmeHint.split(/[\\/]/).at(-1) || dmeHint)
        : null;

      this.barEl.replaceChildren(
        el(
          "div",
          "wb-live-bar-row",
          el("span", "wb-live-pill is-idle", tr("liveMode")),
          ...linkedControls,
          startBtn,
          hintChip,
          el("span", "wb2-sep"),
          el("span", "wb-live-lbl", tr("liveAttachLabel")),
          urlInp,
          tokInp,
          attachBtn,
          el("span", "wb-live-spacer"),
          closeBtn,
        ),
      );
      return;
    }

    if (live.phase === "booting") {
      const logToggleBtn = el(
        "button",
        "wb-live-btn",
        this.logsExpanded ? tr("liveHideLogs") : tr("liveShowLogs"),
      );
      logToggleBtn.type = "button";
      logToggleBtn.onclick = () => {
        this.logsExpanded = !this.logsExpanded;
        this.drawControls();
      };

      const stopBtn = el("button", "wb-live-btn danger", tr("liveStop"));
      stopBtn.type = "button";
      stopBtn.disabled = live.stopping;
      stopBtn.onclick = () => void live.stop();

      const bootPill = el("span", "wb-live-pill is-booting", this.bootText());
      const logText = live.logs.length ? live.logs.join("\n") : tr("liveBootingWait");
      const tailEl = el("span", "wb-live-boot-tail mono", live.logs[live.logs.length - 1] ?? "");
      const logsDrawer = this.logsExpanded
        ? el("pre", "wb-live-logs mono", logText)
        : null;
      this.bootPillEl = bootPill;
      this.bootTailEl = tailEl;
      this.bootLogsEl = logsDrawer;

      const rowNode = el(
        "div",
        "wb-live-bar-row",
        el("span", "wb-live-spinner"),
        bootPill,
        tailEl,
        el("span", "wb-live-spacer"),
        logToggleBtn,
        stopBtn,
      );
      if (logsDrawer) {
        this.barEl.replaceChildren(rowNode, logsDrawer);
      } else {
        this.barEl.replaceChildren(rowNode);
      }
      if (logsDrawer) logsDrawer.scrollTop = logsDrawer.scrollHeight;
      return;
    }

    if (live.phase === "error") {
      const retryBtn = el("button", "wb-live-btn primary", tr("liveRetry"));
      retryBtn.type = "button";
      retryBtn.onclick = () => void this.launch();

      const resetBtn = el("button", "wb-live-btn", tr("liveBackIdle"));
      resetBtn.type = "button";
      resetBtn.onclick = () => live.dismissError();

      const logsDrawer = live.logs.length
        ? el("pre", "wb-live-logs mono", live.logs.slice(-30).join("\n"))
        : null;

      const errRow = el(
        "div",
        "wb-live-bar-row",
        el("span", "wb-live-pill is-error", tr("liveError")),
        el("span", "wb-live-err-msg", live.error),
        el("span", "wb-live-spacer"),
        retryBtn,
        resetBtn,
      );
      if (logsDrawer) {
        this.barEl.replaceChildren(errRow, logsDrawer);
      } else {
        this.barEl.replaceChildren(errRow);
      }
      return;
    }

    // phase === "ready"
    const statusText = (live.paused ? tr("livePausedStatus") : tr("liveRunningStatus"))
      .replace("{tick}", String(live.tick));
    const statusPill = el(
      "span",
      `wb-live-pill ${live.paused ? (live.attached ? "is-error" : "is-paused") : "is-running"} mono`,
      live.paused && live.attached
        ? liveText(`⚠ 在线服已暂停 · ${statusText}`, `⚠ LIVE SERVER PAUSED · ${statusText}`)
        : statusText,
    );
    this.statusPillEl = statusPill;

    const playPauseBtn = el(
      "button",
      `wb-live-btn ${live.paused ? "primary" : ""}`,
      live.paused && live.attached
        ? liveText("立即恢复运行", "Resume Live Server")
        : (live.paused ? tr("liveResume") : tr("livePause")),
    );
    playPauseBtn.type = "button";
    playPauseBtn.disabled = live.busy;
    playPauseBtn.onclick = () => void live.togglePause();

    const step1Btn = el("button", "wb-live-btn mono", "+1");
    step1Btn.type = "button";
    step1Btn.title = tr("liveStep1Tip");
    step1Btn.disabled = live.busy;
    step1Btn.onclick = () => void live.step(1);

    const step10Btn = el("button", "wb-live-btn mono", "+10");
    step10Btn.type = "button";
    step10Btn.title = tr("liveStep10Tip");
    step10Btn.disabled = live.busy;
    step10Btn.onclick = () => void live.step(10);

    // Snapshot / Time-Rewind controls
    const ckInp = input(this.checkpointName, "text");
    ckInp.className = "wb-live-ck-inp mono";
    ckInp.placeholder = `pre-test-${live.nextSnapshot}`;
    ckInp.oninput = () => {
      this.checkpointName = ckInp.value;
    };

    const saveCkBtn = el("button", "wb-live-btn", tr("liveSaveCheckpoint"));
    saveCkBtn.type = "button";
    saveCkBtn.disabled = live.busy;
    saveCkBtn.onclick = () => void this.saveCheckpoint();

    const snapSel = el("select", "wb-live-snap-sel mono");
    if (live.snapshots.length === 0) {
      snapSel.add(new Option(tr("liveNoSnapshotsOpt"), ""));
      snapSel.disabled = true;
    } else {
      for (const s of live.snapshots) {
        snapSel.add(new Option(s, s));
      }
      if (!live.snapshot || !live.snapshots.includes(live.snapshot)) {
        live.snapshot = live.snapshots[live.snapshots.length - 1];
      }
      snapSel.value = live.snapshot;
      snapSel.onchange = () => {
        live.snapshot = snapSel.value;
      };
    }

    const rewindBtn = el("button", "wb-live-btn wb-live-rewind", tr("liveRewind"));
    rewindBtn.type = "button";
    rewindBtn.disabled = live.busy || live.snapshots.length === 0;
    rewindBtn.onclick = () => void live.rewind();

    // Two-Way Map Sync controls (primary workflow)
    const dirtyCount = live.cb.getDoc().totalChangedTiles;
    const pushLabel = dirtyCount > 0 ? `${tr("livePushMap")} (${dirtyCount})` : tr("livePushMap");
    const pushBtn = el("button", `wb-live-btn ${dirtyCount > 0 ? "primary" : ""}`, "↑ " + pushLabel);
    pushBtn.type = "button";
    pushBtn.title = tr("livePushTip");
    pushBtn.disabled = live.busy;
    pushBtn.onclick = () => void live.push();
    this.pushBtnEl = pushBtn;

    const captureBtn = el("button", "wb-live-btn", "↓ " + tr("liveCaptureMap"));
    captureBtn.type = "button";
    captureBtn.title = tr("liveCaptureTip");
    captureBtn.disabled = live.busy;
    captureBtn.onclick = () => void openPullDialog(live);

    // Actor Tools toggle (replaces the old emoji buttons; requires explicit target client)
    const actorCountSuffix = live.clients.length > 0 ? ` (${live.clients.length})` : "";
    const actorToolsBtn = el(
      "button",
      "wb-live-btn",
      liveText(`角色工具${actorCountSuffix}`, `Actor Tools${actorCountSuffix}`) + (live.playersOpen ? " ▴" : " ▾"),
    );
    actorToolsBtn.type = "button";
    actorToolsBtn.setAttribute("aria-pressed", String(live.playersOpen));
    actorToolsBtn.title = liveText(
      "按指定玩家执行定位、传送、观察者切换或生成测试角色（不会误操作其他在线玩家）",
      "Locate, teleport, switch ghost, or spawn a test character for an explicitly selected player",
    );
    actorToolsBtn.onclick = () => {
      live.playersOpen = !live.playersOpen;
      if (live.playersOpen) {
        void live.refreshClients(true);
      }
      this.drawControls(true);
      live.cb.onStateChanged();
    };

    const unreachableLoopback = isUnreachableRemoteLoopback(live.url);
    const nativeBtn = isEmbeddedInNativeApp()
      ? el("button", "wb-live-btn wb-live-ctrl-native", liveText("原生窗口", "Native Window"))
      : null;
    if (nativeBtn) {
      nativeBtn.type = "button";
      nativeBtn.title = unreachableLoopback
        ? liveText(
            "当前远程实例仅绑定回环地址 127.0.0.1，未配置公开 URL（请在服主台设置 public_url）",
            "Remote target is bound to loopback without a public_url (configure public_url in Operator)",
          )
        : liveText(
            "在独立原生 wgpu 客户端窗口中运行实时映射测试",
            "Open Live Mapping in native wgpu client window",
          );
      nativeBtn.disabled = !live.url || unreachableLoopback;
      nativeBtn.onclick = () => live.openNativeWindow();
    }

    // Split-Pane WebGPU & Session controls
    const splitBtn = el("button", "wb-live-btn", tr("liveSplitToggle"));
    splitBtn.type = "button";
    splitBtn.setAttribute("aria-pressed", String(live.gameOpen));
    splitBtn.disabled = !live.url;
    splitBtn.onclick = () => live.showGame(!live.gameOpen);

    const openTabBtn = el("a", "wb-live-btn wb-live-link", "↗ " + tr("liveOpenTab"));
    if (live.url && !unreachableLoopback) {
      openTabBtn.href = buildLiveClientUrl(live.url);
      externalLink(openTabBtn);
    } else {
      openTabBtn.setAttribute("aria-disabled", "true");
      if (unreachableLoopback) {
        openTabBtn.title = liveText(
          "当前实例仅绑定回环地址 127.0.0.1，未配置公开 URL（请在服主台设置 public_url）",
          "Target is bound to loopback without a public_url (configure public_url in Operator)",
        );
      }
    }

    const vvFocusBtn = el("button", "wb-live-btn", tr("liveVvBtn"));
    vvFocusBtn.type = "button";
    vvFocusBtn.onclick = () => {
      live.cb.onRequestVvFocus();
      const sel = live.cb.getSelectedTile();
      if (sel) void live.inspectTile(sel.x, sel.y, live.cb.getDoc().z);
    };

    const stopBtn = el(
      "button",
      "wb-live-btn danger",
      live.mode === "attached" ? tr("liveDetach") : tr("liveStop"),
    );
    stopBtn.type = "button";
    stopBtn.disabled = live.busy;
    stopBtn.onclick = () => void live.stop();

    const instanceChip = live.instanceName
      ? el("span", "wb-live-dme-hint mono", live.instanceName)
      : null;

    const liveMapFiles = live.currentMap?.map_files?.filter((f) => Boolean(f && f.trim())) ?? [];
    const openLiveMapBtn = liveMapFiles.length > 0 && live.cb.onOpenWorkspaceMap
      ? (() => {
        const label = live.currentMap?.name || liveMapFiles[0].split("/").at(-1) || liveMapFiles[0];
        const b = el(
          "button",
          "wb-live-btn",
          liveText(`打开实机图: ${label}`, `Open Live Map: ${label}`),
        );
        b.type = "button";
        b.disabled = live.busy;
        b.title = liveText(
          `打开实机当前加载的源码地图：${liveMapFiles[0]}`,
          `Open the active live station source map: ${liveMapFiles[0]}`,
        );
        b.onclick = () => void live.openServerMap();
        return b;
      })()
      : null;

    const zSummaryChip = live.space.maxZ > 1
      ? el(
        "span",
        "wb-live-dme-hint mono",
        liveText(`${live.space.maxZ} 层 Z`, `${live.space.maxZ} Z-lvls`),
      )
      : null;

    const mainRow = el(
      "div",
      "wb-live-bar-row",
      statusPill,
      instanceChip,
      zSummaryChip,
      openLiveMapBtn,
      el("div", "wb-live-grp", pushBtn, captureBtn),
      el("span", "wb2-sep"),
      el("div", "wb-live-grp", splitBtn, openTabBtn, nativeBtn, vvFocusBtn),
      el("span", "wb2-sep"),
      el("div", "wb-live-grp", playPauseBtn, step1Btn, step10Btn),
      el("span", "wb2-sep"),
      el("div", "wb-live-grp", ckInp, saveCkBtn, snapSel, rewindBtn),
      el("span", "wb2-sep"),
      el("div", "wb-live-grp", actorToolsBtn, stopBtn),
    );

    if (!live.playersOpen) {
      this.barEl.replaceChildren(mainRow);
      return;
    }

    // Secondary explicit-target Actor Tools drawer
    const clientSel = el("select", "wb-live-snap-sel wb-live-client-sel mono");
    clientSel.add(
      new Option(
        live.clients.length === 0
          ? liveText("暂无在线客户端", "No connected clients")
          : liveText("— 请选择目标玩家 —", "— Select target player —"),
        "",
      ),
    );
    for (const c of live.clients) {
      const locText = typeof c.x === "number" && typeof c.y === "number" && typeof c.z === "number"
        ? ` (${c.x},${c.y},Z${c.z})`
        : "";
      const roleText = c.mob_name ? ` · ${c.mob_name}` : "";
      clientSel.add(new Option(`${c.key || c.ckey}${roleText}${locText}`, c.ckey));
    }
    clientSel.value = live.player;
    clientSel.onchange = () => {
      live.player = clientSel.value;
      this.drawControls(true);
      this.drawObjects();
    };

    const refreshClientsBtn = el("button", "wb-live-btn", "↻");
    refreshClientsBtn.type = "button";
    refreshClientsBtn.title = liveText("刷新在线玩家列表", "Refresh connected clients");
    refreshClientsBtn.onclick = () => void live.refreshClients(true);

    const selectedInfo = live.selectedClient;
    const canActOnTarget = !live.busy && Boolean(live.url) &&
      (Boolean(live.player) || (live.mode === "managed" && live.clients.length <= 1));

    const locateBtn = el("button", "wb-live-btn", liveText("定位到地图", "Locate on Map"));
    locateBtn.type = "button";
    locateBtn.disabled = !selectedInfo;
    locateBtn.title = selectedInfo
      ? liveText(`将 2D 地图视角跳转到 ${selectedInfo.key || selectedInfo.ckey} 当前位置（只读）`, `Pan map editor to ${selectedInfo.key || selectedInfo.ckey} (read-only)`)
      : liveText("先选择一名在线玩家", "Select an online player first");
    locateBtn.onclick = () => live.locate();

    const teleportBtn = el("button", "wb-live-btn wb-live-ctrl-tp", liveText("传送目标至此格", "Teleport Here"));
    teleportBtn.type = "button";
    teleportBtn.disabled = !canActOnTarget;
    teleportBtn.onclick = () => void live.control("teleport");

    const controlGhostBtn = el("button", "wb-live-btn wb-live-ctrl-ghost", liveText("切为自由视角", "Free Ghost"));
    controlGhostBtn.type = "button";
    controlGhostBtn.disabled = !canActOnTarget;
    controlGhostBtn.onclick = () => void live.control("ghost");

    const controlHumanBtn = el("button", "wb-live-btn wb-live-ctrl-human", liveText("生成并操控角色", "Spawn Human"));
    controlHumanBtn.type = "button";
    controlHumanBtn.disabled = !canActOnTarget;
    controlHumanBtn.onclick = () => void live.control("human");

    const updateCtrlTitles = () => {
      const mapped = live.controlTarget();
      const who = selectedInfo ? (selectedInfo.key || selectedInfo.ckey) : liveText("当前目标玩家", "selected player");
      const pickFirst = liveText("请先在左侧选择目标玩家", "Select a target player on the left first");
      teleportBtn.title = canActOnTarget
        ? liveText(`将 ${who} 传送到 (${mapped.x}, ${mapped.y}, Z${mapped.z})`, `Teleport ${who} to (${mapped.x}, ${mapped.y}, Z${mapped.z})`)
        : pickFirst;
      controlGhostBtn.title = canActOnTarget
        ? liveText(`将 ${who} 切换为自由观察者视角 @ (${mapped.x}, ${mapped.y}, Z${mapped.z})`, `Switch ${who} to Free Ghost camera @ (${mapped.x}, ${mapped.y}, Z${mapped.z})`)
        : pickFirst;
      controlHumanBtn.title = canActOnTarget
        ? liveText(`在 (${mapped.x}, ${mapped.y}, Z${mapped.z}) 为 ${who} 生成可操控角色（将脱离其原身体）`, `Spawn & control a new human for ${who} at (${mapped.x}, ${mapped.y}, Z${mapped.z})`)
        : pickFirst;
    };
    updateCtrlTitles();
    controlHumanBtn.onmouseenter = controlGhostBtn.onmouseenter = teleportBtn.onmouseenter = updateCtrlTitles;

    const actorRow = el(
      "div",
      "wb-live-bar-row wb-live-actor-row",
      el("span", "wb-live-lbl", liveText("目标玩家:", "Target:")),
      clientSel,
      refreshClientsBtn,
      el("span", "wb2-sep"),
      el("div", "wb-live-grp", locateBtn, teleportBtn, controlGhostBtn, controlHumanBtn),
      !selectedInfo && live.clients.length > 0
        ? el(
          "span",
          "wb-live-dme-hint",
          liveText("需显式选择目标玩家才可执行角色操作", "Select a target player before running actor actions"),
        )
        : null,
    );

    this.barEl.replaceChildren(mainRow, actorRow);
  }

  drawObjects(): void {
    const { live } = this;
    if (live.phase !== "ready") {
      const openBtn = el("button", "wb-mini-btn primary", tr("liveOpenControls"));
      openBtn.type = "button";
      openBtn.onclick = () => this.openBar();

      this.headEl.replaceChildren(
        el("div", "wb-insp-head-top", el("strong", "", tr("liveVvTitle"))),
        muted(tr("liveVvInactiveHint")),
      );
      this.atomsEl.replaceChildren(openBtn);
      this.varsEl.replaceChildren();
      return;
    }

    const tile = live.tile ?? (live.cb.getSelectedTile() ? { ...live.cb.getSelectedTile()!, z: live.cb.getDoc().z } : null);
    const refreshBtn = el("button", "wb-mini-btn", "↻");
    refreshBtn.type = "button";
    refreshBtn.title = tr("liveVvRefresh");
    refreshBtn.disabled = !tile || live.tileLoading;
    refreshBtn.onclick = () => {
      if (tile) void live.inspectTile(tile.x, tile.y, tile.z);
    };

    const spawnBtn = el("button", "wb-mini-btn primary-ghost", "+ " + tr("liveVvSpawnBrush"));
    spawnBtn.type = "button";
    spawnBtn.title = live.cb.getActiveBrush().path;
    spawnBtn.disabled = !tile;
    spawnBtn.onclick = () => void live.spawnBrush();

    const liveTile = tile ? live.toLive(tile.x, tile.y, tile.z) : null;
    this.headEl.replaceChildren(
      el(
        "div",
        "wb-insp-head-top",
        el("strong", "", tr("liveVvTitle")),
        tile && liveTile
          ? mono(
            liveTile.x !== tile.x || liveTile.y !== tile.y
              ? `(${liveTile.x}, ${liveTile.y}, Z${liveTile.z})`
              : liveTile.z !== tile.z
              ? `(${tile.x}, ${tile.y}, Z${tile.z}→${liveTile.z})`
              : `(${tile.x}, ${tile.y}, Z${tile.z})`,
          )
          : muted(tr("selectTileHint")),
      ),
      el("div", "wb-insp-head-meta", refreshBtn, spawnBtn),
    );

    // Live Tile Atoms Section
    const atomsList = el("div", "wb-stack-list wb-vv-atom-list");
    if (live.tileLoading) {
      atomsList.append(muted(tr("loading")));
    } else if (live.tileError) {
      atomsList.append(el("div", "wb-vv-err", live.tileError));
    } else if (!tile) {
      atomsList.append(muted(tr("liveVvClickTileHint")));
    } else if (live.atoms.length === 0) {
      atomsList.append(muted(tr("liveVvEmptyTile")));
    } else {
      for (const atom of live.atoms) {
        const idStr = String(atom.id);
        const path = atom.path || atom.type || "/datum";
        const kind = atom.kind || inferAtomKind(path);
        const selected = idStr === live.objectId;
        const canDelete = kind !== "turf" && kind !== "area";

        const delBtn = canDelete ? el("button", "wb-icon-mini danger", "×") : null;
        if (delBtn) {
          delBtn.type = "button";
          delBtn.title = tr("liveVvDeleteTip");
          delBtn.onclick = (e) => {
            e.stopPropagation();
            void live.deleteObject(atom.id);
          };
        }

        const item = el(
          "div",
          "wb-stack-item wb-vv-atom" + (selected ? " is-selected" : ""),
          el("span", "wb-vv-id mono", `#${idStr}`),
          el(
            "div",
            "wb-stack-info",
            el("div", "wb-stack-name", atom.name || path.split("/").at(-1) || path),
            el("div", "wb-stack-path mono", path),
          ),
          delBtn,
        );
        item.onclick = () => void live.inspectObject(idStr);
        atomsList.append(item);
      }
    }

    this.atomsEl.replaceChildren(
      el("div", "wb-section-bar", el("h3", "", `${tr("liveVvAtoms")} (${live.atoms.length})`)),
      atomsList,
    );

    // Live Object Vars Section
    if (!live.objectId) {
      this.varsEl.replaceChildren(muted(tr("liveVvPickAtomHint")));
      return;
    }

    const obj = live.object;
    const filterInp = input(this.varFilter, "search");
    filterInp.className = "wb-var-filter";
    filterInp.placeholder = tr("filterVars");
    filterInp.oninput = () => {
      this.varFilter = filterInp.value;
      this.drawVariables(rowsWrap);
    };

    const objRefreshBtn = el("button", "wb-icon-mini", "↻");
    objRefreshBtn.type = "button";
    objRefreshBtn.title = tr("liveVvRefresh");
    objRefreshBtn.onclick = () => {
      if (live.objectId) void live.inspectObject(live.objectId);
    };

    const rowsWrap = el("div", "wb-var-rows");
    if (live.objectLoading && !obj) {
      rowsWrap.append(muted(tr("loading")));
    } else {
      this.drawVariables(rowsWrap);
    }

    // Inline set-any-var form
    const newVarKey = input("", "text");
    newVarKey.className = "mono";
    newVarKey.placeholder = tr("varKey");
    const newVarVal = input("", "text");
    newVarVal.className = "mono";
    newVarVal.placeholder = tr("varValue");
    const applyNewBtn = el("button", "wb-mini-btn primary", "✓");
    applyNewBtn.type = "button";
    applyNewBtn.title = tr("liveVvSetVar");
    const submitNewVar = () => {
      if (!live.objectId) return;
      const k = newVarKey.value.trim();
      if (!/^[A-Za-z_][A-Za-z0-9_]*$/.test(k)) {
        toast(tr("invalidVarName"), true);
        return;
      }
      void live.setVariable(live.objectId, k, newVarVal.value.trim() || "null");
      newVarKey.value = "";
      newVarVal.value = "";
    };
    applyNewBtn.onclick = submitNewVar;
    newVarVal.onkeydown = (e) => {
      if (e.key === "Enter") {
        e.preventDefault();
        submitNewVar();
      }
    };

    const vvVarChildren: Node[] = [
      el(
        "div",
        "wb-section-bar",
        el("h3", "", `${tr("liveVvVars")} #${live.objectId}`),
        objRefreshBtn,
      ),
    ];
    if (obj?.path) vvVarChildren.push(el("div", "wb-var-target mono", obj.path));
    if (obj && (obj.path.startsWith("/mob") || obj.kind === "mob")) {
      const targetInfo = live.selectedClient;
      const possessLabel = targetInfo
        ? liveText(`附身控制（${targetInfo.key || targetInfo.ckey}）`, `Possess (${targetInfo.key || targetInfo.ckey})`)
        : liveText("附身控制（需先选目标玩家）", "Possess (select target first)");
      const possessBtn = el(
        "button",
        "wb-live-btn wb-live-possess-btn",
        possessLabel,
      );
      possessBtn.type = "button";
      possessBtn.title = targetInfo
        ? liveText(
          `将 ${targetInfo.key || targetInfo.ckey} 切换到此生物 #${obj.id} (${obj.path})`,
          `Switch ${targetInfo.key || targetInfo.ckey} to possess #${obj.id} (${obj.path})`,
        )
        : liveText(
          `点击前请先在「角色工具」中选择目标玩家，避免影响其他在线玩家`,
          `Choose a target player in Actor Tools first so other online players are not affected`,
        );
      possessBtn.disabled = live.busy || !Number.isFinite(Number(obj.id));
      possessBtn.onclick = () => void live.possess(obj.id);
      vvVarChildren.push(el("div", "wb-live-vv-actions", possessBtn));
    }
    vvVarChildren.push(
      filterInp,
      rowsWrap,
      el("div", "wb-var-add-row", newVarKey, newVarVal, applyNewBtn),
    );
    this.varsEl.replaceChildren(...vvVarChildren);
  }

  private drawVariables(container: HTMLElement): void {
    const { live } = this, obj = live.object;
    if (!obj) {
      container.replaceChildren(muted(tr("loading")));
      return;
    }

    const q = this.varFilter.trim().toLowerCase();
    const filtered = q
      ? obj.vars.filter(
        (v) => v.name.toLowerCase().includes(q) || v.value.toLowerCase().includes(q),
      )
      : obj.vars;

    const ownVars = filtered.filter((v) => v.isOwn);
    const defVars = filtered.filter((v) => !v.isOwn);
    const frag = document.createDocumentFragment();

    const appendVarRow = (entry: LiveVvVarEntry) => {
      const valInp = input(entry.value, "text");
      valInp.className = "mono wb-vv-val-inp";

      const setBtn = el("button", "wb-icon-mini", "✓");
      setBtn.type = "button";
      setBtn.title = tr("liveVvSetVar");
      const commit = () => {
        if (!live.objectId) return;
        const nextVal = valInp.value.trim();
        if (nextVal !== entry.value) {
          void live.setVariable(live.objectId, entry.name, nextVal || "null");
        }
      };
      setBtn.onclick = commit;
      valInp.onkeydown = (e) => {
        if (e.key === "Enter") {
          e.preventDefault();
          commit();
        }
      };

      const rowEl = el(
        "div",
        "wb-var-row" + (entry.isOwn ? " is-edited" : ""),
        el(
          "div",
          "wb-var-head",
          el("span", "wb-var-name mono", entry.name),
          entry.defaultValue !== undefined && entry.isOwn
            ? el("span", "wb-var-def mono", `= ${entry.defaultValue}`)
            : null,
        ),
        el("div", "wb-var-ctrl wb-vv-var-ctrl", valInp, setBtn),
      );
      frag.append(rowEl);
    };

    if (ownVars.length > 0) {
      frag.append(el("div", "wb-var-group-title", `${tr("liveVvOwnVars")} (${ownVars.length})`));
      for (const v of ownVars) appendVarRow(v);
    }

    if (defVars.length > 0) {
      frag.append(el("div", "wb-var-group-title", `${tr("liveVvDefaultVars")} (${defVars.length})`));
      const cap = q ? 120 : 60;
      for (const v of defVars.slice(0, cap)) appendVarRow(v);
      if (defVars.length > cap) {
        frag.append(muted(tr("moreVarsHint").replace("{n}", String(defVars.length - cap))));
      }
    }

    if (filtered.length === 0) {
      frag.append(muted(tr("noMatchingVars")));
    }

    container.replaceChildren(frag);
  }

  private wireSplitResizer(): void {
    const { live } = this;
    let dragging = false;
    let startX = 0;
    let startW = 0;

    this.splitResizerEl.addEventListener("pointerdown", (e) => {
      if (e.button !== 0) return;
      dragging = true;
      startX = e.clientX;
      startW = this.splitPaneEl.getBoundingClientRect().width || 420;
      this.splitResizerEl.setPointerCapture(e.pointerId);
      this.splitResizerEl.classList.add("is-dragging");
      // Prevent iframe from stealing mouse events while dragging resizer
      live.frame.frame.style.pointerEvents = "none";
    }, { signal: this.signal });

    this.splitResizerEl.addEventListener("pointermove", (e) => {
      if (!dragging) return;
      const hostEl = this.splitPaneEl.closest(".wb2") as HTMLElement | null;
      if (!hostEl) return;
      const delta = startX - e.clientX;
      const maxW = Math.max(320, Math.round(hostEl.getBoundingClientRect().width * 0.65));
      const next = Math.max(260, Math.min(maxW, Math.round(startW + delta)));
      hostEl.style.setProperty("--wb-live-w", `${next}px`);
    }, { signal: this.signal });

    const finish = () => {
      if (!dragging) return;
      dragging = false;
      this.splitResizerEl.classList.remove("is-dragging");
      live.frame.frame.style.pointerEvents = "";
    };
    this.splitResizerEl.addEventListener("pointerup", finish, { signal: this.signal });
    this.splitResizerEl.addEventListener("pointercancel", finish, { signal: this.signal });
  }
}
