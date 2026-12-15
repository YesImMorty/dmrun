import type { LauncherHostAdapter } from './launcher-core.js';

export interface ReplayListing {
  id?:string; round_id?:string | number; path?:string; name?:string; map_name?:string;
  world_name?:string; duration_ms?:number; mobs?:number; players?:number; player_count?:number;
  markers?:unknown[] | number; marker_count?:number;
}
export function showArchiveList(root:HTMLElement, adapter:LauncherHostAdapter, records:ReplayListing[]) {
  const doc=root.ownerDocument;
  root.replaceChildren();
  if (!records.length) root.textContent='No recordings available.';
  for (const r of records) {
    const b=doc.createElement('button');
    b.className='dm-replay-row';
    if (r.path) b.dataset.path=r.path;
    const id=String(r.id ?? r.round_id ?? '');
    const title=doc.createElement('strong'), meta=doc.createElement('span');
    title.textContent=[r.name || r.world_name || 'Round '+id,r.map_name].filter(Boolean).join(' · ');
    const describe=()=>{
      const count=(n:number,unit:string)=>n+' '+unit+(n===1?'':'s');
      const players=r.player_count ?? r.players;
      const markers=Array.isArray(r.markers)?r.markers.length:r.marker_count ?? r.markers;
      meta.textContent=[
        r.duration_ms!=null && Math.round(r.duration_ms/1000)+' s',
        players!=null ? count(players,'player') : r.mobs!=null && count(r.mobs,'mob'),
        markers!=null && count(markers,'marker'),
      ].filter(Boolean).join('   /   ') || 'Open  ↗';
    };
    describe();
    // The index can be large. Load it only for the focused recording.
    if (adapter.replayDetails && id && r.markers==null && r.marker_count==null) {
      let loading=false;
      b.onfocus=b.onpointerenter=async ()=>{
        if (loading) return;
        loading=true;
        try { Object.assign(r,await adapter.replayDetails!(id));describe(); }
        catch { loading=false; }
      };
    }
    b.append(title,meta);
    b.onclick=()=>adapter.openReplay?.(r.path || '/api/replays/'+encodeURIComponent(id)+'/file',doc.querySelector<HTMLInputElement>('#dm-replay-assets')?.value.trim());
    root.append(b);
  }
}
export function replayBrowser(root:HTMLElement, adapter:LauncherHostAdapter) {
  const doc=root.ownerDocument;
  const title=doc.createElement('h2'), drop=doc.createElement('button'), file=doc.createElement('input');
  const list=doc.createElement('div'), reload=doc.createElement('button');
  title.textContent='Round replays';
  file.type='file';file.accept='.dmrec';file.hidden=true;
  drop.className='dm-replay-drop';
  drop.textContent='Open a local .dmrec file   ·   Drop a recording here';
  const address=doc.createElement('input');
  address.placeholder='Server address, replay URL or local .dmrec path';
  address.setAttribute('aria-label',address.placeholder);
  address.className='dm-replay-row';
  const assets=doc.createElement('input');
  assets.id='dm-replay-assets';
  assets.className='dm-replay-row';
  assets.placeholder='Optional sprite and audio server URL';
  assets.setAttribute('aria-label',assets.placeholder);
  const open=doc.createElement('button');
  open.className='dm-replay-refresh';
  open.textContent='Open path or URL';
  open.onclick=()=>{if(address.value.trim())adapter.openReplay?.(address.value.trim(),assets.value.trim());};
  drop.onclick=()=>file.click();
  const select=(f?:File)=>{
    if (!f || !/\.dmrec$/i.test(f.name)) return;
    if (adapter.mode==='native' && !('path' in f)) {
      // Standard WebViews hide the full path. Resolve against Rust's local
      // catalog only if the basename has a unique match.
      const matches=[...list.querySelectorAll<HTMLElement>('[data-path]')].filter(b=>b.dataset.path?.split(/[\\/]/).at(-1)===f.name);
      if (matches.length===1) matches[0].click();
      else {
        address.value=f.name;address.select();
        drop.textContent='Enter the full path to '+f.name+' below, then choose Open path or URL.';
      }
    } else adapter.openReplay?.(f,assets.value.trim());
    file.value='';
  };
  file.onchange=()=>select(file.files?.[0]);
  drop.ondragover=e=>e.preventDefault();
  drop.ondrop=e=>{e.preventDefault();select(e.dataTransfer?.files[0]);};
  list.id='dm-replay-list';
  reload.className='dm-replay-refresh';
  reload.textContent='Refresh server archives';
  root.append(title,file,drop);
  if (adapter.mode==='native') root.append(address,assets,open);
  root.append(reload,list);
  const load=async ()=>{
    list.textContent='Loading recordings…';
    try {
      const records=await adapter.listReplays?.(address.value.trim());
      if (records) showArchiveList(list,adapter,records);
    } catch { list.textContent='Server archives unavailable. Local recordings can still be opened.'; }
  };
  reload.onclick=load;
  void load();
}
