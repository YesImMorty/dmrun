import { AcousticHud } from './acoustic-hud.js';
import { hudSettings } from './hud-settings.js';
import {
  browserGeometry, createReplacementFrame, extractExternalIframe, extractExternalRedirect, floatingPosition,
  hiddenBrowserGeometry, TguiDirections, prepareDocument, startIframeMoveDrag, startParentWindowDrag, windowBox,
  type DragZoneRect, type IframeDragStartPayload, type IframeMoveDragHandle, type SubMap, type SubMapSyncPayload,
  type Win,
} from './browse.js';
import { applyAppearanceColors } from './color.js';
import { bindChatHistory, showCommands } from './command-panel.js';
import { ContextMenu } from './context-menu.js';
import { compositionGuard, isCompositionKey } from './input.js';
import { orderGroupedDrawOps, sortDrawOps } from './layer.js';
import { MapCursor } from './map-cursor.js';
import { decodeInlineImages, loadFonts, maptextStyle, setMaptextCss, skinFontFaces, tooltipFontFaces } from './maptext.js';
import { type ShellToHostMsg, type SubmapBatch } from './native-bridge.js';
import { buildPromptList } from './prompt-list.js';
import type { App, Atom, ServerMsg } from './protocol.js';
import { safeStyle, sanitize } from './sanitize.js';
import { serverPath } from './server-path.js';
import { labelControl, text, translatedText, showInitialStatusPanel, revealDockedPanel } from './shell.js';
import {
  activeSkinMacros, controlBox, dockedBrowserPanel, editSkinMacros, isDetachedParent, isMacroMainControl,
  isSkinActionPropertyUpdate, loadSkinMacros, mapOverlayControls, parseParams, skinBrowserAliases, skinControlDefaults,
  skinFlag, skinMacroProperty, skinMacroWildcardProperties, skinTopActionButtons, skinWindowOptions, type MapControl,
  type Skin,
} from './skin.js';
import { SkinWindows } from './skin-windows.js';
import {
  assetRevision, blendMode, failedIcon, flatten, frameIndex, icon, icons, opFrameIndex, TILE, tint, type DrawOp,
  type LoadedIcon,
} from './sprites.js';
import { drawSubmapFrame, submapClip, withSurfaceClip } from './submap-renderer.js';
import { withTransform } from './transform.js';
import { subMapFitBox } from './view.js';
import { nameRestoreButton, windowButton, windowRestoreButton } from './window-chrome.js';
import { FloatingWindowManager, type WindowBounds } from './window-manager.js';

import { DevTools } from './devtools.js';

export interface GameWindow extends Win {
  id: string;
  title?: string;
  browseSize?: string;
  restoreButton?: HTMLButtonElement;
  minimizeButton?: HTMLButtonElement;
  closeButton?: HTMLButtonElement;
  canClose?: boolean;
  disabled?: boolean;
  providesInput?: boolean;
}

type FrameOutput = { func: string; text: string; single?: true };
type FrameState = {
  gen: number;
  ready: boolean;
  dockReady: boolean;
  queue: FrameOutput[];
  geometrySequence: number;
  geometryRevision: number;
  commitRaf?: number;
};

function sanitizeSubmapColor(raw: string | undefined): string {
  const s = (raw ?? '').trim();
  if (!s || s.toLowerCase() === 'none') return '#000';
  if (/^#(?:[0-9a-f]{3}|[0-9a-f]{6})$/i.test(s)) return s;
  if (/^rgb\(\s*\d{1,3}\s*,\s*\d{1,3}\s*,\s*\d{1,3}\s*\)$/i.test(s)) return s;
  return '#000';
}

/** Default SPLURT v5 chat-state seeded when hubStorage has no saved chat layout. */
function installFrameMute(muted: boolean) {
  const changed = new Set<HTMLMediaElement>();
  function mute(media: HTMLMediaElement) {
    if (muted && !media.muted) {
      changed.add(media);
      media.muted = true;
    }
  }
  function update() {
    if (muted) document.querySelectorAll<HTMLMediaElement>('audio,video').forEach(mute);
    else {
      for (const media of changed) media.muted = false;
      changed.clear();
    }
  }
  document.addEventListener('play', (e) => { if (e.target instanceof HTMLMediaElement) mute(e.target); }, true);
  window.addEventListener('message', (e) => {
    if (e.source !== parent || typeof e.data?.dmrunMuted !== 'boolean') return;
    muted = e.data.dmrunMuted;
    update();
  });
  update();
}

function encodeWinsetParams(params: Record<string, string>): string {
  return Object.entries(params)
    .map(([k, v]) => {
      const needsQuotes = /[;\s"=]/.test(v);
      return `${k}=${needsQuotes ? `"${v.replace(/\\/g, '\\\\').replace(/"/g, '\\"')}"` : v}`;
    })
    .join(';');
}

const BLOCKING_SELECTOR = '.modal, dialog[open], #player-settings[open], #dm-settings-overlay.open:not(.dm-settings-floating), #dm-settings-overlay.open.dm-settings-focused, .dm-modal-back.open, #gtb-locale-menu:not([hidden]), .dm-cselect-menu';
export interface InGameHostAdapter {
  readonly doc: Document;
  readonly native: boolean;
  sendInspect(id: number): void;
  onInspectReply(reply: import('./protocol.js').InspectReplyMsg): void;
  inspector?: DevTools;
  openExternal(url: string): boolean;
  measure(id: number, width: number, height: number): void;
  selectVerb(id: number, proc: string, holder: number): void;
}

abstract class GameHost {
  inspector?: DevTools;
  constructor(readonly doc: Document, protected transmit: (msg: object) => void) {}
  sendInspect(id: number) { this.transmit({t:'inspect',id}); }
  onInspectReply(reply: import('./protocol.js').InspectReplyMsg) { this.inspector?.recordInspectReply(reply); }
}

export class WebGameHostAdapter extends GameHost implements InGameHostAdapter {
  readonly native = false;
  openExternal(url: string) { return !!this.doc.defaultView?.open(url,'_blank','noopener'); }
  measure(id: number, width: number, height: number) {
    this.transmit({t:'winget_reply',id,values:{size:width+'x'+height}});
  }
  selectVerb(id: number, proc: string, holder: number) { this.transmit({t:'invoke_obj_verb',id,proc,holder}); }
}

export class NativeGameHostAdapter extends GameHost implements InGameHostAdapter {
  readonly native = true;
  openExternal(url: string) { this.transmit({t:'open_external',url}); return true; }
  measure(id: number, width: number, height: number) { this.transmit({t:'measure_reply',id,width,height}); }
  selectVerb(id: number, proc: string, holder: number) {
    this.transmit({t:'context_menu_select',id,proc,holder,verb:proc,target:String(id)});
  }
}

type SubFrame = { op: DrawOp; ic: LoadedIcon; sx: number; sy: number; x: number; y: number };

/** Shared DMF/TGUI state. The host owns transport, input focus and scene rendering. */
export abstract class InGameShellController {
  readonly doc: Document;
  readonly win: Window;
  protected abstract send(msg: ShellToHostMsg): void;
  abstract runCommand(command:string, key?:string): void;
  abstract focusMap(): void;
  abstract setSidebarWidth(width:number): void;
  abstract setSidebarCollapsed(collapsed:boolean): void;
  protected abstract releaseFrameWalk(frame: HTMLIFrameElement): void;
  protected abstract refreshInputMode(): void;
  protected abstract focusPanelControl(id:'view'|'cmd'): void;
  protected abstract canSendLine(): boolean;
  protected abstract readonly fontsReady: () => void;
  protected abstract readonly appendChat: ReturnType<typeof bindChatHistory>;
  protected abstract readonly connected: boolean;
  protected abstract readonly fullscreen: boolean;
  protected abstract readonly muted: boolean;
  protected abstract readonly mode: 'launcher'|'ingame';
  protected get animatePrompts() { return false; }
  protected setStageFocus(focused:boolean) {}
  protected scheduleSubmapDraw() {}
  protected mapHardwareMode() { return true; }
  protected whenWingetReady(controls:string[], props:string[], reply:()=>void) { reply(); }
  protected submapMoving(id:number, now:number) { return false; }
  protected paintSubmap?: (ctx: CanvasRenderingContext2D, ops: DrawOp[], frames: SubFrame[], subAnchors: Map<number,DrawOp>, x0:number, y1:number) => void;
  protected readonly floating: FloatingWindowManager;
  protected readonly verbMenu: ContextMenu;
  protected readonly mapCursor: MapCursor;
  protected lastSkinActionsKey = '';
  protected readonly listeners: AbortController;
  subOps = new Map<string, DrawOp[]>();
  readonly windows = new Map<string, GameWindow>();
  readonly subMaps = new Map<string, SubMap>();
  readonly subBatches = new Map<string, SubmapBatch>();
  protected readonly subMapBg = new Map<string, string>();
  protected readonly frameOutput = new WeakMap<HTMLIFrameElement, FrameState>();
  protected activeIframeDrag?: IframeMoveDragHandle;
  protected readonly subFrames = new WeakMap<SubMap, { ops?: DrawOp[]; assets: number; width: number; height: number; bg: string; indices?: number[] }>();
  protected readonly subOrders = new WeakMap<DrawOp[], { ops: DrawOp[]; subAnchors: Map<number, DrawOp> }>();
  private submapScratchCanvas?: HTMLCanvasElement;
  private submapScratchCtx?: CanvasRenderingContext2D | null;
  readonly mapControls = new Map<string, MapControl>();
  readonly controlVisible = new Map<string, boolean>();
  readonly controlOverrides = new Map<string, Record<string, string>>();
  protected controlDefaults = skinControlDefaults({ windows: {} });
  protected browserControlAliases = new Map<string, string>();
  protected skinWindows: SkinWindows | null = null;
  protected skin: Skin | null = null;
  protected mainMapId = 'map';
  protected mainMapQualifiedId = 'map';
  protected skinRevision = 0;
  protected skinStyle?: HTMLStyleElement;
  protected skinClasses = new Set<string>();
  protected declaredFonts: ReturnType<typeof skinFontFaces> = [];
  protected skinFontsReady: Promise<unknown> = Promise.resolve();
  protected tooltipFontDefaults = '';
  protected tooltipFontFamily = '';
  protected cacheScope = '';
  protected inputCommand = '';
  verbs: string[] = [];
  protected statTab: string | null = null;
  // Only fallback chat participates. Never retain skin inputs or command arguments.
  protected readonly chatHistory: string[] = [];
  protected historyCursor = 0;
  protected chatDraft = '';
  protected macroState = loadSkinMacros();
  readonly macros = activeSkinMacros(this.macroState);
  protected readonly panelKeys = new TguiDirections(this.macros, text => this.send({ t: 'command', text }));

  readonly gameEl: HTMLElement;
  readonly stageEl: HTMLElement;
  readonly acousticHud: AcousticHud;
  readonly viewEl: HTMLElement;
  readonly overlaysEl: HTMLElement;
  readonly statPaneEl: HTMLElement;
  readonly chatPaneEl: HTMLElement;
  readonly verbsEl: HTMLElement;
  readonly outEl: HTMLElement;
  readonly cmdBarEl: HTMLElement;
  readonly cmdEl: HTMLInputElement;
  readonly maptextEl: HTMLElement;
  readonly sideEl: HTMLElement;

  constructor(protected readonly host: InGameHostAdapter) {
    this.doc = host.doc;
    this.win = this.doc.defaultView ?? window;
    const AbortCtor = (this.win as typeof window).AbortController ?? AbortController;
    this.listeners = new AbortCtor();
    this.gameEl = this.el('game');
    this.stageEl = this.el('stage');
    this.viewEl = this.el('view');
    this.acousticHud = new AcousticHud(this.stageEl);
    const {signal} = this.listeners;
    const syncHud = () => {
      const prefs = hudSettings(this.doc);
      this.acousticHud.setMode(prefs.acoustic);
    };
    syncHud();
    this.doc.addEventListener('dmrun-hud-settings',syncHud,{signal});
    signal.addEventListener('abort',()=>{
      this.acousticHud.clear();
    },{once:true});
    this.overlaysEl = this.el('overlays');
    this.statPaneEl = this.el('stat-pane');
    this.chatPaneEl = this.el('chat-pane');
    this.verbsEl = this.el('verbs');
    this.outEl = this.el('out');
    this.cmdBarEl = this.el('cmdbar');
    this.cmdEl = this.el<HTMLInputElement>('cmd');
    this.maptextEl = this.el('maptext');
    this.sideEl = this.el('side');
    this.floating = new FloatingWindowManager({ width:this.win.innerWidth || 1280, height:this.win.innerHeight || 720 }, 10,
      id => { this.updateCenterWindowsButton(); this.updateFramelessActions(id); });
    this.verbMenu = new ContextMenu(this.viewEl,(id,proc,holder) => host.selectVerb(id,proc,holder));
    this.mapCursor = new MapCursor(css => { this.viewEl.style.cursor = css; });
  }

  protected installInspector(source: ConstructorParameters<typeof DevTools>[1], quic?: ConstructorParameters<typeof DevTools>[2]) {
    return this.host.inspector = new DevTools(msg => {
      if ('t' in msg && msg.t === 'inspect' && 'id' in msg) this.host.sendInspect(Number(msg.id));
      else this.send(msg as ShellToHostMsg);
    }, source, quic, this.host.native);
  }

  toggleInspector() { this.host.inspector?.toggleInspector(); }

  protected centerableFloatingWindows(): { game: GameWindow[]; skinIds: string[] } {
    const game: GameWindow[] = [];
    const skinIds: string[] = [];
    for (const id of this.floating.visibleIds) {
      const w = this.windows.get(id);
      if (w) {
        if (!w.docked && !w.overlay && !w.utility && !w.box.inert && this.shown(w)) game.push(w);
      } else if (!this.floating.isInert(id)) {
        skinIds.push(id);
      }
    }
    return { game, skinIds };
  }

