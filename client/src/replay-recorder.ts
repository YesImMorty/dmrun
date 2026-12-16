import type { ServerMsg, ViewMsg } from './protocol.js';
import { encodeReplay, FLAG_POV_SINGLE_VIEW, type ReplayAssets, type ReplaySegmentBody, type ReplayTick } from './replay-format.js';
import { deflateSync, inflateSync } from 'fflate';

const utf8 = new TextEncoder(), decoder = new TextDecoder();
const PERIOD = 50;
/** Store resolved snapshots so eviction never leaves a reference to an old
 * appearance slot or a missing DMRB base. Events share the same time axis. */
export function isRawTguiIpcPayload(text: string): boolean {
  const t = text.trim();
  if (!t) return true;
  const lower = t.toLowerCase();
  if (lower.startsWith('%7b%22type%22%3a') || lower.startsWith('%7b%22t%22%3a') || lower.startsWith('%7b%22payload%22%3a')) {
    return true;
  }
  if (t.startsWith('{') && t.endsWith('}')) {
    return lower.includes('"type":"update_stat"')
      || lower.includes('"type":"ping/reply"')
      || lower.includes('"type":"update_split_admin_tabs"')
      || lower.includes('"type":"update_client_data"')
      || lower.includes('"type":"asset/')
      || lower.includes('"type":"stat/');
  }
  return false;
}

export function extractReplayChatMessages(control: string | undefined, text: string): string[] {
  const ctrl = (control ?? '').trim();
  if (ctrl) {
    const colon = ctrl.indexOf(':');
    if (colon >= 0) {
      const target = ctrl.slice(0, colon).trim().toLowerCase();
      const leaf = target.split('.').pop() ?? target;
      if (leaf === 'browseroutput') {
        try {
          const decoded = decodeURIComponent(text.replace(/\+/g, ' '));
          const parsed = JSON.parse(decoded);
          const list = Array.isArray(parsed) ? parsed : [parsed];
          const out: string[] = [];
          for (const item of list) {
            const payload = item?.payload ?? item;
            if (typeof payload?.html === 'string' && !isRawTguiIpcPayload(payload.html)) out.push(payload.html);
            else if (typeof payload?.text === 'string' && !isRawTguiIpcPayload(payload.text)) out.push(payload.text);
          }
          return out;
        } catch {
          return [];
        }
      }
      return [];
    }
    const lower = ctrl.toLowerCase();
    const leaf = lower.split('.').pop() ?? lower;
    if (
      leaf === 'browseroutput' || leaf === 'statbrowser' || leaf === 'asset_cache_browser' ||
      leaf === 'tooltip' || leaf === 'tgui_say' || leaf === 'commandbar_spy' ||
      leaf === 'escape_menu' || leaf === 'nova_title_browser' || leaf.startsWith('tgui-window-')
    ) {
      return [];
    }
    if (lower !== 'output' && lower !== 'outputwindow.output' && lower !== 'output_legacy.output' && lower !== 'chat' && lower !== 'mapwindow.output') {
      return [];
    }
  }
  if (isRawTguiIpcPayload(text) || text.includes('reload_tguipanel') || text.includes('Failed to load fancy chat')) {
    return [];
  }
  return [text];
}

