import {
  classifyReplayMobs,
  deriveReplayLocations,
  parseReplayCoordQuery,
  resolveChatMobCoords,
  speeds,
  type ReplayCommand,
  type ReplayLocation,
  type ReplayState,
} from './replay-player.js';
import type { ReplayMob } from './replay-format.js';
import type { Locale } from './i18n-locales.js';
import { detectDocumentLocale, replayMarkerLabel, replayText } from './replay-i18n.js';

type PickerTab = 'all' | 'players' | 'locations' | 'mobs';

export function replayHUD(doc:Document, control:(c:ReplayCommand)=>void, initialLocale?:Locale) {
  let locale: Locale = detectDocumentLocale(doc, initialLocale);
  const tr = (key: Parameters<typeof replayText>[1], vars?: Record<string, string | number>) => replayText(locale, key, vars);

  const root = doc.createElement('section');
  root.id='replay-hud';
  root.setAttribute('aria-label', tr('hudAria'));
  root.dataset.shellControl='';
  const style=doc.createElement('style');
  style.textContent=`
#replay-hud{position:fixed;z-index:2147483600;bottom:14px;left:50%;transform:translateX(-50%);width:fit-content;max-width:min(94vw,980px);min-width:min(90vw,360px);box-sizing:border-box;padding:8px 12px 10px;border:1px solid #eab77852;border-radius:14px;background:#101720eb;color:#f6f0e5;font:13px/1.45 system-ui;box-shadow:0 12px 40px #0008;pointer-events:auto;backdrop-filter:blur(8px);user-select:none}
#replay-hud.dragging{opacity:.92;cursor:grabbing}
#replay-hud.collapsed{min-width:0;padding:4px 8px;border-radius:999px;background:#101720cc;opacity:.76;transition:opacity .15s}
#replay-hud.collapsed:hover{opacity:1}
#replay-hud.collapsed .hud-body,#replay-hud.collapsed .drawer{display:none!important}
#replay-hud:not(.collapsed) .mini-pill{display:none!important}
#replay-hud .mini-pill{display:flex;align-items:center;gap:6px;white-space:nowrap}
#replay-hud .mini-pill output{font-size:12px;margin-right:2px;opacity:.9}
#replay-hud .bar{display:flex;gap:5px;align-items:center;flex-wrap:wrap}
#replay-hud :is(button,select){font:inherit;color:inherit;background:#27323f;border:1px solid #fff1;border-radius:16px;padding:4px 9px;cursor:pointer;max-width:190px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
#replay-hud button:hover,#replay-hud button[aria-pressed=true]{background:#ffcd89;color:#201611}
#replay-hud .grip{cursor:grab;background:transparent;border:none;padding:3px 5px;opacity:.7;letter-spacing:-1px;touch-action:none}
#replay-hud .grip:hover{background:#ffffff1a;color:#ffcd89;opacity:1}
#replay-hud.dragging .grip{cursor:grabbing}
#replay-hud .mini-pill button{padding:2px 8px;font-size:12px}
#replay-hud output{font-variant-numeric:tabular-nums;margin-right:auto}
#replay-hud .coords{font-size:12px;font-variant-numeric:tabular-nums;opacity:.82;padding:2px 7px;border-radius:12px;background:#1d2733;border:1px solid #fff1;cursor:pointer;white-space:nowrap}
#replay-hud .coords:hover{border-color:#eab77866;color:#ffcd89}
#replay-hud input[type=range]{width:100%;margin:0;accent-color:#ffbf76;cursor:ew-resize}
#replay-hud input[type=search]{width:100%;box-sizing:border-box;font:inherit;font-size:12.5px;color:#f6f0e5;background:#192330;border:1px solid #eab77844;border-radius:8px;padding:6px 9px;outline:none;cursor:text;user-select:text}
#replay-hud input[type=search]:focus{border-color:#ffbf76;box-shadow:0 0 0 2px #ffbf7633}
#replay-hud .marks{position:relative;margin:0 8px;height:12px}
#replay-hud .marks button{position:absolute;top:0;padding:0;width:7px;height:10px}
#replay-hud .drawer{position:absolute;right:0;bottom:calc(100% + 6px);display:flex;flex-direction:column;max-height:min(38vh,340px);overflow:hidden;width:min(430px,88vw);background:#101720f2;border:1px solid #eab77840;border-radius:12px;box-shadow:0 10px 32px #0009;user-select:text}
#replay-hud[data-drawer-pos=below] .drawer{bottom:auto;top:calc(100% + 6px)}
#replay-hud .drawer-head{display:flex;flex-direction:column;gap:6px;padding:8px 9px 7px;border-bottom:1px solid #ffffff16;background:#141d28cc;flex:0 0 auto}
#replay-hud .drawer-list{display:flex;flex-direction:column;overflow:auto;flex:1 1 auto;padding:3px 0}
#replay-hud .picker-tabs{display:flex;gap:4px;flex-wrap:wrap;align-items:center}
#replay-hud .picker-tabs button{padding:2px 8px;font-size:12px;border-radius:12px;max-width:none}
#replay-hud .picker-tabs .picker-free{margin-left:auto;background:#3a2a1e;border-color:#eab77866;color:#ffd49b}
#replay-hud .picker-tabs .picker-free:hover{background:#ffcd89;color:#201611}
#replay-hud .picker-item{display:flex;align-items:center;gap:8px;width:100%;max-width:none;text-align:left;background:transparent;border:none;border-radius:0;padding:6px 10px;white-space:normal}
#replay-hud .picker-item:hover{background:#2a3748;color:#fff}
#replay-hud .picker-item.active{background:#eab77829;color:#ffe2b8}
#replay-hud .picker-item .p-badge{flex:0 0 auto;width:20px;text-align:center;font-size:13px}
#replay-hud .picker-item .p-main{flex:1 1 auto;min-width:0;display:flex;flex-direction:column;gap:1px}
#replay-hud .picker-item .p-title{overflow:hidden;text-overflow:ellipsis;white-space:nowrap;font-weight:500}
#replay-hud .picker-item .p-sub{font-size:11.5px;opacity:.72;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
#replay-hud .picker-item .p-coord{flex:0 0 auto;font-size:11.5px;font-variant-numeric:tabular-nums;opacity:.78;background:#ffffff12;padding:1px 6px;border-radius:999px;white-space:nowrap}
#replay-hud .picker-item.jump-coord{background:#eab7781c;border-bottom:1px solid #eab77833;color:#ffe0b2}
#replay-hud .picker-item.jump-coord:hover{background:#ffcd89;color:#201611}
#replay-hud .picker-btn.following{border-color:#eab77880;background:#2f3a47;color:#ffe0b2}
#replay-hud .log-item{display:flex;align-items:baseline;gap:6px;width:100%;text-align:left;background:transparent;white-space:normal;max-width:none;border:none;border-radius:0;padding:5px 10px;overflow-wrap:anywhere}
#replay-hud .log-item:hover{background:#384455;color:#fff}
#replay-hud .log-item .log-tick{flex:0 0 auto;font-size:11.5px;font-variant-numeric:tabular-nums;opacity:.68}
#replay-hud .log-item .log-msg{flex:1 1 auto;min-width:0}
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
`;
  root.append(style);
  const el = <K extends keyof HTMLElementTagNameMap>(tag:K, parent:HTMLElement=root)=>{
    const node=doc.createElement(tag); parent.append(node); return node;
  };

  // Drawers: picker, chat log, status panel
  const pickerBox = el('div');
  pickerBox.className = 'drawer picker';
  pickerBox.hidden = true;
  pickerBox.style.display = 'none';
  const pickerHead = el('div', pickerBox);
  pickerHead.className = 'drawer-head';
  const pickerSearch = el('input', pickerHead);
  pickerSearch.type = 'search';
  pickerSearch.className = 'picker-search';
  pickerSearch.placeholder = tr('pickerSearchPlaceholder');
  pickerSearch.setAttribute('aria-label', tr('pickerAria'));
  const pickerTabs = el('div', pickerHead);
  pickerTabs.className = 'picker-tabs';
  const pickerList = el('div', pickerBox);
  pickerList.className = 'drawer-list picker-list';

  const log = el('div');
  log.className = 'drawer log';
  log.hidden = true;
  log.style.display = 'none';
  const logHead = el('div', log);
  logHead.className = 'drawer-head';
  const chatSearch = el('input', logHead);
  chatSearch.type = 'search';
  chatSearch.className = 'chat-search';
  chatSearch.placeholder = tr('chatSearchPlaceholder');
  chatSearch.setAttribute('aria-label', tr('chatSearchPlaceholder'));
  const logList = el('div', log);
  logList.className = 'drawer-list log-list';

  const statBox = el('div');
  statBox.className = 'drawer stat-panel';
  statBox.hidden = true;
  statBox.style.display = 'none';

  const miniPill=el('div');miniPill.className='mini-pill';
  const hudBody=el('div');hudBody.className='hud-body';
  const marks=el('div',hudBody);marks.className='marks';
  const slider=el('input',hudBody);slider.type='range';slider.setAttribute('aria-label', tr('tickAria'));
  slider.oninput=()=>control({action:'seek',tick:+slider.value});
  const bar=el('div',hudBody);bar.className='bar';
  const button=(label:string,fn:()=>void,parent=bar)=>{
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
  const mainGrip=makeGrip(bar);
  const miniGrip=makeGrip(miniPill);
  const miniPlay=button('▶',()=>control({action:playing?'pause':'play'}),miniPill);
  const miniCounter=el('output',miniPill);
  const showBtn=button('▴ '+tr('showHud'),()=>setCollapsed(false),miniPill);
  showBtn.title=tr('showHudTitle');

  const stepBack=button('−1',()=>control({action:'step',delta:-1}));
  stepBack.setAttribute('aria-label', tr('stepBackAria'));
  const play=button(tr('play'),()=>control({action:playing?'pause':'play'}));
  const stepFwd=button('+1',()=>control({action:'step',delta:1}));
  stepFwd.setAttribute('aria-label', tr('stepForwardAria'));
  const counter=el('output',bar);
  const coordsBadge=el('button',bar);
  coordsBadge.type='button';
  coordsBadge.className='coords';
  coordsBadge.hidden=true;
  coordsBadge.onclick=()=>{
    if (locked) return;
    panelMode = panelMode === 'picker' ? 'none' : 'picker';
    syncPanels();
    if (panelMode === 'picker') {
      renderPicker();
      pickerSearch.focus();
    }
  };
  const pills=speeds.map(speed=>button(speed+'×',()=>control({action:'speed',speed})));
  const z=el('select',bar);
  // Keep the browser popups above the overlay on both host surfaces.
  z.dataset.nativeSelect='true';
  z.setAttribute('aria-label', tr('zLevelAria'));
  z.onchange=()=>control({action:'z',z:+z.value});

  const pickerBtn=button('🔍 ' + tr('pickerButton'),()=>{
    if (locked) return;
    panelMode = panelMode === 'picker' ? 'none' : 'picker';
    syncPanels();
    if (panelMode === 'picker') {
      renderPicker();
      pickerSearch.focus();
    }
  });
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

  let panelMode: 'none' | 'picker' | 'chat' | 'status' = 'none';
  let pickerTab: PickerTab = 'all';
  let pickerQuery = '';
  let chatQuery = '';
  let activeStatTab: string | null = null;

  const syncPanels = () => {
    const showPicker = !collapsed && !locked && panelMode === 'picker';
    const showChat = !collapsed && panelMode === 'chat';
    const showStatus = !collapsed && panelMode === 'status';
    pickerBox.hidden = !showPicker;
    pickerBox.style.display = showPicker ? '' : 'none';
    log.hidden = !showChat;
    log.style.display = showChat ? '' : 'none';
    statBox.hidden = !showStatus;
    statBox.style.display = showStatus ? '' : 'none';
    pickerBtn.setAttribute('aria-pressed', String(showPicker));
    chatBtn.setAttribute('aria-pressed', String(showChat));
    statBtn.setAttribute('aria-pressed', String(showStatus));
  };
  const chatBtn=button(tr('chat'),()=>{
    panelMode = panelMode === 'chat' ? 'none' : 'chat';
    syncPanels();
    if (panelMode === 'chat') {
      renderChat(true);
    }
  });
  const statBtn=button(tr('status'),()=>{panelMode=panelMode==='status'?'none':'status';syncPanels();});
  const hideBtn=button('▾ '+tr('hideHud'),()=>setCollapsed(true));
  hideBtn.title=tr('hideHudTitle');
  const closeBtn=button(tr('close'),()=>control({action:'close'}));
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
  doc.addEventListener('keydown',e=>{
    if (e.code === 'Escape' && panelMode !== 'none') {
      panelMode = 'none';
      syncPanels();
      e.preventDefault();
      return;
    }
    const tgt = e.target as HTMLElement | null;
    if (tgt && (tgt.tagName === 'INPUT' || tgt.tagName === 'TEXTAREA' || tgt.tagName === 'SELECT' || tgt.isContentEditable)) return;
    if (e.altKey || e.ctrlKey || e.metaKey) return;
    if (e.code === 'KeyH') {
      e.preventDefault();
      e.stopImmediatePropagation();
      if (!e.repeat) setCollapsed(!collapsed);
      return;
    }
    if (root.contains(e.target as Node)) return;
    const i=['KeyW','KeyA','KeyS','KeyD'].indexOf(e.code);
    if (i<0 && e.code!=='Space') return;
    e.preventDefault();e.stopImmediatePropagation();
    if (i<0) {if (!e.repeat) play.click();} else pan([0,-1,0,1][i],[1,0,-1,0][i]);
  },{capture:true,signal:abort.signal});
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
    const dx=Math.trunc((x-e.clientX)/unit), dy=Math.trunc((e.clientY-y)/unit);
    if (dx||dy) {pan(dx,dy);x-=dx*unit;y+=dy*unit;}
  },{signal:abort.signal});
  doc.body.append(root);
  let lastMarkers='',lastChat='',lastMobs='',lastStat='',lastPicker='';
  let latestState: ReplayState | undefined;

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
        control({ action: 'jump', x: parsed.x, y: parsed.y, z: parsed.z });
        panelMode = 'none';
        syncPanels();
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

  function formatCoord(cx: number | undefined, cy: number | undefined, cz: number | undefined): string {
    if (cx === undefined || cy === undefined || !Number.isFinite(cx) || !Number.isFinite(cy)) return '';
    return cz !== undefined && Number.isFinite(cz) ? `${Math.trunc(cx)},${Math.trunc(cy)} · Z${Math.trunc(cz)}` : `${Math.trunc(cx)},${Math.trunc(cy)}`;
  }

  function renderPicker() {
    const s = latestState;
    if (!s || locked) return;
    const classified = classifyReplayMobs(s.mobs);
    const locations = deriveReplayLocations(s.mobs, s.markers, s.z, (k, l) => replayMarkerLabel(locale, k, l));
    const pickerKey = JSON.stringify([
      locale,
      pickerTab,
      pickerQuery,
      s.follow ?? null,
      s.z,
      s.mobs.map(m => [m.id, m.name, m.key ?? '', m.player ?? false, m.area ?? '', m.x, m.y, m.z]),
      s.markers.map(m => [m.tick, m.kind, m.label ?? '', m.x ?? null, m.y ?? null, m.z ?? null]),
    ]);
    if (pickerKey === lastPicker) return;
    lastPicker = pickerKey;

    const q = pickerQuery.trim().toLowerCase();
    const matchesQuery = (...fields: (string | number | undefined)[]) => {
      if (!q) return true;
      return fields.some(f => f !== undefined && String(f).toLowerCase().includes(q));
    };

    const filteredPlayers = classified.players.filter(m =>
      matchesQuery(m.name, m.key, m.area, formatCoord(m.x, m.y, m.z), m.id));
    const filteredLocations = locations.filter(loc =>
      matchesQuery(loc.name, loc.markerKind, formatCoord(loc.x, loc.y, loc.z), loc.tick));
    const filteredMobs = classified.npcs.filter(m =>
      matchesQuery(m.name, m.key, m.area, formatCoord(m.x, m.y, m.z), m.id));

    pickerTabs.replaceChildren();
    const tabs: { id: PickerTab; label: string; count: number }[] = [
      { id: 'players', label: tr('pickerTabPlayers'), count: classified.players.length },
      { id: 'locations', label: tr('pickerTabLocations'), count: locations.length },
      { id: 'mobs', label: tr('pickerTabMobs'), count: classified.npcs.length },
      { id: 'all', label: tr('pickerTabAll'), count: classified.players.length + locations.length + classified.npcs.length },
    ];
    for (const tab of tabs) {
      const b = button(`${tab.label} (${tab.count})`, () => {
        pickerTab = tab.id;
        lastPicker = '';
        renderPicker();
      }, pickerTabs);
      b.dataset.pickerTab = tab.id;
      b.setAttribute('aria-pressed', String(pickerTab === tab.id));
    }
    if (s.follow != null) {
      const freeBtn = button(tr('pickerFreeCam'), () => {
        control({ action: 'follow', mob_id: undefined });
        panelMode = 'none';
        syncPanels();
      }, pickerTabs);
      freeBtn.className = 'picker-free';
    }

    pickerList.replaceChildren();
    let rendered = 0;
    const LIMIT = 150;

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
      row.onclick = () => {
        control({ action: 'jump', x: parsedCoords.x, y: parsedCoords.y, z: parsedCoords.z });
        panelMode = 'none';
        syncPanels();
      };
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
      const subParts: string[] = [];
      if (m.key && m.key.trim() && m.key.trim().toLowerCase() !== (m.name || '').trim().toLowerCase()) {
        subParts.push(`@${m.key.trim()}`);
      }
      if (m.area && m.area.trim()) subParts.push(m.area.trim());
      if (subParts.length) {
        const sub = el('span', main);
        sub.className = 'p-sub';
        sub.textContent = subParts.join(' · ');
      }
      const coordText = formatCoord(m.x, m.y, m.z);
      if (coordText) {
        const coordEl = el('span', row);
        coordEl.className = 'p-coord';
        coordEl.textContent = coordText;
      }
      row.onclick = () => {
        control({ action: 'follow', mob_id: m.id });
        panelMode = 'none';
        syncPanels();
      };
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
      coordEl.textContent = formatCoord(loc.x, loc.y, loc.z);
      row.onclick = () => {
        control({
          action: 'jump',
          x: loc.x,
          y: loc.y,
          z: loc.z,
          ...(loc.tick !== undefined ? { tick: loc.tick } : {}),
        });
        panelMode = 'none';
        syncPanels();
      };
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

  function renderChat(scrollBottom: boolean) {
    const s = latestState;
    if (!s) return;
    const q = chatQuery.trim().toLowerCase();
    const filtered = q
      ? s.chat.filter(line => {
          const plain = line.text.replace(/<[^>]+>/g, '');
          return plain.toLowerCase().includes(q) || String(line.tick).includes(q);
        })
      : s.chat;
    const lines = filtered.slice(-150);
    const key = JSON.stringify([locale, q, s.z, lines]);
    if (key === lastChat) return;
    lastChat = key;
    logList.replaceChildren();
    if (!s.chat.length) {
      const empty = el('div', logList);
      empty.className = 'empty';
      empty.textContent = tr('chatEmpty');
      return;
    }
    if (!lines.length) {
      const empty = el('div', logList);
      empty.className = 'empty';
      empty.textContent = tr('chatNoMatch');
      return;
    }
    for (const line of lines) {
      const plain = line.text.replace(/<[^>]+>/g, '').trim();
      const hasExplicitCoords = typeof line.x === 'number' && Number.isFinite(line.x)
        && typeof line.y === 'number' && Number.isFinite(line.y);
      const explicitZ = typeof line.z === 'number' && Number.isFinite(line.z) ? Math.trunc(line.z) : undefined;
      const row = el('button', logList);
      row.type = 'button';
      row.className = 'log-item';
      const tickSpan = el('span', row);
      tickSpan.className = 'log-tick';
      tickSpan.textContent = String(line.tick);
      const msgSpan = el('span', row);
      msgSpan.className = 'log-msg';
      msgSpan.textContent = plain;
      if (hasExplicitCoords) {
        const pill = el('span', row);
        pill.className = 'coord-pill';
        const cx = Math.trunc(line.x!), cy = Math.trunc(line.y!);
        pill.textContent = explicitZ !== undefined && explicitZ !== s.z
          ? `📍 ${cx},${cy} Z${explicitZ}`
          : `📍 ${cx},${cy}`;
        row.title = tr('chatJumpCoordTitle', { tick: line.tick, x: cx, y: cy, z: explicitZ ?? s.z });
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
    }
    if (scrollBottom && !q) {
      logList.scrollTop = logList.scrollHeight;
    }
  }

  function renderStatBox(s: ReplayState) {
    const snap = s.statpanels;
    const statKey = JSON.stringify([locale, activeStatTab, snap ?? null]);
    if (statKey === lastStat) return;
    lastStat = statKey;
    statBox.replaceChildren();
    if (!snap || !snap.panels.length) {
      const empty = el('div', statBox);
      empty.className = 'empty';
      empty.textContent = tr('statusEmpty');
      return;
    }
    if (!snap.panels.some(p => p.name === activeStatTab)) activeStatTab = null;
    const current = snap.panels.find(p => p.name === (activeStatTab ?? snap.active)) ?? snap.panels[0];
    if (snap.panels.length > 1) {
      const tabs = el('div', statBox);
      tabs.className = 'stat-tabs';
      for (const p of snap.panels) {
        const b = button(p.name, () => {
          activeStatTab = p.name;
          lastStat = '';
          renderStatBox(s);
        }, tabs);
        b.setAttribute('aria-pressed', String(p === current));
      }
    }
    for (const [k, v] of current.lines) {
      const row = el('div', statBox);
      row.className = 'stat-row';
      const left = el('span', row);
      left.textContent = k;
      const right = el('span', row);
      right.textContent = v;
    }
  }

  function applyStaticCopy() {
    root.setAttribute('aria-label', tr('hudAria'));
    slider.setAttribute('aria-label', tr('tickAria'));
    stepBack.setAttribute('aria-label', tr('stepBackAria'));
    stepFwd.setAttribute('aria-label', tr('stepForwardAria'));
    z.setAttribute('aria-label', tr('zLevelAria'));
    followCompat.setAttribute('aria-label', tr('followMobAria'));
    pickerBtn.setAttribute('aria-label', tr('pickerAria'));
    pickerSearch.placeholder = tr('pickerSearchPlaceholder');
    pickerSearch.setAttribute('aria-label', tr('pickerAria'));
    chatSearch.placeholder = tr('chatSearchPlaceholder');
    chatSearch.setAttribute('aria-label', tr('chatSearchPlaceholder'));
    chatBtn.textContent = tr('chat');
    statBtn.textContent = tr('status');
    hideBtn.textContent = '▾ ' + tr('hideHud');
    hideBtn.title = tr('hideHudTitle');
    showBtn.textContent = '▴ ' + tr('showHud');
    showBtn.title = tr('showHudTitle');
    mainGrip.title = miniGrip.title = tr('dragHandle');
    mainGrip.setAttribute('aria-label', tr('dragHandle'));
    miniGrip.setAttribute('aria-label', tr('dragHandle'));
    closeBtn.textContent = tr('close');
  }

  function update(s:ReplayState) {
    latestState = s;
    locked=s.pov;
    playing=s.playing;
    play.textContent=tr(playing?'pause':'play');
    miniPlay.textContent=playing?'⏸':'▶';
    miniPlay.setAttribute('aria-label', tr(playing?'pause':'play'));
    counter.textContent=tr('tickCounter',{tick:s.tick,last:s.last});
    miniCounter.textContent=`${s.tick}/${s.last}`;
    const camX = s.x ?? s.camera?.[0];
    const camY = s.y ?? s.camera?.[1];
    const hasCoords = !locked && typeof camX === 'number' && Number.isFinite(camX) && typeof camY === 'number' && Number.isFinite(camY);
    coordsBadge.hidden = !hasCoords;
    if (hasCoords) {
      coordsBadge.textContent = tr('coordsReadout', { x: Math.trunc(camX), y: Math.trunc(camY), z: s.z });
    }
    slider.min=String(s.first);slider.max=String(s.last);slider.value=String(s.tick);
    pills.forEach((p,i)=>p.setAttribute('aria-pressed',String(s.speed===speeds[i])));
    z.hidden = pickerBtn.hidden = locked;
    if (locked && panelMode === 'picker') {
      panelMode = 'none';
    }
    syncPanels();

    const followedMob = s.follow != null ? s.mobs.find(m => m.id === s.follow) : undefined;
    if (followedMob) {
      pickerBtn.textContent = '🎯 ' + (followedMob.name || `#${followedMob.id}`);
      pickerBtn.title = tr('pickerFollowing', { name: followedMob.name || `#${followedMob.id}` });
      pickerBtn.classList.add('following');
    } else if (s.follow != null) {
      pickerBtn.textContent = `🎯 #${s.follow}`;
      pickerBtn.title = tr('pickerFollowing', { name: `#${s.follow}` });
      pickerBtn.classList.add('following');
    } else {
      pickerBtn.textContent = '🔍 ' + tr('pickerButton');
      pickerBtn.title = tr('pickerAria');
      pickerBtn.classList.remove('following');
    }

    const mobKey=JSON.stringify([locale,s.max_z,s.mobs.map(m=>[m.id,m.name])]);
    if (mobKey!==lastMobs) {
      lastMobs=mobKey;
      z.replaceChildren();followCompat.replaceChildren();
      for(let i=1;i<=Math.min(4096,s.max_z);i++) {
        const o=el('option',z);o.value=String(i);o.textContent=tr('zLevelOption',{z:i});
      }
      const free=el('option',followCompat);free.value='';free.textContent=tr('freeCam');
      for (const m of s.mobs) {const o=el('option',followCompat);o.value=String(m.id);o.textContent=m.name;}
    }
    z.value=String(s.z);followCompat.value=String(s.follow ?? '');

    const markerKey=JSON.stringify([locale,s.markers]);
    if (markerKey!==lastMarkers) {
      lastMarkers=markerKey;marks.replaceChildren();
      for (const m of s.markers) {
        const b=button('',()=>{
          if (!locked && typeof m.x === 'number' && Number.isFinite(m.x) && typeof m.y === 'number' && Number.isFinite(m.y)) {
            control({
              action: 'seek',
              tick: m.tick,
              x: Math.trunc(m.x),
              y: Math.trunc(m.y),
              ...(typeof m.z === 'number' && Number.isFinite(m.z) ? { z: Math.trunc(m.z) } : {}),
            });
          } else {
            control({action:'seek',tick:m.tick});
          }
        },marks);
        b.title=replayMarkerLabel(locale, m.kind, m.label)+' · '+m.tick;b.setAttribute('aria-label',b.title);
        b.style.left=100*(m.tick-s.first)/Math.max(1,s.last-s.first)+'%';
        b.style.background=m.kind==='death'?'#ff667d':m.kind==='explosion'?'#ffb943':'#5de5c7';
      }
    }
    if (panelMode === 'picker') renderPicker();
    renderChat(true);
    renderStatBox(s);
  }
  function setLocale(next: Locale) {
    locale = detectDocumentLocale(doc, next);
    applyStaticCopy();
    lastMarkers = lastChat = lastMobs = lastStat = lastPicker = '';
    if (latestState) update(latestState);
  }
  return {update,setLocale,dispose(){abort.abort();root.remove();}};
}
