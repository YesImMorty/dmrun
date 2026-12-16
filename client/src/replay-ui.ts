import { speeds, type ReplayCommand, type ReplayState } from './replay-player.js';
import type { Locale } from './i18n-locales.js';
import { detectDocumentLocale, replayMarkerLabel, replayText } from './replay-i18n.js';

export function replayHUD(doc:Document, control:(c:ReplayCommand)=>void, initialLocale?:Locale) {
  let locale: Locale = detectDocumentLocale(doc, initialLocale);
  const tr = (key: Parameters<typeof replayText>[1], vars?: Record<string, string | number>) => replayText(locale, key, vars);

  const root = doc.createElement('section');
  root.id='replay-hud';
  root.setAttribute('aria-label', tr('hudAria'));
  root.dataset.shellControl='';
  const style=doc.createElement('style');
  style.textContent=`
#replay-hud{position:fixed;z-index:2147483600;bottom:14px;left:50%;transform:translateX(-50%);width:fit-content;max-width:min(94vw,960px);min-width:min(90vw,360px);box-sizing:border-box;padding:8px 12px 10px;border:1px solid #eab77852;border-radius:14px;background:#101720eb;color:#f6f0e5;font:13px/1.45 system-ui;box-shadow:0 12px 40px #0008;pointer-events:auto;backdrop-filter:blur(8px);user-select:none}
#replay-hud.dragging{opacity:.92;cursor:grabbing}
#replay-hud.collapsed{min-width:0;padding:4px 8px;border-radius:999px;background:#101720cc;opacity:.76;transition:opacity .15s}
#replay-hud.collapsed:hover{opacity:1}
#replay-hud.collapsed .hud-body,#replay-hud.collapsed .drawer{display:none!important}
#replay-hud:not(.collapsed) .mini-pill{display:none!important}
#replay-hud .mini-pill{display:flex;align-items:center;gap:6px;white-space:nowrap}
#replay-hud .mini-pill output{font-size:12px;margin-right:2px;opacity:.9}
#replay-hud .bar{display:flex;gap:5px;align-items:center;flex-wrap:wrap}
#replay-hud :is(button,select){font:inherit;color:inherit;background:#27323f;border:1px solid #fff1;border-radius:16px;padding:4px 9px;cursor:pointer;max-width:180px}
#replay-hud button:hover,#replay-hud button[aria-pressed=true]{background:#ffcd89;color:#201611}
#replay-hud .grip{cursor:grab;background:transparent;border:none;padding:3px 5px;opacity:.7;letter-spacing:-1px;touch-action:none}
#replay-hud .grip:hover{background:#ffffff1a;color:#ffcd89;opacity:1}
#replay-hud.dragging .grip{cursor:grabbing}
#replay-hud .mini-pill button{padding:2px 8px;font-size:12px}
#replay-hud output{font-variant-numeric:tabular-nums;margin-right:auto}
#replay-hud input{width:100%;margin:0;accent-color:#ffbf76;cursor:ew-resize}
#replay-hud .marks{position:relative;margin:0 8px;height:12px}
#replay-hud .marks button{position:absolute;top:0;padding:0;width:7px;height:10px}
#replay-hud .drawer{position:absolute;right:0;bottom:calc(100% + 6px);display:grid;max-height:26vh;overflow:auto;width:min(400px,84vw);background:#101720ee;border:1px solid #eab77838;border-radius:10px;box-shadow:0 8px 28px #0008;user-select:text}
#replay-hud[data-drawer-pos=below] .drawer{bottom:auto;top:calc(100% + 6px)}
#replay-hud .log button{text-align:left;background:transparent;white-space:normal;max-width:none;border:none;border-radius:0;overflow-wrap:anywhere}
#replay-hud .log button:hover{background:#384455;color:white}
#replay-hud .empty{padding:10px 12px;opacity:.72}
#replay-hud .stat-panel{padding:8px 10px;display:grid;gap:4px}
#replay-hud .stat-tabs{display:flex;gap:4px;flex-wrap:wrap;margin-bottom:4px}
#replay-hud .stat-tabs button{padding:2px 8px;font-size:12px}
#replay-hud .stat-row{display:flex;justify-content:space-between;gap:10px;font-size:12px;border-bottom:1px solid #fff1;padding:2px 0}
#replay-hud .stat-row span:first-child{opacity:.78;flex:0 0 auto}
#replay-hud .stat-row span:last-child{text-align:right;overflow-wrap:anywhere}
`;
  root.append(style);
  const el = <K extends keyof HTMLElementTagNameMap>(tag:K, parent:HTMLElement=root)=>{
    const node=doc.createElement(tag); parent.append(node); return node;
  };
  const log=el('div');log.className='drawer log';
  const statBox=el('div');statBox.className='drawer stat-panel';statBox.hidden=true;statBox.style.display='none';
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
  const pills=speeds.map(speed=>button(speed+'×',()=>control({action:'speed',speed})));
  const z=el('select',bar), follow=el('select',bar);
  // Keep the browser popups above the overlay on both host surfaces.
  z.dataset.nativeSelect=follow.dataset.nativeSelect='true';
  z.setAttribute('aria-label', tr('zLevelAria'));
  follow.setAttribute('aria-label', tr('followMobAria'));
  z.onchange=()=>control({action:'z',z:+z.value});
  follow.onchange=()=>control({action:'follow',mob_id:follow.value?+follow.value:undefined});
  let panelMode: 'none' | 'chat' | 'status' = 'none';
  let activeStatTab: string | null = null;
  const syncPanels = () => {
    const showChat = !collapsed && panelMode === 'chat';
    const showStatus = !collapsed && panelMode === 'status';
    log.hidden = !showChat;
    log.style.display = showChat ? '' : 'none';
    statBox.hidden = !showStatus;
    statBox.style.display = showStatus ? '' : 'none';
    chatBtn.setAttribute('aria-pressed', String(showChat));
    statBtn.setAttribute('aria-pressed', String(showStatus));
  };
  const chatBtn=button(tr('chat'),()=>{panelMode=panelMode==='chat'?'none':'chat';syncPanels();});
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

  let locked=false;
  const pan=(dx:number,dy:number)=>{if (!locked) control({action:'pan',dx,dy});};
  doc.addEventListener('keydown',e=>{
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
  let lastMarkers='',lastChat='',lastMobs='',lastStat='';
  let latestState: ReplayState | undefined;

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
    follow.setAttribute('aria-label', tr('followMobAria'));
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
    slider.min=String(s.first);slider.max=String(s.last);slider.value=String(s.tick);
    pills.forEach((p,i)=>p.setAttribute('aria-pressed',String(s.speed===speeds[i])));
    z.hidden=follow.hidden=locked;
    const mobKey=JSON.stringify([locale,s.max_z,s.mobs.map(m=>[m.id,m.name])]);
    if (mobKey!==lastMobs) {
      lastMobs=mobKey;
      z.replaceChildren();follow.replaceChildren();
      for(let i=1;i<=Math.min(4096,s.max_z);i++) {
        const o=el('option',z);o.value=String(i);o.textContent=tr('zLevelOption',{z:i});
      }
      const free=el('option',follow);free.value='';free.textContent=tr('freeCam');
      for (const m of s.mobs) {const o=el('option',follow);o.value=String(m.id);o.textContent=m.name;}
    }
    z.value=String(s.z);follow.value=String(s.follow ?? '');
    const markerKey=JSON.stringify([locale,s.markers]);
    if (markerKey!==lastMarkers) {
      lastMarkers=markerKey;marks.replaceChildren();
      for (const m of s.markers) {
        const b=button('',()=>control({action:'seek',tick:m.tick}),marks);
        b.title=replayMarkerLabel(locale, m.kind, m.label)+' · '+m.tick;b.setAttribute('aria-label',b.title);
        b.style.left=100*(m.tick-s.first)/Math.max(1,s.last-s.first)+'%';
        b.style.background=m.kind==='death'?'#ff667d':m.kind==='explosion'?'#ffb943':'#5de5c7';
      }
    }
    const lines=s.chat.slice(-100), key=JSON.stringify([locale,lines]);
    if (key!==lastChat) {
      lastChat=key;log.replaceChildren();
      if (!lines.length) {
        const empty=el('div',log);empty.className='empty';empty.textContent=tr('chatEmpty');
      } else {
        for (const line of lines) button(line.tick+'  '+line.text.replace(/<[^>]+>/g,''),()=>control({action:'seek',tick:line.tick}),log);
      }
      log.scrollTop=log.scrollHeight;
    }
    renderStatBox(s);
  }
  function setLocale(next: Locale) {
    locale = detectDocumentLocale(doc, next);
    applyStaticCopy();
    lastMarkers = lastChat = lastMobs = lastStat = '';
    if (latestState) update(latestState);
  }
  return {update,setLocale,dispose(){abort.abort();root.remove();}};
}