export class PovRecorder {
  private entries:{at:number;bytes:Uint8Array;view:boolean;size:number}[]=[];
  private used=0;
  private latest?:{tl:number;cx:number;cy:number;cz:number};
  constructor(readonly capacity=32<<20, readonly duration=180_000) {}
  get byteLength() { return this.used; }
  clear() {this.entries=[];this.used=0;this.latest=undefined;}
  record(m:ServerMsg, at=performance.now()) {
    if (m.t!=='view' && m.t!=='output' && m.t!=='msg' && m.t!=='sound' && m.t!=='flick') return;
    if (m.t==='output' || m.t==='msg') {
      const chat = extractReplayChatMessages(m.t==='output' ? m.control : undefined, m.text);
      if (!chat.length) return;
      if (!this.latest) return;
      for (const text of chat) {
        const raw = utf8.encode(JSON.stringify({ t: 'msg', text }));
        const bytes = deflateSync(raw,{level:1});
        this.entries.push({at,bytes,view:false,size:raw.length});
        this.used+=bytes.length;
      }
      while (this.entries.length && (this.used>this.capacity || at-this.entries[0].at>this.duration || !this.entries[0].view)) {
        this.used-=this.entries.shift()!.bytes.length;
      }
      return;
    }
    if (m.t==='view') this.latest={tl:m.tl ?? .5,cx:m.cx,cy:m.cy,cz:m.cz ?? 1};
    if (!this.latest) return;
    const raw = utf8.encode(JSON.stringify(m));
    const bytes = deflateSync(raw,{level:1});
    this.entries.push({at,bytes,view:m.t==='view',size:raw.length});
    this.used+=bytes.length;
    while (this.entries.length && (this.used>this.capacity || at-this.entries[0].at>this.duration || !this.entries[0].view)) {
      this.used-=this.entries.shift()!.bytes.length;
    }
  }
  async save(now=performance.now(), collect?:(icons:Set<string>, sounds:Set<string>)=>ReplayAssets) {
    const entries=this.entries.filter(e=>now-e.at<=this.duration);
    const first=entries.findIndex(e=>e.view);
    const v=this.latest;
    if (first<0 || !v) throw Error('No recent view recorded');
    // Avoid retaining three minutes of expanded snapshots while saving.
    // Only pack assets referenced by these frames, never unrelated cache entries.
    const paths=new Set<string>(), sounds=new Set<string>();
    if (collect) {
      for (const entry of entries.slice(first)) {
        const raw = decoder.decode(inflateSync(entry.bytes));
        for (const item of raw.matchAll(/"(?:i|icon|file)":("(?:[^"\\]|\\.)*")/g)) {
          const name=JSON.parse(item[1]);
          if (item[0].startsWith('"file"')) sounds.add(name);
          else paths.add(name);
        }
      }
    }
    async function* segments():AsyncGenerator<ReplaySegmentBody> {
      let body:ReplaySegmentBody | undefined, current:ReplayTick | undefined, size=0;
      for (const e of entries.slice(first)) {
        const tick=Math.round((e.at-entries[first].at)/PERIOD);
        const m=JSON.parse(decoder.decode(inflateSync(e.bytes))) as ServerMsg;
        if (!current || current.tick!==tick) {
          current={tick,wt:current?.wt ?? tick*PERIOD/100};
          if (!body || (e.view && (size+e.size>8<<20 || tick-body.ticks[0].tick>=100))) {
            if (body) {
              yield body;
              await new Promise(resolve=>setTimeout(resolve,0));
            }
            body={keyframe:true,world_time_start:current.wt,ticks:[],assets:body?undefined:collect?.(paths,sounds)};
            size=0;
          }
          body.ticks.push(current);
        }
        size+=e.size;
        if (m.t==='view') {
          current.pov_view={...m,ac:undefined} as ViewMsg;
          current.wt=m.wt ?? current.wt;
          if (body!.ticks.length===1) body!.world_time_start=current.wt;
        } else if (m.t==='msg'||m.t==='output') (current.chat??=[]).push({text:m.text});
        else if (m.t==='sound') (current.sounds??=[]).push(m);
        else if (m.t==='flick') (current.flicks??=[]).push(m);
      }
      if (body) yield body;
    }
    return encodeReplay({round_id:'local',world_name:'POV',map_name:'Local clip',max_x:v.cx,max_y:v.cy,max_z:v.cz,
      tick_lag:v.tl,icon_size:32,record_hz:1000/PERIOD,started_unix_ms:Date.now()-(now-entries[first].at),ended_unix_ms:Date.now()},
      FLAG_POV_SINGLE_VIEW,segments());
  }
}