  protected updateCenterWindowsButton(): void {
    const btn = this.maybeEl<HTMLButtonElement>('btn-center-windows');
    if (!btn) return;
    const label = text('centerWindows');
    btn.title = label;
    btn.setAttribute('aria-label', label);
    const { game, skinIds } = this.centerableFloatingWindows();
    btn.disabled = game.length === 0 && skinIds.length === 0;
  }

  centerFloatingWindows(): void {
    const { game, skinIds } = this.centerableFloatingWindows();
    for (const w of game) this.centerWindow(w);
    if (skinIds.length) {
      const stage = this.stageEl.getBoundingClientRect();
      const area = stage.width && stage.height
        ? { x: stage.left, y: stage.top, width: stage.width, height: stage.height }
        : undefined;
      for (const id of skinIds) this.floating.recenter(id, area);
    }
  }

  protected tooltipFontCss(): string {
    const origin = typeof location !== 'undefined' ? location.origin : 'http://127.0.0.1';
    return `${tooltipFontFaces(origin)}\n:where(body){${this.tooltipFontDefaults}}\n:where(#wrap.wrap) > .content[id="content"]{${this.tooltipFontFamily}}`;
  }

  protected syncTooltipFonts(w = this.findWindow('tooltip')): void {
    if (!w) return;
    const state = this.frameOutput.get(w.frame);
    if (state?.ready) {
      w.frame.contentWindow?.postMessage({ dmrunTooltipFonts: this.tooltipFontCss(), generation: state.gen }, '*');
    }
  }

  protected sanitizeOutput(html: string, onTopic: (href: string) => void = () => {}): DocumentFragment {
    return sanitize(html, onTopic, { allowStyle: true, classes: this.skinClasses, cacheScope: this.cacheScope });
  }

  installSkin(skin: Skin): void {
    const firstSkin = this.skin === null;
    this.skin = skin;
    if (this.skinWindows) this.skinWindows.replace(skin);
    else this.skinWindows = new SkinWindows(skin, (command) => this.runCommand(command), this.floating, () => this.updateCommandBar());

    const maps = Object.entries(skin.windows).flatMap(([winName, w]) =>
      w.elems.filter((e) => e.type?.toUpperCase() === 'MAP').map((e) => ({ winName, elem: e })));
    const chosen = maps.find(({ elem }) => skinFlag(elem['is-default'], false))
      ?? maps.find(({ elem }) => elem.style) ?? maps[0];
    const map = chosen?.elem;
    this.mainMapId = map?.id.toLowerCase() ?? 'map';
    this.mainMapQualifiedId = chosen
      ? (this.mainMapId.startsWith(chosen.winName.toLowerCase() + '.')
        ? this.mainMapId
        : `${chosen.winName.toLowerCase()}.${this.mainMapId}`)
      : 'map';

    const family = map?.['font-family'];
    const familyCss = family && (/^[\w-]+$/.test(family) || family.includes(',') ? family : JSON.stringify(family));
    this.tooltipFontFamily = familyCss ? safeStyle(`font-family:${familyCss}`) : '';
    const defaults = safeStyle([
      familyCss && `font-family:${familyCss}`,
      map?.['font-size'] && `font-size:${/^\d+(?:\.\d+)?$/.test(map['font-size']) ? map['font-size'] + 'pt' : map['font-size']}`,
    ].filter(Boolean).join(';'));
    this.tooltipFontDefaults = defaults;
    this.skinClasses = new Set();

    const rules = map?.style ?? '';
    const css = (defaults ? `#maptext{${defaults}}\n` : '') + maptextStyle(rules, '#maptext', this.skinClasses);
    if (!this.host.native) setMaptextCss(css);
    this.skinStyle?.remove();
    this.skinStyle = undefined;
    if (css) {
      this.skinStyle = this.doc.createElement('style');
      this.skinStyle.textContent = `${css}\n${maptextStyle(rules, '#out')}`;
      this.doc.head.append(this.skinStyle);
    }

    const resourceUrl = (path: string) => serverPath(`/rsc/${path.split('/').map(encodeURIComponent).join('/')}`);
    const fonts = new Set(skin.fonts ?? []);
    this.declaredFonts = skinFontFaces(rules);
    const aliases = new Map<string, string[]>();
    for (const { family: faceFamily, file } of this.declaredFonts) {
      if (file.startsWith('browse/')) continue;
      const path = fonts.has(file) ? file : [...fonts].find((p) => p.endsWith('/' + file)) ?? file;
      const list = aliases.get(path) ?? [];
      list.push(faceFamily);
      aliases.set(path, list);
      fonts.add(path);
    }
    this.skinFontsReady = Promise.all([...fonts].map((path) =>
      loadFonts([path], resourceUrl, this.fontsReady, aliases.get(path))));
    this.syncTooltipFonts();

    this.mapControls.clear();
    for (const c of mapOverlayControls(skin)) {
      this.mapControls.set(c.id.toLowerCase(), c);
    }
    this.browserControlAliases = skinBrowserAliases(skin, this.mapControls);
    this.controlDefaults = skinControlDefaults(skin, this.browserControlAliases);
    if (firstSkin) {
      const input = this.controlDefaults.get('inputwindow.input') ?? this.controlDefaults.get('input');
      if (input) this.winset('input', input, false);
    }

    // Reconcile any existing windows with updated skin overlay/dock classifications.
    for (const [id, w] of this.windows) {
      const control = this.mapControls.get(id);
      if (w.overlay) {
        if (!control) {
          this.closeWindow(id);
          continue;
        }
        w.overlay = control;
        this.show(w, this.visibleControl(id) ?? control.visible);
      } else if (control && !w.docked) {
        this.upgradeWindowToOverlay(w, control);
      }
    }

    this.layoutOverlays();
    this.macroState = loadSkinMacros(skin);
    this.refreshMacros();
    this.renderSkinActionButtons();
  }

  protected renderSkinActionButtons(): void {
    const bar = this.maybeEl('skin-actions');
    if (!bar) return;
    const buttons = skinTopActionButtons(this.skin, this.controlOverrides);
    const key = JSON.stringify(buttons);
    if (key === this.lastSkinActionsKey) return;
    this.lastSkinActionsKey = key;
    bar.replaceChildren(...buttons.map((btn) => {
      const el = this.doc.createElement('button');
      el.type = 'button';
      el.className = 'skin-action-btn';
      el.textContent = btn.label;
      el.dataset.skinActionId = btn.qualifiedId;
      el.dataset.skinCommand = btn.command;
      el.setAttribute('aria-pressed', btn.isChecked ? 'true' : 'false');
      if (btn.tooltip) el.title = btn.tooltip;
      if (btn.backgroundColor) el.style.backgroundColor = btn.backgroundColor;
      if (btn.textColor) el.style.color = btn.textColor;
      el.addEventListener('click', () => {
        this.runCommand(btn.command);
        if (this.doc.activeElement === el) {
          el.blur();
          this.focusMap();
        }
      });
      return el;
    }));
  }

  protected refreshMacros(): void {
    this.macros.clear();
    for (const [name, macro] of activeSkinMacros(this.macroState)) this.macros.set(name, macro);
    this.refreshInputMode();
  }

  protected isMainMap(control: string): boolean {
    const id = control.replace(/^:+/, '').toLowerCase();
    return id === 'map' || id === this.mainMapId || id === this.mainMapQualifiedId || id.endsWith('.' + this.mainMapId);
  }

  protected controlProps(id: string): Record<string, string> | undefined {
    const base = this.controlDefaults.get(id);
    const live = this.controlOverrides.get(id);
    return live ? { ...base, ...live } : base;
  }

  protected visibleControl(id: string): boolean | undefined {
    const live = this.controlVisible.get(id);
    if (live !== undefined) return live;
    // SPLURT opens its initially hidden statbrowser via browse alone.
    const value = id === 'statbrowser' ? undefined : this.controlDefaults.get(id)?.['is-visible'];
    return value === undefined ? undefined : skinFlag(value, true);
  }

  protected browserControlId(control: string): string {
    const lower = control.toLowerCase();
    const declared = this.browserControlAliases.get(lower);
    if (declared) return declared;
    if (this.windows.has(lower)) return lower;
    const name = lower.replace(/\.browser$/, '');
    const parent = this.browserControlAliases.get(name);
    if (parent) return parent;
    const leaf = name.split('.').at(-1)!;
    if (this.windows.has(name)) return name;
    if (this.windows.has(leaf) || this.mapControls.has(leaf) || dockedBrowserPanel(leaf, this.skin)) return leaf;
    return name;
  }

  findWindow(control: string): GameWindow | undefined {
    return this.windows.get(this.browserControlId(control.split(':')[0]));
  }

  protected isUtilityBrowser(props: Record<string, string>, frameless: boolean): boolean {
    const inMap = props.parent?.toLowerCase() === 'mapwindow';
    const width = (inMap && this.stageEl.clientWidth) || this.win.innerWidth || 1280;
    const height = (inMap && this.stageEl.clientHeight) || this.win.innerHeight || 720;
    return hiddenBrowserGeometry(props, width, height, frameless);
  }

  /**
   * Clear any parent-document selection that accidentally encompasses an embedded
   * `<iframe>` (e.g. a double-click hitting the host element during a Chromium
   * OOPIF surface swap), which otherwise paints a blue active highlight followed
   * by a stuck grey/white inactive overlay once focus enters the iframe document.
   * Unrelated chat/panel text selections are left untouched.
   */
  protected clearFrameHostSelection(frame: HTMLIFrameElement): void {
    const sel = this.win.getSelection?.();
    if (!sel || sel.isCollapsed || sel.rangeCount === 0) return;
    try {
      for (let i = 0; i < sel.rangeCount; i++) {
        const range = sel.getRangeAt?.(i);
        if (typeof range?.intersectsNode === 'function') {
          if (range.intersectsNode(frame)) {
            sel.removeAllRanges();
            return;
          }
        } else if (typeof sel.containsNode === 'function' && sel.containsNode(frame, true)) {
          sel.removeAllRanges();
          return;
        }
      }
    } catch { /* detached or synthetic DOM */ }
  }

  protected guardWindowBoxSelection(box: HTMLElement): void {
    box.addEventListener('selectstart', (e) => {
      const target = e.target as Element | null;
      if (target?.closest?.('input, textarea, [contenteditable]')) return;
      e.preventDefault();
    });
  }

  protected guardFrameHostSelection(frame: HTMLIFrameElement): void {
    frame.addEventListener('selectstart', (e) => e.preventDefault());
    frame.addEventListener('mousedown', (e) => {
      if (e.detail > 1) e.preventDefault();
      this.clearFrameHostSelection(frame);
    });
    frame.addEventListener('focus', () => this.clearFrameHostSelection(frame));
  }

  createOverlay(id: string, control: MapControl): GameWindow {
    const box = this.doc.createElement('div');
    box.className = 'overlay';
    box.dataset.controlId = id;
    const frame = this.doc.createElement('iframe');
    frame.setAttribute('sandbox', 'allow-scripts allow-modals');
    labelControl(frame, id === 'statbrowser' ? 'stat' : 'chat');
    this.guardWindowBoxSelection(box);
    this.guardFrameHostSelection(frame);
    box.append(frame);
    this.overlaysEl.append(box);
    const w: GameWindow = { id, box, frame, keep: true, overlay: control };
    this.windows.set(id, w);
    this.layoutOverlays();
    return w;
  }

  layoutOverlays(): void {
    const stageW = this.stageEl.clientWidth || Math.round(this.stageEl.getBoundingClientRect().width);
    const stageH = this.stageEl.clientHeight || Math.round(this.stageEl.getBoundingClientRect().height);
    for (const w of this.windows.values()) {
      if (!w.overlay) continue;
      const [x, y, width, height] = controlBox(w.overlay, stageW, stageH, this.controlOverrides.get(w.id));
      Object.assign(w.box.style, floatingPosition(x, y), { width: `${width}px`, height: `${height}px` });
      this.postBox(w);
      this.syncSubMaps(w);
      const covering = stageW > 0 && stageH > 0 && x <= 0 && y <= 0 && x + width >= stageW && y + height >= stageH;
      w.box.classList.toggle(
        'overlay-blur',
        covering && this.shown(w) && this.connected && (w.id === 'escape_menu' || !!w.overlay.transparent),
      );
    }
  }

  createDocked(id: string, docked: 'stat' | 'chat'): GameWindow {
    const box = this.doc.createElement('div');
    // Keep docked iframes laid out under `.win-hidden` (never `display: none`) so
    // WebKitGTK inherits the parent DPI page-zoom factor when revealed.
    box.className = `docked docked-${docked}`;
    if (this.host.native) box.classList.add('win-hidden');
    if (!this.host.native) box.style.display = 'none';
    box.dataset.controlId = id;
    const frame = this.doc.createElement('iframe');
    frame.setAttribute('sandbox', 'allow-scripts allow-modals');
    if (docked === 'chat') frame.allow = 'focus-without-user-activation *';
    labelControl(frame, 'windowContentNamed', { name: id });
    this.guardWindowBoxSelection(box);
    this.guardFrameHostSelection(frame);
    box.append(frame);
    (docked === 'stat' ? this.verbsEl : this.outEl).before(box);
    const w: GameWindow = { id, box, frame, docked, wantFocus: skinFlag(this.controlProps(id)?.focus, false) };
    this.windows.set(id, w);
    return w;
  }

