import { speeds, type ReplayCommand, type ReplayState } from './replay-player.js';

export function replayHUD(doc:Document, control:(c:ReplayCommand)=>void) {
  const root = doc.createElement('section');
  root.id='replay-hud';
  root.setAttribute('aria-label','Round replay');
  root.dataset.shellControl='';
  const style=doc.createElement('style');
  style.textContent=`
#replay-hud{position:fixed;z-index:2147483600;bottom:14px;left:50%;transform:translateX(-50%);width:min(94vw,980px);box-sizing:border-box;padding:12px 16px 14px;border:1px solid #eab77852;border-radius:16px;background:#101720f5;color:#f6f0e5;font:13px/1.45 system-ui;box-shadow:0 12px 50px #0008;pointer-events:auto}
#replay-hud .bar{display:flex;gap:5px;align-items:center;flex-wrap:wrap}
#replay-hud :is(button,select){font:inherit;color:inherit;background:#27323f;border:1px solid #fff1;border-radius:18px;padding:5px 10px;cursor:pointer;max-width:180px}
#replay-hud button:hover,#replay-hud button[aria-pressed=true]{background:#ffcd89;color:#201611}
#replay-hud output{font-variant-numeric:tabular-nums;margin-right:auto}
#replay-hud input{width:100%;margin:0;accent-color:#ffbf76;cursor:ew-resize}
#replay-hud .marks{position:relative;margin:0 8px;height:12px}
#replay-hud .marks button{position:absolute;top:0;padding:0;width:7px;height:10px}
#replay-hud .log{position:absolute;right:0;bottom:calc(100% + 6px);display:grid;max-height:22vh;overflow:auto;width:min(380px,80vw);background:#101720de;border-radius:10px}
#replay-hud .log button{text-align:left;background:transparent;white-space:normal;max-width:none;border:none;border-radius:0;overflow-wrap:anywhere}
#replay-hud .log button:hover{background:#384455;color:white}
`;
  root.append(style);
  const el = <K extends keyof HTMLElementTagNameMap>(tag:K, parent:HTMLElement=root)=>{
    const node=doc.createElement(tag); parent.append(node); return node;
  };
  const log=el('div');log.className='log';
  const marks=el('div');marks.className='marks';
  const slider=el('input');slider.type='range';slider.setAttribute('aria-label','Replay tick');
  slider.oninput=()=>control({action:'seek',tick:+slider.value});
  const bar=el('div');bar.className='bar';
  const button=(label:string,fn:()=>void,parent=bar)=>{
    const b=el('button',parent);b.textContent=label;b.onclick=fn;return b;
  };
  let playing=false;
  button('−1',()=>control({action:'step',delta:-1}));
  const play=button('Play',()=>control({action:playing?'pause':'play'}));
  button('+1',()=>control({action:'step',delta:1}));
  const counter=el('output',bar);
  const pills=speeds.map(speed=>button(speed+'×',()=>control({action:'speed',speed})));
  const z=el('select',bar), follow=el('select',bar);
  // Keep the browser popups above the overlay on both host surfaces.
  z.dataset.nativeSelect=follow.dataset.nativeSelect='true';
  z.setAttribute('aria-label','Z level');
  follow.setAttribute('aria-label','Follow mob');
  z.onchange=()=>control({action:'z',z:+z.value});
  follow.onchange=()=>control({action:'follow',mob_id:follow.value?+follow.value:undefined});
  let chatOpen=true;
  button('Chat',()=>{chatOpen=!chatOpen;log.hidden=!chatOpen;log.style.display=chatOpen?'':'none';});
  button('Close ×',()=>control({action:'close'}));
  const stage=doc.getElementById('stage') ?? doc.getElementById('map');
  const abort = new AbortController();
  let locked=false;
  const pan=(dx:number,dy:number)=>{if (!locked) control({action:'pan',dx,dy});};
  doc.addEventListener('keydown',e=>{
    if (root.contains(e.target as Node) || e.altKey || e.ctrlKey || e.metaKey) return;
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
  let lastMarkers='',lastChat='',lastMobs='';
  function update(s:ReplayState) {
    locked=s.pov;
    playing=s.playing;
    play.textContent=playing?'Pause':'Play';
    counter.textContent='Tick '+s.tick+' / '+s.last;
    slider.min=String(s.first);slider.max=String(s.last);slider.value=String(s.tick);
    pills.forEach((p,i)=>p.setAttribute('aria-pressed',String(s.speed===speeds[i])));
    z.hidden=follow.hidden=locked;
    const mobKey=JSON.stringify([s.max_z,s.mobs.map(m=>[m.id,m.name])]);
    if (mobKey!==lastMobs) {
      lastMobs=mobKey;
      z.replaceChildren();follow.replaceChildren();
      for(let i=1;i<=Math.min(4096,s.max_z);i++) {
        const o=el('option',z);o.value=String(i);o.textContent='Z '+i;
      }
      const free=el('option',follow);free.value='';free.textContent='Free cam · WASD';
      for (const m of s.mobs) {const o=el('option',follow);o.value=String(m.id);o.textContent=m.name;}
    }
    z.value=String(s.z);follow.value=String(s.follow ?? '');
    const markerKey=JSON.stringify(s.markers);
    if (markerKey!==lastMarkers) {
      lastMarkers=markerKey;marks.replaceChildren();
      for (const m of s.markers) {
        const b=button('',()=>control({action:'seek',tick:m.tick}),marks);
        b.title=(m.label || m.kind)+' · '+m.tick;b.setAttribute('aria-label',b.title);
        b.style.left=100*(m.tick-s.first)/Math.max(1,s.last-s.first)+'%';
        b.style.background=m.kind==='death'?'#ff667d':m.kind==='explosion'?'#ffb943':'#5de5c7';
      }
    }
    const lines=s.chat.slice(-100), key=JSON.stringify(lines);
    if (key!==lastChat) {
      lastChat=key;log.replaceChildren();
      for (const line of lines) button(line.tick+'  '+line.text.replace(/<[^>]+>/g,''),()=>control({action:'seek',tick:line.tick}),log);
      log.scrollTop=log.scrollHeight;
    }
  }
  return {update,dispose(){abort.abort();root.remove();}};
}
