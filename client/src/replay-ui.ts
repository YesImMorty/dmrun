import {
  classifyReplayChatCategory,
  classifyReplayMobs,
  deriveReplayLocations,
  parseReplayCoordQuery,
  REPLAY_CHAT_CATEGORIES,
  REPLAY_LIGHTING_MODES,
  resolveChatMobCoords,
  speeds,
  type ReplayChatCategory,
  type ReplayCommand,
  type ReplayLightingMode,
  type ReplayLocation,
  type ReplayState,
} from './replay-player.js';
import type { ReplayChatItem, ReplayMob, ReplayZLevelMeta } from './replay-format.js';
import {
  decodeBase64Grid,
  formatZLevelLabel,
  hitTestReplayMinimap,
  inferReplayZLevels,
  isSpaceAreaName,
  renderReplayMinimap,
  type ReplayMinimapHighlight,
} from './replay-minimap.js';
import type { Locale } from './i18n-locales.js';
import { detectDocumentLocale, formatReplayBytes, replayMarkerLabel, replayText } from './replay-i18n.js';
import { formatTickTime, type ExportProgress } from './replay-export.js';

type PickerTab = 'all' | 'players' | 'locations' | 'mobs';

export interface ReplayExportFormat {
  id: string;
  label: string;
  ext?: string;
}

export interface ReplayExportHooks {
  rate: number;
  roundId?: string | number;
  formats?: ReplayExportFormat[];
  videoFormatLabel?: string | null;
  initialOpen?: boolean;
  openDir?: () => void;
  exportVideo: (opts: {
    startTick: number;
    endTick: number;
    speed: number;
    fps: number;
    bitrateMbps: number;
    watermark: boolean;
    formatId?: string;
    onProgress: (p: ExportProgress) => void;
    signal: AbortSignal;
  }) => Promise<{ filename: string; size: number }>;
  exportDmrec: (opts: {
    startTick: number;
    endTick: number;
    onProgress: (p: ExportProgress) => void;
    signal: AbortSignal;
  }) => Promise<{ filename: string; size: number }>;
}

export interface ReplayDockedPanels {
  statContainer?: HTMLElement | null;
  chatContainer?: HTMLElement | null;
  toggleSidebar?: () => void;
  isSidebarCollapsed?: () => boolean;
}