  createWindow(id: string, title: string, titlebar: boolean, props: Record<string, string> = {}, selfManaged = false, visible = true): GameWindow {
    const box = this.doc.createElement('div');
    box.className = titlebar ? 'win framed' : 'win';
    box.dataset.controlId = id;
    const frame = this.doc.createElement('iframe');
    frame.setAttribute('sandbox', 'allow-scripts allow-modals');
    if (selfManaged) frame.allow = 'focus-without-user-activation *';
    const w: GameWindow = { id, box, frame, selfManaged, wantFocus: skinFlag(props.focus, false) };
    if (props['is-disabled'] !== undefined) w.disabled = skinFlag(props['is-disabled'], false);
    if (!visible) box.classList.add('win-hidden');
    this.updateWindowInput(w, visible);
    box.tabIndex = -1;
    const options = skinWindowOptions(props);
    w.canClose = options.canClose;
    if (titlebar) this.attachWindowTitlebar(w, options);
    this.titleWindow(w, title);
    this.guardWindowBoxSelection(box);
    this.guardFrameHostSelection(frame);
    frame.addEventListener('focus', () => { if (!box.inert) this.floating.focus(id); });
    box.append(frame);
    this.doc.body.append(box);
    this.windows.set(id, w);
    this.registerWindow(w, props);
    if (options.minimized) this.floating.minimize(id);
    return w;
  }

  browse(options: string, html: string): void {
    const p = parseParams(options);
    const id = this.browserControlId(p.window || 'browser');
    if (!html) {
      this.closeWindow(id);
      return;
    }
    // asset_cache's arrival confirmation probe: reply immediately.
    const probe = html.match(/byond:\/\/\?asset_cache_confirm_arrival=(\d+)/);
    if (probe) {
      this.send({ t: 'topic', href: `?asset_cache_confirm_arrival=${probe[1]}`, window: id });
      return;
    }
    const dock = dockedBrowserPanel(id, this.skin);
    if (dock) {
      const w = this.windows.get(id) ?? this.createDocked(id, dock);
      this.setWindowHtml(w, html);
      return;
    }
    const control = this.mapControls.get(id);
    if (control) {
      const w = this.windows.get(id) ?? this.createOverlay(id, control);
      w.wantFocus ??= skinFlag(this.controlProps(id)?.focus, false);
      w.utility = hiddenBrowserGeometry({ size: control.size.join('x') }, this.win.innerWidth || 1280, this.win.innerHeight || 720, false);
      this.setWindowHtml(w, html);
      this.show(w, this.visibleControl(id) ?? control.visible);
      return;
    }
    const saved = this.controlProps(id);
    const tgui = Boolean(p.file) || id.startsWith('tgui-window-');
    const assetCache = id === 'asset_cache_browser';
    if (!tgui && !assetCache && p.display !== '0') {
      const redir = extractExternalRedirect(html);
      if (redir) {
        if (!this.host.openExternal(redir.url)) {
          const link = this.doc.createElement('a');
          link.href = redir.url;
          link.target = '_blank';
          link.rel = 'noopener noreferrer';
          link.textContent = redir.title ? redir.title + ' (' + redir.url + ')' : redir.url;
          this.print(link.outerHTML);
        }
        this.closeWindow(id);
        return;
      }
    }
    const size = p.size || saved?.size || (tgui ? '400x600' : '400x300');
    const props: Record<string, string> = { ...saved, ...p, size };
    const frameless = assetCache || tgui || !skinWindowOptions(props).titlebar ||
      (saved?.type?.toLowerCase() === 'browser' && props.titlebar === undefined);
    const utility = assetCache || this.isUtilityBrowser(props, frameless && !tgui);
    const visible = !assetCache && p.display !== '0' && skinFlag(p['is-visible'], this.visibleControl(id) ?? !tgui);
    const existing = this.windows.get(id);
    const wasShown = existing ? this.shown(existing) : false;
    const w = existing ?? this.createWindow(id, p.title || id, !frameless && !utility, props, tgui, false);
    w.utility = utility;
    if (p.focus !== undefined) w.wantFocus = !w.utility && skinFlag(p.focus, false);
    if (tgui && !w.selfManaged) {
      this.floating.restore(id);
      w.box.querySelector('.win-bar')?.remove();
      w.box.classList.remove('framed');
      w.minimizeButton = undefined;
      w.closeButton = undefined;
      w.selfManaged = true;
      w.frame.allow = 'focus-without-user-activation *';
      this.registerWindow(w, props);
    }
    if (tgui || frameless || !visible || utility) w.keep = true;
    if (w.browseSize !== size) {
      w.browseSize = size;
      const [sw, sh] = size.split('x').map(Number);
      this.resizeWindow(w, sw, sh);
    }
    if (p.title !== undefined) this.titleWindow(w, p.title);
    if (props.pos && !w.placed && !utility) {
      this.setBrowserBounds(w, { pos: props.pos }, props.parent);
    } else if (!w.placed && visible && !utility) {
      this.centerWindow(w);
    }
    this.setWindowHtml(w, html);
    this.show(w, visible);
    if (!wasShown && visible && !w.docked && !w.overlay && !w.utility && !w.box.inert && props.focus === undefined) {
      w.wantFocus = true;
      this.focusWindowIfRequested(w);
    }
  }

  protected setWindowHtml(w: GameWindow, html: string): void {
    if (this.activeIframeDrag?.windowId === w.id) this.activeIframeDrag.stop(false);
    const oldFrame = w.frame;
    this.panelKeys.release(this.frameOutput.get(oldFrame));
    this.releaseFrameWalk(oldFrame);
    const prev = this.frameOutput.get(oldFrame);
    if (prev?.commitRaf !== undefined && typeof cancelAnimationFrame === 'function') {
      cancelAnimationFrame(prev.commitRaf);
    }
    const hadFocus = this.doc.activeElement === oldFrame;
    const geometry = this.browserBox(w);
    const gen = (prev?.gen ?? 0) + 1;
    const state: FrameState = {
      gen,
      ready: false,
      dockReady: prev?.dockReady ?? false,
      queue: [],
      geometrySequence: 0,
      geometryRevision: 0,
    };

    // Replace the <iframe> element on reloads so an in-flight opaque-origin
    // about:srcdoc navigation in Chromium / WebView2 cannot commit over or
    // suppress the newer document (e.g. back-to-back refresh_tgui +
    // stat_panel.initialize() browse packets during initial flush or reconnect).
    const replacing = prev !== undefined || oldFrame.hasAttribute('srcdoc') || oldFrame.hasAttribute('src');
    const frame = replacing
      ? createReplacementFrame(
          this.doc,
          oldFrame,
          !w.docked && !w.overlay
            ? () => { if (!w.box.inert) this.floating.focus(w.id); }
            : undefined,
        )
      : oldFrame;
    if (replacing) {
      if (w.overlay) labelControl(frame, w.id === 'statbrowser' ? 'stat' : 'chat');
      else if (w.docked) labelControl(frame, 'windowContentNamed', { name: w.id });
      else if (w.title) labelControl(frame, 'windowContentNamed', { name: w.title });
      else labelControl(frame, 'windowContent');
      this.frameOutput.delete(oldFrame);
      w.frame = frame;
      this.guardFrameHostSelection(frame);
      if (w.dragStrip) w.dragStrip.style.display = 'none';
      if (hadFocus) w.wantFocus = true;
      for (const [mapId, m] of this.subMaps) {
        if (m.parent === w.id) {
          m.canvas.remove();
          this.subMaps.delete(mapId);
        }
      }
    }
    this.frameOutput.set(frame, state);
    this.updateWindowInput(w, this.shown(w));
    // During a Chromium surface swap a trusted click can land on the iframe
    // border, focusing the element without routing keys to the new document.
    if (w.selfManaged) frame.addEventListener('click', event => {
      this.clearFrameHostSelection(frame);
      if (event.isTrusted && this.doc.hasFocus() && this.doc.activeElement === frame &&
          w.frame === frame && this.shown(w) && !w.box.inert && !frame.inert) {
        frame.contentWindow?.focus();
      }
    });

    const mountReplacement = () => {
      if (!replacing) return;
      if (oldFrame.parentNode) oldFrame.replaceWith(frame);
      else w.box.append(frame);
    };

    const ext = !w.selfManaged && !w.docked && !w.overlay
      ? extractExternalIframe(html, this.win.location?.protocol === 'https:')
      : null;
    const bar = w.box.querySelector('.win-bar');
    bar?.querySelector('.dmrun-ext-link')?.remove();
    if (ext) {
      if (ext.title) this.titleWindow(w, ext.title);
      const crossOrigin = typeof location === 'undefined' || new URL(ext.url).origin !== location.origin;
      const sandbox = crossOrigin
        ? 'allow-scripts allow-same-origin allow-forms allow-popups allow-popups-to-escape-sandbox'
        : 'allow-scripts allow-forms allow-popups';
      if (frame.getAttribute('sandbox') !== sandbox) frame.setAttribute('sandbox', sandbox);
      if (frame.hasAttribute('srcdoc')) frame.removeAttribute('srcdoc');
      mountReplacement();
      frame.src = ext.url;
      if (bar) {
        const openTab = this.doc.createElement('button');
        openTab.type = 'button';
        openTab.className = 'dmrun-ext-link';
        openTab.textContent = '↗';
        openTab.title = ext.url;
        openTab.setAttribute('aria-label', ext.url);
        openTab.onclick = () => this.host.openExternal(ext.url);
        bar.append(openTab);
      }
      return;
    }

    const sandbox = 'allow-scripts allow-modals';
    if (frame.getAttribute('sandbox') !== sandbox) frame.setAttribute('sandbox', sandbox);
    if (frame.hasAttribute('src')) frame.removeAttribute('src');
    const audio = `<script>(${installFrameMute.toString()})(${this.muted})</script>`;
    const ids = w.selfManaged
      ? [w.id, `${w.id}.browser`, ...[...this.browserControlAliases].filter(([, id]) => id === w.id).map(([alias]) => alias)]
      : undefined;
    const tooltipCss = w.id === 'tooltip' ? this.tooltipFontCss() : undefined;
    // Attach the replacement iframe to the live DOM before assigning `srcdoc`
    // so Chromium/WebView2/WebKit never aborts or stalls a detached `about:srcdoc` load.
    mountReplacement();
    frame.srcdoc = prepareDocument(html + audio, w, gen, this.cacheScope, geometry, ids, tooltipCss);
  }

  output(control: string, content: string, single?: true): void {
    const func = control.split(':')[1] ?? '';
    const w = this.findWindow(control);
    if (func) {
      if (!w) return;
      const item: FrameOutput = { func, text: content, ...(single && { single }) };
      const state = this.frameOutput.get(w.frame);
      if (state && !state.ready) {
        state.queue.push(item);
        return;
      }
      w.frame.contentWindow?.postMessage({ dmrunOutput: item, generation: state?.gen }, '*');
    } else if (!w) {
      this.print(content);
    }
  }

  print(html: string, muted = false): void {
    const div = this.doc.createElement('div');
    div.append(this.sanitizeOutput(html, (href) => this.send({ t: 'topic', href })));
    if (muted) div.className = 'muted';
    this.appendChat(div);
  }

  protected updateFramelessActions(id = this.floating.activeId) {
    let w = id ? this.windows.get(id) : undefined;
    if (w && (w.box.inert || w.docked || w.overlay || w.utility || !this.shown(w))) {
      w = undefined;
    }
    if (!w) {
      let top = -Infinity;
      for (const candidate of this.windows.values()) {
        const z = this.floating.getZIndex(candidate.id);
        if (!candidate.box.inert && !candidate.docked && !candidate.overlay && !candidate.utility &&
            this.shown(candidate) && z !== undefined && z > top) {
          w = candidate;
          top = z;
        }
      }
    }
    const bar = this.doc.getElementById('frameless-actions');
    const center = this.doc.getElementById('frameless-center') as HTMLButtonElement | null;
    const minimize = this.doc.getElementById('frameless-minimize') as HTMLButtonElement | null;
    const close = this.doc.getElementById('frameless-close') as HTMLButtonElement | null;
    if (!bar || !center || !minimize || !close) return;

    bar.hidden = !w || !!w.minimizeButton;
    if (bar.hidden || !w) {
      center.onclick = minimize.onclick = close.onclick = null;
      return;
    }
    const titleEl = this.doc.getElementById('frameless-title');
    if (titleEl) titleEl.textContent = w.title || w.id;
    center.onclick = () => this.centerWindow(w!);
    minimize.hidden = !this.floating.canMinimize(w.id, true);
    minimize.onclick = () => {
      const hadFocus = this.doc.activeElement === minimize;
      if (this.floating.minimize(w!.id, true) && hadFocus) w!.restoreButton?.focus({ preventScroll: true });
    };
    // TGUI's native close action returns its UI to the game's window pool.
    close.hidden = !!w.selfManaged || !w.canClose;
    close.onclick = close.hidden ? null : () => {
      const hadFocus = this.doc.activeElement === close;
      this.closeWindow(w!.id, true);
      if (hadFocus) this.focusMap();
    };
  }

  protected titleWindow(w: GameWindow, title: string): void {
    w.title = title;
    const label = w.box.querySelector('.win-bar')?.querySelector('span');
    if (label) label.textContent = title;
    if (title) labelControl(w.frame, 'windowContentNamed', { name: title });
    else labelControl(w.frame, 'windowContent');
    if (w.restoreButton) nameRestoreButton(w.restoreButton, title || w.id);
    if (this.floating.activeId === w.id) this.updateFramelessActions(w.id);
  }

  protected attachWindowTitlebar(w: GameWindow, options: ReturnType<typeof skinWindowOptions>): void {
    if (w.box.querySelector('.win-bar')) return;
    const bar = this.doc.createElement('div');
    bar.className = 'win-bar';
    const label = this.doc.createElement('span');
    label.textContent = w.title || w.id;
    bar.append(label);
    w.minimizeButton = windowButton('−', 'windowMinimize', () => this.floating.minimize(w.id));
    w.closeButton = windowButton('×', 'windowClose', () => this.closeWindow(w.id, true));
    w.minimizeButton.hidden = !options.canMinimize;
    w.closeButton.hidden = !options.canClose;
    bar.append(windowButton('+', 'windowRecenter', () => this.centerWindow(w)), w.minimizeButton, w.closeButton);
    if (w.frame.parentElement === w.box && typeof w.box.prepend === 'function') w.box.prepend(bar);
    else if (w.frame.parentElement === w.box && typeof w.frame.before === 'function') w.frame.before(bar);
    else w.box.append(bar);
    w.box.classList.add('framed');
  }

  protected setWindowTitlebar(w: GameWindow, titlebar: boolean, props: Record<string, string>): void {
    const hasBar = !!w.box.querySelector('.win-bar');
    if (titlebar === hasBar && titlebar === w.box.classList.contains('framed')) return;
    const options = skinWindowOptions(props);
    if (titlebar) {
      this.attachWindowTitlebar(w, options);
    } else {
      w.box.querySelector('.win-bar')?.remove();
      w.box.classList.remove('framed');
      w.minimizeButton = undefined;
      w.closeButton = undefined;
    }
    this.registerWindow(w, props);
  }

  protected registerWindow(w: GameWindow, props: Record<string, string>): void {
    const { id, box, frame } = w;
    const titlebar = box.querySelector<HTMLElement>('.win-bar') ?? undefined;
    const { canResize, canMinimize } = skinWindowOptions(props);
    const framelessSelfManaged = w.selfManaged && !titlebar;
    w.chrome = framelessSelfManaged ? undefined : { width: box.offsetWidth - frame.offsetWidth, height: box.offsetHeight - frame.offsetHeight };
    const bounds = this.floating.getPreferredBounds(id) ??
      { x: box.offsetLeft, y: box.offsetTop, width: box.offsetWidth, height: box.offsetHeight };
    this.floating.register(id, bounds, {
      box,
      titlebar,
      canResize,
      canMinimize,
      selfManaged: framelessSelfManaged,
      fitViewport: true,
      visible: this.shown(w),
      applyBounds: (b) => this.applyWindowBounds(w, b),
      onMinimizedChange: (minimized, hadFocus) => {
        if (minimized) {
          if (this.activeIframeDrag?.windowId === id) this.activeIframeDrag.stop(true);
          w.restoreButton = windowRestoreButton(w.title || id, () => {
            if (this.floating.restore(id)) {
              if (this.isMapOnlyWindow(w)) this.focusMap();
              else w.frame.focus();
            }
          });
          if (hadFocus) w.restoreButton.focus({ preventScroll: true });
        } else {
          w.restoreButton?.remove();
          w.restoreButton = undefined;
        }
        this.updateCenterWindowsButton();
      },
    });
    this.updateCenterWindowsButton();
  }

  protected applyWindowBounds(w: GameWindow, bounds: WindowBounds): void {
    Object.assign(w.box.style, floatingPosition(bounds.x, bounds.y));
    w.frame.style.width = Math.max(0, bounds.width - (w.chrome?.width ?? 0)) + 'px';
    w.frame.style.height = Math.max(0, bounds.height - (w.chrome?.height ?? 0)) + 'px';
    this.syncSubMaps(w);
    if (this.activeIframeDrag?.windowId === w.id) return;
    this.postBox(w);
    if (w.selfManaged) {
      const state = this.frameOutput.get(w.frame);
      if (state && typeof requestAnimationFrame === 'function') {
        if (state.commitRaf !== undefined && typeof cancelAnimationFrame === 'function') {
          cancelAnimationFrame(state.commitRaf);
        }
        const gen = state.gen;
        state.commitRaf = requestAnimationFrame(() => {
          if (this.listeners.signal.aborted) return;
          const cur = this.frameOutput.get(w.frame);
          if (!cur || cur.gen !== gen) return;
          cur.commitRaf = undefined;
          w.frame.contentWindow?.postMessage({
            dmrunBoxCommitted: this.browserBox(w),
            generation: cur.gen,
            geometrySequence: cur.geometrySequence,
            geometryRevision: cur.geometryRevision,
          }, '*');
        });
      }
    }
  }

  protected startIframeDrag(w: GameWindow, state: FrameState, payload: IframeDragStartPayload): void {
    this.activeIframeDrag?.stop(true);
    if (state.commitRaf !== undefined && typeof cancelAnimationFrame === 'function') {
      cancelAnimationFrame(state.commitRaf);
      state.commitRaf = undefined;
    }
    this.floating.focus(w.id);
    const initialBox = this.browserBox(w);
    const bounds = this.floating.getBounds(w.id);
    const gen = state.gen;
    const frame = w.frame;
    const drag = startIframeMoveDrag({
      doc: this.doc,
      win: this.win,
      windowId: w.id,
      box: w.box,
      frame,
      generation: gen,
      chromeHeight: w.chrome?.height ?? 0,
      startX: initialBox.x,
      startY: initialBox.y,
      width: bounds?.width || w.box.offsetWidth || initialBox.width,
      height: bounds?.height || w.box.offsetHeight || initialBox.height,
      viewportTop: this.floating.viewportTop,
      clamp: (x, y) => this.floating.clampPosition(w.id, x, y),
      payload,
      onMove: (x, y) => {
        if (this.listeners.signal.aborted || this.windows.get(w.id) !== w || w.frame !== frame ||
            this.frameOutput.get(frame)?.gen !== gen) {
          drag.stop(false);
          return;
        }
        w.placed = true;
        this.setWindowBounds(w, { x, y });
      },
      onEnd: (notifyFrame, offsetX, offsetY) => {
        if (this.activeIframeDrag === drag) this.activeIframeDrag = undefined;
        if (this.listeners.signal.aborted || this.windows.get(w.id) !== w || w.frame !== frame) return;
        this.syncSubMaps(w);
        if (!notifyFrame) return;
        const cur = this.frameOutput.get(frame);
        if (!cur || cur.gen !== gen) return;
        const finalBox = this.browserBox(w);
        frame.contentWindow?.postMessage({
          dmrunBox: finalBox,
          dmrunBoxCommitted: finalBox,
          dmrunDragEnd: { x: finalBox.x, y: finalBox.y, offsetX, offsetY },
          generation: cur.gen,
          geometrySequence: cur.geometrySequence,
          geometryRevision: ++cur.geometryRevision,
        }, '*');
      },
    });
    this.activeIframeDrag = drag;
    frame.contentWindow?.postMessage({ dmrunDragActive: true, generation: gen }, '*');
  }

  protected updateWindowDragStrip(w: GameWindow, zone: DragZoneRect | null): void {
    if (!zone || !w.selfManaged || w.docked || w.overlay || w.utility) {
      if (w.dragStrip) w.dragStrip.style.display = 'none';
      return;
    }
    let strip = w.dragStrip;
    if (!strip) {
      strip = this.doc.createElement('div');
      strip.className = 'tgui-drag-strip';
      strip.addEventListener('pointerdown', (e) => {
        if (e.button !== 0 || e.pointerType !== 'mouse' || w.box.inert || !this.shown(w)) return;
        const state = this.frameOutput.get(w.frame);
        if (!state) return;
        e.preventDefault();
        e.stopPropagation();
        this.activeIframeDrag?.stop(true);
        if (state.commitRaf !== undefined && typeof cancelAnimationFrame === 'function') {
          cancelAnimationFrame(state.commitRaf);
          state.commitRaf = undefined;
        }
        this.floating.focus(w.id);
        const initialBox = this.browserBox(w);
        const gen = state.gen;
        const frame = w.frame;
        const drag = startParentWindowDrag({
          doc: this.doc,
          win: this.win,
          windowId: w.id,
          strip: strip!,
          pointerEvent: e,
          startX: initialBox.x,
          startY: initialBox.y,
          onMove: (x, y) => {
            if (this.listeners.signal.aborted || this.windows.get(w.id) !== w || w.frame !== frame ||
                this.frameOutput.get(frame)?.gen !== gen) {
              drag.stop(false);
              return;
            }
            w.placed = true;
            this.setWindowBounds(w, { x, y });
          },
          onEnd: (moved, offsetX, offsetY) => {
            if (this.activeIframeDrag === drag) this.activeIframeDrag = undefined;
            if (this.listeners.signal.aborted || this.windows.get(w.id) !== w || w.frame !== frame) return;
            if (!w.box.inert && this.shown(w)) {
              try { frame.focus({ preventScroll: true }); } catch { /* ignore */ }
            }
            this.syncSubMaps(w);
            if (!moved) return;
            const cur = this.frameOutput.get(frame);
            if (!cur || cur.gen !== gen) return;
            const finalBox = this.browserBox(w);
            frame.contentWindow?.postMessage({
              dmrunBox: finalBox,
              dmrunBoxCommitted: finalBox,
              dmrunDragEnd: { x: finalBox.x, y: finalBox.y, offsetX, offsetY, fromParentStrip: true },
              generation: cur.gen,
              geometrySequence: cur.geometrySequence,
              geometryRevision: ++cur.geometryRevision,
            }, '*');
          },
        });
        this.activeIframeDrag = drag;
      });
      w.box.append(strip);
      w.dragStrip = strip;
    }
    strip.style.display = '';
    strip.style.left = `${Math.round(w.frame.offsetLeft + zone.x)}px`;
    strip.style.top = `${Math.round(w.frame.offsetTop + zone.y)}px`;
    strip.style.width = `${Math.round(zone.width)}px`;
    strip.style.height = `${Math.round(zone.height)}px`;
  }

  protected setWindowBounds(w: GameWindow, change: Partial<WindowBounds>): void {
    const current = this.floating.getPreferredBounds(w.id);
    if (!current) return;
    const displayed = w.selfManaged && this.floating.getBounds(w.id);
    if (displayed) ({ x: current.x, y: current.y } = displayed);
    this.floating.setBounds(w.id, { ...current, ...change });
  }

  winclone(src: string, id: string): void {
    if (this.skinWindows?.clone(src, id)) return;
    id = id.toLowerCase();
    const def = this.skin?.windows[src] ??
      Object.entries(this.skin?.windows ?? {}).find(([k]) => k.toLowerCase() === src.toLowerCase())?.[1];
    const main = def?.elems.find((e) => e.type?.toUpperCase() === 'MAIN');
    if (!main || this.windows.has(id)) return;
    const w = this.createWindow(id, main.title ?? '', skinWindowOptions(main).titlebar, main, id.startsWith('tgui-window-'), false);
    w.keep = true;
    this.show(w, false);
    const [x, y] = (main.size ?? '').split('x').map(Number);
    if (Number.isFinite(x) && Number.isFinite(y)) this.resizeWindow(w, x, y);
  }

  show(w: GameWindow, visible: boolean): void {
    visible &&= !w.utility;
    if (!visible && this.activeIframeDrag?.windowId === w.id) this.activeIframeDrag.stop(true);
    w.box.classList.toggle('win-utility', !!w.utility);
    this.updateWindowInput(w, visible);
    this.floating.setVisible(w.id, visible);
    if (w.restoreButton) w.restoreButton.hidden = !visible;
    if (w.docked) {
      const fallback = w.docked === 'stat' ? this.verbsEl : this.outEl;
      const dockVisible = visible || [...this.windows.values()].some((other) => other !== w && other.docked === w.docked && this.shown(other));
      const moveFocus = dockVisible && (fallback.contains(this.doc.activeElement) ||
        (w.docked === 'chat' && this.doc.activeElement?.id === 'jump-latest'));
      fallback.style.display = dockVisible ? 'none' : '';
      if (w.docked === 'chat') this.appendChat.resize();
      if (moveFocus) this.focusPanelControl('view');
      if (w.docked === 'stat') {
        const tabs = this.maybeEl('stat-tabs');
        const body = this.maybeEl('stat-body');
        if (tabs) tabs.style.display = dockVisible ? 'none' : '';
        if (body) body.style.display = dockVisible ? 'none' : '';
      }
    }
    w.box.classList.toggle('win-hidden', !visible);
    w.box.style.display = (w.keep || (this.host.native && w.docked)) ? '' : (visible ? '' : 'none');
    if (w.overlay) this.layoutOverlays();
    if (w.docked === 'chat') this.updateCommandBar();
    this.syncSubMaps(w);
    if (visible) {
      this.clearFrameHostSelection(w.frame);
      const state = this.frameOutput.get(w.frame);
      if (state) w.frame.contentWindow?.postMessage({ dmrunSyncSubmaps: true, generation: state.gen }, '*');
      this.focusWindowIfRequested(w);
    }
    this.updateCenterWindowsButton();
  }

  protected updateCommandBar(): void {
    const hasInput = this.skinWindows?.hasVisibleInput() ||
      [...this.windows.values()].some((w) => w.docked === 'chat' && w.providesInput && this.shown(w));
    const moveFocus = hasInput && this.cmdBarEl.contains(this.doc.activeElement);
    this.cmdBarEl.hidden = !!hasInput;
    if (moveFocus) this.focusPanelControl('view');
  }

  protected showDocked(w: GameWindow): void {
    const ready = this.frameOutput.get(w.frame)?.dockReady && (this.visibleControl(w.id) ?? true);
    this.show(w, !!ready);
    if (!this.host.native && ready && w.docked === 'stat') showInitialStatusPanel();
  }

  protected blurWindowFrame(w: GameWindow): void {
    const state = this.frameOutput.get(w.frame);
    if (!state || (!state.ready && !state.dockReady)) return;
    try {
      w.frame.contentWindow?.postMessage(
        { dmrunBlur: true, generation: state.gen },
        '*',
      );
    } catch { /* detached or cross-origin */ }
  }