export function replayHUD(
  doc:Document,
  control:(c:ReplayCommand)=>void,
  initialLocale?:Locale,
  exportHooks?:ReplayExportHooks,
  dockedPanels?:ReplayDockedPanels,
) {
  let locale: Locale = detectDocumentLocale(doc, initialLocale);
  const tr = (key: Parameters<typeof replayText>[1], vars?: Record<string, string | number>) => replayText(locale, key, vars);
  const dockStatEl = dockedPanels?.statContainer ?? null;
  const dockChatEl = dockedPanels?.chatContainer ?? null;
  const isDocked = !!(dockStatEl || dockChatEl);
  if (isDocked && doc.body) {
    doc.body.dataset.replayMode = 'true';
  }

  const root = doc.createElement('section');
  root.id='replay-hud';
  root.setAttribute('aria-label', tr('hudAria'));
  root.dataset.shellControl='';
  const style=doc.createElement('style');
  style.textContent=`
#replay-hud{position:fixed;z-index:2147483600;bottom:14px;left:50%;transform:translateX(-50%);width:fit-content;max-width:min(96vw,1080px);min-width:min(90vw,360px);box-sizing:border-box;padding:8px 12px 10px;border:1px solid #eab77852;border-radius:14px;background:rgb(11 14 20 / .92);color:#f6f0e5;color-scheme:dark;font:13px/1.45 system-ui;box-shadow:0 12px 40px #0008;pointer-events:auto;user-select:none}
#replay-hud.dragging{opacity:.92;cursor:grabbing}
#replay-hud.collapsed{min-width:0;padding:4px 8px;border-radius:999px;background:#101720cc;opacity:.76;transition:opacity .15s}
#replay-hud.collapsed:hover{opacity:1}
#replay-hud.collapsed .hud-body,#replay-hud.collapsed .drawer{display:none!important}
#replay-hud:not(.collapsed) .mini-pill{display:none!important}
#replay-hud .mini-pill{display:flex;align-items:center;gap:6px;white-space:nowrap}
#replay-hud .mini-pill output{font-size:12px;margin-right:2px;opacity:.9}
#replay-hud .bar{display:flex;gap:5px;align-items:center;flex-wrap:wrap}
#replay-hud .bar button.play-btn{min-width:54px;text-align:center}
#replay-hud :is(button,select){font:inherit;color:#f6f0e5;background-color:#27323f;border:1px solid #ffffff24;border-radius:16px;padding:4px 9px;cursor:pointer;max-width:190px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
#replay-hud select{color-scheme:dark;appearance:none;-webkit-appearance:none;background-color:#27323f;color:#f6f0e5;padding-right:24px;background-image:url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='10' height='6' viewBox='0 0 10 6'%3E%3Cpath fill='%23e2e8f0' d='M1 1l4 4 4-4'/%3E%3C/svg%3E");background-repeat:no-repeat;background-position:right 8px center;background-size:10px 6px}
#replay-hud select:hover,#replay-hud select:focus-visible{border-color:#eab77899;background-color:#2f3c4c}
#replay-hud select option{background-color:#161e29;color:#f6f0e5}
#replay-hud select.z-select{max-width:240px}
#replay-hud select.speed-select{max-width:86px;padding:4px 22px 4px 8px}
#replay-hud button:hover,#replay-hud button[aria-pressed=true]{background:#ffcd89;color:#201611}
#replay-hud button.lighting-btn[data-lighting=nightvision]{background:#1b3554;border-color:#5cf2ff66;color:#d6f5ff}
#replay-hud button.lighting-btn[data-lighting=nightvision]:hover{background:#5cf2ff;color:#081624}
#replay-hud button.lighting-btn[data-lighting=fullbright]{background:#4f381b;border-color:#ffbf7688;color:#ffe6ba}
#replay-hud button.lighting-btn[data-lighting=fullbright]:hover{background:#ffcd89;color:#201611}
#replay-hud .grip{cursor:grab;background:transparent;border:none;padding:3px 5px;opacity:.7;letter-spacing:-1px;touch-action:none}
#replay-hud .grip:hover{background:#ffffff1a;color:#ffcd89;opacity:1}
#replay-hud.dragging .grip{cursor:grabbing}
#replay-hud .mini-pill button{padding:2px 8px;font-size:12px}
#replay-hud output{font-variant-numeric:tabular-nums;white-space:nowrap;font-size:12.5px}
#replay-hud .coords{font-size:12px;font-variant-numeric:tabular-nums;opacity:.86;padding:3px 8px;border-radius:12px;background:#1d2733;border:1px solid #fff1;cursor:pointer;white-space:nowrap}
#replay-hud .coords:hover{border-color:#eab77866;color:#ffcd89}
#replay-hud input[type=range]{width:100%;margin:0;accent-color:#ffbf76;cursor:ew-resize}
#replay-hud input[type=search]{width:100%;box-sizing:border-box;font:inherit;font-size:12.5px;color:#f6f0e5;background:#192330;border:1px solid #eab77844;border-radius:8px;padding:6px 9px;outline:none;cursor:text;user-select:text}
#replay-hud input[type=search]:focus{border-color:#ffbf76;box-shadow:0 0 0 2px #ffbf7633}
#replay-hud .marks{position:relative;margin:0 8px;height:12px}
#replay-hud .marks button{position:absolute;top:0;padding:0;width:7px;height:10px}
#replay-hud .clip-track{position:relative;height:4px;margin:2px 8px 4px;border-radius:999px;background:#ffffff14;overflow:hidden}
#replay-hud .clip-fill{position:absolute;top:0;bottom:0;background:linear-gradient(90deg,#ffbf76,#ff8b5e);border-radius:999px}
#replay-hud .export-panel{padding:10px 12px;display:flex;flex-direction:column;gap:8px;overflow:auto}
#replay-hud .export-head{display:flex;align-items:center;justify-content:space-between;gap:8px;font-weight:600;color:#ffe2b8}
#replay-hud .export-range-info{font-size:12px;font-variant-numeric:tabular-nums;background:#192330;border:1px solid #eab77833;border-radius:8px;padding:6px 9px;display:flex;justify-content:space-between;align-items:center;gap:6px;flex-wrap:wrap}
#replay-hud .export-btn-row{display:flex;gap:5px;flex-wrap:wrap;align-items:center}
#replay-hud .export-btn-row button{padding:3px 9px;font-size:12px;border-radius:10px;max-width:none}
#replay-hud .export-grid{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:6px}
#replay-hud .export-field{display:flex;flex-direction:column;gap:3px;font-size:11.5px;color:#cbd5e1}
#replay-hud .export-field select{width:100%;max-width:none;border-radius:8px;padding:4px 7px;font-size:12px}
#replay-hud .export-check{display:flex;align-items:center;gap:6px;font-size:12px;cursor:pointer;color:#e2e8f0}
#replay-hud .export-actions{display:flex;gap:6px;flex-wrap:wrap;align-items:center}
#replay-hud .export-actions button{flex:1 1 auto;max-width:none;padding:6px 10px;border-radius:10px;font-weight:500}
#replay-hud .export-actions button.primary{background:#eab778;color:#1b120c;border-color:#ffd7a1}
#replay-hud .export-actions button.primary:hover{background:#ffd396}
#replay-hud .export-actions button.danger{background:#5a1f2b;color:#ffd2da;border-color:#ff667d66}
#replay-hud .export-actions button.danger:hover{background:#ff667d;color:#1c0b10}
#replay-hud .export-actions button:disabled{opacity:.45;cursor:not-allowed}
#replay-hud .export-progress{display:flex;flex-direction:column;gap:4px}
#replay-hud .export-bar-bg{height:6px;border-radius:999px;background:#ffffff16;overflow:hidden}
#replay-hud .export-bar-fill{height:100%;width:0%;background:linear-gradient(90deg,#ffbf76,#5de5c7);transition:width .12s linear}
#replay-hud .export-status{font-size:12px;color:#cbd5e1;overflow-wrap:anywhere}
#replay-hud .export-status.ok{color:#8ff3d9}
#replay-hud .export-status.err{color:#ff8fa0}
#replay-hud .export-hint{font-size:11.5px;opacity:.72}
#replay-hud .drawer{position:absolute;right:0;bottom:calc(100% + 6px);display:flex;flex-direction:column;max-height:min(38vh,340px);overflow:hidden;width:min(430px,88vw);background:#101720f2;border:1px solid #eab77840;border-radius:12px;box-shadow:0 10px 32px #0009;user-select:text}
#replay-hud .drawer.map-drawer{width:min(760px,94vw);max-height:min(66vh,520px)}
#replay-hud[data-drawer-pos=below] .drawer{bottom:auto;top:calc(100% + 6px)}
#replay-hud .map-drawer-body{display:grid;grid-template-columns:minmax(0,1fr) 304px;flex:1 1 auto;min-height:0;overflow:hidden}
#replay-hud .picker-pane{display:flex;flex-direction:column;min-width:0;min-height:0;border-right:1px solid #ffffff16}
#replay-hud .minimap-pane{display:flex;flex-direction:column;gap:6px;padding:8px 10px;background:#0c131d;min-width:0;min-height:0}
#replay-hud .minimap-head{display:flex;align-items:center;gap:6px;flex:0 0 auto}
#replay-hud .minimap-head select{flex:1 1 auto;min-width:0;max-width:none;font-size:12px;padding:4px 8px;border-radius:10px}
#replay-hud .minimap-head button{flex:0 0 auto;font-size:11.5px;padding:4px 8px;border-radius:10px;max-width:none}
#replay-hud .minimap-meta{display:flex;align-items:center;justify-content:space-between;gap:6px;font-size:11.5px;color:#94a3b8;flex:0 0 auto}
#replay-hud .minimap-badge{display:inline-flex;align-items:center;gap:4px;padding:1px 7px;border-radius:999px;font-size:11px;background:#192536;color:#cbd5e1;border:1px solid #ffffff14}
#replay-hud .minimap-badge.recorded{background:#12332a;color:#8ff3d9;border-color:#2dd4bf44}
#replay-hud .minimap-canvas-wrap{display:flex;justify-content:center;align-items:center;flex:0 0 auto}
#replay-hud .minimap-canvas{width:280px;height:280px;max-width:100%;aspect-ratio:1/1;border-radius:8px;border:1px solid #eab77838;background:#070d18;cursor:crosshair;touch-action:none;display:block}
#replay-hud .minimap-caption{font-size:11.5px;line-height:1.35;color:#cbd5e1;min-height:16px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;flex:0 0 auto}
#replay-hud .drawer-head{display:flex;flex-direction:column;gap:6px;padding:8px 9px 7px;border-bottom:1px solid #ffffff16;background:#141d28cc;flex:0 0 auto}
#replay-hud .drawer-list{display:flex;flex-direction:column;overflow:auto;flex:1 1 auto;min-height:0;overscroll-behavior:contain;padding:3px 0}
#replay-hud .picker-tabs{display:flex;gap:4px;flex-wrap:wrap;align-items:center}
#replay-hud .picker-tabs button{padding:2px 8px;font-size:12px;border-radius:12px;max-width:none}
#replay-hud .picker-tabs .picker-free{margin-left:auto;background:#3a2a1e;border-color:#eab77866;color:#ffd49b}
#replay-hud .picker-tabs .picker-free:hover{background:#ffcd89;color:#201611}
#replay-hud .picker-item{flex:0 0 auto;overflow:visible;box-sizing:border-box;min-height:36px;line-height:1.35;display:flex;align-items:center;gap:8px;width:100%;max-width:none;text-align:left;background:transparent;border:none;border-radius:0;padding:6px 10px;white-space:normal}
#replay-hud .picker-item:hover{background:#2a3748;color:#fff}
#replay-hud .picker-item.active{background:#eab77829;color:#ffe2b8}
#replay-hud .picker-item .p-badge{flex:0 0 auto;width:20px;text-align:center;font-size:13px}
#replay-hud .picker-item .p-main{flex:1 1 auto;min-width:0;display:flex;flex-direction:column;gap:1px}
#replay-hud .picker-item .p-title{overflow:hidden;text-overflow:ellipsis;white-space:nowrap;font-weight:500}
#replay-hud .picker-item .p-sub{font-size:11.5px;opacity:.72;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
#replay-hud .picker-item .p-coord{flex:0 0 auto;font-size:11.5px;font-variant-numeric:tabular-nums;opacity:.82;background:#ffffff12;padding:1px 6px;border-radius:999px;white-space:nowrap}
#replay-hud .picker-item.jump-coord{background:#eab7781c;border-bottom:1px solid #eab77833;color:#ffe0b2}
#replay-hud .picker-item.jump-coord:hover{background:#ffcd89;color:#201611}
#replay-hud .picker-btn.following{border-color:#eab77880;background:#2f3a47;color:#ffe0b2}
#replay-hud .log-item{flex:0 0 auto;overflow:visible;box-sizing:border-box;line-height:1.4;display:flex;align-items:baseline;gap:6px;width:100%;text-align:left;background:transparent;white-space:normal;max-width:none;border:none;border-radius:0;padding:5px 10px;overflow-wrap:anywhere}
#replay-hud .log-item:hover{background:#384455;color:#fff}
#replay-hud .log-item .log-tick{flex:0 0 auto;font-size:11.5px;font-variant-numeric:tabular-nums;opacity:.68}
#replay-hud .log-item .log-msg{flex:1 1 auto;min-width:0}
#replay-hud .log-item .log-cat{flex:0 0 auto;font-size:10.5px;padding:0 5px;border-radius:999px;background:#ffffff14;color:#cbd5e1;white-space:nowrap}
#replay-hud .log-item .log-cat[data-cat=radio]{background:#15364a;color:#7dd3fc}
#replay-hud .log-item .log-cat[data-cat=combat]{background:#4a1d24;color:#fda4af}
#replay-hud .log-item .log-cat[data-cat=ooc]{background:#2d254a;color:#c4b5fd}
#replay-hud .log-item .log-cat[data-cat=say]{background:#22382b;color:#86efac}
#replay-hud .chat-filters{display:flex;gap:4px;flex-wrap:wrap;align-items:center}
#replay-hud .chat-filters button{padding:2px 7px;font-size:11.5px;border-radius:12px;max-width:none}
#replay-hud .log-item .coord-pill{flex:0 0 auto;font-size:11px;font-variant-numeric:tabular-nums;padding:1px 6px;border-radius:999px;background:#eab77824;color:#ffd9a1;white-space:nowrap}
#replay-hud .log-item:hover .coord-pill{background:#ffffff24;color:#fff}
#replay-hud .empty{padding:12px;opacity:.72;text-align:center;font-size:12.5px}
#replay-hud .stat-panel{padding:8px 10px;display:grid;gap:4px;overflow:auto}
#replay-hud .stat-tabs{display:flex;gap:4px;flex-wrap:wrap;margin-bottom:4px}
#replay-hud .stat-tabs button{padding:2px 8px;font-size:12px}
#replay-hud .stat-row{display:flex;justify-content:space-between;gap:10px;font-size:12px;border-bottom:1px solid #fff1;padding:2px 0}
#replay-hud .stat-row span:first-child{opacity:.78;flex:0 0 auto}
#replay-hud .stat-row span:last-child{text-align:right;overflow-wrap:anywhere}
#replay-hud .compat-select{display:none!important}
body[data-replay-mode="true"] #cmdbar{display:none!important}
body[data-replay-mode="true"] #stat-pane > :not(.replay-dock-stat){display:none!important}
body[data-replay-mode="true"] #chat-pane > :not(.replay-dock-chat){display:none!important}
.replay-dock-stat,.replay-dock-chat{display:flex;flex-direction:column;height:100%;min-height:0;overflow:hidden;background:var(--bg-2,#101720);color:var(--fg,#f6f0e5);font:12.5px/1.45 var(--font,system-ui)}
.replay-dock-head{flex:none;display:flex;align-items:center;justify-content:space-between;gap:8px;padding:7px 10px;border-bottom:1px solid var(--line,#ffffff1a);background:var(--panel,#141d28);font-weight:600;font-size:12px}
.replay-dock-meta{font-weight:400;font-size:11.5px;color:var(--muted,#94a3b8);font-variant-numeric:tabular-nums;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.replay-dock-stat .stat-panel{flex:1 1 auto;min-height:0;overflow:auto;padding:8px 10px;display:flex;flex-direction:column;gap:4px}
.replay-dock-stat .stat-tabs{display:flex;gap:4px;flex-wrap:wrap;margin-bottom:4px}
.replay-dock-stat .stat-tabs button{padding:3px 9px;font-size:11.5px;border-radius:999px;border:1px solid var(--line-2,#ffffff22);background:var(--panel,#1c2633);color:var(--fg,#f6f0e5);cursor:pointer}
.replay-dock-stat .stat-tabs button[aria-pressed=true],.replay-dock-stat .stat-tabs button:hover{border-color:var(--accent,#eab778);background:rgb(var(--accent-rgb,234 183 120) / .18);color:var(--fg,#f6f0e5)}
.replay-dock-stat .stat-row{display:flex;justify-content:space-between;gap:10px;font-size:12px;border-bottom:1px solid var(--line,#ffffff14);padding:3px 0}
.replay-dock-stat .stat-row span:first-child{color:var(--muted,#94a3b8);flex:0 0 auto}
.replay-dock-stat .stat-row span:last-child{text-align:right;overflow-wrap:anywhere;font-variant-numeric:tabular-nums}
.replay-dock-chat .drawer-head{flex:none;display:flex;flex-direction:column;gap:6px;padding:7px 9px;border-bottom:1px solid var(--line,#ffffff1a);background:var(--panel,#141d28)}
.replay-dock-chat .chat-filters{display:flex;gap:4px;flex-wrap:wrap;align-items:center}
.replay-dock-chat .chat-filters button{padding:2px 8px;font-size:11px;border-radius:999px;border:1px solid var(--line-2,#ffffff22);background:var(--bg-2,#192330);color:var(--muted,#cbd5e1);cursor:pointer;line-height:1.35}
.replay-dock-chat .chat-filters button:hover,.replay-dock-chat .chat-filters button[aria-pressed=true]{border-color:var(--accent,#eab778);background:rgb(var(--accent-rgb,234 183 120) / .2);color:var(--fg,#f6f0e5)}
.replay-dock-chat input[type=search]{width:100%;box-sizing:border-box;font:inherit;font-size:12px;color:var(--fg,#f6f0e5);background:var(--bg-2,#192330);border:1px solid var(--line-2,#ffffff24);border-radius:8px;padding:5px 9px;outline:none}
.replay-dock-chat input[type=search]:focus{border-color:var(--accent,#eab778)}
.replay-dock-chat .drawer-list{flex:1 1 auto;min-height:0;overflow:auto;display:flex;flex-direction:column;padding:3px 0;overscroll-behavior:contain}
.replay-dock-chat .log-item{flex:0 0 auto;display:flex;align-items:baseline;gap:6px;width:100%;text-align:left;background:transparent;color:var(--fg,#f6f0e5);border:none;border-bottom:1px solid var(--line,#ffffff0d);padding:5px 10px;cursor:pointer;line-height:1.4;overflow-wrap:anywhere;font:inherit}
.replay-dock-chat .log-item:hover{background:rgb(var(--accent-rgb,234 183 120) / .14)}
.replay-dock-chat .log-item .log-tick{flex:0 0 auto;font-size:11px;font-variant-numeric:tabular-nums;color:var(--muted,#94a3b8)}
.replay-dock-chat .log-item .log-msg{flex:1 1 auto;min-width:0}
.replay-dock-chat .log-item .log-cat{flex:0 0 auto;font-size:10.5px;padding:0 5px;border-radius:999px;background:var(--panel,#1c2633);color:var(--muted,#cbd5e1);white-space:nowrap}
.replay-dock-chat .log-item .log-cat[data-cat=radio]{background:#15364a;color:#7dd3fc}
.replay-dock-chat .log-item .log-cat[data-cat=combat]{background:#4a1d24;color:#fda4af}
.replay-dock-chat .log-item .log-cat[data-cat=ooc]{background:#2d254a;color:#c4b5fd}
.replay-dock-chat .log-item .log-cat[data-cat=say]{background:#22382b;color:#86efac}
.replay-dock-chat .log-item .coord-pill{flex:0 0 auto;font-size:11px;font-variant-numeric:tabular-nums;padding:1px 6px;border-radius:999px;background:rgb(var(--accent-rgb,234 183 120) / .18);color:var(--accent,#eab778);white-space:nowrap}
.replay-dock-stat .empty,.replay-dock-chat .empty{padding:14px 10px;color:var(--muted,#94a3b8);text-align:center;font-size:12px}
@media (max-width:700px){
#replay-hud .map-drawer-body{grid-template-columns:1fr;overflow:auto}
#replay-hud .picker-pane{border-right:none;border-bottom:1px solid #ffffff16;max-height:220px}
#replay-hud .minimap-canvas{width:min(260px,80vw);height:min(260px,80vw)}
}
`;
  root.append(style);
  const el = <K extends keyof HTMLElementTagNameMap>(tag:K, parent:HTMLElement=root)=>{
    const node=doc.createElement(tag); parent.append(node); return node;
  };

  // Drawers: World-Builder 2-column map navigator / picker, chat log, status panel, export panel
  const pickerBox = el('div');
  pickerBox.className = 'drawer picker map-drawer';
  pickerBox.hidden = true;
  pickerBox.style.display = 'none';
  const mapDrawerBody = el('div', pickerBox);
  mapDrawerBody.className = 'map-drawer-body';

  const pickerPane = el('div', mapDrawerBody);
  pickerPane.className = 'picker-pane';
  const pickerHead = el('div', pickerPane);
  pickerHead.className = 'drawer-head';
  const pickerSearch = el('input', pickerHead);
  pickerSearch.type = 'search';
  pickerSearch.className = 'picker-search';
  pickerSearch.placeholder = tr('pickerSearchPlaceholder');
  pickerSearch.setAttribute('aria-label', tr('pickerAria'));
  const pickerTabs = el('div', pickerHead);
  pickerTabs.className = 'picker-tabs';
  const pickerList = el('div', pickerPane);
  pickerList.className = 'drawer-list picker-list';

  const minimapPane = el('div', mapDrawerBody);
  minimapPane.className = 'minimap-pane';
  const minimapHead = el('div', minimapPane);
  minimapHead.className = 'minimap-head';
  const minimapZSel = el('select', minimapHead);
  minimapZSel.className = 'minimap-z-select';
  minimapZSel.dataset.nativeSelect = 'true';
  minimapZSel.setAttribute('aria-label', tr('minimapPreviewAria'));
  const minimapCenterBtn = el('button', minimapHead);
  minimapCenterBtn.type = 'button';
  minimapCenterBtn.className = 'minimap-center-btn';
  minimapCenterBtn.textContent = tr('minimapCenterBtn');
  const minimapMeta = el('div', minimapPane);
  minimapMeta.className = 'minimap-meta';
  const minimapRecBadge = el('span', minimapMeta);
  minimapRecBadge.className = 'minimap-badge';
  const minimapCountText = el('span', minimapMeta);
  const minimapCanvasWrap = el('div', minimapPane);
  minimapCanvasWrap.className = 'minimap-canvas-wrap';
  const minimapCanvas = el('canvas', minimapCanvasWrap);
  minimapCanvas.className = 'minimap-canvas';
  minimapCanvas.width = 280;
  minimapCanvas.height = 280;
  const minimapCaption = el('div', minimapPane);
  minimapCaption.className = 'minimap-caption';
  minimapCaption.textContent = tr('minimapCaptionIdle');

  let dockStatWrap: HTMLElement | null = null;
  let dockStatTitle: HTMLElement | null = null;
  let dockStatMeta: HTMLElement | null = null;
  let dockChatWrap: HTMLElement | null = null;
  let dockChatTitle: HTMLElement | null = null;
  let dockChatMeta: HTMLElement | null = null;

  const log = dockChatEl ? doc.createElement('div') : el('div');
  if (dockChatEl) {
    dockChatWrap = doc.createElement('div');
    dockChatWrap.className = 'replay-dock-chat';
    dockChatWrap.dataset.shellControl = '';
    const chatHeader = el('div', dockChatWrap);
    chatHeader.className = 'replay-dock-head';
    dockChatTitle = el('span', chatHeader);
    dockChatTitle.textContent = tr('chat');
    dockChatMeta = el('span', chatHeader);
    dockChatMeta.className = 'replay-dock-meta';
    log.className = 'log';
    log.style.display = 'contents';
    dockChatWrap.append(log);
    dockChatEl.append(dockChatWrap);
  } else {
    log.className = 'drawer log';
    log.hidden = true;
    log.style.display = 'none';
  }
  const logHead = el('div', log);
  logHead.className = 'drawer-head';
  const chatSearch = el('input', logHead);
  chatSearch.type = 'search';
  chatSearch.className = 'chat-search';
  chatSearch.placeholder = tr('chatSearchPlaceholder');
  chatSearch.setAttribute('aria-label', tr('chatSearchPlaceholder'));
  const chatFilters = el('div', logHead);
  chatFilters.className = 'chat-filters';
  const logList = el('div', log);
  logList.className = 'drawer-list log-list';

  const statBox = dockStatEl ? doc.createElement('div') : el('div');
  if (dockStatEl) {
    dockStatWrap = doc.createElement('div');
    dockStatWrap.className = 'replay-dock-stat';
    dockStatWrap.dataset.shellControl = '';
    const statHeader = el('div', dockStatWrap);
    statHeader.className = 'replay-dock-head';
    dockStatTitle = el('span', statHeader);
    dockStatTitle.textContent = tr('status');
    dockStatMeta = el('span', statHeader);
    dockStatMeta.className = 'replay-dock-meta';
    statBox.className = 'stat-panel';
    dockStatWrap.append(statBox);
    dockStatEl.append(dockStatWrap);
  } else {
    statBox.className = 'drawer stat-panel';
    statBox.hidden = true;
    statBox.style.display = 'none';
  }

  const exportBox = el('div');
  exportBox.className = 'drawer export-panel';
  exportBox.hidden = true;
  exportBox.style.display = 'none';

  const miniPill=el('div');miniPill.className='mini-pill';
  const hudBody=el('div');hudBody.className='hud-body';
  const marks=el('div',hudBody);marks.className='marks';
  const slider=el('input',hudBody);slider.type='range';slider.setAttribute('aria-label', tr('tickAria'));
  slider.oninput=()=>control({action:'seek',tick:+slider.value});
  const clipTrack = el('div', hudBody);
  clipTrack.className = 'clip-track';
  clipTrack.hidden = true;
  const clipFill = el('div', clipTrack);
  clipFill.className = 'clip-fill';
  const bar=el('div',hudBody);bar.className='bar';
  const button=(label:string,fn:()=>void,parent:HTMLElement=bar)=>{
    const b=el('button',parent);b.type='button';b.textContent=label;b.onclick=fn;return b;
  };
  let playing=false;
  let collapsed=false;
  let customPos=false;
  let locked=false;

  const makeGrip=(parent:HTMLElement)=>{
    const g=el('button',parent);
    g.type='button';
    g.className='grip';
    g.textContent='⋮⋮';
    g.title=tr('dragHandle');
    g.setAttribute('aria-label', tr('dragHandle'));
    g.ondblclick=()=>resetHudPosition();
    return g;
  };
  const bindInstantActivate = (btn: HTMLButtonElement, fn: () => void) => {
    let pointerFired = false;
    btn.addEventListener('pointerdown', (ev) => {
      if (ev.button !== 0) return;
      pointerFired = true;
      ev.preventDefault();
      fn();
    });
    btn.onclick = () => {
      if (pointerFired) {
        pointerFired = false;
        return;
      }
      fn();
    };
  };
  const togglePlay = () => {
    const nextPlaying = !playing;
    playing = nextPlaying;
    play.textContent = tr(playing ? 'pause' : 'play');
    miniPlay.textContent = playing ? '⏸' : '▶';
    miniPlay.setAttribute('aria-label', tr(playing ? 'pause' : 'play'));
    control({ action: nextPlaying ? 'play' : 'pause' });
  };
  const mainGrip=makeGrip(bar);
  const miniGrip=makeGrip(miniPill);
  const miniPlay=el('button',miniPill);
  miniPlay.type='button';
  miniPlay.textContent='▶';
  bindInstantActivate(miniPlay, togglePlay);
  const miniCounter=el('output',miniPill);
  const showBtn=button('▴ '+tr('showHud'),()=>setCollapsed(false),miniPill);
  showBtn.title=tr('showHudTitle');

  const stepBack=button('−1',()=>control({action:'step',delta:-1}));
  stepBack.setAttribute('aria-label', tr('stepBackAria'));
  const play=el('button',bar);
  play.type='button';
  play.className='play-btn';
  play.textContent=tr('play');
  bindInstantActivate(play, togglePlay);
  const stepFwd=button('+1',()=>control({action:'step',delta:1}));
  stepFwd.setAttribute('aria-label', tr('stepForwardAria'));
  const counter=el('output',bar);
  const coordsBadge=el('button',bar);
  coordsBadge.type='button';
  coordsBadge.className='coords';
  coordsBadge.hidden=true;
  const openPickerDrawer = () => {
    if (locked) return;
    const opening = panelMode !== 'picker';
    panelMode = opening ? 'picker' : 'none';
    if (opening && latestState) {
      previewZ = latestState.z;
      hoveredAreaName = null;
      hoveredPlayerId = null;
      hoveredListTarget = null;
      minimapCaption.textContent = tr('minimapCaptionIdle');
      if (latestState.minimap?.z !== previewZ) {
        control({ action: 'minimap', z: previewZ });
      }
    }
    syncPanels();
    if (panelMode === 'picker') {
      clearHeldPan();
      renderPicker();
      renderMinimap();
      pickerSearch.focus();
    }
  };
  coordsBadge.onclick = openPickerDrawer;

  const speedSel = el('select', bar);
  speedSel.className = 'speed-select';
  speedSel.dataset.nativeSelect = 'true';
  speedSel.setAttribute('aria-label', tr('speedAria'));
  for (const sp of speeds) {
    const o = el('option', speedSel);
    o.value = String(sp);
    o.textContent = `${sp}×`;
  }
  speedSel.value = '1';
  speedSel.onchange = () => control({ action: 'speed', speed: +speedSel.value });

  let currentLighting: ReplayLightingMode = 'standard';
  const lightingLabel = (mode: ReplayLightingMode) =>
    mode === 'nightvision' ? tr('lightingNightvision')
    : mode === 'fullbright' ? tr('lightingFullbright')
    : tr('lightingStandard');
  const lightingBtn = button(lightingLabel(currentLighting), () => {
    if (locked) return;
    const idx = REPLAY_LIGHTING_MODES.indexOf(currentLighting);
    const next = REPLAY_LIGHTING_MODES[(idx + 1) % REPLAY_LIGHTING_MODES.length];
    currentLighting = next;
    lightingBtn.textContent = lightingLabel(next);
    lightingBtn.dataset.lighting = next;
    control({ action: 'lighting', mode: next });
  });
  lightingBtn.className = 'lighting-btn';
  lightingBtn.dataset.lighting = currentLighting;
  lightingBtn.title = tr('lightingAria');
  lightingBtn.setAttribute('aria-label', tr('lightingAria'));

  const z=el('select',bar);
  z.className='z-select';
  // Keep the browser popups above the overlay on both host surfaces.
  z.dataset.nativeSelect='true';
  z.setAttribute('aria-label', tr('zLevelAria'));
  z.onchange=()=>control({action:'z',z:+z.value});

  const pickerBtn=button('🗺 ' + tr('pickerButton'), openPickerDrawer);
  pickerBtn.className='picker-btn';
  pickerBtn.setAttribute('aria-label', tr('pickerAria'));

  // Hidden compatibility select keeps programmatic follow-mob hooks working without visual clutter.
  const followCompat = el('select', bar);
  followCompat.className = 'compat-select';
  followCompat.hidden = true;
  followCompat.tabIndex = -1;
  followCompat.setAttribute('aria-hidden', 'true');
  followCompat.setAttribute('aria-label', tr('followMobAria'));
  followCompat.onchange = () => control({ action: 'follow', mob_id: followCompat.value ? +followCompat.value : undefined });

  let panelMode: 'none' | 'picker' | 'chat' | 'status' | 'export' = 'none';
  let latestState: ReplayState | undefined;
  let pickerTab: PickerTab = 'all';
  let pickerQuery = '';
  let chatCategory: ReplayChatCategory = 'all';
  let chatQuery = '';
  let activeStatTab: string | null = null;
  let pickerWasOpen = false;
  let clipIn: number | null = null;
  let clipOut: number | null = null;
  let clipCustom = false;
  let exportAbort: AbortController | null = null;
  let exportOpenedInitially = false;
  let previewZ = 1;
  let hoveredAreaName: string | null = null;
  let hoveredPlayerId: number | null = null;
  let hoveredListTarget: ReplayMinimapHighlight | null = null;
  let minimapDragging = false;
  let lastDragTile = '';
  let decodedGridKey = '';
  let decodedGrid: Uint8Array | null = null;
  let lastSyncPanelsKey = '';
  let lastClipTrackKey = '';

  const syncPanels = () => {
    lastSyncPanelsKey = `${collapsed}|${locked}|${panelMode}`;
    const showPicker = !collapsed && !locked && panelMode === 'picker';
    if (pickerWasOpen && !showPicker) {
      control({ action: 'minimap_close' });
    }
    pickerWasOpen = showPicker;
    const showChat = !dockChatEl && !collapsed && panelMode === 'chat';
    const showStatus = !dockStatEl && !collapsed && panelMode === 'status';
    const showExport = !collapsed && !!exportHooks && panelMode === 'export';
    pickerBox.hidden = !showPicker;
    pickerBox.style.display = showPicker ? '' : 'none';
    if (!dockChatEl) {
      log.hidden = !showChat;
      log.style.display = showChat ? '' : 'none';
    }
    if (!dockStatEl) {
      statBox.hidden = !showStatus;
      statBox.style.display = showStatus ? '' : 'none';
    }
    exportBox.hidden = !showExport;
    exportBox.style.display = showExport ? '' : 'none';
    pickerBtn.setAttribute('aria-pressed', String(showPicker));
    chatBtn.setAttribute('aria-pressed', String(showChat));
    statBtn.setAttribute('aria-pressed', String(showStatus));
    exportBtn.setAttribute('aria-pressed', String(showExport));
    syncSidebar();
    updateClipTrack();
  };
  const chatBtn=button(tr('chat'),()=>{
    panelMode = panelMode === 'chat' ? 'none' : 'chat';
    syncPanels();
    if (panelMode === 'chat') {
      renderChat(true);
    }
  });
  chatBtn.hidden = !!dockChatEl;
  const statBtn=button(tr('status'),()=>{
    panelMode=panelMode==='status'?'none':'status';
    syncPanels();
    if (panelMode === 'status' && latestState) {
      renderStatBox(latestState);
    }
  });
  statBtn.hidden = !!dockStatEl;
  const sidebarBtn = isDocked && dockedPanels?.toggleSidebar
    ? button(tr('sidebar'), () => {
        dockedPanels.toggleSidebar?.();
        syncSidebar();
      })
    : null;
  function syncSidebar() {
    if (!sidebarBtn || !dockedPanels?.isSidebarCollapsed) return;
    sidebarBtn.setAttribute('aria-pressed', String(!dockedPanels.isSidebarCollapsed()));
  }
  const exportBtn=button('🎬 ' + tr('exportBtn'),()=>{
    if (!exportHooks) return;
    panelMode = panelMode === 'export' ? 'none' : 'export';
    syncPanels();
    if (panelMode === 'export') updateExportPanel();
  });
  exportBtn.hidden = !exportHooks;
  const hideBtn=button('▾ '+tr('hideHud'),()=>setCollapsed(true));
  hideBtn.title=tr('hideHudTitle');
  const closeBtn=button(tr('close'),()=>{
    exportAbort?.abort();
    control({action:'close'});
  });

  // --- Export drawer controls ---
  const expHead = el('div', exportBox);
  expHead.className = 'export-head';
  const expTitle = el('span', expHead);
  expTitle.textContent = tr('exportTitle');
  const expRangeInfo = el('div', exportBox);
  expRangeInfo.className = 'export-range-info';
  const expRangeText = el('span', expRangeInfo);
  const expJumpRow = el('span', expRangeInfo);
  expJumpRow.className = 'export-btn-row';
  const expJumpInBtn = button('↖ In', () => {
    if (clipIn != null) control({ action: 'seek', tick: clipIn });
  }, expJumpRow);
  const expJumpOutBtn = button('Out ↗', () => {
    if (clipOut != null) control({ action: 'seek', tick: clipOut });
  }, expJumpRow);

  const expRangeBtns = el('div', exportBox);
  expRangeBtns.className = 'export-btn-row';
  const setInPoint = () => {
    const s = latestState;
    if (!s) return;
    clipIn = s.tick;
    if (clipOut == null || clipOut < clipIn) clipOut = s.last;
    clipCustom = true;
    updateClipTrack();
    updateExportPanel();
  };
  const setOutPoint = () => {
    const s = latestState;
    if (!s) return;
    clipOut = s.tick;
    if (clipIn == null || clipIn > clipOut) clipIn = s.first;
    clipCustom = true;
    updateClipTrack();
    updateExportPanel();
  };
  const setAroundPreset = () => {
    const s = latestState;
    if (!s || !exportHooks) return;
    const half = Math.max(1, Math.round(30 * exportHooks.rate));
    clipIn = Math.max(s.first, s.tick - half);
    clipOut = Math.min(s.last, s.tick + half);
    clipCustom = true;
    updateClipTrack();
    updateExportPanel();
  };
  const setFullPreset = () => {
    const s = latestState;
    if (!s) return;
    clipIn = s.first;
    clipOut = s.last;
    clipCustom = false;
    updateClipTrack();
    updateExportPanel();
  };
  const expSetInBtn = button(tr('exportSetIn'), setInPoint, expRangeBtns);
  const expSetOutBtn = button(tr('exportSetOut'), setOutPoint, expRangeBtns);
  const expAroundBtn = button(tr('exportPresetAround'), setAroundPreset, expRangeBtns);
  const expFullBtn = button(tr('exportPresetFull'), setFullPreset, expRangeBtns);

  const expGrid = el('div', exportBox);
  expGrid.className = 'export-grid';
  const makeSelectField = (labelText: string, options: [string, string][], initial: string) => {
    const wrap = el('label', expGrid);
    wrap.className = 'export-field';
    const lbl = el('span', wrap);
    lbl.textContent = labelText;
    const sel = el('select', wrap);
    sel.dataset.nativeSelect = 'true';
    for (const [val, txt] of options) {
      const opt = el('option', sel);
      opt.value = val;
      opt.textContent = txt;
    }
    sel.value = initial;
    return { wrap, lbl, sel };
  };
  const resolvedFormats: ReplayExportFormat[] = exportHooks?.formats?.length
    ? exportHooks.formats
    : exportHooks?.videoFormatLabel
      ? [{ id: 'default', label: exportHooks.videoFormatLabel }]
      : [];
  const expFormat = makeSelectField(
    tr('exportFormat'),
    resolvedFormats.length ? resolvedFormats.map(f => [f.id, f.label] as [string, string]) : [['none', 'N/A']],
    resolvedFormats[0]?.id ?? 'none',
  );
  const expSpeed = makeSelectField(tr('exportSpeed'), [['1', '1×'], ['2', '2×'], ['4', '4×']], '1');
  const expFps = makeSelectField(tr('exportFps'), [['30', '30 FPS'], ['60', '60 FPS']], '30');
  const expBitrate = makeSelectField(tr('exportQuality'), [['6', '6 Mbps'], ['12', '12 Mbps'], ['20', '20 Mbps']], '12');
  expFormat.sel.addEventListener('change', () => updateExportPanel());

  const expWatermarkLbl = el('label', exportBox);
  expWatermarkLbl.className = 'export-check';
  const expWatermark = el('input', expWatermarkLbl);
  expWatermark.type = 'checkbox';
  expWatermark.checked = true;
  const expWatermarkSpan = el('span', expWatermarkLbl);
  expWatermarkSpan.textContent = tr('exportWatermark');

  const expActions = el('div', exportBox);
  expActions.className = 'export-actions';
  const expVideoBtn = el('button', expActions);
  expVideoBtn.type = 'button';
  expVideoBtn.className = 'primary';
  const expDmrecBtn = el('button', expActions);
  expDmrecBtn.type = 'button';
  const expCancelBtn = el('button', expActions);
  expCancelBtn.type = 'button';
  expCancelBtn.className = 'danger';
  expCancelBtn.hidden = true;
  const expOpenDirBtn = el('button', expActions);
  expOpenDirBtn.type = 'button';
  expOpenDirBtn.hidden = !exportHooks?.openDir;
  expOpenDirBtn.textContent = tr('openDirBtn');
  expOpenDirBtn.onclick = () => exportHooks?.openDir?.();

  const expProgressWrap = el('div', exportBox);
  expProgressWrap.className = 'export-progress';
  expProgressWrap.hidden = true;
  const expBarBg = el('div', expProgressWrap);
  expBarBg.className = 'export-bar-bg';
  const expBarFill = el('div', expBarBg);
  expBarFill.className = 'export-bar-fill';
  const expStatus = el('div', exportBox);
  expStatus.className = 'export-status';
  expStatus.hidden = true;
  const expHint = el('div', exportBox);
  expHint.className = 'export-hint';
  expHint.textContent = tr('exportHint');

  function effectiveClipRange(): [number, number] {
    const s = latestState;
    if (!s) return [0, 0];
    const start = Math.max(s.first, Math.min(s.last, clipIn ?? s.first));
    const end = Math.max(start, Math.min(s.last, clipOut ?? s.last));
    return [start, end];
  }

  function updateClipTrack() {
    const s = latestState;
    const visibleTrack = !!exportHooks && !!s && (panelMode === 'export' || clipCustom) && !collapsed;
    const [start, end] = visibleTrack && s ? effectiveClipRange() : [0, 0];
    const key = visibleTrack && s ? `1|${s.first}|${s.last}|${start}|${end}` : '0';
    if (key === lastClipTrackKey) return;
    lastClipTrackKey = key;
    clipTrack.hidden = !visibleTrack;
    if (!visibleTrack || !s) return;
    const total = Math.max(1, s.last - s.first);
    const leftPct = Math.max(0, Math.min(100, ((start - s.first) / total) * 100));
    const rightPct = Math.max(leftPct, Math.min(100, ((end - s.first) / total) * 100));
    clipFill.style.left = `${leftPct}%`;
    clipFill.style.width = `${Math.max(1.5, rightPct - leftPct)}%`;
  }

  function formatDurationLabel(ticks: number, rate: number): string {
    const totalSec = Math.max(0, Math.round(ticks / Math.max(0.01, rate)));
    const m = Math.floor(totalSec / 60);
    const s = totalSec % 60;
    return m > 0 ? `${m}:${String(s).padStart(2, '0')}` : `${s}s`;
  }

  function updateExportPanel() {
    if (!exportHooks || !latestState) return;
    const s = latestState;
    const [start, end] = effectiveClipRange();
    const rate = exportHooks.rate;
    const ticks = Math.max(1, end - start + 1);
    expRangeText.textContent = tr('exportDuration', {
      start: formatTickTime(start, s.first, rate),
      end: formatTickTime(end, s.first, rate),
      dur: formatDurationLabel(ticks, rate),
      ticks,
    });
    const busy = !!exportAbort;
    const selectedFmt = resolvedFormats.find(f => f.id === expFormat.sel.value) ?? resolvedFormats[0];
    const hasVideo = !!selectedFmt;
    expVideoBtn.textContent = hasVideo
      ? tr('exportVideoBtn', { fmt: selectedFmt.label })
      : tr('exportVideoBtn', { fmt: 'N/A' });
    expVideoBtn.disabled = busy || !hasVideo;
    expDmrecBtn.textContent = tr('exportDmrecBtn');
    expDmrecBtn.disabled = busy;
    expCancelBtn.textContent = tr('exportCancel');
    expCancelBtn.hidden = !busy;
    expSetInBtn.disabled = expSetOutBtn.disabled = expAroundBtn.disabled = expFullBtn.disabled = busy;
    expFormat.sel.disabled = busy || !hasVideo;
    expSpeed.sel.disabled = expFps.sel.disabled = expBitrate.sel.disabled = expWatermark.disabled = busy;
    if (!hasVideo && expStatus.hidden) {
      expStatus.hidden = false;
      expStatus.className = 'export-status';
      expStatus.textContent = tr('exportUnsupported');
    }
  }

  async function runExport(kind: 'video' | 'dmrec') {
    if (!exportHooks || !latestState || exportAbort) return;
    const [startTick, endTick] = effectiveClipRange();
    const ac = new AbortController();
    exportAbort = ac;
    expProgressWrap.hidden = false;
    expBarFill.style.width = '2%';
    expStatus.hidden = false;
    expStatus.className = 'export-status';
    expStatus.textContent = tr('exportPreparing', { pct: 0 });
    updateExportPanel();

    const onProgress = (p: ExportProgress) => {
      const pct = Math.max(0, Math.min(100, Math.round(p.fraction * 100)));
      expBarFill.style.width = `${Math.max(2, pct)}%`;
      if (p.phase === 'preparing') expStatus.textContent = tr('exportPreparing', { pct });
      else if (p.phase === 'recording') expStatus.textContent = tr('exportRecording', { pct, tick: p.tick, end: p.endTick });
      else if (p.phase === 'encoding') expStatus.textContent = tr('exportEncoding', { pct });
      else expStatus.textContent = tr('exportFinalizing');
    };

    try {
      const res = kind === 'video'
        ? await exportHooks.exportVideo({
            startTick,
            endTick,
            speed: Number(expSpeed.sel.value) || 1,
            fps: Number(expFps.sel.value) || 30,
            bitrateMbps: Number(expBitrate.sel.value) || 12,
            watermark: expWatermark.checked,
            formatId: expFormat.sel.value !== 'none' ? expFormat.sel.value : undefined,
            onProgress,
            signal: ac.signal,
          })
        : await exportHooks.exportDmrec({
            startTick,
            endTick,
            onProgress,
            signal: ac.signal,
          });
      expBarFill.style.width = '100%';
      expStatus.className = 'export-status ok';
      expStatus.textContent = tr('exportDone', { name: res.filename, size: formatReplayBytes(res.size) });
    } catch (err) {
      if (ac.signal.aborted || (err instanceof DOMException && err.name === 'AbortError')) {
        expStatus.className = 'export-status';
        expStatus.textContent = tr('exportCancelled');
      } else {
        expStatus.className = 'export-status err';
        expStatus.textContent = err instanceof Error ? err.message : String(err);
      }
    } finally {
      if (exportAbort === ac) exportAbort = null;
      expProgressWrap.hidden = true;
      updateExportPanel();
    }
  }

  expVideoBtn.onclick = () => { void runExport('video'); };
  expDmrecBtn.onclick = () => { void runExport('dmrec'); };
  expCancelBtn.onclick = () => { exportAbort?.abort(); };
  syncPanels();

  const view = doc.defaultView;
  const clampPosition = () => {
    if (!customPos || !view) return;
    const rect = root.getBoundingClientRect();
    const vw = view.innerWidth || 0;
    const vh = view.innerHeight || 0;
    if (vw <= 0 || vh <= 0) return;
    const margin = 8;
    const maxL = Math.max(margin, vw - rect.width - margin);
    const maxT = Math.max(margin, vh - rect.height - margin);
    const left = Math.min(maxL, Math.max(margin, rect.left));
    const top = Math.min(maxT, Math.max(margin, rect.top));
    root.style.left = left + 'px';
    root.style.top = top + 'px';
    root.style.bottom = 'auto';
    root.style.right = 'auto';
    root.style.transform = 'none';
    root.dataset.drawerPos = top < vh * 0.45 ? 'below' : 'above';
  };
  function resetHudPosition() {
    customPos = false;
    root.style.left = '';
    root.style.top = '';
    root.style.bottom = '';
    root.style.right = '';
    root.style.transform = '';
    delete root.dataset.drawerPos;
  }
  function setCollapsed(next: boolean) {
    collapsed = next;
    root.classList.toggle('collapsed', collapsed);
    root.setAttribute('data-collapsed', collapsed ? 'true' : 'false');
    hideBtn.setAttribute('aria-expanded', String(!collapsed));
    syncPanels();
    if (customPos) clampPosition();
  }

  const stage=doc.getElementById('stage') ?? doc.getElementById('map');
  const abort = new AbortController();

  // Dragging the HUD by its grip or empty bar background.
  let dragState: { id: number; startX: number; startY: number; origLeft: number; origTop: number; moved: boolean } | null = null;
  root.addEventListener('pointerdown', (e) => {
    if (e.button !== 0) return;
    const target = e.target as HTMLElement | null;
    if (!target) return;
    if (target.closest('.drawer')) return;
    const isGrip = !!target.closest('.grip');
    if (!isGrip && target.closest('button,input,select,option')) return;
    const rect = root.getBoundingClientRect();
    dragState = {
      id: e.pointerId,
      startX: e.clientX,
      startY: e.clientY,
      origLeft: rect.left,
      origTop: rect.top,
      moved: false,
    };
    root.classList.add('dragging');
    try { root.setPointerCapture?.(e.pointerId); } catch { /* ignore in JSDOM */ }
    e.preventDefault();
  }, { signal: abort.signal });
  root.addEventListener('pointermove', (e) => {
    if (!dragState || e.pointerId !== dragState.id) return;
    const dx = e.clientX - dragState.startX;
    const dy = e.clientY - dragState.startY;
    if (!dragState.moved && Math.abs(dx) + Math.abs(dy) < 4) return;
    dragState.moved = true;
    customPos = true;
    const vw = view?.innerWidth || 0;
    const vh = view?.innerHeight || 0;
    const rect = root.getBoundingClientRect();
    const margin = 8;
    const rawL = dragState.origLeft + dx;
    const rawT = dragState.origTop + dy;
    const left = vw > 0 ? Math.min(Math.max(margin, vw - rect.width - margin), Math.max(margin, rawL)) : rawL;
    const top = vh > 0 ? Math.min(Math.max(margin, vh - rect.height - margin), Math.max(margin, rawT)) : rawT;
    root.style.left = left + 'px';
    root.style.top = top + 'px';
    root.style.bottom = 'auto';
    root.style.right = 'auto';
    root.style.transform = 'none';
    if (vh > 0) root.dataset.drawerPos = top < vh * 0.45 ? 'below' : 'above';
  }, { signal: abort.signal });
  const endDrag = (e: PointerEvent) => {
    if (!dragState || e.pointerId !== dragState.id) return;
    dragState = null;
    root.classList.remove('dragging');
    try {
      if (root.hasPointerCapture?.(e.pointerId)) root.releasePointerCapture?.(e.pointerId);
    } catch { /* ignore */ }
  };
  root.addEventListener('pointerup', endDrag, { signal: abort.signal });
  root.addEventListener('pointercancel', endDrag, { signal: abort.signal });
  view?.addEventListener('resize', clampPosition, { signal: abort.signal });

  const pan=(dx:number,dy:number)=>{if (!locked) control({action:'pan',dx,dy});};
  const PAN_KEYS = new Set(['KeyW', 'KeyA', 'KeyS', 'KeyD']);
  const PAN_SPEED_TILES_PER_SEC = 10;
  const PAN_FAST_SPEED_TILES_PER_SEC = 22;
  const heldPan = new Set<string>();
  let panShift = false;
  let panRafId = 0;
  let panLastTs = 0;
  const nowMs = () => view?.performance?.now?.() ?? Date.now();
  const stopPanLoop = () => {
    if (panRafId && view?.cancelAnimationFrame) {
      view.cancelAnimationFrame(panRafId);
    }
    panRafId = 0;
    panLastTs = 0;
  };
  const clearHeldPan = () => {
    heldPan.clear();
    panShift = false;
    stopPanLoop();
  };
  const stepHeldPan = (dtSec: number) => {
    if (locked || heldPan.size === 0) {
      clearHeldPan();
      return;
    }
    let vx = (heldPan.has('KeyD') ? 1 : 0) - (heldPan.has('KeyA') ? 1 : 0);
    let vy = (heldPan.has('KeyW') ? 1 : 0) - (heldPan.has('KeyS') ? 1 : 0);
    if (vx === 0 && vy === 0) return;
    if (vx !== 0 && vy !== 0) {
      vx *= Math.SQRT1_2;
      vy *= Math.SQRT1_2;
    }
    const speed = panShift ? PAN_FAST_SPEED_TILES_PER_SEC : PAN_SPEED_TILES_PER_SEC;
    pan(vx * speed * dtSec, vy * speed * dtSec);
  };
  const tickPanLoop = (ts: number) => {
    panRafId = 0;
    if (locked || heldPan.size === 0) {
      clearHeldPan();
      return;
    }
    const dtSec = panLastTs > 0 ? Math.min(0.05, Math.max(0.001, (ts - panLastTs) / 1000)) : 1 / 60;
    panLastTs = ts;
    stepHeldPan(dtSec);
    if (heldPan.size > 0 && !locked && view?.requestAnimationFrame) {
      panRafId = view.requestAnimationFrame(tickPanLoop);
    }
  };
  const ensurePanLoop = () => {
    if (panRafId || locked || heldPan.size === 0 || !view?.requestAnimationFrame) return;
    panLastTs = nowMs();
    panRafId = view.requestAnimationFrame(tickPanLoop);
  };
  doc.addEventListener('keydown',e=>{
    if (e.code === 'ShiftLeft' || e.code === 'ShiftRight') {
      panShift = true;
      return;
    }
    if (e.code === 'Escape' && panelMode !== 'none') {
      panelMode = 'none';
      syncPanels();
      e.preventDefault();
      return;
    }
    const tgt = e.target as HTMLElement | null;
    const isTextControl = !!(
      tgt
      && (
        (tgt.tagName === 'INPUT' && (tgt as HTMLInputElement).type !== 'range' && (tgt as HTMLInputElement).type !== 'checkbox')
        || tgt.tagName === 'TEXTAREA'
        || tgt.tagName === 'SELECT'
        || tgt.isContentEditable
      )
    );
    if (isTextControl) return;
    if (e.altKey || e.ctrlKey || e.metaKey) return;
    if (e.code === 'KeyH') {
      e.preventDefault();
      e.stopImmediatePropagation();
      if (!e.repeat) setCollapsed(!collapsed);
      return;
    }
    if (exportHooks && !exportAbort && (e.code === 'BracketLeft' || e.code === 'BracketRight')) {
      e.preventDefault();
      e.stopImmediatePropagation();
      if (!e.repeat) {
        if (e.code === 'BracketLeft') setInPoint();
        else setOutPoint();
      }
      return;
    }
    const isPanKey = PAN_KEYS.has(e.code);
    if (!isPanKey && e.code !== 'Space') return;
    if (!isPanKey && root.contains(e.target as Node)) return;
    e.preventDefault();e.stopImmediatePropagation();
    if (!isPanKey) {
      if (!e.repeat) play.click();
      return;
    }
    panShift = e.shiftKey;
    if (e.repeat || locked) return;
    const wasIdle = heldPan.size === 0;
    heldPan.add(e.code);
    if (wasIdle) {
      // Immediate first frame step removes OS key-repeat delay while keeping taps crisp.
      stepHeldPan(1 / 60);
    }
    ensurePanLoop();
  },{capture:true,signal:abort.signal});
  doc.addEventListener('keyup', e => {
    if (e.code === 'ShiftLeft' || e.code === 'ShiftRight') {
      panShift = false;
      return;
    }
    if (!PAN_KEYS.has(e.code)) return;
    heldPan.delete(e.code);
    if (heldPan.size === 0) stopPanLoop();
  }, { capture: true, signal: abort.signal });
  view?.addEventListener('blur', clearHeldPan, { signal: abort.signal });
  doc.addEventListener('visibilitychange', () => {
    if (doc.hidden) clearHeldPan();
  }, { signal: abort.signal });
  abort.signal.addEventListener('abort', clearHeldPan);
  let x=0,y=0;
  stage?.addEventListener('pointerdown',e=>{
    if (locked) return;
    x=e.clientX;y=e.clientY;
    stage.setPointerCapture(e.pointerId);
    e.stopImmediatePropagation();
  },{capture:true,signal:abort.signal});
  stage?.addEventListener('pointermove',e=>{
    if (!stage.hasPointerCapture(e.pointerId)) return;
    const unit=Math.max(12,stage.clientWidth/17);
    const dx=(x-e.clientX)/unit, dy=(e.clientY-y)/unit;
    if (Math.abs(dx) >= 1 / 64 || Math.abs(dy) >= 1 / 64) {
      pan(dx,dy);
      x=e.clientX;
      y=e.clientY;
    }
  },{signal:abort.signal});
  doc.body.append(root);
  const MAX_CHAT_ROWS = 120;
  const MAX_TIMELINE_MARKERS = 200;
  const MAX_COMPAT_MOBS = 150;
  const MAX_STAT_ROWS = 250;
  type ParsedChatEntry = {
    line: ReplayChatItem;
    plain: string;
    plainLower: string;
    cat: Exclude<ReplayChatCategory, 'all'>;
  };
  const parsedChatCache = new WeakMap<ReplayChatItem, ParsedChatEntry>();
  let lastMarkers='',lastChat='',lastZLabelsKey='',lastFollowCompatKey='',lastStat='',lastPicker='';
  let lastMobsRef: ReplayState['mobs'] | undefined;
  let lastZLevelsRef: ReplayState['z_levels'] | undefined;
  let lastMobsLocale: Locale | undefined;
  let lastMobsMaxZ = -1;
  let lastFollowCompatFollow: number | undefined;
  let lastMarkersRef: ReplayState['markers'] | undefined;
  let lastMarkersMeta = '';
  let lastChatRef: ReplayState['chat'] | undefined;
  let lastChatHead: ReplayChatItem | undefined;
  let lastChatTail: ReplayChatItem | undefined;
  let cachedChatEntries: ParsedChatEntry[] = [];
  let cachedChatCounts: Record<ReplayChatCategory, number> = {
    all: 0,
    say: 0,
    radio: 0,
    combat: 0,
    system: 0,
    ooc: 0,
  };
  let renderedChatLines: ReplayChatItem[] = [];
  let renderedChatModeKey = '';
  let logListHasEmpty = false;
  const chatFilterButtons = new Map<ReplayChatCategory, HTMLButtonElement>();
  let lastStatRef: ReplayState['statpanels'] | undefined;
  let lastStatKeyFast = '';
  let lastDockStatMeta = '';
  let statDomMode: 'none' | 'empty' | 'dock-summary' | 'snap' = 'none';
  let statRowPool: { row: HTMLDivElement; left: HTMLSpanElement; right: HTMLSpanElement }[] = [];
  let statTabsEl: HTMLDivElement | null = null;
  let statTabsKey = '';
  let statEmptyEl: HTMLDivElement | null = null;
  let lastBarPlayText = '';
  let lastBarMiniPlayText = '';
  let lastBarCounterText = '';
  let lastBarMiniCounterText = '';
  let lastBarCoordsHidden: boolean | null = null;
  let lastBarCoordsText = '';
  let lastBarSliderMin = '';
  let lastBarSliderMax = '';
  let lastBarSliderVal = '';
  let lastBarSpeedVal = '';
  let lastBarLightingKey = '';
  let lastBarLocked: boolean | null = null;
  let lastBarPickerKey = '';
  let lastBarZVal = '';
  let lastBarMinimapZVal = '';
  let lastBarFollowVal = '';
  let pickerMobRowRefs = new Map<number, {
    coordEl: HTMLSpanElement;
    subEl: HTMLSpanElement | null;
    target: ReplayMinimapHighlight;
    mob: ReplayMob;
  }>();

  pickerSearch.addEventListener('input', () => {
    pickerQuery = pickerSearch.value;
    lastPicker = '';
    renderPicker();
  }, { signal: abort.signal });
  pickerSearch.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') {
      panelMode = 'none';
      syncPanels();
      pickerSearch.blur();
      e.preventDefault();
      return;
    }
    if (e.key === 'Enter') {
      const s = latestState;
      const parsed = s ? parseReplayCoordQuery(pickerSearch.value, s.z, s.max_x, s.max_y, s.max_z) : null;
      if (parsed) {
        panelMode = 'none';
        syncPanels();
        pickerSearch.blur();
        control({ action: 'jump', x: parsed.x, y: parsed.y, z: parsed.z });
        e.preventDefault();
        return;
      }
      const firstBtn = pickerList.querySelector<HTMLButtonElement>('button.picker-item');
      if (firstBtn) {
        firstBtn.click();
        e.preventDefault();
      }
    }
  }, { signal: abort.signal });

  chatSearch.addEventListener('input', () => {
    chatQuery = chatSearch.value;
    lastChat = '';
    renderChat(false);
  }, { signal: abort.signal });
  chatSearch.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') {
      panelMode = 'none';
      syncPanels();
      chatSearch.blur();
      e.preventDefault();
    }
  }, { signal: abort.signal });

  function markerGlyph(kind: string | undefined): string {
    if (kind === 'death') return '☠';
    if (kind === 'explosion') return '💥';
    if (kind === 'bookmark') return '🔖';
    return '📍';
  }

  const EMPTY_CHUNK_MAP = new Map<string, never[]>();
  function resolveZLevels(s: ReplayState): ReplayZLevelMeta[] {
    if (Array.isArray(s.z_levels) && s.z_levels.length > 0) return s.z_levels;
    const maxZ = Math.max(1, Math.min(256, Math.trunc(s.max_z || 1)));
    const inferred = inferReplayZLevels(
      { map_name: '', max_x: s.max_x ?? 255, max_y: s.max_y ?? 255, max_z: maxZ },
      s.mobs,
      s.mobs,
      EMPTY_CHUNK_MAP,
    );
    // Without archive chunk data, avoid falsely marking levels unrecorded.
    return inferred.map(({ recorded: _r, ...rest }) => rest);
  }

  function formatCoord(cx: number | undefined, cy: number | undefined, cz: number | undefined, zLevels?: readonly ReplayZLevelMeta[]): string {
    if (cx === undefined || cy === undefined || !Number.isFinite(cx) || !Number.isFinite(cy)) return '';
    if (cz === undefined || !Number.isFinite(cz)) return `${Math.trunc(cx)},${Math.trunc(cy)}`;
    const tz = Math.trunc(cz);
    const zl = zLevels?.find(item => item.z === tz);
    const shortZ = zl?.name ? `Z${tz} ${zl.name.length > 12 ? zl.name.slice(0, 11) + '…' : zl.name}` : `Z${tz}`;
    return `${Math.trunc(cx)},${Math.trunc(cy)} · ${shortZ}`;
  }

  function decodeCurrentMinimapGrid(s: ReplayState, targetZ: number): { grid: Uint8Array | null; rev: number; recorded: boolean } {
    const mm = s.minimap;
    if (mm && Math.trunc(mm.z) === Math.trunc(targetZ)) {
      const key = `${mm.z}:${mm.rev}:${mm.max_x}x${mm.max_y}:${mm.grid_b64.length}`;
      if (key !== decodedGridKey) {
        decodedGridKey = key;
        decodedGrid = mm.grid_b64 ? decodeBase64Grid(mm.grid_b64, mm.max_x * mm.max_y) : null;
      }
      return { grid: decodedGrid, rev: mm.rev, recorded: mm.recorded };
    }
    const zl = resolveZLevels(s).find(item => item.z === Math.trunc(targetZ));
    return { grid: null, rev: 0, recorded: zl?.recorded ?? true };
  }

  function renderMinimap() {
    const s = latestState;
    if (!s || locked || panelMode !== 'picker') return;
    const zLevels = resolveZLevels(s);
    const maxZ = Math.max(1, s.max_z || 1);
    previewZ = Math.max(1, Math.min(maxZ, Math.trunc(previewZ || s.z)));
    const zl = zLevels.find(item => item.z === previewZ);
    const playersByZ = countPlayersByZFast(s.mobs);
    const pCount = playersByZ.get(previewZ) ?? 0;
    const areaCount = (zl?.areas ?? []).filter(a => !isSpaceAreaName(a.name)).length;
    const mm = decodeCurrentMinimapGrid(s, previewZ);
    const recorded = zl?.recorded !== undefined ? zl.recorded : mm.recorded;

    minimapZSel.value = String(previewZ);
    minimapCenterBtn.textContent = previewZ !== s.z ? tr('minimapCurrentZBtn') : tr('minimapCenterBtn');
    minimapRecBadge.textContent = recorded ? tr('minimapRecordedBadge') : tr('minimapUnrecordedBadge');
    minimapRecBadge.className = 'minimap-badge' + (recorded ? ' recorded' : '');
    const countParts: string[] = [];
    if (pCount > 0) countParts.push(tr('players', { n: pCount }));
    if (areaCount > 0) countParts.push(tr('minimapAreasCount', { n: areaCount }));
    minimapCountText.textContent = countParts.join(' · ');

    renderReplayMinimap(minimapCanvas, {
      z: previewZ,
      maxX: s.minimap && Math.trunc(s.minimap.z) === previewZ ? s.minimap.max_x : (s.max_x ?? 255),
      maxY: s.minimap && Math.trunc(s.minimap.z) === previewZ ? s.minimap.max_y : (s.max_y ?? 255),
      rev: mm.rev,
      recorded,
      grid: mm.grid,
      zLevel: zl,
      locale,
      mobs: s.mobs,
      follow: s.follow,
      markers: s.markers,
      cameraX: s.x ?? s.camera?.[0],
      cameraY: s.y ?? s.camera?.[1],
      cameraZ: s.z,
      hoveredAreaName,
      hoveredPlayerId,
      highlight: hoveredListTarget,
    });
  }

  minimapZSel.addEventListener('change', () => {
    const nextZ = Math.max(1, Number.parseInt(minimapZSel.value, 10) || 1);
    previewZ = nextZ;
    hoveredAreaName = null;
    hoveredPlayerId = null;
    minimapCaption.textContent = tr('minimapCaptionIdle');
    control({ action: 'minimap', z: nextZ });
    renderMinimap();
  }, { signal: abort.signal });

  minimapCenterBtn.addEventListener('click', () => {
    const s = latestState;
    if (!s || locked) return;
    if (previewZ !== s.z) {
      previewZ = s.z;
      hoveredAreaName = null;
      hoveredPlayerId = null;
      if (s.minimap?.z !== previewZ) control({ action: 'minimap', z: previewZ });
      renderMinimap();
      return;
    }
    const zl = resolveZLevels(s).find(item => item.z === previewZ);
    const named = (zl?.areas ?? []).filter(a => !isSpaceAreaName(a.name));
    const tx = named[0]?.cx ?? Math.ceil((s.max_x ?? 255) / 2);
    const ty = named[0]?.cy ?? Math.ceil((s.max_y ?? 255) / 2);
    control({ action: 'jump', x: tx, y: ty, z: previewZ });
  }, { signal: abort.signal });

  const minimapHitFromEvent = (ev: MouseEvent) => {
    const s = latestState;
    if (!s) return null;
    const rect = minimapCanvas.getBoundingClientRect();
    const cw = minimapCanvas.width || 280;
    const ch = minimapCanvas.height || 280;
    const cx = rect.width > 0 ? ((ev.clientX - rect.left) / rect.width) * cw : ev.offsetX;
    const cy = rect.height > 0 ? ((ev.clientY - rect.top) / rect.height) * ch : ev.offsetY;
    const zl = resolveZLevels(s).find(item => item.z === previewZ);
    return hitTestReplayMinimap(cx, cy, cw, ch, {
      z: previewZ,
      maxX: s.minimap && Math.trunc(s.minimap.z) === previewZ ? s.minimap.max_x : (s.max_x ?? 255),
      maxY: s.minimap && Math.trunc(s.minimap.z) === previewZ ? s.minimap.max_y : (s.max_y ?? 255),
      zLevel: zl,
      mobs: s.mobs,
      markers: s.markers,
    });
  };

  minimapCanvas.addEventListener('pointermove', (ev) => {
    if (locked || !latestState) return;
    const hit = minimapHitFromEvent(ev);
    if (!hit) return;
    const nextArea = hit.area?.name ?? null;
    const nextPlayer = hit.player?.id ?? null;
    const changed = nextArea !== hoveredAreaName || nextPlayer !== hoveredPlayerId;
    hoveredAreaName = nextArea;
    hoveredPlayerId = nextPlayer;
    minimapCanvas.style.cursor = hit.player ? 'pointer' : 'crosshair';

    const parts = [`(${hit.x}, ${hit.y}) · Z${previewZ}`];
    if (hit.area) parts.push(`${hit.area.is_ruin ? tr('minimapRuinTag') : ''}${hit.area.name}`);
    if (hit.player) parts.push(`👤 ${hit.player.name || `#${hit.player.id}`}`);
    else if (hit.marker) parts.push(`${markerGlyph(hit.marker.kind)} ${replayMarkerLabel(locale, hit.marker.kind, hit.marker.label)}`);
    minimapCaption.textContent = parts.join(' · ');

    if (minimapDragging) {
      const tileKey = `${hit.x},${hit.y}`;
      if (tileKey !== lastDragTile) {
        lastDragTile = tileKey;
        control({ action: 'jump', x: hit.x, y: hit.y, z: previewZ });
      }
    }
    if (changed) renderMinimap();
  }, { signal: abort.signal });

  minimapCanvas.addEventListener('pointerleave', () => {
    if (hoveredAreaName !== null || hoveredPlayerId !== null) {
      hoveredAreaName = null;
      hoveredPlayerId = null;
      renderMinimap();
    }
    minimapCaption.textContent = tr('minimapCaptionIdle');
  }, { signal: abort.signal });

  minimapCanvas.addEventListener('pointerdown', (ev) => {
    if (ev.button !== 0 || locked || !latestState) return;
    const hit = minimapHitFromEvent(ev);
    if (!hit) return;
    if (hit.player) {
      control({ action: 'follow', mob_id: hit.player.id });
      return;
    }
    minimapDragging = true;
    lastDragTile = `${hit.x},${hit.y}`;
    try { minimapCanvas.setPointerCapture?.(ev.pointerId); } catch { /* ignore in JSDOM */ }
    control({ action: 'jump', x: hit.x, y: hit.y, z: previewZ });
    ev.preventDefault();
  }, { signal: abort.signal });

  const endMinimapDrag = (ev: PointerEvent) => {
    if (!minimapDragging) return;
    minimapDragging = false;
    lastDragTile = '';
    try {
      if (minimapCanvas.hasPointerCapture?.(ev.pointerId)) minimapCanvas.releasePointerCapture?.(ev.pointerId);
    } catch { /* ignore */ }
  };
  minimapCanvas.addEventListener('pointerup', endMinimapDrag, { signal: abort.signal });
  minimapCanvas.addEventListener('pointercancel', endMinimapDrag, { signal: abort.signal });

  function renderPicker() {
    const s = latestState;
    if (!s || locked) return;
    const zLevels = resolveZLevels(s);
    const classified = classifyReplayMobs(s.mobs);
    const locations = deriveReplayLocations(s.mobs, s.markers, s.z, (k, l) => replayMarkerLabel(locale, k, l), zLevels);
    // Exclude volatile mob `(x, y)` coordinates from the structural rebuild key so playing
    // ticks update `.p-coord` in-place instead of destroying `<button class="picker-item">`
    // nodes mid-click (which previously swallowed clicks on usernames).
    const pickerKey = JSON.stringify([
      locale,
      pickerTab,
      pickerQuery,
      s.follow ?? null,
      zLevels.map(zl => [zl.z, zl.name, zl.areas?.length ?? 0]),
      classified.players.map(m => [m.id, m.name, m.key ?? '', m.area ?? '']),
      classified.npcs.map(m => [m.id, m.name, m.area ?? '']),
      locations.map(l => [l.kind, l.name, l.z, l.tick ?? null, l.count ?? 0]),
    ]);
    if (pickerKey === lastPicker) {
      // Fast in-place coordinate refresh without touching DOM tree identity!
      for (const m of s.mobs) {
        const ref = pickerMobRowRefs.get(m.id);
        if (!ref) continue;
        ref.mob = m;
        const coordText = formatCoord(m.x, m.y, m.z, zLevels);
        if (ref.coordEl.textContent !== coordText) ref.coordEl.textContent = coordText;
        if (Number.isFinite(m.x) && Number.isFinite(m.y) && Number.isFinite(m.z)) {
          ref.target.x = m.x;
          ref.target.y = m.y;
          ref.target.z = m.z;
          ref.target.areaName = m.area;
        }
      }
      return;
    }
    lastPicker = pickerKey;
    pickerMobRowRefs = new Map();

    const q = pickerQuery.trim().toLowerCase();
    const matchesQuery = (...fields: (string | number | undefined)[]) => {
      if (!q) return true;
      return fields.some(f => f !== undefined && String(f).toLowerCase().includes(q));
    };

    const filteredPlayers = classified.players.filter(m =>
      matchesQuery(m.name, m.key, m.area, formatCoord(m.x, m.y, m.z, zLevels), m.id));
    const filteredLocations = locations.filter(loc =>
      matchesQuery(loc.name, loc.markerKind, formatCoord(loc.x, loc.y, loc.z, zLevels), loc.tick));
    const filteredMobs = classified.npcs.filter(m =>
      matchesQuery(m.name, m.key, m.area, formatCoord(m.x, m.y, m.z, zLevels), m.id));

    pickerTabs.replaceChildren();
    const tabs: { id: PickerTab; label: string; count: number }[] = [
      { id: 'players', label: tr('pickerTabPlayers'), count: classified.players.length },
      { id: 'locations', label: tr('pickerTabLocations'), count: locations.length },
      { id: 'mobs', label: tr('pickerTabMobs'), count: classified.npcs.length },
      { id: 'all', label: tr('pickerTabAll'), count: classified.players.length + locations.length + classified.npcs.length },
    ];
    for (const tab of tabs) {
      const b = el('button', pickerTabs);
      b.type = 'button';
      b.textContent = `${tab.label} (${tab.count})`;
      b.dataset.pickerTab = tab.id;
      b.setAttribute('aria-pressed', String(pickerTab === tab.id));
      bindInstantActivate(b, () => {
        pickerTab = tab.id;
        lastPicker = '';
        renderPicker();
      });
    }
    if (s.follow != null) {
      const freeBtn = el('button', pickerTabs);
      freeBtn.type = 'button';
      freeBtn.textContent = tr('pickerFreeCam');
      freeBtn.className = 'picker-free';
      bindInstantActivate(freeBtn, () => {
        panelMode = 'none';
        syncPanels();
        control({ action: 'follow', mob_id: undefined });
      });
    }

    pickerList.replaceChildren();
    let rendered = 0;
    const LIMIT = 150;

    const bindHoverHighlight = (row: HTMLButtonElement, target: ReplayMinimapHighlight | null) => {
      row.addEventListener('pointerenter', () => {
        hoveredListTarget = target;
        renderMinimap();
      });
      row.addEventListener('pointerleave', () => {
        if (hoveredListTarget === target) {
          hoveredListTarget = null;
          renderMinimap();
        }
      });
    };

    const parsedCoords = parseReplayCoordQuery(pickerQuery, s.z, s.max_x, s.max_y, s.max_z);
    if (parsedCoords) {
      const row = el('button', pickerList);
      row.type = 'button';
      row.className = 'picker-item jump-coord';
      const badge = el('span', row);
      badge.className = 'p-badge';
      badge.textContent = '🎯';
      const main = el('span', row);
      main.className = 'p-main';
      const title = el('span', main);
      title.className = 'p-title';
      title.textContent = tr('pickerJumpCoords', parsedCoords);
      bindHoverHighlight(row, { x: parsedCoords.x, y: parsedCoords.y, z: parsedCoords.z });
      bindInstantActivate(row, () => {
        panelMode = 'none';
        syncPanels();
        control({ action: 'jump', x: parsedCoords.x, y: parsedCoords.y, z: parsedCoords.z });
      });
      rendered++;
    }

    const pushMob = (m: ReplayMob, iconChar: string) => {
      if (rendered >= LIMIT) return;
      const row = el('button', pickerList);
      row.type = 'button';
      row.className = 'picker-item' + (s.follow === m.id ? ' active' : '');
      row.dataset.mobId = String(m.id);
      if (s.follow === m.id) row.setAttribute('aria-current', 'true');
      const badge = el('span', row);
      badge.className = 'p-badge';
      badge.textContent = iconChar;
      const main = el('span', row);
      main.className = 'p-main';
      const title = el('span', main);
      title.className = 'p-title';
      title.textContent = m.name || `#${m.id}`;
      let subEl: HTMLSpanElement | null = null;
      const subParts: string[] = [];
      if (m.key && m.key.trim() && m.key.trim().toLowerCase() !== (m.name || '').trim().toLowerCase()) {
        subParts.push(`@${m.key.trim()}`);
      }
      if (m.area && m.area.trim()) subParts.push(m.area.trim());
      if (subParts.length) {
        subEl = el('span', main);
        subEl.className = 'p-sub';
        subEl.textContent = subParts.join(' · ');
      }
      const coordEl = el('span', row);
      coordEl.className = 'p-coord';
      coordEl.textContent = formatCoord(m.x, m.y, m.z, zLevels);
      const target: ReplayMinimapHighlight = {
        x: Number.isFinite(m.x) ? m.x : s.x ?? 1,
        y: Number.isFinite(m.y) ? m.y : s.y ?? 1,
        z: Number.isFinite(m.z) ? m.z : s.z,
        areaName: m.area,
        label: m.name,
      };
      if (Number.isFinite(m.x) && Number.isFinite(m.y) && Number.isFinite(m.z)) {
        bindHoverHighlight(row, target);
      }
      const rowRef = { coordEl, subEl, target, mob: m };
      pickerMobRowRefs.set(m.id, rowRef);
      bindInstantActivate(row, () => {
        const cur = rowRef.mob;
        panelMode = 'none';
        syncPanels();
        control({ action: 'follow', mob_id: cur.id });
      });
      rendered++;
    };

    const pushLocation = (loc: ReplayLocation) => {
      if (rendered >= LIMIT) return;
      const row = el('button', pickerList);
      row.type = 'button';
      row.className = 'picker-item';
      row.dataset.locKind = loc.kind;
      const badge = el('span', row);
      badge.className = 'p-badge';
      badge.textContent = loc.kind === 'area' ? '📍' : markerGlyph(loc.markerKind);
      const main = el('span', row);
      main.className = 'p-main';
      const title = el('span', main);
      title.className = 'p-title';
      title.textContent = loc.name;
      const subParts: string[] = [];
      if (loc.kind === 'area' && loc.count) subParts.push(tr('pickerAreaCount', { n: loc.count }));
      if (loc.tick !== undefined) subParts.push(tr('tickCounter', { tick: loc.tick, last: s.last }));
      if (subParts.length) {
        const sub = el('span', main);
        sub.className = 'p-sub';
        sub.textContent = subParts.join(' · ');
      }
      const coordEl = el('span', row);
      coordEl.className = 'p-coord';
      coordEl.textContent = formatCoord(loc.x, loc.y, loc.z, zLevels);
      bindHoverHighlight(row, {
        x: loc.x,
        y: loc.y,
        z: loc.z,
        ...(loc.kind === 'area' ? { areaName: loc.name } : {}),
        label: loc.name,
      });
      bindInstantActivate(row, () => {
        panelMode = 'none';
        syncPanels();
        control({
          action: 'jump',
          x: loc.x,
          y: loc.y,
          z: loc.z,
          ...(loc.tick !== undefined ? { tick: loc.tick } : {}),
        });
      });
      rendered++;
    };

    if (pickerTab === 'all' || pickerTab === 'players') {
      for (const m of filteredPlayers) pushMob(m, '👤');
    }
    if (pickerTab === 'all' || pickerTab === 'locations') {
      for (const loc of filteredLocations) pushLocation(loc);
    }
    if (pickerTab === 'all' || pickerTab === 'mobs') {
      for (const m of filteredMobs) pushMob(m, '🐾');
    }

    if (rendered === 0) {
      const empty = el('div', pickerList);
      empty.className = 'empty';
      empty.textContent = tr('pickerEmpty');
    }
  }

  function chatCategoryLabel(cat: ReplayChatCategory): string {
    switch (cat) {
      case 'say': return tr('chatFilterSay');
      case 'radio': return tr('chatFilterRadio');
      case 'combat': return tr('chatFilterCombat');
      case 'system': return tr('chatFilterSystem');
      case 'ooc': return tr('chatFilterOoc');
      default: return tr('chatFilterAll');
    }
  }

  function getParsedChatEntry(line: ReplayChatItem): ParsedChatEntry {
    let entry = parsedChatCache.get(line);
    if (!entry) {
      const plain = line.text.replace(/<[^>]+>/g, '').trim();
      const cat = classifyReplayChatCategory(line);
      entry = { line, plain, plainLower: plain.toLowerCase(), cat };
      parsedChatCache.set(line, entry);
    }
    return entry;
  }

  function buildChatRow(entry: ParsedChatEntry, currentZ: number): HTMLButtonElement {
    const { line, plain, cat } = entry;
    const hasExplicitCoords = typeof line.x === 'number' && Number.isFinite(line.x)
      && typeof line.y === 'number' && Number.isFinite(line.y);
    const explicitZ = typeof line.z === 'number' && Number.isFinite(line.z) ? Math.trunc(line.z) : undefined;
    const row = doc.createElement('button');
    row.type = 'button';
    row.className = 'log-item';
    row.dataset.chatCat = cat;
    const tickSpan = el('span', row);
    tickSpan.className = 'log-tick';
    tickSpan.textContent = String(line.tick);
    if (chatCategory === 'all') {
      const catSpan = el('span', row);
      catSpan.className = 'log-cat';
      catSpan.dataset.cat = cat;
      catSpan.textContent = chatCategoryLabel(cat);
    }
    const msgSpan = el('span', row);
    msgSpan.className = 'log-msg';
    msgSpan.textContent = plain;
    if (hasExplicitCoords) {
      const pill = el('span', row);
      pill.className = 'coord-pill';
      const cx = Math.trunc(line.x!), cy = Math.trunc(line.y!);
      pill.textContent = explicitZ !== undefined && explicitZ !== currentZ
        ? `📍 ${cx},${cy} Z${explicitZ}`
        : `📍 ${cx},${cy}`;
      row.title = tr('chatJumpCoordTitle', { tick: line.tick, x: cx, y: cy, z: explicitZ ?? currentZ });
    }
    row.onclick = () => {
      if (!locked) {
        if (hasExplicitCoords) {
          control({
            action: 'jump',
            tick: line.tick,
            x: Math.trunc(line.x!),
            y: Math.trunc(line.y!),
            ...(explicitZ !== undefined ? { z: explicitZ } : {}),
          });
          return;
        }
        const matched = resolveChatMobCoords(plain, latestState?.mobs ?? []);
        if (matched) {
          control({ action: 'jump', tick: line.tick, x: matched.x, y: matched.y, z: matched.z });
          return;
        }
      }
      control({ action: 'seek', tick: line.tick });
    };
    return row;
  }

  function renderChat(scrollBottom: boolean) {
    const s = latestState;
    if (!s) return;
    if (!dockChatEl && panelMode !== 'chat') return;
    const head = s.chat.length ? s.chat[0] : undefined;
    const tail = s.chat.length ? s.chat[s.chat.length - 1] : undefined;
    const chatChanged = s.chat !== lastChatRef || head !== lastChatHead || tail !== lastChatTail;
    if (chatChanged) {
      lastChatRef = s.chat;
      lastChatHead = head;
      lastChatTail = tail;
      const counts: Record<ReplayChatCategory, number> = {
        all: s.chat.length,
        say: 0,
        radio: 0,
        combat: 0,
        system: 0,
        ooc: 0,
      };
      const entries: ParsedChatEntry[] = new Array(s.chat.length);
      for (let i = 0; i < s.chat.length; i++) {
        const entry = getParsedChatEntry(s.chat[i]);
        entries[i] = entry;
        counts[entry.cat]++;
      }
      cachedChatEntries = entries;
      cachedChatCounts = counts;
    }
    const q = chatQuery.trim().toLowerCase();
    const modeKey = `${locale}|${chatCategory}|${q}|${s.z}`;
    const fastKey = `${modeKey}|${s.chat.length}`;
    if (!chatChanged && fastKey === lastChat) return;
    lastChat = fastKey;

    // Create chat filter pills once and update labels/pressed states in place.
    for (const cat of REPLAY_CHAT_CATEGORIES) {
      let b = chatFilterButtons.get(cat);
      if (!b) {
        b = button('', () => {
          if (chatCategory === cat) return;
          chatCategory = cat;
          lastChat = '';
          renderChat(false);
        }, chatFilters);
        b.dataset.chatFilter = cat;
        chatFilterButtons.set(cat, b);
      }
      const count = cachedChatCounts[cat];
      const label = count > 0 ? `${chatCategoryLabel(cat)} (${count})` : chatCategoryLabel(cat);
      if (b.textContent !== label) b.textContent = label;
      const pressed = String(chatCategory === cat);
      if (b.getAttribute('aria-pressed') !== pressed) b.setAttribute('aria-pressed', pressed);
    }

    const filtered = (chatCategory === 'all' && !q)
      ? cachedChatEntries
      : cachedChatEntries.filter(entry => {
          if (chatCategory !== 'all' && entry.cat !== chatCategory) return false;
          if (!q) return true;
          return entry.plainLower.includes(q) || String(entry.line.tick).includes(q);
        });
    if (dockChatMeta) {
      const metaText = s.chat.length
        ? (chatCategory !== 'all' || q ? `${filtered.length} / ${s.chat.length}` : String(s.chat.length))
        : '';
      if (dockChatMeta.textContent !== metaText) dockChatMeta.textContent = metaText;
    }
    const lines = filtered.length > MAX_CHAT_ROWS ? filtered.slice(-MAX_CHAT_ROWS) : filtered;

    if (!s.chat.length || !lines.length) {
      const emptyMsg = !s.chat.length ? tr('chatEmpty') : tr('chatNoMatch');
      if (!logListHasEmpty || logList.firstElementChild?.textContent !== emptyMsg) {
        logList.replaceChildren();
        const empty = el('div', logList);
        empty.className = 'empty';
        empty.textContent = emptyMsg;
      }
      renderedChatLines = [];
      renderedChatModeKey = modeKey;
      logListHasEmpty = true;
      return;
    }

    // Incremental append/shift fast-path avoids clearing & recreating ~600 DOM nodes per tick during 4x playback.
    let updatedIncrementally = false;
    if (renderedChatModeKey === modeKey && !logListHasEmpty && renderedChatLines.length > 0) {
      const firstNew = lines[0].line;
      let shift = -1;
      for (let i = 0; i < renderedChatLines.length; i++) {
        if (renderedChatLines[i] === firstNew) {
          shift = i;
          break;
        }
      }
      if (shift >= 0) {
        const kept = renderedChatLines.length - shift;
        if (kept <= lines.length) {
          let overlapOk = true;
          for (let k = 1; k < kept; k++) {
            if (renderedChatLines[shift + k] !== lines[k].line) {
              overlapOk = false;
              break;
            }
          }
          if (overlapOk) {
            for (let i = 0; i < shift; i++) logList.firstElementChild?.remove();
            if (kept < lines.length) {
              const frag = doc.createDocumentFragment();
              for (let k = kept; k < lines.length; k++) {
                frag.append(buildChatRow(lines[k], s.z));
              }
              logList.append(frag);
            }
            renderedChatLines = lines.map(e => e.line);
            updatedIncrementally = true;
          }
        }
      }
    }

    if (!updatedIncrementally) {
      const frag = doc.createDocumentFragment();
      for (let i = 0; i < lines.length; i++) {
        frag.append(buildChatRow(lines[i], s.z));
      }
      logList.replaceChildren(frag);
      renderedChatLines = lines.map(e => e.line);
      renderedChatModeKey = modeKey;
      logListHasEmpty = false;
    }
    if (scrollBottom && !q && chatCategory === 'all') {
      logList.scrollTop = logList.scrollHeight;
    }
  }

  function syncStatRowsInPlace(rows: readonly (readonly [string, string, ...unknown[]])[], appendEmptyText?: string) {
    const limit = Math.min(rows.length, MAX_STAT_ROWS);
    // Ensure statEmptyEl is detached before adjusting rows so empty stays at the end.
    if (statEmptyEl && statEmptyEl.parentElement === statBox) statEmptyEl.remove();
    while (statRowPool.length > limit) {
      statRowPool.pop()!.row.remove();
    }
    for (let i = 0; i < limit; i++) {
      const [k, v] = rows[i];
      let slot = statRowPool[i];
      if (!slot) {
        const row = el('div', statBox);
        row.className = 'stat-row';
        const left = el('span', row);
        const right = el('span', row);
        slot = { row, left, right };
        statRowPool.push(slot);
      }
      if (slot.left.textContent !== k) slot.left.textContent = k;
      if (slot.right.textContent !== v) slot.right.textContent = v;
    }
    if (appendEmptyText !== undefined) {
      if (!statEmptyEl) {
        statEmptyEl = doc.createElement('div');
        statEmptyEl.className = 'empty';
      }
      if (statEmptyEl.textContent !== appendEmptyText) statEmptyEl.textContent = appendEmptyText;
      statBox.append(statEmptyEl);
    }
  }

  function renderStatBox(s: ReplayState) {
    const classified = (dockStatMeta || (dockStatEl && (!s.statpanels || !s.statpanels.panels.length)))
      ? classifyReplayMobs(s.mobs)
      : null;
    if (dockStatMeta && classified) {
      const playersCount = classified.players.length;
      const parts = [tr('tickCounter', { tick: s.tick, last: s.last })];
      if (!s.pov && typeof s.x === 'number' && typeof s.y === 'number') {
        parts.push(tr('coordsReadout', { x: Math.trunc(s.x), y: Math.trunc(s.y), z: s.z }));
      }
      if (playersCount > 0) parts.push(tr('players', { n: playersCount }));
      const nextMeta = parts.join(' · ');
      if (nextMeta !== lastDockStatMeta) {
        lastDockStatMeta = nextMeta;
        dockStatMeta.textContent = nextMeta;
      }
    }
    if (!dockStatEl && panelMode !== 'status') return;
    const snap = s.statpanels;
    const fastMeta = dockStatEl && (!snap || !snap.panels.length)
      ? `${locale}|${s.tick}|${s.last}|${s.z}|${s.mobs.length}|${classified?.players.length ?? 0}|${s.follow ?? ''}`
      : `${locale}|${activeStatTab ?? ''}`;
    if (snap === lastStatRef && fastMeta === lastStatKeyFast && lastStat === 'ok') return;
    lastStatRef = snap;
    lastStatKeyFast = fastMeta;
    lastStat = 'ok';

    if (!snap || !snap.panels.length) {
      if (statTabsEl) {
        statTabsEl.remove();
        statTabsEl = null;
        statTabsKey = '';
      }
      if (dockStatEl) {
        if (statDomMode !== 'dock-summary') {
          statBox.replaceChildren();
          statRowPool = [];
          statEmptyEl = null;
          statDomMode = 'dock-summary';
        }
        const zLevels = resolveZLevels(s);
        const curZ = zLevels.find(zl => zl.z === s.z);
        const playersCount = (classified ?? classifyReplayMobs(s.mobs)).players.length;
        const followed = s.follow != null ? s.mobs.find(m => m.id === s.follow) : undefined;
        const summaryRows: [string, string][] = [
          [tr('tickAria'), `${s.tick} / ${s.last}`],
          [tr('zLevelAria'), curZ ? formatZLevelLabel(curZ, locale) : `Z${s.z}`],
          [tr('pickerTabPlayers'), String(playersCount)],
        ];
        if (followed) {
          summaryRows.push([tr('followMobAria'), followed.name || `#${followed.id}`]);
        }
        syncStatRowsInPlace(summaryRows, tr('statusEmpty'));
      } else {
        if (statDomMode !== 'empty') {
          statBox.replaceChildren();
          statRowPool = [];
          statEmptyEl = el('div', statBox);
          statEmptyEl.className = 'empty';
          statDomMode = 'empty';
        }
        const emptyText = tr('statusEmpty');
        if (statEmptyEl && statEmptyEl.textContent !== emptyText) statEmptyEl.textContent = emptyText;
      }
      return;
    }

    if (statDomMode !== 'snap') {
      statBox.replaceChildren();
      statRowPool = [];
      statTabsEl = null;
      statTabsKey = '';
      statEmptyEl = null;
      statDomMode = 'snap';
    }
    if (!snap.panels.some(p => p.name === activeStatTab)) activeStatTab = null;
    const current = snap.panels.find(p => p.name === (activeStatTab ?? snap.active)) ?? snap.panels[0];
    if (snap.panels.length > 1) {
      const nextTabsKey = `${current.name}|${snap.panels.map(p => p.name).join('\0')}`;
      if (nextTabsKey !== statTabsKey) {
        statTabsKey = nextTabsKey;
        if (!statTabsEl) {
          statTabsEl = doc.createElement('div');
          statTabsEl.className = 'stat-tabs';
          statBox.prepend(statTabsEl);
        } else {
          statTabsEl.replaceChildren();
        }
        for (const p of snap.panels) {
          const b = button(p.name, () => {
            activeStatTab = p.name;
            lastStat = '';
            renderStatBox(s);
          }, statTabsEl);
          b.setAttribute('aria-pressed', String(p === current));
        }
      }
    } else if (statTabsEl) {
      statTabsEl.remove();
      statTabsEl = null;
      statTabsKey = '';
    }
    syncStatRowsInPlace(current.lines);
  }

  function applyStaticCopy() {
    root.setAttribute('aria-label', tr('hudAria'));
    slider.setAttribute('aria-label', tr('tickAria'));
    stepBack.setAttribute('aria-label', tr('stepBackAria'));
    stepFwd.setAttribute('aria-label', tr('stepForwardAria'));
    speedSel.setAttribute('aria-label', tr('speedAria'));
    lightingBtn.textContent = lightingLabel(currentLighting);
    lightingBtn.title = tr('lightingAria');
    lightingBtn.setAttribute('aria-label', tr('lightingAria'));
    z.setAttribute('aria-label', tr('zLevelAria'));
    minimapZSel.setAttribute('aria-label', tr('minimapPreviewAria'));
    minimapCaption.textContent = tr('minimapCaptionIdle');
    followCompat.setAttribute('aria-label', tr('followMobAria'));
    pickerBtn.setAttribute('aria-label', tr('pickerAria'));
    pickerSearch.placeholder = tr('pickerSearchPlaceholder');
    pickerSearch.setAttribute('aria-label', tr('pickerAria'));
    chatSearch.placeholder = tr('chatSearchPlaceholder');
    chatSearch.setAttribute('aria-label', tr('chatSearchPlaceholder'));
    chatBtn.textContent = tr('chat');
    statBtn.textContent = tr('status');
    if (sidebarBtn) sidebarBtn.textContent = tr('sidebar');
    if (dockStatTitle) dockStatTitle.textContent = tr('status');
    if (dockChatTitle) dockChatTitle.textContent = tr('chat');
    exportBtn.textContent = '🎬 ' + tr('exportBtn');
    expTitle.textContent = tr('exportTitle');
    expSetInBtn.textContent = tr('exportSetIn');
    expSetOutBtn.textContent = tr('exportSetOut');
    expAroundBtn.textContent = tr('exportPresetAround');
    expFullBtn.textContent = tr('exportPresetFull');
    expFormat.lbl.textContent = tr('exportFormat');
    expSpeed.lbl.textContent = tr('exportSpeed');
    expFps.lbl.textContent = tr('exportFps');
    expBitrate.lbl.textContent = tr('exportQuality');
    expWatermarkSpan.textContent = tr('exportWatermark');
    expOpenDirBtn.textContent = tr('openDirBtn');
    expHint.textContent = tr('exportHint');
    hideBtn.textContent = '▾ ' + tr('hideHud');
    hideBtn.title = tr('hideHudTitle');
    showBtn.textContent = '▴ ' + tr('showHud');
    showBtn.title = tr('showHudTitle');
    mainGrip.title = miniGrip.title = tr('dragHandle');
    mainGrip.setAttribute('aria-label', tr('dragHandle'));
    miniGrip.setAttribute('aria-label', tr('dragHandle'));
    closeBtn.textContent = tr('close');
  }

  function countPlayersByZFast(mobs: readonly ReplayMob[]): Map<number, number> {
    const byZ = new Map<number, number>();
    const { players } = classifyReplayMobs(mobs);
    for (let i = 0; i < players.length; i++) {
      const mz = players[i].z;
      if (!Number.isFinite(mz)) continue;
      const tz = Math.trunc(mz);
      byZ.set(tz, (byZ.get(tz) ?? 0) + 1);
    }
    return byZ;
  }

  function syncSelectOptionsInPlace(sel: HTMLSelectElement, entries: readonly (readonly [string, string])[]) {
    const opts = sel.options;
    if (opts.length === entries.length) {
      let valuesMatch = true;
      for (let i = 0; i < entries.length; i++) {
        if (opts[i].value !== entries[i][0]) {
          valuesMatch = false;
          break;
        }
      }
      if (valuesMatch) {
        for (let i = 0; i < entries.length; i++) {
          if (opts[i].textContent !== entries[i][1]) opts[i].textContent = entries[i][1];
        }
        return;
      }
    }
    const frag = doc.createDocumentFragment();
    for (let i = 0; i < entries.length; i++) {
      const o = doc.createElement('option');
      o.value = entries[i][0];
      o.textContent = entries[i][1];
      frag.append(o);
    }
    sel.replaceChildren(frag);
  }

  function sampleTimelineMarkers(s: ReplayState): ReplayState['markers'] {
    if (s.markers.length <= MAX_TIMELINE_MARKERS) return s.markers;
    const span = Math.max(1, s.last - s.first);
    const priority = (kind: string) => (kind === 'death' ? 3 : kind === 'explosion' ? 2 : 1);
    const buckets = new Map<number, ReplayState['markers'][number]>();
    for (let i = 0; i < s.markers.length; i++) {
      const m = s.markers[i];
      const slot = Math.max(0, Math.min(MAX_TIMELINE_MARKERS - 1, Math.floor(((m.tick - s.first) / span) * MAX_TIMELINE_MARKERS)));
      const prev = buckets.get(slot);
      if (!prev || priority(m.kind) > priority(prev.kind)) {
        buckets.set(slot, m);
      }
    }
    return [...buckets.values()];
  }

  function update(s:ReplayState) {
    latestState = s;
    locked=s.pov;
    playing=s.playing;
    const playText = tr(playing?'pause':'play');
    if (playText !== lastBarPlayText) {
      lastBarPlayText = playText;
      play.textContent = playText;
      miniPlay.setAttribute('aria-label', playText);
    }
    const miniPlayText = playing?'⏸':'▶';
    if (miniPlayText !== lastBarMiniPlayText) {
      lastBarMiniPlayText = miniPlayText;
      miniPlay.textContent = miniPlayText;
    }
    const counterText = tr('tickCounter',{tick:s.tick,last:s.last});
    if (counterText !== lastBarCounterText) {
      lastBarCounterText = counterText;
      counter.textContent = counterText;
    }
    const miniCounterText = `${s.tick}/${s.last}`;
    if (miniCounterText !== lastBarMiniCounterText) {
      lastBarMiniCounterText = miniCounterText;
      miniCounter.textContent = miniCounterText;
    }
    const camX = s.x ?? s.camera?.[0];
    const camY = s.y ?? s.camera?.[1];
    const hasCoords = !locked && typeof camX === 'number' && Number.isFinite(camX) && typeof camY === 'number' && Number.isFinite(camY);
    if (lastBarCoordsHidden !== !hasCoords) {
      lastBarCoordsHidden = !hasCoords;
      coordsBadge.hidden = !hasCoords;
    }
    if (hasCoords) {
      const coordsText = tr('coordsReadout', { x: Math.trunc(camX), y: Math.trunc(camY), z: s.z });
      if (coordsText !== lastBarCoordsText) {
        lastBarCoordsText = coordsText;
        coordsBadge.textContent = coordsText;
      }
    }
    const minStr = String(s.first);
    const maxStr = String(s.last);
    const tickStr = String(s.tick);
    if (minStr !== lastBarSliderMin) { lastBarSliderMin = minStr; slider.min = minStr; }
    if (maxStr !== lastBarSliderMax) { lastBarSliderMax = maxStr; slider.max = maxStr; }
    if (tickStr !== lastBarSliderVal) { lastBarSliderVal = tickStr; slider.value = tickStr; }
    const speedStr = String(speeds.includes(s.speed) ? s.speed : 1);
    if (speedStr !== lastBarSpeedVal) { lastBarSpeedVal = speedStr; speedSel.value = speedStr; }
    if (s.lighting_mode && REPLAY_LIGHTING_MODES.includes(s.lighting_mode)) {
      currentLighting = s.lighting_mode;
    }
    const lightKey = `${locale}|${currentLighting}`;
    if (lightKey !== lastBarLightingKey) {
      lastBarLightingKey = lightKey;
      lightingBtn.textContent = lightingLabel(currentLighting);
      lightingBtn.dataset.lighting = currentLighting;
    }
    if (lastBarLocked !== locked) {
      lastBarLocked = locked;
      lightingBtn.hidden = locked;
      z.hidden = pickerBtn.hidden = locked;
    }
    if (locked && panelMode === 'picker') {
      panelMode = 'none';
    }
    const nextSyncKey = `${collapsed}|${locked}|${panelMode}`;
    if (nextSyncKey !== lastSyncPanelsKey) {
      syncPanels();
    }

    const followedMob = s.follow != null ? s.mobs.find(m => m.id === s.follow) : undefined;
    const pickerBtnKey = `${locale}|${s.follow ?? ''}|${followedMob?.name ?? ''}`;
    if (pickerBtnKey !== lastBarPickerKey) {
      lastBarPickerKey = pickerBtnKey;
      if (followedMob) {
        pickerBtn.textContent = '🎯 ' + (followedMob.name || `#${followedMob.id}`);
        pickerBtn.title = tr('pickerFollowing', { name: followedMob.name || `#${followedMob.id}` });
        pickerBtn.classList.add('following');
      } else if (s.follow != null) {
        pickerBtn.textContent = `🎯 #${s.follow}`;
        pickerBtn.title = tr('pickerFollowing', { name: `#${s.follow}` });
        pickerBtn.classList.add('following');
      } else {
        pickerBtn.textContent = '🗺 ' + tr('pickerButton');
        pickerBtn.title = tr('pickerAria');
        pickerBtn.classList.remove('following');
      }
    }

    if (
      s.mobs !== lastMobsRef
      || s.z_levels !== lastZLevelsRef
      || s.max_z !== lastMobsMaxZ
      || locale !== lastMobsLocale
      || s.follow !== lastFollowCompatFollow
      || lastZLabelsKey === ''
    ) {
      lastMobsRef = s.mobs;
      lastZLevelsRef = s.z_levels;
      lastMobsMaxZ = s.max_z;
      lastMobsLocale = locale;
      lastFollowCompatFollow = s.follow;
      const zLevels = resolveZLevels(s);
      const playersByZ = countPlayersByZFast(s.mobs);
      const zEntries = zLevels.map(zl => [String(zl.z), formatZLevelLabel(zl, locale, playersByZ.get(zl.z))] as const);
      const zKey = JSON.stringify([locale, s.max_z, zEntries]);
      if (zKey !== lastZLabelsKey) {
        lastZLabelsKey = zKey;
        syncSelectOptionsInPlace(z, zEntries);
        syncSelectOptionsInPlace(minimapZSel, zEntries);
        lastBarZVal = '';
        lastBarMinimapZVal = '';
      }
      const classified = classifyReplayMobs(s.mobs);
      const compatMobs: ReplayMob[] = [];
      const seenCompat = new Set<number>();
      if (followedMob) {
        compatMobs.push(followedMob);
        seenCompat.add(followedMob.id);
      }
      for (let i = 0; i < classified.players.length && compatMobs.length < MAX_COMPAT_MOBS; i++) {
        const m = classified.players[i];
        if (!seenCompat.has(m.id)) {
          compatMobs.push(m);
          seenCompat.add(m.id);
        }
      }
      for (let i = 0; i < classified.npcs.length && compatMobs.length < MAX_COMPAT_MOBS; i++) {
        const m = classified.npcs[i];
        if (!seenCompat.has(m.id)) {
          compatMobs.push(m);
          seenCompat.add(m.id);
        }
      }
      const compatEntries: [string, string][] = [['', tr('freeCam')]];
      for (let i = 0; i < compatMobs.length; i++) {
        compatEntries.push([String(compatMobs[i].id), compatMobs[i].name]);
      }
      const compatKey = JSON.stringify([locale, compatEntries]);
      if (compatKey !== lastFollowCompatKey) {
        lastFollowCompatKey = compatKey;
        syncSelectOptionsInPlace(followCompat, compatEntries);
        lastBarFollowVal = '';
      }
    }
    const zVal = String(s.z);
    if (zVal !== lastBarZVal) { lastBarZVal = zVal; z.value = zVal; }
    if (panelMode !== 'picker') previewZ = s.z;
    const minimapZVal = String(previewZ);
    if (minimapZVal !== lastBarMinimapZVal) { lastBarMinimapZVal = minimapZVal; minimapZSel.value = minimapZVal; }
    const followVal = String(s.follow ?? '');
    if (followVal !== lastBarFollowVal) { lastBarFollowVal = followVal; followCompat.value = followVal; }

    const markersMeta = `${locale}|${s.first}|${s.last}|${s.markers.length}`;
    if (s.markers !== lastMarkersRef || markersMeta !== lastMarkersMeta || lastMarkers === '') {
      lastMarkersRef = s.markers;
      lastMarkersMeta = markersMeta;
      const visibleMarkers = sampleTimelineMarkers(s);
      const markerKey = JSON.stringify([locale, s.first, s.last, visibleMarkers]);
      if (markerKey !== lastMarkers) {
        lastMarkers = markerKey;
        const frag = doc.createDocumentFragment();
        const span = Math.max(1, s.last - s.first);
        for (const m of visibleMarkers) {
          const b = doc.createElement('button');
          b.type = 'button';
          b.onclick = () => {
            if (!locked && typeof m.x === 'number' && Number.isFinite(m.x) && typeof m.y === 'number' && Number.isFinite(m.y)) {
              control({
                action: 'seek',
                tick: m.tick,
                x: Math.trunc(m.x),
                y: Math.trunc(m.y),
                ...(typeof m.z === 'number' && Number.isFinite(m.z) ? { z: Math.trunc(m.z) } : {}),
              });
            } else {
              control({ action: 'seek', tick: m.tick });
            }
          };
          b.title = replayMarkerLabel(locale, m.kind, m.label) + ' · ' + m.tick;
          b.setAttribute('aria-label', b.title);
          b.style.left = 100 * (m.tick - s.first) / span + '%';
          b.style.background = m.kind === 'death' ? '#ff667d' : m.kind === 'explosion' ? '#ffb943' : '#5de5c7';
          frag.append(b);
        }
        marks.replaceChildren(frag);
      }
    }
    if (panelMode === 'picker') {
      renderPicker();
      renderMinimap();
    }
    renderChat(true);
    renderStatBox(s);
    if (exportHooks && !exportOpenedInitially && exportHooks.initialOpen) {
      exportOpenedInitially = true;
      panelMode = 'export';
      syncPanels();
    }
    updateClipTrack();
    if (panelMode === 'export') updateExportPanel();
  }
  function setLocale(next: Locale) {
    locale = detectDocumentLocale(doc, next);
    applyStaticCopy();
    lastMarkers = lastChat = lastZLabelsKey = lastFollowCompatKey = lastStat = lastPicker = '';
    lastDockStatMeta = lastBarPlayText = lastBarCounterText = lastBarCoordsText = lastBarLightingKey = lastBarPickerKey = '';
    renderedChatModeKey = '';
    lastMobsRef = undefined;
    lastZLevelsRef = undefined;
    lastMarkersRef = undefined;
    lastChatRef = undefined;
    lastChatHead = undefined;
    lastChatTail = undefined;
    lastStatRef = undefined;
    if (latestState) update(latestState);
  }
  return {
    update,
    setLocale,
    syncSidebar,
    dispose() {
      exportAbort?.abort();
      abort.abort();
      dockStatWrap?.remove();
      dockChatWrap?.remove();
      if (isDocked && doc.body) delete doc.body.dataset.replayMode;
      root.remove();
    },
  };
}