  protected updateWindowInput(w: GameWindow, visible: boolean): void {
    // Passive popups such as Tooltip must never steal clicks or map hover underneath;
    // empty `about:blank` map-only popups (`winclone("popupwindow", ...)` with no HTML)
    // must keep their iframe inert & non-focusable so keyboard hotkeys are never trapped.
    const disabled = w.disabled ?? skinFlag(this.controlProps(w.id)?.['is-disabled'], w.id === 'tooltip');
    const inert = !!w.utility || (!visible && !w.selfManaged) || disabled;
    const mapOnly = this.isMapOnlyWindow(w);
    if (!visible || inert) {
      this.panelKeys.release(this.frameOutput.get(w.frame));
      this.releaseFrameWalk(w.frame);
      this.blurWindowFrame(w);
    }
    if ((!visible || inert) && w.box.contains(this.doc.activeElement)) {
      (this.doc.activeElement as HTMLElement | null)?.blur?.();
      this.focusMap();
    }
    if (mapOnly && this.doc.activeElement === w.frame) {
      this.blurWindowFrame(w);
      w.frame.blur?.();
      this.focusMap();
    }
    w.box.inert = inert;
    w.box.style.pointerEvents = disabled ? 'none' : '';
    w.box.classList.toggle('win-map-only', mapOnly);
    if (mapOnly) w.box.dataset.mapOnly = '1';
    else delete w.box.dataset.mapOnly;
    w.frame.style.pointerEvents = mapOnly ? 'none' : '';
    w.frame.inert = inert || mapOnly;
    w.frame.tabIndex = visible && !inert && !mapOnly ? 0 : -1;
  }

  protected focusWindowIfRequested(w: GameWindow): void {
    const state = this.frameOutput.get(w.frame);
    // Never auto-focus empty `about:blank` map-only iframes (`!state`).
    if (!state || !w.wantFocus || !this.shown(w) || (!state.ready && !state.dockReady)) return;
    w.wantFocus = false;
    setTimeout(() => {
      if (this.listeners.signal.aborted || this.windows.get(w.id) !== w || !this.shown(w) || w.box.inert || this.isMapOnlyWindow(w)) return;
      if (w.docked) this.host.native ? this.setSidebarCollapsed(false) : revealDockedPanel(w.docked);
      this.clearFrameHostSelection(w.frame);
      this.floating.focus(w.id);
      if (this.doc.activeElement !== w.frame) w.frame.focus({ preventScroll: true });
      const cur = this.frameOutput.get(w.frame);
      if (cur && (cur.ready || cur.dockReady)) {
        w.frame.contentWindow?.postMessage({ dmrunRestoreFocus: true, generation: cur.gen }, '*');
      }
    }, 0);
  }

  shown(w: GameWindow): boolean {
    return !w.utility && !this.floating.isMinimized(w.id) &&
      w.box.style.display !== 'none' && !w.box.classList.contains('win-hidden');
  }

  centerWindow(w: GameWindow): void {
    const stage = this.stageEl.getBoundingClientRect();
    this.floating.recenter(
      w.id,
      stage.width && stage.height ? { x: stage.left, y: stage.top, width: stage.width, height: stage.height } : undefined,
    );
    w.placed = true;
  }

  protected postBox(w: GameWindow): void {
    const state = this.frameOutput.get(w.frame);
    if (!state) return;
    w.frame.contentWindow?.postMessage({
      dmrunBox: this.browserBox(w),
      generation: state.gen,
      geometrySequence: state.geometrySequence,
      geometryRevision: ++state.geometryRevision,
    }, '*');
  }

  protected browserBox(w: GameWindow) {
    return windowBox(w, this.floating.getBounds(w.id), this.floating.getPreferredBounds(w.id), this.floating.viewportTop);
  }

  resizeWindow(w: GameWindow, width: number, height: number): void {
    this.setWindowBounds(w, {
      ...(Number.isFinite(width) && width > 0 && { width: width + (w.chrome?.width ?? 0) }),
      ...(Number.isFinite(height) && height > 0 && { height: height + (w.chrome?.height ?? 0) }),
    });
  }

  protected setBrowserBounds(w: GameWindow, props: Record<string, string>, parent?: string): void {
    const change = browserGeometry(props);
    if (change.width !== undefined) change.width += w.chrome?.width ?? 0;
    if (change.height !== undefined) change.height += w.chrome?.height ?? 0;
    if (change.x !== undefined && change.y !== undefined) {
      const parentId = parent?.toLowerCase() ?? (w.id === 'tooltip' ? 'mapwindow' : undefined);
      if (!w.selfManaged && parentId && (parentId === 'mapwindow' || this.mapControls.has(parentId))) {
        const parentBox = this.windows.get(parentId)?.box ?? this.stageEl;
        const rect = parentBox.getBoundingClientRect();
        if (rect.width > 0 && rect.height > 0) {
          change.x += rect.left;
          change.y += rect.top;
        }
      }
      w.placed = true;
    }
    this.setWindowBounds(w, change);
  }

  winset(control: string, p: Record<string, string>, syncToHost = false): void {
    if (this.host.native && syncToHost && Object.keys(p).length) {
      this.send({ t: 'winset_sync', control, params: encodeWinsetParams(p) });
    }
    if (control === '') {
      const byControl = new Map<string, Record<string, string>>();
      for (const [k, v] of Object.entries(p)) {
        const dot = k.lastIndexOf('.');
        if (dot < 0) continue;
        const [c, prop] = [k.slice(0, dot), k.slice(dot + 1)];
        byControl.set(c, { ...byControl.get(c), [prop]: v });
      }
      for (const [c, props] of byControl) this.winset(c, props, false);
      if (p.command) this.runCommand(p.command);
      return;
    }
    if (this.isMainMap(control) && p['right-click'] !== undefined) {
      this.controlOverrides.set('map', { ...this.controlOverrides.get('map'), 'right-click': p['right-click'] });
    }
    const macros = editSkinMacros(this.macroState, control, p);
    if (macros) {
      if (macros !== this.macroState) {
        this.macroState = macros;
        this.refreshMacros();
      }
      if (p.macro === undefined || !isMacroMainControl(macros, control)) return;
    }
    control = control.toLowerCase();
    const legacyInput = control === 'input' || control === 'inputwindow.input';
    if (!legacyInput && this.skinWindows?.set(control, p)) {
      this.controlOverrides.set(control, { ...this.controlOverrides.get(control), ...p });
      if (isSkinActionPropertyUpdate(p)) this.renderSkinActionButtons();
      return;
    }
    if (legacyInput || control.endsWith('.input')) {
      if (p.command !== undefined) {
        if (p.command.startsWith('!')) {
          this.cmdEl.value = p.command.slice(1);
          this.inputCommand = '';
        } else {
          this.inputCommand = p.command;
        }
      }
      if (p.text !== undefined) this.cmdEl.value = p.text;
      if (p.focus === 'true' || p.focus === '1') {
        this.setSidebarCollapsed(false);
        this.cmdEl.focus({ preventScroll: true });
      } else if (p.focus === 'false' || p.focus === '0') {
        if (this.doc.activeElement === this.cmdEl) {
          this.cmdEl.blur();
          this.focusMap();
        }
      }
      return;
    }
    if (p.type?.toLowerCase() === 'map' || this.subMaps.has(control)) {
      this.subMap(control, p);
      return;
    }
    const id = this.browserControlId(control);
    if (isDetachedParent(p.parent)) {
      const existing = this.windows.get(id);
      if (existing && !existing.docked && !existing.overlay) {
        this.closeWindow(id);
        this.controlOverrides.delete(id);
        this.controlVisible.delete(id);
        return;
      }
    }
    if ((control === 'map' || control.endsWith('.map')) && (p.focus === 'true' || p.focus === '1')) {
      this.focusMap();
      return;
    }
    const leaf = control.split('.').pop() ?? control;
    if (leaf.includes('split') && p.splitter !== undefined) {
      const pct = Number(p.splitter);
      const gameW = this.gameEl.getBoundingClientRect().width || this.win.innerWidth || 1280;
      if (Number.isFinite(pct) && gameW > 0) {
        this.setSidebarWidth(gameW * (1 - pct / 100) - 6);
      }
      this.controlOverrides.set(control, { ...this.controlOverrides.get(control), ...p });
      if (isSkinActionPropertyUpdate(p)) this.renderSkinActionButtons();
      return;
    }
    const props = { ...this.controlProps(id), ...p };
    this.controlOverrides.set(id, { ...this.controlOverrides.get(id), ...p });
    if (id !== leaf && !this.browserControlAliases.has(control) && !this.windows.has(id)) {
      this.controlOverrides.set(leaf, { ...this.controlOverrides.get(leaf), ...p });
    }
    if (p['is-visible'] !== undefined) this.controlVisible.set(id, skinFlag(p['is-visible'], true));
    if (isSkinActionPropertyUpdate(p)) this.renderSkinActionButtons();

    let w = this.windows.get(id);
    if (!w && p.type?.toLowerCase() === 'browser' && props.parent && !isDetachedParent(props.parent) &&
        !this.mapControls.has(id) && !dockedBrowserPanel(id, this.skin)) {
      const framed = skinFlag(props.titlebar, false) && !this.isUtilityBrowser(props, false);
      w = this.createWindow(id, props.title ?? '', framed, props, id.startsWith('tgui-window-'), false);
      w.keep = true;
    }
    if (!w) return;

    const wasShown = this.shown(w);
    const wasUtility = w.utility;
    if (!w.docked && !w.overlay && (p.type || p.size || p.pos || p.titlebar !== undefined)) {
      w.utility = id === 'asset_cache_browser' ||
        this.isUtilityBrowser({ size: w.browseSize ?? '', ...props }, !w.selfManaged && !w.box.classList.contains('framed'));
    }
    if (w.utility !== wasUtility) {
      const state = this.frameOutput.get(w.frame);
      if (state) w.frame.contentWindow?.postMessage({ dmrunUtility: w.utility, generation: state.gen }, '*');
    }

    const options = skinWindowOptions(p);
    if (!w.docked && !w.overlay && !w.utility && p.titlebar !== undefined) {
      this.setWindowTitlebar(w, skinFlag(p.titlebar, false), props);
    }
    if (p['can-resize'] !== undefined || p.can_resize !== undefined) {
      this.floating.setCanResize(w.id, this.isMapOnlyWindow(w) ? true : options.canResize);
    }
    if (p['can-close'] !== undefined) {
      w.canClose = options.canClose;
      if (w.closeButton) w.closeButton.hidden = !options.canClose;
    }
    if (p['can-minimize'] !== undefined) {
      if (w.minimizeButton) w.minimizeButton.hidden = !options.canMinimize;
      this.floating.setCanMinimize(w.id, options.canMinimize);
    }
    if (p['is-disabled'] !== undefined) {
      w.disabled = skinFlag(p['is-disabled'], false);
      this.updateWindowInput(w, this.shown(w));
      if (this.floating.activeId === w.id) this.updateFramelessActions();
    }
    if (p.title !== undefined) this.titleWindow(w, p.title);
    if (p['can-close'] !== undefined || p['can-minimize'] !== undefined) this.updateFramelessActions();
    if (p['on-close'] !== undefined) w.onClose = p['on-close'];
    if (p.size || p.pos) {
      if (w.overlay) this.layoutOverlays();
      else if (!w.docked && (!w.utility || w.selfManaged)) this.setBrowserBounds(w, p, props.parent);
    }
    if (p.focus !== undefined) w.wantFocus = !w.utility && skinFlag(p.focus, false);
    if (w.docked) {
      if (p['is-visible'] !== undefined) this.showDocked(w);
      else this.focusWindowIfRequested(w);
      return;
    }
    if (p['is-visible'] !== undefined || w.utility !== wasUtility) {
      const visible = this.visibleControl(id) ?? (wasUtility ? !!this.frameOutput.get(w.frame) : this.shown(w));
      this.show(w, visible);
      if (visible && !w.utility && !w.placed && !w.overlay) this.centerWindow(w);
      if (!wasShown && visible && !w.docked && !w.overlay && !w.utility && !w.box.inert && !this.isMapOnlyWindow(w) && p.focus === undefined) {
        w.wantFocus = true;
      }
    }
    if (p['is-minimized'] !== undefined) {
      if (options.minimized) this.floating.minimize(w.id);
      else this.floating.restore(w.id);
    }
    this.focusWindowIfRequested(w);
  }

  clientWinset(spec: string): void {
    let i = 0;
    const n = spec.length;
    const skipSep = () => { while (i < n && (spec[i] === ';' || spec[i] === ' ' || spec[i] === '\t')) i++; };
    const readVal = (stopAt: string): string => {
      while (i < n && (spec[i] === ' ' || spec[i] === '\t')) i++;
      if (i < n && spec[i] === '"') {
        i++;
        let out = '';
        while (i < n) {
          const ch = spec[i++];
          if (ch === '\\' && i < n) out += spec[i++];
          else if (ch === '"') break;
          else out += ch;
        }
        return out;
      }
      let out = '';
      while (i < n && !stopAt.includes(spec[i])) out += spec[i++];
      return out.trim();
    };
    const readAssign = (stopAt: string): [string, string, string] | null => {
      skipSep();
      const start = i;
      if (spec.slice(i, i + 5).toLowerCase() === ':map.') i++;
      const lhsStart = i;
      while (i < n && spec[i] !== '=' && !stopAt.includes(spec[i])) i++;
      if (i >= n || spec[i] !== '=') { i = start; return null; }
      const lhs = spec.slice(lhsStart, i).trim();
      i++;
      const val = readVal(stopAt);
      const dot = lhs.lastIndexOf('.');
      if (dot < 0) return null;
      return [lhs.slice(0, dot), lhs.slice(dot + 1).toLowerCase(), val];
    };
    let target = '';
    let properties: Record<string, string> = {};
    const flush = () => {
      if (!target) return;
      this.winset(target, properties, true);
      target = '';
      properties = {};
    };
    const apply = ([control, prop, value]: [string, string, string]) => {
      if (target !== control || Object.hasOwn(properties, prop)) flush();
      target = control;
      properties[prop] = value;
    };
    while (i < n) {
      skipSep();
      if (i >= n) break;
      const first = readAssign('?;:');
      if (!first) break;
      while (i < n && (spec[i] === ' ' || spec[i] === '\t')) i++;
      if (i < n && spec[i] === '?') {
        flush();
        i++;
        const [c, prop, expected] = first;
        const current = this.skinWinget(c, prop) || String(this.winget(c, [prop])[prop] ?? '');
        const expectedValue = /^(?:true|false|0|1)$/i.test(expected) && /^(?:true|false)$/.test(current)
          ? String(skinFlag(expected, false)) : expected;
        const matched = current === expectedValue;
        const applyBranch = (run: boolean, stopChars: string) => {
          while (i < n) {
            while (i < n && (spec[i] === ';' || spec[i] === ' ' || spec[i] === '\t')) i++;
            if (i >= n || (stopChars.includes(spec[i]) && spec.slice(i, i + 5).toLowerCase() !== ':map.')) break;
            if (/^[^\s;=?:"]+\.[^\s;=?:"]+=(?:"(?:\\.|[^"])*"|[^;?:]*)\s*\?/.test(spec.slice(i))) break;
            const assign = readAssign(`${stopChars};`);
            if (!assign) break;
            if (run) apply(assign);
          }
          flush();
        };
        applyBranch(matched, ':');
        if (i < n && spec[i] === ':') {
          i++;
          applyBranch(!matched, '');
        }
      } else {
        apply(first);
      }
    }
    flush();
  }

  skinWinget(control: string, prop: string): string {
    if (this.isMainMap(control) && prop === 'right-click') {
      const value = this.controlOverrides.get('map')?.[prop]
        ?? this.controlDefaults.get(this.mainMapQualifiedId)?.[prop]
        ?? this.controlDefaults.get(this.mainMapId)?.[prop];
      return String(skinFlag(value, false));
    }
    if (!control && prop === 'hwmode') return String(this.mapHardwareMode());
    if (!control && prop === 'dpi') return '1';
    const macroVal = skinMacroProperty(this.macroState, control, prop);
    if (macroVal !== undefined) return macroVal;
    const lower = control.toLowerCase();
    const skinVal = lower === 'input' || lower === 'inputwindow.input' ? undefined : this.skinWindows?.get(control, prop);
    if (skinVal !== undefined) return skinVal;
    const leaf = lower.split('.').pop() ?? '';
    const id = this.browserControlId(control);
    const w = this.windows.get(id);
    const size = (el: Element | null) => {
      const r = el?.getBoundingClientRect();
      return r ? `${Math.round(r.width)}x${Math.round(r.height)}` : '';
    };
    const pos = (el: Element | null) => {
      const r = el?.getBoundingClientRect();
      return r ? `${Math.round(r.left)},${Math.round(r.top)}` : '';
    };
    const known: Record<string, Element | null> = {
      map: this.viewEl,
      mapwindow: this.stageEl,
      mainwindow: this.doc.documentElement,
      split: this.gameEl,
      mainwindow_split: this.gameEl,
      info: this.statPaneEl,
      statwindow: this.statPaneEl,
      output: this.chatPaneEl,
      outputwindow: this.chatPaneEl,
      browseroutput: this.chatPaneEl,
      input: this.cmdEl,
    };
    const el = known[leaf];
    switch (prop) {
      case 'type':
        return (this.controlProps(lower)?.type ?? this.controlProps(id)?.type ?? this.controlProps(leaf)?.type ??
          (this.findWindow(control) ? 'BROWSER' : '')).toUpperCase();
      case 'inner-size':
      case 'outer-size': {
        if (leaf === 'mainwindow') return size(this.doc.documentElement);
        const box = w && this.browserBox(w);
        const outer = w && prop === 'outer-size' && this.floating.getBounds(w.id);
        return outer ? `${Math.round(outer.width)}x${Math.round(outer.height)}` : box ? `${box.width}x${box.height}` : '';
      }
      case 'size':
      case 'pos': {
        if (!w) return prop === 'size' ? size(el) : pos(el);
        const box = this.browserBox(w);
        return prop === 'size' ? `${box.width}x${box.height}` : `${box.x},${box.y}`;
      }
      case 'is-visible':
        return String(w ? this.shown(w) : this.visibleControl(id) ?? this.mapControls.get(id)?.visible ??
          (leaf === 'input' ? !this.cmdBarEl.hidden : !!el));
      case 'is-maximized': return 'true';
      case 'is-minimized': return String(this.floating.isMinimized(this.findWindow(control)?.id ?? control));
      case 'is-fullscreen': return this.fullscreen ? 'true' : 'false';
      case 'zoom': return '0';
      case 'icon-size': return '0';
      case 'zoom-mode': return 'normal';
      case 'focus': return String(this.doc.activeElement === (w?.frame ?? el));
      case 'text':
        return leaf === 'input' ? this.cmdEl.value : (this.controlProps(lower)?.text ?? this.controlProps(leaf)?.text ?? '');
      case 'command':
        return leaf === 'input' ? this.inputCommand : (this.controlProps(lower)?.command ?? this.controlProps(leaf)?.command ?? '');
      case 'splitter': {
        const vw = Math.max(1, this.win.innerWidth || 1280);
        const sw = this.stageEl.getBoundingClientRect().width || this.stageEl.clientWidth;
        return leaf.includes('split') ? String(Math.round((100 * sw) / vw)) : '';
      }
      default:
        return this.controlProps(id)?.[prop] ?? this.controlProps(leaf)?.[prop] ?? '';
    }
  }

  winget(control: string, props: string[]): Record<string, unknown> {
    const out: Record<string, unknown> = {};
    const lower = control.toLowerCase();
    if (lower !== 'input' && lower !== 'inputwindow.input' && this.skinWindows?.has(control)) {
      for (const prop of props) {
        const val = this.skinWindows.get(control, prop) ?? '';
        if (prop === 'pos' || prop === 'size' || prop === 'inner-size' || prop === 'outer-size') {
          const [x, y] = val.split(prop === 'pos' ? ',' : 'x').map(Number);
          if (Number.isFinite(x) && Number.isFinite(y)) out[prop] = { x, y };
        } else if (prop === 'is-visible' || prop === 'is-checked' || prop === 'is-disabled' || prop === 'focus') {
          out[prop] = val === 'true';
        } else {
          out[prop] = val;
        }
      }
      return out;
    }
    const w = this.findWindow(control);
    const box = w && props.some((p) => p === 'pos' || p === 'size') ? this.browserBox(w) : undefined;
    const leaf = lower.split('.').pop() ?? '';
    for (const prop of props) {
      if (leaf === 'map' && (prop === 'size' || prop === 'view-size')) {
        const bounds = (prop === 'view-size' && !this.host.native ? this.viewEl : this.stageEl).getBoundingClientRect();
        out[prop] = { x: Math.round(bounds.width || this.stageEl.clientWidth), y: Math.round(bounds.height || this.stageEl.clientHeight) };
        continue;
      }
      if (prop === '*' && lower.endsWith('.*')) {
        const expanded = skinMacroWildcardProperties(this.macroState, control);
        if (expanded) {
          Object.assign(out, expanded);
          continue;
        }
      }
      const macroVal = skinMacroProperty(this.macroState, control, prop);
      if (macroVal !== undefined) {
        out[prop] = prop === 'is-disabled' ? macroVal === 'true' : macroVal;
        continue;
      }
      if (this.isMainMap(control) && prop === 'right-click') {
        out[prop] = this.skinWinget(control, prop) === 'true';
        continue;
      }
      if (!control && prop === 'hwmode') {
        out[prop] = this.mapHardwareMode();
        continue;
      }
      if (!control && prop === 'dpi') {
        out[prop] = 1;
        continue;
      }
      if (prop === 'inner-size' || prop === 'outer-size') {
        const dims = this.skinWinget(control, prop);
        if (dims) {
          const [x, y] = dims.split('x').map(Number);
          out[prop] = { x, y };
        }
        continue;
      }
      if (prop === 'is-visible') {
        out[prop] = this.skinWinget(control, prop) === 'true';
        continue;
      }
      if (leaf === 'input' && (prop === 'text' || prop === 'command' || prop === 'focus')) {
        const value = this.skinWinget(control, prop);
        out[prop] = prop === 'focus' ? value === 'true' : value;
        continue;
      }
      if (w) {
        if (prop === 'is-minimized') { out[prop] = this.floating.isMinimized(w.id); continue; }
        if (prop === 'focus') { out[prop] = this.doc.activeElement === w.frame; continue; }
        if (prop === 'pos' && box) { out.pos = { x: box.x, y: box.y }; continue; }
        if (prop === 'size' && box) { out.size = { x: box.width, y: box.height }; continue; }
      }
      const fallback = this.controlProps(this.browserControlId(control))?.[prop] ?? this.controlProps(leaf)?.[prop];
      if (fallback !== undefined) {
        out[prop] = (prop === 'is-visible' || prop === 'is-checked' || prop === 'is-disabled')
          ? (fallback === 'true' || fallback === '1')
          : fallback;
      }
    }
    return out;
  }

  windowCall(from: GameWindow, url: string, geometrySequence?: unknown) {
    const rest = url.replace(/^byond:\/\//, '');
    const q = rest.indexOf('?');
    const path = q < 0 ? rest : rest.slice(0, q);
    const query = q < 0 ? '' : rest.slice(q + 1);
    if (path === '') {
      this.send({ t: 'topic', href: `?${query}`, ...(this.host.native && {window:from.id}) });
      return;
    }
    const p = parseParams(query);
    if (path === 'winset') {
      if (p.id === undefined && p.command === undefined) return;
      const { id = '', ...props } = p;
      const state = this.frameOutput.get(from.frame);
      if (state && from.selfManaged && !id && props.command && Object.keys(props).length === 1 &&
          !this.panelKeys.accept(state, props.command,
            this.canSendLine() && this.doc.hasFocus() && this.doc.activeElement === from.frame &&
            !from.frame.inert && !from.box.inert && this.shown(from))) return;
      if (this.activeIframeDrag?.windowId === from.id && this.findWindow(id) === from && props.pos !== undefined) {
        delete props.pos;
        if (!Object.keys(props).length) return;
      }
      if (state && from.selfManaged && this.findWindow(id) === from && typeof geometrySequence === 'number' &&
          Number.isSafeInteger(geometrySequence) && (props.pos || props.size)) {
        if (geometrySequence <= state.geometrySequence) return;
        state.geometrySequence = geometrySequence;
      }
      this.winset(id, props, true);
    } else if (path === 'winget' && p.callback) {
      const control = p.id ?? '', props = (p.property ?? '').split(',');
      const state = this.frameOutput.get(from.frame);
      const generation = state?.gen;
      this.whenWingetReady([control], props, () => {
        if (this.frameOutput.get(from.frame)?.gen !== generation) return;
        const value = this.winget(control, props);
        const geometrySequence = from.selfManaged && this.findWindow(control) === from ? state?.geometrySequence : undefined;
        from.frame.contentWindow?.postMessage({ dmrunCallback: { name: p.callback, value }, generation,
          ...(geometrySequence !== undefined && { geometrySequence }) }, '*');
      });
    }
  }

  closeWindow(id: string, byPlayer = false): void {
    if (this.activeIframeDrag?.windowId === id) this.activeIframeDrag.stop(false);
    const w = this.windows.get(id);
    if (w) {
      this.panelKeys.release(this.frameOutput.get(w.frame));
      this.releaseFrameWalk(w.frame);
      this.blurWindowFrame(w);
    }
    if (byPlayer && w?.onClose) this.send({ t: 'command', text: w.onClose });
    if (w && (w.box.contains(this.doc.activeElement) || w.restoreButton === this.doc.activeElement)) {
      (this.doc.activeElement as HTMLElement | null)?.blur?.();
      this.focusMap();
    }
    if (w?.docked) this.show(w, false);
    this.floating.unregister(id);
    w?.restoreButton?.remove();
    w?.box.remove();
    this.windows.delete(id);
    for (const [mapId, m] of this.subMaps) {
      if (m.parent === id) {
        m.canvas.remove();
        this.subMaps.delete(mapId);
        this.subMapBg.delete(mapId);
      }
    }
    this.updateCenterWindowsButton();
  }

  protected syncSubMaps(w: GameWindow): void {
    const ox = w.frame.offsetLeft;
    const oy = w.frame.offsetTop;
    const mapOnly = this.isMapOnlyWindow(w);
    const bounds = mapOnly ? this.floating.getBounds(w.id) : undefined;
    const frameW = bounds ? Math.max(0, Math.round(bounds.width - (w.chrome?.width ?? 0))) : Math.max(0, Math.round(parseFloat(w.frame.style.width) || 0));
    const frameH = bounds ? Math.max(0, Math.round(bounds.height - (w.chrome?.height ?? 0))) : Math.max(0, Math.round(parseFloat(w.frame.style.height) || 0));
    let resized = false;
    for (const m of this.subMaps.values()) {
      if (m.parent !== w.id) continue;
      if (m.canvas.parentElement !== w.box) w.box.append(m.canvas);
      const cssW = mapOnly && frameW > 0 ? frameW : Math.max(0, Math.round(m.size[0]));
      const cssH = mapOnly && frameH > 0 ? frameH : Math.max(0, Math.round(m.size[1]));
      const left = mapOnly ? ox : ox + m.pos[0];
      const top = mapOnly ? oy : oy + m.pos[1];
      Object.assign(m.canvas.style, {
        left: `${Math.round(left)}px`,
        top: `${Math.round(top)}px`,
        width: `${cssW}px`,
        height: `${cssH}px`,
        clipPath: !mapOnly && m.clip ? `inset(${Math.round(m.clip[0])}px ${Math.round(m.clip[1])}px ${Math.round(m.clip[2])}px ${Math.round(m.clip[3])}px)` : '',
      });
      const width = Math.max(1, cssW);
      const height = Math.max(1, cssH);
      if (m.canvas.width !== width) { m.canvas.width = width; resized = true; }
      if (m.canvas.height !== height) { m.canvas.height = height; resized = true; }
      m.canvas.hidden = !!m.hidden || cssW <= 0 || cssH <= 0;
    }
    if (resized) this.scheduleSubmapDraw();
  }

  protected applySubMapSync(from: GameWindow, sync: SubMapSyncPayload): void {
    const m = this.subMaps.get(sync.id.toLowerCase());
    if (!m || m.parent !== from.id) return;
    m.pos = [sync.pos[0], sync.pos[1]];
    m.size = [sync.size[0], sync.size[1]];
    m.clip = Array.isArray(sync.clip) && sync.clip.length >= 4
      ? [sync.clip[0], sync.clip[1], sync.clip[2], sync.clip[3]]
      : undefined;
    if (sync.visible !== undefined) m.hidden = !sync.visible;
    this.syncSubMaps(from);
    this.scheduleSubmapDraw();
  }

  subMap(id: string, p: Record<string, string>): void {
    const key = id.toLowerCase();
    let m = this.subMaps.get(key);
    if (isDetachedParent(p.parent)) {
      m?.canvas.remove();
      this.subMaps.delete(key);
      this.subMapBg.delete(key);
      return;
    }
    const parent = p.parent ? this.browserControlId(p.parent) : m?.parent;
    const w = parent ? this.windows.get(parent) : undefined;
    if (!parent || !w) return;
    if (!m) {
      const canvas = this.doc.createElement('canvas');
      canvas.className = 'submap';
      canvas.dataset.mapId = key;
      m = { parent, canvas, pos: [0, 0], size: [0, 0] };
      this.subMaps.set(key, m);
    }
    m.parent = parent;
    if (p.pos) {
      const [x, y] = p.pos.split(',').map(Number);
      if (Number.isFinite(x) && Number.isFinite(y)) {
        m.pos = [x, y];
        m.clip = undefined;
      }
    }
    if (p.size) {
      const [x, y] = p.size.split('x').map(Number);
      if (Number.isFinite(x) && Number.isFinite(y)) {
        m.size = [x, y];
        m.clip = undefined;
      }
    }
    if (p['is-visible'] !== undefined) m.hidden = p['is-visible'] === 'false';
    if (p['background-color'] !== undefined) {
      m.background = sanitizeSubmapColor(p['background-color']);
      this.subMapBg.set(key, m.background);
    }
    if (this.isMapOnlyWindow(w) && !w.docked && !w.overlay && !w.selfManaged) {
      this.floating.setCanResize(w.id, true);
    }
    this.syncSubMaps(w);
    this.updateWindowInput(w, this.shown(w));
    this.scheduleSubmapDraw();
  }

  drawSubMaps(now = performance.now(), animationChanged = false): boolean {
    const assets = assetRevision();
    let needMoreFrames = false;

    for (const [id, m] of this.subMaps) {
      if (m.canvas.hidden) continue;
      const batch = this.subBatches.get(id);
      const rawOps = batch?.ops ?? this.subOps.get(id);
      const { width, height } = m.canvas;
      const bg = this.subMapBackground(id);
      const last = this.subFrames.get(m);
      if (!animationChanged && last && !last.indices && last.ops === rawOps && last.assets === assets && last.width === width && last.height === height && last.bg === bg) {
        continue;
      }
      if (!rawOps?.length) {
        this.subFrames.delete(m);
        const ctx = m.canvas.getContext('2d');
        if (!ctx) continue;
        ctx.setTransform?.(1, 0, 0, 1, 0, 0);
        ctx.globalAlpha = 1;
        ctx.globalCompositeOperation = 'source-over';
        if (typeof ctx.fillRect === 'function') {
          ctx.fillStyle = bg;
          ctx.fillRect(0, 0, width, height);
        } else {
          ctx.clearRect(0, 0, width, height);
        }
        this.subFrames.set(m, { ops: rawOps, assets, width, height, bg });
        continue;
      }

      const tile = batch?.iconSize || TILE;
      let stable = true;
      let hasAnimated = false;
      let order = this.subOrders.get(rawOps);
      if (!order) {
        const presentAnchors = new Map(rawOps.filter((op) => op.groupAnchor).map((op) => [op.group!, op]));
        const groupVisible = (gid: number | undefined): boolean => {
          while (gid !== undefined) {
            const anchor = presentAnchors.get(gid);
            if (!anchor) return false;
            gid = anchor.parentGroup;
          }
          return true;
        };
        const visibleOps = rawOps.filter((op) => op.group === undefined || groupVisible(op.group));
        const ops = visibleOps.some((op) => op.group !== undefined)
          ? orderGroupedDrawOps(visibleOps, (roots) => sortDrawOps(roots), (op) => op.seq)
          : sortDrawOps(visibleOps);
        order = { ops, subAnchors: presentAnchors };
        this.subOrders.set(rawOps, order);
      }

      const { ops, subAnchors } = order;
      const frames: { op: DrawOp; ic: LoadedIcon; sx: number; sy: number; x: number; y: number }[] = [];
      const frameIndices: number[] = [];
      let [x0, y0, x1, y1] = [Infinity, Infinity, -Infinity, -Infinity];
      let [fx0, fy0, fx1, fy1] = [Infinity, Infinity, -Infinity, -Infinity];
      for (const op of ops) {
        if (op.filters?.length) stable = false;
        if (op.groupAnchor) continue;
        if (op.clip && (op.clip.w <= 0 || op.clip.h <= 0)) continue;
        let w = 0;
        let h = 0;
        if (!op.particleSurface) {
          const ic = icon(op.icon);
          if (!ic) {
            if (op.icon && !failedIcon(op.icon)) {
              stable = false;
              needMoreFrames = true;
            }
            continue;
          }
          const st = ic.meta.states[op.state] ?? ic.meta.states[''];
          if (!st) continue;
          if (st.f > 1) {
            hasAnimated = true;
            needMoreFrames = true;
          }
          const idx = opFrameIndex(st, op, now, true, !op.screen && this.submapMoving(op.id,now));
          frameIndices.push(idx);
          const { cols } = ic.meta;
          ({ w, h } = ic.meta);
          const x = (op.abs?.[0] ?? op.tx * tile) + op.px;
          const y = (op.abs?.[1] ?? op.ty * tile) + op.py;
          frames.push({ op, ic, sx: (idx % cols) * w, sy: Math.floor(idx / cols) * h, x, y });
          fx0 = Math.min(fx0, Math.floor(x / tile) * tile);
          fy0 = Math.min(fy0, Math.floor(y / tile) * tile);
          fx1 = Math.max(fx1, Math.ceil((x + w) / tile) * tile);
          fy1 = Math.max(fy1, Math.ceil((y + h) / tile) * tile);
        }
        // Fit strictly to tile-grid / screen_loc base rects (ignoring child movable pixel_x/pixel_y
        // and oversized sprite overhang); fall back to full sprite bounds only if no base rect exists.
        const fit = subMapFitBox(op, w, h, tile);
        if (!fit) continue;
        const [bx, by, fitW, fitH] = fit;
        x0 = Math.min(x0, Math.floor(bx / tile) * tile);
        y0 = Math.min(y0, Math.floor(by / tile) * tile);
        x1 = Math.max(x1, Math.ceil((bx + fitW) / tile) * tile);
        y1 = Math.max(y1, Math.ceil((by + fitH) / tile) * tile);
      }
      if (!(x1 > x0 && y1 > y0)) [x0, y0, x1, y1] = [fx0, fy0, fx1, fy1];
      if (!animationChanged && stable && last && last.ops === rawOps && last.assets === assets
          && last.width === width && last.height === height && last.bg === bg
          && last.indices && last.indices.length === frameIndices.length) {
        let same = true;
        for (let i = 0; i < frameIndices.length; i++) {
          if (frameIndices[i] !== last.indices[i]) { same = false; break; }
        }
        if (same) continue;
      }
      this.subFrames.delete(m);
      const ctx = m.canvas.getContext('2d');
      if (!ctx) continue;
      ctx.setTransform?.(1, 0, 0, 1, 0, 0);
      ctx.globalAlpha = 1;
      ctx.globalCompositeOperation = 'source-over';
      if (typeof ctx.fillRect === 'function') {
        ctx.fillStyle = bg;
        ctx.fillRect(0, 0, width, height);
      } else {
        ctx.clearRect(0, 0, width, height);
      }
      if (stable) this.subFrames.set(m, { ops: rawOps, assets, width, height, bg, indices: hasAnimated ? frameIndices : undefined });
      if (!frames.length || !(x1 > x0 && y1 > y0)) continue;

      const scale = Math.min(width / (x1 - x0), height / (y1 - y0));
      const ox = (width - (x1 - x0) * scale) / 2;
      const oy = (height - (y1 - y0) * scale) / 2;
      ctx.imageSmoothingEnabled = false;
      ctx.setTransform(scale, 0, 0, scale, ox, oy);
      ctx.save();
      ctx.beginPath();
      ctx.rect(0, 0, x1 - x0, y1 - y0);
      ctx.clip();
      try {
        if (this.paintSubmap) {
          this.paintSubmap(ctx, ops, frames, subAnchors, x0, y1);
          continue;
        }
        const frameOf = new Map(frames.map((f) => [f.op, f]));

        for (let index = 0; index < ops.length;) {
          const op = ops[index];
          if (op.groupAnchor && op.group !== undefined) {
            const end = this.groupRunEnd(ops, index, subAnchors);
            if (!op.target?.startsWith('*')) {
              this.drawSubmapGroup(ctx, op, ops.slice(index + 1, end), frameOf, x0, y1, tile);
            }
            index = end;
            continue;
          }
          index++;
          if (op.group !== undefined) continue;
          const frame = frameOf.get(op);
          if (frame) {
            drawSubmapFrame(ctx, frame, x0, y1, (_target, image, sw, sh, dx, dy) => {
              let c = this.submapScratchCanvas;
              if (!c) {
                c = this.doc.createElement('canvas');
                this.submapScratchCanvas = c;
                this.submapScratchCtx = c.getContext('2d');
              }
              const cctx = this.submapScratchCtx;
              if (!cctx) return null;
              if (c.width !== sw) c.width = sw;
              if (c.height !== sh) c.height = sh;
              cctx.clearRect(0, 0, sw, sh);
              cctx.drawImage(image, 0, 0, sw, sh);
              return { canvas: c, x: dx, y: dy };
            });
          }
        }
      } finally {
        ctx.restore();
        ctx.globalAlpha = 1;
        ctx.globalCompositeOperation = 'source-over';
        ctx.setTransform?.(1, 0, 0, 1, 0, 0);
      }
    }

    return needMoreFrames;
  }

  renderStatPanels(panels: { name: string; lines: [string, string, number?][] }[], active: string | null): void {
    let tabs = this.maybeEl('stat-tabs');
    let body = this.maybeEl('stat-body');
    if (!tabs || !body) {
      tabs = this.doc.createElement('div');
      tabs.id = 'stat-tabs';
      const strip = tabs;
      strip.addEventListener('wheel', event => {
        if (event.ctrlKey || event.shiftKey || event.deltaX || !event.deltaY) return;
        if (strip.scrollWidth <= strip.clientWidth) return;
        event.preventDefault();
        strip.scrollLeft += event.deltaY * (event.deltaMode === 0 ? 1 : 32);
      }, { passive: false });
      body = this.doc.createElement('div');
      body.id = 'stat-body';
      this.statPaneEl.prepend(body);
      this.statPaneEl.prepend(tabs);
    }
    const statDockVisible = [...this.windows.values()].some((w) => w.docked === 'stat' && this.shown(w));
    tabs.style.display = statDockVisible ? 'none' : '';
    body.style.display = statDockVisible ? 'none' : '';

    if (!panels.some(panel => panel.name === this.statTab)) this.statTab = null;
    const current = panels.find(panel => panel.name === (this.statTab ?? active)) ?? panels[0];
    // Status snapshots arrive during play. Keep surviving controls in the DOM
    // so refreshes never steal keyboard focus or reset the horizontal scroll.
    panels.forEach((panel, index) => {
      let button = tabs.children[index] as HTMLButtonElement | undefined;
      if (!button) {
        button = this.doc.createElement('button');
        button.type = 'button';
        button.setAttribute('aria-controls', 'stat-body');
        button.onkeydown = (e) => {
          if (isCompositionKey(e) || e.ctrlKey || e.metaKey || e.altKey) return;
          const count = tabs.childElementCount;
          const next = e.key === 'Home' ? 0 : e.key === 'End' ? count - 1
            : e.key === 'ArrowLeft' ? (index + count - 1) % count
            : e.key === 'ArrowRight' ? (index + 1) % count : null;
          if (next === null) return;
          e.preventDefault();
          (tabs.children[next] as HTMLButtonElement).focus();
        };
        tabs.append(button);
      }
      if (button.textContent !== panel.name) button.textContent = button.title = panel.name;
      const pressed = String(panel === current);
      if (button.getAttribute('aria-pressed') !== pressed) {
        button.classList.toggle('on', panel === current);
        button.setAttribute('aria-pressed', pressed);
      }
      button.onclick = () => {
        this.statTab = panel.name;
        this.send({ t: 'statpanel', name: panel.name });
        this.renderStatPanels(panels, panel.name);
      };
    });
    while (tabs.childElementCount > panels.length) tabs.lastElementChild!.remove();
    const lines = current?.lines ?? [];
    lines.forEach(([label, value, id], index) => {
      let row = body.children[index];
      if (!row) {
        row = this.doc.createElement('div');
        row.className = 'stat-line';
        row.append(this.doc.createElement('span'));
        body.append(row);
      }
      const name = row.children[0];
      if (name.textContent !== label) name.textContent = label;
      // Never reuse a focused action for a different target at the same index.
      const target = typeof id === 'number' && id ? id : null;
      let field = row.children[1] as HTMLElement | undefined;
      if (!field || (field.dataset.statId ?? '') !== String(target ?? '')) {
        field?.remove();
        field = this.doc.createElement(target === null ? 'span' : 'a');
        if (target !== null) {
          field.dataset.statId = String(target);
          field.dataset.shellControl = '';
          field.tabIndex = 0;
          field.setAttribute('role', 'button');
          field.onclick = () => this.send({ t: 'stat_click', id: target });
          field.onkeydown = (e) => {
            if (isCompositionKey(e) || (e.key !== 'Enter' && e.key !== ' ')) return;
            e.preventDefault();
            if (!e.repeat) (e.currentTarget as HTMLElement).click();
          };
        }
        row.append(field);
      }
      if (field.textContent !== value) field.textContent = value;
    });
    while (body.childElementCount > lines.length) body.lastElementChild!.remove();
  }

  prompt(m: Extract<ServerMsg, { t: 'prompt' }>): void {
    const back = this.doc.createElement('div');
    back.className = 'modal';
    const box = this.doc.createElement('div');
    box.className = 'modal-box';
    const title = this.doc.createElement('div');
    title.className = 'muted';
    title.textContent = m.title;
    const messageEl = this.doc.createElement('p');
    messageEl.textContent = m.message;
    box.append(title, messageEl);

    const answer = (value: string | null) => {
      if (!back.classList.contains('modal')) return;
      back.className = 'modal-closing';
      const active = this.doc.activeElement as HTMLElement | null;
      if (active && back.contains(active)) {
        active.blur?.();
      }
      if (this.animatePrompts) {
        back.inert = true;
        setTimeout(() => back.remove(), 120);
      } else back.remove();
      this.send({ t: 'prompt_reply', id: m.id, value });
      if (!this.doc.querySelector('.modal')) this.focusMap();
      this.refreshInputMode();
    };

    const actions = this.doc.createElement('div');
    actions.className = 'modal-buttons modal-actions';
    let initialFocus: HTMLElement | undefined;

    if (m.kind === 'list' && m.choices.length > 20) {
      const list = buildPromptList(m, answer);
      box.append(...list.controls);
      actions.append(list.confirm);
      initialFocus = list.select;
    } else if (m.kind === 'alert' || m.kind === 'list') {
      const row = this.doc.createElement('div');
      row.className = 'modal-buttons modal-choices';
      m.choices.forEach((choice, i) => {
        const b = this.doc.createElement('button');
        b.type = 'button';
        b.textContent = m.labels?.[i] ?? choice;
        b.onclick = () => answer(choice);
        row.append(b);
      });
      box.append(row);
      initialFocus = row.querySelector('button') ?? undefined;
    } else {
      const input = this.doc.createElement(m.kind === 'message' ? 'textarea' : 'input');
      if (m.kind === 'num') input.setAttribute('type', 'number');
      input.value = m.default ?? '';
      const ok = this.doc.createElement('button');
      ok.type = 'button';
      translatedText(ok, 'confirm');
      ok.onclick = () => answer(input.value);
      const composing = compositionGuard(input);
      input.addEventListener('keydown', (e) => {
        if (!composing(e as KeyboardEvent) && (e as KeyboardEvent).key === 'Enter' && m.kind !== 'message') {
          answer(input.value);
        }
      });
      box.append(input);
      actions.append(ok);
      initialFocus = input;
    }

    if (m.cancelable) {
      const cancel = this.doc.createElement('button');
      cancel.type = 'button';
      translatedText(cancel, 'promptCancel');
      cancel.onclick = () => answer(null);
      actions.append(cancel);
    }
    if (actions.childElementCount) box.append(actions);
    box.setAttribute('role', 'dialog');
    box.setAttribute('aria-modal', 'true');
    if (m.title || m.message) box.setAttribute('aria-label', m.title || m.message);

    box.addEventListener('keydown', (e) => {
      if (isCompositionKey(e)) return;
      if (e.key === 'Escape' && m.cancelable) {
        e.preventDefault();
        answer(null);
        return;
      }
      if (e.key !== 'Tab') return;
      const controls = Array.from(box.querySelectorAll<HTMLButtonElement | HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement>('button, input, textarea, select'))
        .filter((c) => !c.disabled);
      const first = controls[0];
      const last = controls.at(-1);
      if (!first || !last) return;
      if (this.doc.activeElement === (e.shiftKey ? first : last)) {
        e.preventDefault();
        (e.shiftKey ? last : first).focus();
      }
    });

    back.append(box);
    this.doc.body.append(back);
    this.setStageFocus(false);
    this.refreshInputMode();
    if (m.kind === 'alert' || m.kind === 'list') initialFocus?.focus();
    else setTimeout(() => { if (back.matches('.modal') && back.isConnected) initialFocus?.focus(); }, 0);
  }

  async renderIcon(app: App): Promise<string> {
    const ops: DrawOp[] = [];
    flatten([0, 0, 0, 3, '', app] as Atom, ops, { n: 0 }, [0, 0]);
    ops.sort((a, b) => a.layer - b.layer || a.seq - b.seq);
    for (let i = 0; i < 100 && ops.some((op) => op.icon && !icons.get(op.icon) && !failedIcon(op.icon)); i++) {
      for (const op of ops) icon(op.icon);
      await new Promise((r) => setTimeout(r, 50));
    }
    const frames: { op: DrawOp; ic: LoadedIcon; sx: number; sy: number }[] = [];
    let [x0, y0, x1, y1] = [Infinity, Infinity, -Infinity, -Infinity];
    for (const op of ops) {
      if (op.groupAnchor) continue;
      const ic = icon(op.icon);
      const st = ic && (ic.meta.states[op.state] ?? ic.meta.states['']);
      if (!ic || !st) continue;
      const idx = frameIndex(st, op.dir, 0);
      const { w, h, cols } = ic.meta;
      frames.push({ op, ic, sx: (idx % cols) * w, sy: Math.floor(idx / cols) * h });
      x0 = Math.min(x0, op.px);
      y0 = Math.min(y0, op.py);
      x1 = Math.max(x1, op.px + w);
      y1 = Math.max(y1, op.py + h);
    }
    const canvas = this.doc.createElement('canvas');
    canvas.width = Math.max(1, frames.length ? x1 - x0 : TILE);
    canvas.height = Math.max(1, frames.length ? y1 - y0 : TILE);
    const ctx = canvas.getContext('2d');
    if (ctx) {
      for (const { op, ic, sx, sy } of frames) {
        const { w, h } = ic.meta;
        ctx.globalAlpha = op.alpha;
        ctx.globalCompositeOperation = blendMode(op.blend);
        withTransform(ctx, op.transform, op.px - x0, y1 - op.py - h, w, h, (tx, ty) => {
          if (op.colors.length) ctx.drawImage(tint(ic.img, sx, sy, w, h, op.colors), tx, ty);
          else ctx.drawImage(ic.img, sx, sy, w, h, tx, ty, w, h);
        });
      }
    }
    try {
      return canvas.toDataURL('image/png');
    } catch {
      return 'data:image/png;base64,';
    }
  }

  protected upgradeWindowToOverlay(w: GameWindow, control: MapControl): void {
    this.panelKeys.release(this.frameOutput.get(w.frame));
    this.releaseFrameWalk(w.frame);
    this.floating.unregister(w.id);
    w.restoreButton?.remove();
    w.restoreButton = undefined;
    w.box.querySelector('.win-bar')?.remove();
    w.box.className = 'overlay';
    w.box.style.display = '';
    w.frame.style.width = '';
    w.frame.style.height = '';
    w.overlay = control;
    w.selfManaged = false;
    w.keep = true;
    this.overlaysEl.append(w.box);
    this.layoutOverlays();
    this.show(w, this.visibleControl(w.id) ?? control.visible);
  }

  protected isMapOnlyWindow(w: GameWindow): boolean {
    if (!this.host.native) return !this.frameOutput.has(w.frame) && [...this.subMaps.values()].some(m => m.parent === w.id);
    return !w.docked && !w.overlay && !this.frameOutput.has(w.frame) &&
      !w.frame.hasAttribute('srcdoc') && !w.frame.hasAttribute('src');
  }

  renderVerbs(list: string[]): void {
    this.verbs = list;
    if (!this.host.native) { showCommands(list); return; }
    showCommands(list, this.verbsEl, verb => {
      if (this.cmdBarEl.hidden || this.verbsEl.style.display === 'none' ||
          this.mode !== 'ingame' || this.doc.querySelector(BLOCKING_SELECTOR)) return;
      this.cmdEl.value = verb + ' ';
      this.historyCursor = this.chatHistory.length;
      this.chatDraft = '';
      if (this.sideEl.classList.contains('collapsed')) this.setSidebarCollapsed(false);
      this.focusPanelControl('cmd');
    });
  }

  protected handleMeasure(m: Extract<ServerMsg, { t: 'measure' }>): void {
    const box = this.doc.createElement('div');
    box.className = 'mt';
    box.style.cssText = `visibility:hidden;left:-10000px;top:0;width:${m.width ? `${m.width}px` : 'max-content'};`;
    const inner = this.doc.createElement('div');
    inner.setAttribute('style', safeStyle(m.style));
    inner.append(this.sanitizeOutput(m.text));
    box.append(inner);
    this.maptextEl.append(box);
    void Promise.all([this.skinFontsReady, decodeInlineImages(box)]).finally(() => {
      const rect = box.getBoundingClientRect();
      const width = Math.round(box.offsetWidth || rect.width);
      const height = Math.round(box.offsetHeight || rect.height);
      box.remove();
      this.host.measure(m.id, width, height);
    });
  }

  protected el<T extends HTMLElement = HTMLElement>(id: string): T {
    const node = this.doc.getElementById(id);
    if (!node) throw new Error(`NativeShell missing required element #${id}`);
    return node as T;
  }

  protected maybeEl<T extends HTMLElement = HTMLElement>(id: string): T | null {
    return this.doc.getElementById(id) as T | null;
  }

  protected groupRunEnd(ops: readonly DrawOp[], anchorIndex: number, anchors: ReadonlyMap<number, DrawOp>): number {
    const rootId = ops[anchorIndex].group!;
    const belongs = (groupId: number | undefined): boolean => {
      let cur = groupId;
      while (cur !== undefined) {
        if (cur === rootId) return true;
        cur = anchors.get(cur)?.parentGroup;
      }
      return false;
    };
    let end = anchorIndex + 1;
    while (end < ops.length && belongs(ops[end].group)) end++;
    return end;
  }

  protected drawSubmapGroup(
    ctx: CanvasRenderingContext2D,
    anchor: DrawOp,
    members: readonly DrawOp[],
    frameOf: ReadonlyMap<DrawOp, { op: DrawOp; ic: LoadedIcon; sx: number; sy: number; x: number; y: number }>,
    x0: number,
    y1: number,
    tile: number,
  ): void {
    const items: { op: DrawOp; image: CanvasImageSource; x: number; y: number; w: number; h: number }[] = [];
    let [left, top, right, bottom] = [Infinity, Infinity, -Infinity, -Infinity];
    for (const member of members) {
      if (member.groupAnchor) continue;
      const f = frameOf.get(member);
      if (!f) continue;
      const { w, h } = f.ic.meta;
      const image = tint(f.ic.img, f.sx, f.sy, w, h, member.colors);
      const x = (member.abs?.[0] ?? member.tx * tile) + member.px - x0;
      const y = y1 - ((member.abs?.[1] ?? member.ty * tile) + member.py) - h;
      items.push({ op: member, image, x, y, w, h });
      left = Math.min(left, Math.floor(x));
      top = Math.min(top, Math.floor(y));
      right = Math.max(right, Math.ceil(x + w));
      bottom = Math.max(bottom, Math.ceil(y + h));
    }
    if (!items.length || !(right > left && bottom > top)) return;
    const cw = right - left;
    const ch = bottom - top;
    const surface = this.doc.createElement('canvas');
    surface.width = cw;
    surface.height = ch;
    const sctx = surface.getContext('2d', { willReadFrequently: true });
    if (!sctx) return;
    for (const item of items) {
      withSurfaceClip(sctx, submapClip(item.op, x0 + left, y1 - top), () => {
        sctx.globalAlpha = item.op.alpha;
        sctx.globalCompositeOperation = blendMode(item.op.blend);
        withTransform(sctx, item.op.transform, item.x - left, item.y - top, item.w, item.h, (dx, dy) => {
          sctx.drawImage(item.image, dx, dy, item.w, item.h);
        });
      });
    }
    sctx.globalAlpha = 1;
    sctx.globalCompositeOperation = 'source-over';
    if (anchor.colors.length) {
      const data = sctx.getImageData(0, 0, cw, ch);
      applyAppearanceColors(data.data, anchor.colors);
      sctx.putImageData(data, 0, 0);
    }
    ctx.globalAlpha = anchor.alpha;
    ctx.globalCompositeOperation = blendMode(anchor.blend);
    withTransform(ctx, anchor.transform, left, top, cw, ch, (dx, dy) => {
      ctx.drawImage(surface, dx, dy, cw, ch);
    });
    ctx.globalAlpha = 1;
    ctx.globalCompositeOperation = 'source-over';
  }

  protected subMapBackground(id: string): string {
    return this.subMapBg.get(id) ?? sanitizeSubmapColor(this.controlProps(id)?.['background-color']);
  }

}
