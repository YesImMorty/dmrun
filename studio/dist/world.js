"use strict";(()=>{var pi=document.currentScript,{action:Dt,api:W,area:Us,badge:Xs,blankState:Gs,btn:Ys,buildAtelierImageUrl:qs,copy:Ks,demoImage:Zs,el:p,field:Be,form:Hr,grid:Ui,imports:Js,input:re,modal:ui,mono:Ae,muted:de,numeric:hi,panel:Qs,poll:eo,row:Nr,run:Xi,scoped:to,segment:io,select:gt,stack:ro,t:$r,toast:N,toggle:no}=pi.services;var Fr=[2,1,4,8],Gi=[2,1,4,8,6,10,5,9];function Wr(s,e,i,t){return s+t*e+i}function Ur(s,e,i,t){return{x:s%e*i,y:Math.floor(s/e)*t,width:i,height:t}}var wa=typeof document<"u"?document.currentScript?.services?.api:void 0,ka=512,Sa=2048,Xr=6,Gr=16384,Yr=1024,qr=25,Pa=32,Ma={black:[0,0,0],white:[255,255,255],red:[255,0,0],green:[0,128,0],blue:[0,0,255],cyan:[0,255,255],aqua:[0,255,255],yellow:[255,255,0],orange:[255,165,0],purple:[128,0,128],pink:[255,192,203],gray:[128,128,128],grey:[128,128,128],silver:[192,192,192],gold:[255,215,0],teal:[0,128,128],lime:[0,255,0],maroon:[128,0,0],navy:[0,0,128],olive:[128,128,0],fuchsia:[255,0,255],magenta:[255,0,255],brown:[165,42,42],darkred:[139,0,0],darkgreen:[0,100,0],darkblue:[0,0,139],darkgray:[169,169,169],darkgrey:[169,169,169],lightgray:[211,211,211],lightgrey:[211,211,211],lightblue:[173,216,230],lightgreen:[144,238,144],indigo:[75,0,130],violet:[238,130,238],coral:[255,127,80],crimson:[220,20,60],turquoise:[64,224,208],tan:[210,180,140],beige:[245,245,220]},Kr={NORTH:1,SOUTH:2,EAST:4,WEST:8,NORTHEAST:5,SOUTHEAST:6,NORTHWEST:9,SOUTHWEST:10},Qr=new Set(Gi);function ze(s){return s<0?0:s>1?1:s}function _t(s){let e=s.trim();return!e||e==="null"?null:e.length>=2&&(e.startsWith('"')&&e.endsWith('"')||e.startsWith("'")&&e.endsWith("'"))?e.slice(1,-1).replace(/\\(["'\\])/g,"$1"):e}function bi(s){if(!s)return"";let e=_t(s)??"";return e=e.trim().replace(/\\/g,"/").replace(/^\.\//,"").replace(/^\/+/,""),!e||e.length>512||/[\0-\x1f\x7f:%?#]/.test(e)||e.split("/").some(t=>!t||t==="."||t==="..")?"":e}function Xe(s){let e=s.trim();if(!e||e==="null")return;let i=Number(e);return Number.isFinite(i)?i:void 0}function Ta(s){let e=s.trim();if(!e)return;let i=e.toUpperCase();if(i in Kr)return Kr[i];let t=Number(e);if(Number.isInteger(t)&&Qr.has(t))return t}function Ca(s){let e=s.path||"";return s.kind==="area"||e.startsWith("/area")?1:s.kind==="turf"||e.startsWith("/turf")?2:s.kind==="mob"||e.startsWith("/mob")?4:/\/(effect\/decal|effect\/turf_decal)(\/|$)/i.test(e)?2.04:/\/(disposalpipe|disposal_pipe|disposal_pipes|disposals?\/pipe)/i.test(e)?2.35:/\/(atmospherics\/pipe|atmospherics\/components|pipe|pipes)(\/|$)/i.test(e)?2.4:/\/(cable|wire|wiring)(\/|$)/i.test(e)?2.44:/\/(effect\/mapping_helpers|effect\/spawner|effect\/abstract|effect\/landmark|effect\/trigger|effect\/light_emitter)(\/|$)/i.test(e)?10:3}function La(s,e){let i=e!==void 0&&Number.isFinite(e)?ze(e/255):1;if(s==null)return[1,1,1,i];let t=_t(String(s));if(!t)return[1,1,1,i];let r=t.trim().toLowerCase();if(!r||r==="null"||r==="none")return[1,1,1,i];if(r.startsWith("#")){let o=r.slice(1);if(o.length===3&&/^[0-9a-f]{3}$/.test(o)){let c=parseInt(o[0],16)/15,l=parseInt(o[1],16)/15,d=parseInt(o[2],16)/15;return[c,l,d,i]}if(o.length===4&&/^[0-9a-f]{4}$/.test(o)){let c=parseInt(o[0],16)/15,l=parseInt(o[1],16)/15,d=parseInt(o[2],16)/15,u=parseInt(o[3],16)/15;return[c,l,d,ze(u*i)]}if(o.length===6&&/^[0-9a-f]{6}$/.test(o)){let c=parseInt(o.slice(0,2),16)/255,l=parseInt(o.slice(2,4),16)/255,d=parseInt(o.slice(4,6),16)/255;return[c,l,d,i]}if(o.length===8&&/^[0-9a-f]{8}$/.test(o)){let c=parseInt(o.slice(0,2),16)/255,l=parseInt(o.slice(2,4),16)/255,d=parseInt(o.slice(4,6),16)/255,u=parseInt(o.slice(6,8),16)/255;return[c,l,d,ze(u*i)]}return[1,1,1,i]}let n=Ma[r];if(n)return[n[0]/255,n[1]/255,n[2]/255,i];let a=/^rgba?\(\s*([+-]?\d+(?:\.\d+)?)\s*,\s*([+-]?\d+(?:\.\d+)?)\s*,\s*([+-]?\d+(?:\.\d+)?)(?:\s*,\s*([+-]?\d+(?:\.\d+)?))?\s*\)$/.exec(r);if(a){let o=ze(Number(a[1])/255),c=ze(Number(a[2])/255),l=ze(Number(a[3])/255),d=1;if(a[4]!==void 0){let u=Number(a[4]);d=u>1?ze(u/255):ze(u)}return[o,c,l,ze(d*i)]}return[1,1,1,i]}function tt(s,e){if(!s||!e)return;let i=s.types;if(!i)return;let t=e.trim();if(!t)return;let r=i[t];if(r)return r;for(;;){let n=t.lastIndexOf("/");if(n<=0)break;t=t.slice(0,n);let a=i[t];if(a)return a}}function Ea(s){return typeof ImageBitmap<"u"&&s instanceof ImageBitmap}function Ge(s){if(Ea(s))try{s.close()}catch{}else typeof HTMLImageElement<"u"&&s instanceof HTMLImageElement&&s.removeAttribute("src")}function Yi(s,e="image/png"){let i=s.includes(",")?s.slice(s.indexOf(",")+1):s,t=atob(i),r=new Uint8Array(t.length);for(let n=0;n<t.length;n++)r[n]=t.charCodeAt(n);return new Blob([r],{type:e})}async function fi(s,e){if(e.throwIfAborted(),typeof createImageBitmap=="function"){let r=await createImageBitmap(s);return e.aborted&&(r.close(),e.throwIfAborted()),r}let i=URL.createObjectURL(s),t=new Image;try{return t.src=i,await t.decode(),e.throwIfAborted(),t}finally{URL.revokeObjectURL(i)}}function mi(s){return typeof HTMLImageElement<"u"&&s instanceof HTMLImageElement?{w:s.naturalWidth||s.width,h:s.naturalHeight||s.height}:{w:s.width,h:s.height}}function Aa(s,e){if(s===1)return 0;if(s===4){let i=Fr.indexOf(e);return i>=0?i:e&2?0:e&1?1:e&4?2:e&8?3:0}if(s===8){let i=Gi.indexOf(e);return i>=0?i:0}return 0}function Zr(s){if(!s||!Array.isArray(s.states))return!1;let{width:e,height:i,cols:t,rows:r,sheet_width:n,sheet_height:a}=s;return!(![e,i,t,r,n,a].every(o=>Number.isSafeInteger(o)&&o>0)||e>Yr||i>Yr||n>Gr||a>Gr||t*e>n||r*i>a)}function Jr(s){let e=new Map,i=[],t=new Set;for(let r of s){t.has(r.name)||(t.add(r.name),i.push(r.name));let n=e.get(r.name);(!n||n.movement&&!r.movement)&&e.set(r.name,r)}return{map:e,names:i}}var gi=class{constructor(e,i){this._onInvalidate=e;this.apiClient=i??wa}_onInvalidate;index;controller=new AbortController;apiClient;sheets=new Map;failedSheets=new Set;queuedSheets=new Set;sheetQueue=[];activeSheetLoads=0;bundleEndpointUnsupported=!1;gagsCache=new Map;gagsQueued=new Map;gagsInFlight=new Set;gagsFlushTimer;spriteResolveUnsupported=!1;watchers=new Set;evictionListeners=new Set;notifyScheduled=!1;setIndex(e){this.index=e,this.scheduleNotify()}getIndex(){return this.index}resolveVisual(e){let i=tt(this.index,e.path),t=bi(i?.icon),r=i?.icon_state??"",n=i?.icon_state!==void 0&&i?.icon_state!==null,a=i?.dir&&Qr.has(i.dir)?i.dir:2,o=i?.color,c=i?.alpha,l=i?.layer??Ca(e),d=i?.plane??0,u=i?.pixel_x??0,h=i?.pixel_y??0,m=i?.pixel_w??0,v=i?.pixel_z??0,y=i?.invisibility??0,w=i?.greyscale_config,x=i?.greyscale_colors;if(e.vars&&e.vars.length>0)for(let T of e.vars){let L=T.key,M=T.value;switch(L){case"icon":t=bi(M);break;case"icon_state":{r=_t(M)??"",n=!0;break}case"dir":{let k=Ta(M);k!==void 0&&(a=k);break}case"color":o=M.trim()==="null"?null:M;break;case"alpha":{let k=Xe(M);k!==void 0&&(c=k);break}case"layer":{let k=Xe(M);k!==void 0&&(l=k);break}case"plane":{let k=Xe(M);k!==void 0&&(d=k);break}case"pixel_x":{let k=Xe(M);k!==void 0&&(u=k);break}case"pixel_y":{let k=Xe(M);k!==void 0&&(h=k);break}case"pixel_w":{let k=Xe(M);k!==void 0&&(m=k);break}case"pixel_z":{let k=Xe(M);k!==void 0&&(v=k);break}case"invisibility":{let k=Xe(M);k!==void 0&&(y=k);break}case"greyscale_config":w=_t(M);break;case"greyscale_colors":x=_t(M);break;default:break}}!n&&i?.base_icon_state&&(r=i.base_icon_state);let E=w&&w.trim()&&w.trim()!=="null"?w.trim():null,S=x&&x.trim()&&x.trim()!=="null"?x.trim():null;if(!(!t&&!E))return{icon:t,state:r,dir:a,color:La(o,c),layer:l,plane:d,pixelX:u+m,pixelY:h+v,invisibility:y,gagsConfig:E,gagsColors:S}}getSprite(e){if(this.controller.signal.aborted)return;if(e.gagsConfig){let r=`${e.gagsConfig}\0${e.gagsColors??""}\0${e.state}\0${e.dir}`;if(this.gagsCache.has(r)){let n=this.gagsCache.get(r);if(n)return this.touchGagsLru(r,n),n}else this.enqueueGags({key:r,config:e.gagsConfig,colors:e.gagsColors??"",icon:e.icon,state:e.state,dir:e.dir})}let i=e.icon;if(!i)return;let t=this.sheets.get(i);if(!t){this.enqueueSheet(i);return}return this.sheets.delete(i),this.sheets.set(i,t),this.extractSpriteFromSheet(t,e.state,e.dir)}hasSheetState(e,i){let t=bi(e);if(!t)return!1;let r=this.sheets.get(t);if(!r){this.enqueueSheet(t);return}return r.stateMap.has(i)}getTypeThumbnail(e,i=2){let n={kind:tt(this.index,e)?.kind??(e.startsWith("/turf")?"turf":e.startsWith("/area")?"area":e.startsWith("/mob")?"mob":"obj"),path:e,vars:i!==2?[{key:"dir",value:String(i)}]:[]},a=this.resolveVisual(n);if(a)return this.getSprite(a)}getSheetStates(e){let i=bi(e);if(!i)return;let t=this.sheets.get(i);if(!t){this.enqueueSheet(i);return}return t.stateNames}getStats(){let e=0;for(let t of this.sheets.values())e+=t.sprites.size;let i=0;for(let t of this.gagsCache.values())t&&i++;return{sheetsLoaded:this.sheets.size,spritesCached:e,gagsCached:i,pending:this.activeSheetLoads+this.sheetQueue.length+this.gagsQueued.size+this.gagsInFlight.size}}watch(e){return this.watchers.add(e),()=>{this.watchers.delete(e)}}onEvict(e){return this.evictionListeners.add(e),()=>{this.evictionListeners.delete(e)}}dispose(){this.controller.abort(),this.gagsFlushTimer!==void 0&&(clearTimeout(this.gagsFlushTimer),this.gagsFlushTimer=void 0),this.sheetQueue.length=0,this.queuedSheets.clear(),this.failedSheets.clear(),this.gagsQueued.clear(),this.gagsInFlight.clear();for(let e of this.sheets.values())this.notifyEvict(e.image),Ge(e.image);this.sheets.clear();for(let e of this.gagsCache.values())e&&(this.notifyEvict(e.source),Ge(e.source));this.gagsCache.clear(),this.watchers.clear(),this.evictionListeners.clear()}notifyEvict(e){for(let i of this.evictionListeners)try{i(e)}catch{}}scheduleNotify(){this.notifyScheduled||this.controller.signal.aborted||(this.notifyScheduled=!0,queueMicrotask(()=>{if(this.notifyScheduled=!1,!this.controller.signal.aborted){this._onInvalidate();for(let e of this.watchers)try{e()}catch{}}}))}extractSpriteFromSheet(e,i,t){let r=`${i}\0${t}`;if(e.sprites.has(r))return e.sprites.get(r)??void 0;let n=e.stateMap.get(i);if(!n&&i&&(n=e.stateMap.get(`${i}-0`)),!n&&i){let v=i.toLowerCase();for(let[y,w]of e.stateMap)if(y.toLowerCase()===v){n=w;break}}if(!n&&i===""&&e.meta.states.length===1&&(n=e.meta.states[0]),!n||n.frames<1){e.sprites.set(r,null);return}let a=n.dirs===8||n.dirs===4?n.dirs:1,o=Aa(a,t),c=Wr(n.first_slot,a,o,0),l=e.meta.cols*e.meta.rows;if(!Number.isSafeInteger(c)||c<0||c>=l){e.sprites.set(r,null);return}let d=Ur(c,e.meta.cols,e.meta.width,e.meta.height),u=e.meta.sheet_width,h=e.meta.sheet_height,m={source:e.image,sx:d.x,sy:d.y,sw:d.width,sh:d.height,width:e.meta.width,height:e.meta.height,u0:d.x/u,v0:d.y/h,u1:(d.x+d.width)/u,v1:(d.y+d.height)/h};return e.sprites.set(r,m),m}enqueueSheet(e){this.controller.signal.aborted||this.sheets.has(e)||this.failedSheets.has(e)||this.queuedSheets.has(e)||(this.queuedSheets.add(e),this.activeSheetLoads<Xr?this.loadSheet(e):this.sheetQueue.push(e))}async loadSheet(e){this.activeSheetLoads++;let{signal:i}=this.controller;try{let t=await this.fetchSheetMetaAndImage(e,i);if(i.throwIfAborted(),!t){this.failedSheets.add(e);return}this.insertSheetLru(t),this.scheduleNotify()}catch{i.aborted||this.failedSheets.add(e)}finally{if(this.queuedSheets.delete(e),this.activeSheetLoads--,!i.aborted&&this.sheetQueue.length>0&&this.activeSheetLoads<Xr){let t=this.sheetQueue.shift();this.loadSheet(t)}}}insertSheetLru(e){let i=this.sheets.get(e.path);for(i&&(this.sheets.delete(e.path),this.notifyEvict(i.image),Ge(i.image));this.sheets.size>=ka;){let t=this.sheets.keys().next().value;if(t===void 0)break;let r=this.sheets.get(t);this.sheets.delete(t),r&&(this.notifyEvict(r.image),Ge(r.image))}this.sheets.set(e.path,e)}async fetchSheetMetaAndImage(e,i){if(!this.bundleEndpointUnsupported)try{let l=await this.apiRequest("atelier/dmi/bundle",{query:{path:e},signal:i});i.throwIfAborted();let d=l.meta??(l.states?{path:l.path??e,width:l.width??32,height:l.height??32,sheet_width:l.sheet_width??32,sheet_height:l.sheet_height??32,cols:l.cols??1,rows:l.rows??1,states:l.states}:void 0),u=l.png_base64??l.image_base64??l.data_url;if(Zr(d)&&typeof u=="string"&&u.length>0){let h=Yi(u,"image/png"),m=await fi(h,i),v=mi(m);if(v.w===d.sheet_width&&v.h===d.sheet_height){let{map:y,names:w}=Jr(d.states);return{path:e,meta:d,image:m,stateMap:y,stateNames:w,sprites:new Map}}Ge(m)}}catch(l){if(i.aborted)throw l;let d=l?.status;(d===404||d===405||d===501)&&(this.bundleEndpointUnsupported=!0)}let[t,r]=await Promise.all([this.apiRequest("atelier/dmi/meta",{query:{path:e},signal:i,wrap:"meta"}),this.fetchImageBlob(e,i)]);if(i.throwIfAborted(),!Zr(t))return;let n=await fi(r,i),a=mi(n);if(a.w!==t.sheet_width||a.h!==t.sheet_height){Ge(n);return}let{map:o,names:c}=Jr(t.states);return{path:e,meta:t,image:n,stateMap:o,stateNames:c,sprites:new Map}}async apiRequest(e,i={}){if(this.apiClient)return this.apiClient.request(e,i);let t=new URLSearchParams;if(i.query)for(let[l,d]of Object.entries(i.query))d!==void 0&&t.set(l,String(d));let r=e.startsWith("/api/v1/")?e:`/api/v1/${e.replace(/^\/+/,"")}`,n=t.toString()?`${r}?${t.toString()}`:r,a=await fetch(n,{method:i.method??"GET",signal:i.signal,cache:"no-store",credentials:"same-origin",headers:{Accept:"application/json",...i.body?{"Content-Type":"application/json"}:{}},body:i.body?JSON.stringify(i.body):void 0});if(!a.ok){let l=new Error(`HTTP ${a.status}`);throw l.status=a.status,l}let o=await a.json(),c=o?.data??o;return i.wrap&&c&&typeof c=="object"&&i.wrap in c?c[i.wrap]:c}async fetchImageBlob(e,i){let t=this.apiClient?.token??"",r=this.apiClient?.bridgeToken??"",n=await fetch("/api/v1/atelier/dmi/image?path="+encodeURIComponent(e),{signal:i,cache:"no-store",redirect:"error",credentials:"same-origin",headers:{Accept:"image/png",...t?{Authorization:"Bearer "+t}:{},...r?{"X-DMRun-Token":r}:{}}});if(i.throwIfAborted(),n.status===401&&this.apiClient?.onUnauthorized(),!n.ok){let o=new Error(`HTTP ${n.status}`);throw o.status=n.status,o}let a=n.headers.get("content-type")??"";if(a&&!a.startsWith("image/png"))throw new Error("unexpected content-type for dmi/image");return n.blob()}touchGagsLru(e,i){this.gagsCache.delete(e),this.gagsCache.set(e,i)}insertGagsLru(e,i){let t=this.gagsCache.get(e);for(t&&(this.gagsCache.delete(e),this.notifyEvict(t.source),Ge(t.source));this.gagsCache.size>=Sa;){let r=this.gagsCache.keys().next().value;if(r===void 0)break;let n=this.gagsCache.get(r);this.gagsCache.delete(r),n&&(this.notifyEvict(n.source),Ge(n.source))}this.gagsCache.set(e,i)}enqueueGags(e){this.controller.signal.aborted||this.spriteResolveUnsupported||this.gagsCache.has(e.key)||this.gagsQueued.has(e.key)||this.gagsInFlight.has(e.key)||(this.gagsQueued.set(e.key,e),this.gagsFlushTimer===void 0&&(this.gagsFlushTimer=setTimeout(()=>{this.gagsFlushTimer=void 0,this.flushGagsQueue()},qr)))}async flushGagsQueue(){if(this.controller.signal.aborted||this.gagsQueued.size===0)return;let e=[];for(let[t,r]of this.gagsQueued)if(e.push(r),this.gagsQueued.delete(t),this.gagsInFlight.add(t),e.length>=Pa)break;this.gagsQueued.size>0&&this.gagsFlushTimer===void 0&&(this.gagsFlushTimer=setTimeout(()=>{this.gagsFlushTimer=void 0,this.flushGagsQueue()},qr));let{signal:i}=this.controller;try{let t=await this.apiRequest("atelier/sprite/resolve",{method:"POST",body:{items:e.map(o=>({id:o.key,greyscale_config:o.config,greyscale_colors:o.colors||void 0,icon:o.icon||void 0,icon_state:o.state,dir:o.dir}))},signal:i});i.throwIfAborted();let r=Array.isArray(t)?t:t.results??t.items??t.sprites??[],n=new Map;for(let o=0;o<r.length;o++){let c=r[o],l=c.id??c.key??e[o]?.key;l&&n.set(l,c)}let a=!1;await Promise.all(e.map(async o=>{let c=n.get(o.key),l=c?.png_base64??c?.image_base64??c?.data_url;if(!l){this.insertGagsLru(o.key,null);return}try{let d=Yi(l,"image/png"),u=await fi(d,i),h=mi(u),m=c?.width||h.w,v=c?.height||h.h,y={source:u,sx:0,sy:0,sw:h.w,sh:h.h,width:m,height:v,u0:0,v0:0,u1:1,v1:1};this.insertGagsLru(o.key,y),a=!0}catch{this.insertGagsLru(o.key,null)}})),a&&this.scheduleNotify()}catch(t){if(!i.aborted){let r=t?.status;if(r===404||r===405||r===501){this.spriteResolveUnsupported=!0,this.gagsQueued.clear();let n=!1;for(let a of e){if(i.aborted)break;if(!a.config.toLowerCase().endsWith(".json")){this.insertGagsLru(a.key,null);continue}try{let o=a.colors.match(/#[0-9a-fA-F]{3,8}/g)??[],c=await this.apiRequest("atelier/gags/render",{method:"POST",body:{config_path:a.config,icon_state:a.state||void 0,icon_path:a.icon||void 0,colors:o,dir:a.dir,frame:0},signal:i});if(c?.png_base64){let l=Yi(c.png_base64,"image/png"),d=await fi(l,i),u=mi(d);this.insertGagsLru(a.key,{source:d,sx:0,sy:0,sw:u.w,sh:u.h,width:c.width||u.w,height:c.height||u.h,u0:0,v0:0,u1:1,v1:1}),n=!0;continue}}catch{}this.insertGagsLru(a.key,null)}n&&this.scheduleNotify()}else for(let n of e)this.insertGagsLru(n.key,null)}}finally{for(let t of e)this.gagsInFlight.delete(t.key)}}};var en=["area","turf","cables","pipes","disposals","decals","objects","mobs","helpers"],Ia=/\/(effect\/mapping_helpers|effect\/spawner|effect\/abstract|effect\/landmark|effect\/trigger|effect\/light_emitter)(\/|$)/i,Ra=/\/(effect\/decal|effect\/turf_decal)(\/|$)/i,Da=/\/(cable|wire|wiring)(\/|$)/i,_a=/\/(disposalpipe|disposal_pipe|disposal_pipes|disposals?\/pipe)/i,Va=/\/(atmospherics\/pipe|atmospherics\/components|pipe|pipes)(\/|$)/i,Ba=/(?:\/layer_?|[_-]l)([1-5])(?=\/|$)/i;function it(s={}){return{area:!0,turf:!0,cables:!0,pipes:!0,disposals:!0,decals:!0,objects:!0,mobs:!0,helpers:!1,...s}}function rt(s={}){return{area:!1,turf:!1,cables:!1,pipes:!1,disposals:!1,decals:!1,objects:!1,mobs:!1,helpers:!1,...s}}function nt(){return{1:!0,2:!0,3:!0,4:!0,5:!0}}function tn(){return{visible:it(),locked:rt(),pipeLayers:nt(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]}}var za={all:{visible:it({helpers:!0}),locked:rt(),pipeLayers:nt(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]},structure:{visible:it({area:!1,turf:!0,cables:!1,pipes:!1,disposals:!1,decals:!1,objects:!0,mobs:!1,helpers:!1}),locked:rt(),pipeLayers:nt(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]},atmos:{visible:it({area:!1,turf:!0,cables:!1,pipes:!0,disposals:!0,decals:!1,objects:!1,mobs:!1,helpers:!1}),locked:rt(),pipeLayers:nt(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]},power:{visible:it({area:!1,turf:!0,cables:!0,pipes:!1,disposals:!1,decals:!1,objects:!1,mobs:!1,helpers:!1}),locked:rt(),pipeLayers:nt(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]},areas:{visible:it({area:!0,turf:!0,cables:!1,pipes:!1,disposals:!1,decals:!1,objects:!1,mobs:!1,helpers:!1}),locked:rt(),pipeLayers:nt(),areaTint:!0,areaLabels:!0,includePaths:[],excludePaths:[]},playview:{visible:it({area:!1,turf:!0,cables:!0,pipes:!0,disposals:!0,decals:!0,objects:!0,mobs:!0,helpers:!1}),locked:rt(),pipeLayers:nt(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]}};function ja(s){return{visible:{...s.visible},locked:{...s.locked},pipeLayers:{...s.pipeLayers},areaTint:s.areaTint,areaLabels:s.areaLabels,includePaths:[...s.includePaths],excludePaths:[...s.excludePaths]}}function rn(s,e){let i=ja(za[s]);return e&&(i.locked={...e.locked}),i}function nn(s,e){if(s.vars?.length)for(let i=s.vars.length-1;i>=0;i--){let t=s.vars[i];if(t.key===e){let r=Number(t.value.trim());return Number.isFinite(r)?r:void 0}}}function je(s,e){let i=s.path||"";return s.kind==="area"||i==="/area"||i.startsWith("/area/")?"area":s.kind==="turf"||i==="/turf"||i.startsWith("/turf/")?"turf":s.kind==="mob"||i==="/mob"||i.startsWith("/mob/")?"mobs":Ia.test(i)?"helpers":Ra.test(i)?"decals":Da.test(i)?"cables":_a.test(i)?"disposals":Va.test(i)?"pipes":(nn(s,"invisibility")??e?.invisibility??0)>=100?"helpers":"objects"}function Vt(s,e){let i=nn(s,"piping_layer");if(i!==void 0&&Number.isInteger(i)&&i>=1&&i<=5)return i;let t=e?.piping_layer;if(typeof t=="number"&&Number.isInteger(t)&&t>=1&&t<=5)return t;let r=Ba.exec(s.path||"");if(r){let n=Number(r[1]);if(n>=1&&n<=5)return n}}function Oe(s,e,i){let t=je(s,i);if(!e.visible[t])return!1;if(t==="pipes"){let a=Vt(s,i);if(a!==void 0&&a>=1&&a<=5&&e.pipeLayers[a]===!1)return!1}let r=e.includePaths&&e.includePaths.length>0,n=e.excludePaths&&e.excludePaths.length>0;if(r||n){let a=(s.path||"").toLowerCase();if(r){let o=!1,c=!1;for(let l of e.includePaths){let d=l.trim().toLowerCase();if(d&&(o=!0,a.includes(d))){c=!0;break}}if(o&&!c)return!1}if(n)for(let o of e.excludePaths){let c=o.trim().toLowerCase();if(c&&a.includes(c))return!1}}return!0}function Ye(s,e,i){let t=je(s,i);return!!e.locked[t]}function an(s){let e=2166136261;for(let i=0;i<s.length;i++)e=Math.imul(e^s.charCodeAt(i),16777619);return(e>>>0)%360}function Bt(s,e=.35){return`hsla(${an(s)}, 78%, 55%, ${e})`}function vt(s,e=.35){let i=an(s)/60,t=.78,r=.55,n=(1-Math.abs(2*r-1))*t,a=n*(1-Math.abs(i%2-1)),o=r-n/2,c=0,l=0,d=0;return i<1?(c=n,l=a):i<2?(c=a,l=n):i<3?(l=n,d=a):i<4?(l=a,d=n):i<5?(c=a,d=n):(c=n,d=a),[c+o,l+o,d+o,e]}function vi(s,e=""){let i=e.toLowerCase();switch(s){case"turf":return i.includes("space")||i.includes("openspace")||i.includes("open_space")?[.05,.08,.14,.35]:i.includes("wall")?[.36,.42,.52,1]:i.includes("plating")?[.28,.32,.38,1]:i.includes("floor")||i.includes("carpet")?[.46,.5,.56,1]:i.includes("lava")?[.85,.32,.12,1]:i.includes("water")||i.includes("chasm")?[.14,.3,.52,1]:[.3,.35,.42,1];case"cables":return[.98,.75,.25,.85];case"pipes":return[.25,.82,.96,.85];case"disposals":return[.68,.52,.38,.85];case"decals":return[.55,.62,.7,.45];case"mobs":return[.42,.92,.58,.92];case"helpers":return[.86,.45,.96,.68];case"area":return vt(e,.28);default:return i.includes("window")||i.includes("grille")?[.42,.76,.94,.78]:i.includes("door")||i.includes("airlock")?[.74,.66,.44,.92]:i.includes("table")||i.includes("rack")||i.includes("chair")?[.56,.64,.72,.88]:i.includes("machinery")||i.includes("computer")?[.34,.68,.88,.9]:[.64,.7,.78,.82]}}var Oa=200,Ha={1:4,4:2,2:8,8:1,5:6,6:10,10:9,9:5};var Na={1:1,2:2,4:8,8:4,5:9,9:5,6:10,10:6},$a={1:2,2:1,4:4,8:8,5:6,6:5,9:10,10:9};function xe(s){return s==="/area"||s.startsWith("/area/")?"area":s==="/turf"||s.startsWith("/turf/")?"turf":s==="/obj"||s.startsWith("/obj/")?"obj":s==="/mob"||s.startsWith("/mob/")?"mob":"unknown"}function H(s,e=[]){return{kind:xe(s),path:s,vars:e.map(i=>({key:i.key,value:i.value}))}}function Q(s){return{kind:s.kind||xe(s.path),path:s.path,vars:s.vars.length?s.vars.map(e=>({key:e.key,value:e.value})):[]}}function we(s){return s===null?null:s.map(Q)}function wi(s,e){for(let i=0;i<s.vars.length;i++)if(s.vars[i].key===e)return s.vars[i].value}function ye(s,e,i){let t=Q(s),r=t.vars.findIndex(n=>n.key===e);return i===null?r>=0&&t.vars.splice(r,1):r>=0?t.vars[r].value=i:t.vars.push({key:e,value:i}),t}function ve(s,e){let i=wi(s,e);if(i===void 0)return;let t=i.trim();if(!/^-?\d+(?:\.\d+)?$/.test(t))return;let r=Number(t);return Number.isFinite(r)?r:void 0}function yi(s){let e=Object.is(s,-0)?0:s;return Number.isInteger(e),String(e)}function He(s,e){return s?.types[e]}function Ki(s,e,i,t){let r=Q(s),n=ve(r,"dir");if(n!==void 0&&e[n]!==void 0)r=ye(r,"dir",String(e[n]));else if(n===void 0&&t&&(r.kind==="obj"||r.kind==="mob")){let d=He(t,r.path)?.dir;if(d!==void 0&&e[d]!==void 0){let u=e[d];u!==d&&(r=ye(r,"dir",String(u)))}}let a=ve(r,"pixel_x"),o=ve(r,"pixel_y");if(a!==void 0||o!==void 0){let[d,u]=i(a??0,o??0);r=ye(r,"pixel_x",d===0?null:yi(d)),r=ye(r,"pixel_y",u===0?null:yi(u))}let c=ve(r,"pixel_w"),l=ve(r,"pixel_z");if(c!==void 0||l!==void 0){let[d,u]=i(c??0,l??0);r=ye(r,"pixel_w",d===0?null:yi(d)),r=ye(r,"pixel_z",u===0?null:yi(u))}return r}function Zi(s,e){return Ki(s,Ha,(i,t)=>[t,-i],e)}function ki(s,e){return Ki(s,Na,(i,t)=>[-i,t],e)}function Si(s,e){return Ki(s,$a,(i,t)=>[i,-t],e)}function on(s,e){let i=s.height,t=s.width,r=new Array(i*t).fill(null);for(let n=0;n<s.height;n++)for(let a=0;a<s.width;a++){let o=s.tiles[n*s.width+a],c=n,l=s.width-1-a;r[l*i+c]=o?o.map(d=>Zi(d,e)):null}return{width:i,height:t,tiles:r,label:s.label}}function ln(s,e){let i=new Array(s.width*s.height).fill(null);for(let t=0;t<s.height;t++)for(let r=0;r<s.width;r++){let n=s.tiles[t*s.width+r],a=s.width-1-r;i[t*s.width+a]=n?n.map(o=>ki(o,e)):null}return{width:s.width,height:s.height,tiles:i,label:s.label}}function cn(s,e){let i=new Array(s.width*s.height).fill(null);for(let t=0;t<s.height;t++)for(let r=0;r<s.width;r++){let n=s.tiles[t*s.width+r],a=s.height-1-t;i[a*s.width+r]=n?n.map(o=>Si(o,e)):null}return{width:s.width,height:s.height,tiles:i,label:s.label}}function xi(s){if(s===null)return"NULL";let e="";for(let i=0;i<s.length;i++){let t=s[i];if(i>0&&(e+=""),e+=t.kind+""+t.path,t.vars.length)for(let r=0;r<t.vars.length;r++)e+=""+t.vars[r].key+"="+t.vars[r].value}return e}function qi(s,e){if(s===e)return!0;if(s===null||e===null||s.length!==e.length)return!1;for(let i=0;i<s.length;i++){let t=s[i],r=e[i];if(t.path!==r.path||t.kind!==r.kind||t.vars.length!==r.vars.length)return!1;for(let n=0;n<t.vars.length;n++)if(t.vars[n].key!==r.vars[n].key||t.vars[n].value!==r.vars[n].value)return!1}return!0}function sn(s,e){let i=s.path,t=He(e,i),r=ve(s,"dir")??t?.dir??2;return s.kind==="turf"?"turf":s.kind==="area"?"area":/^\/obj\/structure\/cable(?:\/|$)/.test(i)?"cable":/^\/obj\/machinery\/atmospherics\/(?:pipe|components|unary|binary|trinary)(?:\/|$)/.test(i)?`pipe:${Vt(s,t)??ve(s,"piping_layer")??t?.piping_layer??2}`:/^\/obj\/structure\/disposalpipe(?:\/|$)/.test(i)?"disposalpipe":/^\/obj\/machinery\/door\/firedoor(?:\/|$)/.test(i)?"firedoor":/^\/obj\/machinery\/door(?:\/|$)/.test(i)?"door":/^\/obj\/(?:structure\/window|effect\/spawner\/structure\/window)(?:\/|$)/.test(i)?/fulltile|reinforced\/full|spawner\/structure\/window/.test(i)?"window:full":`window:${r}`:/^\/obj\/structure\/grille(?:\/|$)/.test(i)?"grille":/^\/obj\/structure\/lattice(?:\/|$)/.test(i)?"lattice":/^\/obj\/machinery\/light(?:\/|$)/.test(i)?`light:${r}`:/^\/obj\/machinery\/power\/apc(?:\/|$)/.test(i)?"apc":/^\/obj\/structure\/table(?:\/|$)/.test(i)?"table":/^\/obj\/structure\/chair(?:\/|$)/.test(i)?"chair":/^\/obj\/machinery\/computer(?:\/|$)/.test(i)?"computer":/^\/obj\/structure\/closet(?:\/|$)/.test(i)?"closet":/^\/obj\/effect\/turf_decal(?:\/|$)/.test(i)?`decal:${i}:${r}`:`exact:${i}:${r}`}function zt(s,e,i,t){let r=[],n=s,a=e,o=Math.abs(i-s),c=Math.abs(t-e),l=s<i?1:-1,d=e<t?1:-1,u=o-c;for(;r.push({x:n,y:a}),!(n===i&&a===t);){let h=2*u;h>-c&&(u-=c,n+=l),h<o&&(u+=o,a+=d)}return r}function Pi(s,e,i,t,r){let n=Math.min(s,i),a=Math.max(s,i),o=Math.min(e,t),c=Math.max(e,t),l=[];for(let d=o;d<=c;d++)for(let u=n;u<=a;u++)(r||u===n||u===a||d===o||d===c)&&l.push({x:u,y:d});return l}function dn(s,e,i,t,r=65536){if(!s.contains(e,i))return[];if(!t(s.getStack(e,i)))return[];let n=s.width*s.height,a=new Uint8Array(n),o=new Int32Array(Math.min(n,r+1)),c=new Int32Array(Math.min(n,r+1)),l=[],d=0,u=0,h=s.tileIndex(e,i);for(a[h]=1,o[u]=e,c[u]=i,u++;d<u&&l.length<r;){let m=o[d],v=c[d];d++,l.push({x:m,y:v});let y=[[m+1,v],[m-1,v],[m,v+1],[m,v-1]];for(let w=0;w<4;w++){let x=y[w][0],E=y[w][1];if(!s.contains(x,E))continue;let S=s.tileIndex(x,E);a[S]||t(s.getStack(x,E))&&(a[S]=1,u<o.length&&(o[u]=x,c[u]=E,u++))}}return l}var Ne=class s{path=null;sha256=null;tgm=!0;width;height;z;zLevels;revision=1;savedRevision=1;diffTiles;lintHighlights=new Map;searchHighlights=new Set;player;layers=new Map;originals=new Map;diffByZ=new Map;dirtyIndices=new Set;dirtyAll=!0;undoStack=[];redoStack=[];activeBatch=null;constructor(e,i,t=1,r=[t]){this.width=Math.max(1,Math.floor(e)),this.height=Math.max(1,Math.floor(i)),this.z=t,this.zLevels=r.length?[...r]:[t],this.diffTiles=new Set,this.diffByZ.set(t,this.diffTiles)}static createBlank(e=32,i=32,t=1,r="/turf/open/floor/iron",n="/area/space"){let a=Array.from({length:Math.max(1,Math.min(32,t))},(d,u)=>u+1),o=new s(e,i,1,a),c=[H(r),H(n)],l=o.width*o.height;for(let d of a){let u=new Array(l),h=new Array(l);for(let m=0;m<l;m++)u[m]=c,h[m]=c;o.layers.set(d,u),o.originals.set(d,h),o.diffByZ.set(d,new Set)}return o.diffTiles=o.diffByZ.get(1),o.dirtyAll=!0,o}static createStarterStation(){let t=new s(32,24,1,[1]),r=768,n=[H("/turf/open/space"),H("/area/space")],a=[H("/turf/open/floor/iron"),H("/area/station/hallway/primary")],o=[H("/turf/closed/wall"),H("/area/station/hallway/primary")],c=[H("/turf/closed/wall/r_wall"),H("/area/station/command/bridge")],l=[H("/turf/open/floor/iron/dark"),H("/area/station/command/bridge")],d=[H("/obj/structure/grille"),H("/obj/structure/window/reinforced/fulltile"),H("/turf/open/floor/plating"),H("/area/station/hallway/primary")],u=new Array(r).fill(n),h=(m,v,y)=>{u[(v-1)*32+(m-1)]=y};for(let m=5;m<=19;m++)for(let v=5;v<=27;v++){let y=v===5||v===27||m===5||m===19,w=v>=19;y?(m===5||m===19)&&v>=10&&v<=14?h(v,m,d):h(v,m,w?c:o):h(v,m,w?l:a)}for(let m=6;m<=18;m++)m===12?h(19,m,[H("/obj/machinery/door/airlock/command",[{key:"dir",value:"4"}]),H("/turf/open/floor/iron/dark"),H("/area/station/command/bridge")]):h(19,m,c);h(5,12,[H("/obj/machinery/door/airlock/external",[{key:"dir",value:"4"}]),H("/turf/open/floor/plating"),H("/area/station/hallway/primary")]),h(23,15,[H("/obj/machinery/computer/communications",[{key:"dir",value:"2"}]),...l]),h(24,15,[H("/obj/machinery/computer/crew",[{key:"dir",value:"2"}]),...l]),h(23,14,[H("/obj/structure/chair/office",[{key:"dir",value:"1"}]),...l]),h(24,14,[H("/obj/structure/chair/office",[{key:"dir",value:"1"}]),...l]),h(11,12,[H("/obj/structure/table"),...a]),h(12,12,[H("/obj/structure/table"),...a]),h(11,11,[H("/obj/structure/chair",[{key:"dir",value:"1"}]),...a]),h(8,18,[H("/obj/machinery/light",[{key:"dir",value:"1"}]),...a]),h(15,18,[H("/obj/machinery/light",[{key:"dir",value:"1"}]),...a]),h(23,18,[H("/obj/machinery/light",[{key:"dir",value:"1"}]),...l]);for(let m=7;m<=25;m++){if(m===19)continue;let v=m>=19?l:a;h(m,8,[H("/obj/structure/cable",[{key:"icon_state",value:"4-8"}]),H("/obj/machinery/atmospherics/pipe/smart/manifold4w/supply/hidden/layer4",[{key:"piping_layer",value:"4"},{key:"dir",value:"4"}]),...v])}return t.layers.set(1,u),t.originals.set(1,u.slice()),t.diffByZ.set(1,new Set),t.diffTiles=t.diffByZ.get(1),t.dirtyAll=!0,t}static fromFullMap(e){let i=e.z_levels?.length?[...e.z_levels]:[e.z||1],t=new s(e.width,e.height,e.z||i[0],i);return t.path=e.path,t.sha256=e.sha256,t.tgm=e.tgm,t.loadZLevel(e),t.savedRevision=t.revision,t}loadZLevel(e){this.path=e.path,this.sha256=e.sha256,this.tgm=e.tgm,this.width=e.width,this.height=e.height,e.z_levels?.length&&(this.zLevels=[...e.z_levels]);let i=new Map;for(let[l,d]of Object.entries(e.dictionary)){let u=d.map(h=>({kind:h.kind||xe(h.path),path:h.path,vars:h.vars?h.vars.map(m=>({key:m.key,value:m.value})):[]}));i.set(l,u)}let t=this.width*this.height,r=new Array(t),n=new Array(t),a=e.keys;for(let l=0;l<t;l++){let d=a[l],u=d!=null?i.get(d)??null:null;r[l]=u,n[l]=u}let o=e.z||1;this.layers.set(o,r),this.originals.set(o,n);let c=new Set;this.diffByZ.set(o,c),this.z=o,this.diffTiles=c,this.dirtyAll=!0,this.dirtyIndices.clear(),this.revision++}hasZLoaded(e){return this.layers.has(e)}switchZ(e){if(!this.layers.has(e))return!1;if(this.z===e)return!0;this.z=e;let i=this.diffByZ.get(e);return i||(i=new Set,this.diffByZ.set(e,i)),this.diffTiles=i,this.dirtyAll=!0,this.dirtyIndices.clear(),this.revision++,!0}contains(e,i){return e>=1&&e<=this.width&&i>=1&&i<=this.height}tileIndex(e,i){return(i-1)*this.width+(e-1)}tileCoords(e){return{x:e%this.width+1,y:Math.floor(e/this.width)+1}}getStack(e,i,t=this.z){if(!this.contains(e,i))return null;let r=this.layers.get(t);return r?r[(i-1)*this.width+(e-1)]??null:null}getOriginalStack(e,i,t=this.z){if(!this.contains(e,i))return null;let r=this.originals.get(t);return r?r[(i-1)*this.width+(e-1)]??null:null}consumeDirty(){if(this.dirtyAll)return this.dirtyAll=!1,this.dirtyIndices.clear(),"all";if(this.dirtyIndices.size===0)return this.dirtyIndices;let e=new Set(this.dirtyIndices);return this.dirtyIndices.clear(),e}markAllDirty(){this.dirtyAll=!0,this.dirtyIndices.clear()}get totalChangedTiles(){let e=0;for(let i of this.diffByZ.values())e+=i.size;return e}get dirty(){return this.totalChangedTiles>0}get canUndo(){return this.undoStack.length>0}get canRedo(){return this.redoStack.length>0}beginBatch(e){if(this.activeBatch){this.activeBatch.depth++;return}this.activeBatch={label:e,depth:1,byKey:new Map}}commitBatch(){if(!this.activeBatch||(this.activeBatch.depth--,this.activeBatch.depth>0))return;let e=this.activeBatch;this.activeBatch=null;let i=[];for(let t of e.byKey.values())qi(t.before,t.after)||i.push(t);i.length&&(this.undoStack.push({label:e.label,entries:i}),this.undoStack.length>Oa&&this.undoStack.shift(),this.redoStack.length=0)}abortBatch(){if(!this.activeBatch)return;let e=this.activeBatch;this.activeBatch=null;for(let i of e.byKey.values())this.applyDirect(i.z,i.idx,i.before)}applyDirect(e,i,t){let r=this.layers.get(e);if(!r)return;r[i]=t;let n=this.originals.get(e)?.[i]??null,a=this.diffByZ.get(e);a||(a=new Set,this.diffByZ.set(e,a)),qi(t,n)?a.delete(i):a.add(i),e===this.z&&(this.diffTiles=a,this.dirtyAll||this.dirtyIndices.add(i)),this.revision++}setTileStack(e,i,t,r=this.z){if(!this.contains(e,i))return!1;let n=this.layers.get(r);if(!n)return!1;let a=this.tileIndex(e,i),o=n[a]??null,c=we(t);if(qi(o,c))return!1;let l=!this.activeBatch;l&&this.beginBatch("edit");let d=`${r}:${a}`,u=this.activeBatch.byKey.get(d);return u?u.after=c:this.activeBatch.byKey.set(d,{z:r,idx:a,before:we(o),after:c}),this.applyDirect(r,a,c),l&&this.commitBatch(),!0}paintPrefab(e,i,t,r="replace_same",n,a){if(!this.contains(e,i))return!1;let o=this.getStack(e,i);if(o===null)return!1;let c=Q(t);c.kind=c.kind||xe(c.path);let l=He(n,c.path);if(a&&Ye(c,a,l))return!1;let d=o.map(Q);if(c.kind==="area"){let h=d.findIndex(m=>m.kind==="area");return h>=0?d[h]=c:d.push(c),this.setTileStack(e,i,d)}if(c.kind==="turf"){let h=d.findIndex(m=>m.kind==="turf");if(h>=0)d[h]=c;else{let m=d.findIndex(v=>v.kind==="area");m>=0?d.splice(m,0,c):d.push(c)}return this.setTileStack(e,i,d)}if(r==="replace_layer"){let h=je(c,l);for(let m=d.length-1;m>=0;m--){if(d[m].kind==="turf"||d[m].kind==="area")continue;let v=He(n,d[m].path);je(d[m],v)===h&&(!a||!Ye(d[m],a,v))&&d.splice(m,1)}}else if(r==="replace_same"){let h=sn(c,n),m=!1;for(let v=d.length-1;v>=0;v--){if(d[v].kind==="turf"||d[v].kind==="area")continue;let y=He(n,d[v].path);if(!(a&&Ye(d[v],a,y))&&sn(d[v],n)===h){d[v]=c,m=!0;break}}if(m)return this.setTileStack(e,i,d)}let u=d.findIndex(h=>h.kind==="turf"||h.kind==="area");return u>=0?d.splice(u,0,c):d.push(c),this.setTileStack(e,i,d)}eraseTopVisible(e,i,t,r,n="/turf/open/space"){let a=this.getStack(e,i);if(!a||a.length===0)return!1;let o=a.map(Q);for(let l=o.length-1;l>=0;l--){let d=o[l];if(d.kind==="turf"||d.kind==="area")continue;let u=He(r,d.path);if(Oe(d,t,u)&&!Ye(d,t,u))return o.splice(l,1),this.setTileStack(e,i,o)}let c=o.findIndex(l=>l.kind==="turf");if(c>=0){let l=o[c],d=He(r,l.path);if(Oe(l,t,d)&&!Ye(l,t,d)&&l.path!==n)return o[c]=H(n),this.setTileStack(e,i,o)}return!1}eraseCategory(e,i,t,r,n="/turf/open/space"){let a=this.getStack(e,i);if(!a)return!1;let o=a.map(Q),c=!1;if(t==="turf"){let l=o.findIndex(d=>d.kind==="turf");l>=0&&o[l].path!==n&&(o[l]=H(n),c=!0)}else if(t==="area"){let l=o.findIndex(d=>d.kind==="area");l>=0&&o[l].path!=="/area/space"&&(o[l]=H("/area/space"),c=!0)}else for(let l=o.length-1;l>=0;l--){let d=o[l];d.kind==="turf"||d.kind==="area"||je(d,He(r,d.path))===t&&(o.splice(l,1),c=!0)}return c?this.setTileStack(e,i,o):!1}eraseRect(e,i,t,r,n,a){let o=Math.max(1,Math.min(e,t)),c=Math.min(this.width,Math.max(e,t)),l=Math.max(1,Math.min(i,r)),d=Math.min(this.height,Math.max(i,r)),u=0;this.beginBatch("erase_rect");for(let h=l;h<=d;h++)for(let m=o;m<=c;m++)this.eraseTopVisible(m,h,n,a)&&u++;return this.commitBatch(),u}mutateVar(e,i,t,r,n){let a=this.getStack(e,i);if(!a||t<0||t>=a.length)return!1;let o=a.map(Q);return o[t]=ye(o[t],r,n),this.setTileStack(e,i,o)}replaceStackItemPath(e,i,t,r){let n=this.getStack(e,i);if(!n||t<0||t>=n.length)return!1;let a=n.map(Q);return a[t]={...a[t],kind:xe(r),path:r},this.setTileStack(e,i,a)}reorderStack(e,i,t,r){let n=this.getStack(e,i);if(!n||t<0||t>=n.length||r<0||r>=n.length||t===r)return!1;let a=n.map(Q),[o]=a.splice(t,1);return a.splice(r,0,o),this.setTileStack(e,i,a)}deleteStackItem(e,i,t){let r=this.getStack(e,i);if(!r||t<0||t>=r.length)return!1;let n=r[t];if(n.kind==="turf"&&r.filter(o=>o.kind==="turf").length<=1||n.kind==="area"&&r.filter(o=>o.kind==="area").length<=1)return!1;let a=r.map(Q);return a.splice(t,1),this.setTileStack(e,i,a)}duplicateStackItem(e,i,t){let r=this.getStack(e,i);if(!r||t<0||t>=r.length)return!1;let n=r[t];if(n.kind==="turf"||n.kind==="area")return!1;let a=r.map(Q);return a.splice(t+1,0,Q(n)),this.setTileStack(e,i,a)}addStackItem(e,i,t){return this.paintPrefab(e,i,t,"add")}sanitizePrefab(e,i,t,r){let n=this.getStack(e,i);if(!n||t<0||t>=n.length)return 0;let a=n[t],o=a.vars.filter(d=>{let u=r[d.key];return u===void 0?!0:d.value.trim()!==u.trim()}),c=a.vars.length-o.length;if(c<=0)return 0;let l=n.map(Q);return l[t].vars=o.map(d=>({key:d.key,value:d.value})),this.setTileStack(e,i,l),c}sanitizeTile(e,i,t){let r=this.getStack(e,i);if(!r)return 0;let n=0,a=r.map(o=>{let c=t(o.path);if(!c||!o.vars.length)return Q(o);let l=o.vars.filter(d=>{let u=c[d.key];return u===void 0||d.value.trim()!==u.trim()});return n+=o.vars.length-l.length,{kind:o.kind,path:o.path,vars:l.map(d=>({key:d.key,value:d.value}))}});return n>0&&this.setTileStack(e,i,a),n}undo(){this.activeBatch&&this.commitBatch();let e=this.undoStack.pop();if(!e)return!1;for(let i=e.entries.length-1;i>=0;i--){let t=e.entries[i];this.applyDirect(t.z,t.idx,we(t.before))}return this.redoStack.push(e),!0}redo(){this.activeBatch&&this.commitBatch();let e=this.redoStack.pop();if(!e)return!1;for(let i=0;i<e.entries.length;i++){let t=e.entries[i];this.applyDirect(t.z,t.idx,we(t.after))}return this.undoStack.push(e),!0}copyRegion(e,i,t,r){let n=Math.max(1,Math.min(e,t)),a=Math.min(this.width,Math.max(e,t)),o=Math.max(1,Math.min(i,r)),c=Math.min(this.height,Math.max(i,r)),l=Math.max(1,a-n+1),d=Math.max(1,c-o+1),u=new Array(l*d).fill(null);for(let h=0;h<d;h++)for(let m=0;m<l;m++)u[h*l+m]=we(this.getStack(n+m,o+h));return{width:l,height:d,tiles:u,label:`${l}×${d} (${n},${o})`}}pasteBlock(e,i,t,r="replace",n){let a=0;this.beginBatch("paste");for(let o=0;o<t.height;o++)for(let c=0;c<t.width;c++){let l=e+c,d=i+o;if(!this.contains(l,d))continue;let u=t.tiles[o*t.width+c];if(u)if(r==="replace")this.setTileStack(l,d,u)&&a++;else{let h=!1;for(let m of u)m.kind!=="area"&&(m.kind==="turf"&&m.path.includes("/space")||this.paintPrefab(l,d,m,"replace_same",n)&&(h=!0));h&&a++}}return this.commitBatch(),a}pickTopVisible(e,i,t,r){let n=this.getStack(e,i);if(!n)return null;for(let o=n.length-1;o>=0;o--){let c=n[o];if(c.kind!=="area"&&Oe(c,t,He(r,c.path)))return Q(c)}let a=n.find(o=>o.kind==="turf");return a?Q(a):n[0]?Q(n[0]):null}buildDiffEdits(e=!0){let i=new Map,t=[];for(let[r,n]of this.diffByZ.entries()){let a=this.layers.get(r);if(!(!a||n.size===0))for(let o of n){let c=a[o];if(!c)continue;let{x:l,y:d}=this.tileCoords(o);if(!e){t.push({x:l,y:d,z:r,stack:c.map(Q)});continue}let u=xi(c),h=i.get(u);h?(h.repeat??=[],h.repeat.push([l,d,r])):i.set(u,{x:l,y:d,z:r,stack:c.map(Q)})}}return e?Array.from(i.values()):t}buildAllEdits(){let e=new Map;for(let[i,t]of this.layers.entries())for(let r=0;r<t.length;r++){let n=t[r];if(!n)continue;let{x:a,y:o}=this.tileCoords(r),c=xi(n),l=e.get(c);l?(l.repeat??=[],l.repeat.push([a,o,i])):e.set(c,{x:a,y:o,z:i,stack:n.map(Q)})}return Array.from(e.values())}buildSavePayload(e){if(!this.path||!this.sha256)throw new Error("Cannot save in-place: map has no workspace path or sha256");return{path:this.path,sha256:this.sha256,edits:this.buildDiffEdits(e?.groupRepeats??!0),...e?.sanitize!==void 0&&{sanitize:e.sanitize},...e?.pruneUnusedKeys!==void 0&&{prune_unused_keys:e.pruneUnusedKeys},...e?.dme&&{dme:e.dme}}}buildExportFullPayload(e){return this.path&&this.sha256?this.buildSavePayload(e):{width:this.width,height:this.height,edits:this.buildAllEdits(),...e?.sanitize!==void 0&&{sanitize:e.sanitize},...e?.pruneUnusedKeys!==void 0&&{prune_unused_keys:e.pruneUnusedKeys},...e?.dme&&{dme:e.dme}}}exportToTgmString(){let e="abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ",i=e.length,t=v=>{if(!v.vars||v.vars.length===0)return v.path;let y=v.vars.map(w=>`	${w.key} = ${w.value}`).join(`;
`);return`${v.path}{
${y}
	}`},r=new Map,n=[],a=this.getLoadedZLevels(),o=[],c=new Set;for(let v of a){let y=this.layers.get(v);if(y)for(let w=0;w<y.length;w++){let x=y[w];if(!x)continue;let E=xi(x);c.has(E)||(c.add(E),o.push({canonical:E,stack:x}))}}let l=1,d=i;for(;d<Math.max(1,o.length);)l++,d*=i;let u=v=>{let y=v,w="";for(let x=0;x<l;x++)w=e[y%i]+w,y=Math.floor(y/i);return w};o.forEach(({canonical:v,stack:y},w)=>{let x=u(w);r.set(v,x),n.push({key:x,stack:y})});let h=["//MAP CONVERTED BY dmm2tgm.py THIS HEADER COMMENT PREVENTS RECONVERSION, DO NOT REMOVE"];for(let v of n)h.push(`"${v.key}" = (`),v.stack.forEach((y,w)=>{let x=w<v.stack.length-1?",":")";h.push(`${t(y)}${x}`)});h.push("");let m=n[0]?.key??u(0);for(let v of a){let y=this.layers.get(v);if(y)for(let w=1;w<=this.width;w++){h.push(`(${w},1,${v}) = {"`);for(let x=this.height;x>=1;x--){let E=y[this.tileIndex(w,x)],S=E?r.get(xi(E))??m:m;h.push(S)}h.push('"}')}}return h.join(`
`)+`
`}markSaved(e){e&&(this.sha256=e);for(let[i,t]of this.diffByZ.entries()){let r=this.layers.get(i),n=this.originals.get(i);if(r&&n)for(let a of t)n[a]=we(r[a]);t.clear()}this.savedRevision=this.revision,this.dirtyAll=!0}collectAllPaths(){let e=new Set,i=new Set;for(let t of this.layers.values())for(let r=0;r<t.length;r++){let n=t[r];if(!(!n||e.has(n))){e.add(n);for(let a=0;a<n.length;a++)i.add(n[a].path)}}return i}getLoadedZLevels(){return Array.from(this.layers.keys()).sort((e,i)=>e-i)}toDraftSnapshot(){return{format:"dmrun-world-doc-v2",path:this.path,sha256:this.sha256,width:this.width,height:this.height,z:this.z,z_levels:[...this.zLevels],edits:this.path?this.buildDiffEdits(!0):this.buildAllEdits(),updated_at:Date.now()}}applyDraftSnapshot(e){if(e.format!=="dmrun-world-doc-v2")throw new Error("Unsupported draft format");let i=0;this.beginBatch("restore_draft");for(let t of e.edits)if(this.hasZLoaded(t.z)&&this.setTileStack(t.x,t.y,t.stack,t.z)&&i++,t.repeat)for(let[r,n,a]of t.repeat)this.hasZLoaded(a)&&this.setTileStack(r,n,t.stack,a)&&i++;return this.commitBatch(),i}};var Mi=1,Fa=2,un=4,Wa=8,Ua=16,hn=1,bn=2,fn=4,mn=8,gn=16,vn=32,yn=64,xn=128,Xa=/\/(wall|r_wall|table|window|grille|carpet|catwalk|shuttle|mineral|sandstone|cult|wood|titanium|plastitanium|abductor|clockwork|lattice|railing)(\/|$)/i,Ga=/^(.+)-(\d+)$/,Ya=/^\/turf\/closed\/wall(\/|$)/i,qa=/^\/obj\/(machinery\/door\/airlock|structure\/window\/(reinforced\/)?fulltile|effect\/spawner\/structure\/window)(\/|$)/i;function Ji(s,e){if(s.vars?.length)for(let i=s.vars.length-1;i>=0;i--){let t=s.vars[i];if(t.key===e){let r=t.value.trim();return!r||r==="null"?"":r.length>=2&&(r.startsWith('"')&&r.endsWith('"')||r.startsWith("'")&&r.endsWith("'"))?r.slice(1,-1):r}}}function pn(s,e){if(s.vars?.length)for(let i=s.vars.length-1;i>=0;i--){let t=s.vars[i];if(t.key===e){let r=Number(t.value.trim());return Number.isFinite(r)?r:void 0}}}function Ka(s,e){let i=pn(s,"smoothing_flags");if(i!==void 0)return i|0;if(e?.smoothing_flags)return e.smoothing_flags|0;let t=pn(s,"smooth");if(t&&t>0){let n=Mi;return t&4&&(n|=Fa),t&8&&(n|=un),n}let r=Ji(s,"icon_state")??e?.icon_state??"";return e?.base_icon_state&&r===`${e.base_icon_state}-0`||r.endsWith("-0")&&Xa.test(s.path||"")?Mi:0}function Za(s,e){let i=Ji(s,"base_icon_state");if(i)return i;if(e?.base_icon_state)return e.base_icon_state;let t=Ji(s,"icon_state")??e?.icon_state??"";if(!t)return"";let r=Ga.exec(t);return r?r[1]:t}function Qi(s){let i=(s.startsWith("/")?s.slice(1):s).split("/");return i.length>=4&&i[0]==="turf"&&i[1]==="open"&&i[2]==="floor"?"/"+i.slice(0,4).join("/"):"/"+i.slice(0,Math.min(3,i.length)).join("/")}function Ja(s,e,i){let t=i?.smoothing_groups,r=e.path||"";for(let n=0;n<s.length;n++){let a=s[n];if(a&&(t&&t.length>0&&t.includes(a)||a.charCodeAt(0)===47&&(r===a||r.startsWith(a+"/"))))return!0}return!1}function Qa(s,e,i,t,r,n,a){if(n.kind==="area"||n.path.startsWith("/area"))return!1;let o=e?.can_smooth_with,c=e?.smoothing_groups;if(o&&o.length>0)return!!(Ja(o,n,a)||!a&&n.path===s.path);if(c&&c.length>0){let l=a?.smoothing_groups;if(l&&l.length>0){for(let d=0;d<c.length;d++)if(l.includes(c[d]))return!0;return!1}if(a)return!1}return!!(n.path===s.path||n.kind===s.kind&&Qi(n.path)===i||(r&Wa)!==0&&Qi(n.path)===i||t&&qa.test(n.path))}function es(s,e,i,t,r,n,a){let o=(n&un)!==0,c=Qi(t.path||""),l=Ya.test(t.path||""),d=(w,x)=>{if(w<1||w>s.width||x<1||x>s.height)return o;let E=s.getStack(w,x);if(!E||E.length===0)return!1;for(let S=0;S<E.length;S++){let T=E[S];if(T.kind==="area")continue;let L=tt(a,T.path);if(Qa(t,r,c,l,n,T,L))return!0}return!1},u=d(e,i+1),h=d(e,i-1),m=d(e+1,i),v=d(e-1,i),y=(u?hn:0)|(h?bn:0)|(m?fn:0)|(v?mn:0);return u&&m&&d(e+1,i+1)&&(y|=gn),u&&v&&d(e-1,i+1)&&(y|=vn),h&&m&&d(e+1,i-1)&&(y|=yn),h&&v&&d(e-1,i-1)&&(y|=xn),y}function ts(s){let e=(s&hn)!==0,i=(s&bn)!==0,t=(s&fn)!==0,r=(s&mn)!==0,n=(s&gn)!==0,a=(s&vn)!==0,o=(s&yn)!==0,c=(s&xn)!==0;return[{state:e&&r?a?"1-f":"1-nw":e?"1-n":r?"1-w":"1-i",dir:2},{state:e&&t?n?"2-f":"2-ne":e?"2-n":t?"2-e":"2-i",dir:2},{state:i&&r?c?"3-f":"3-sw":i?"3-s":r?"3-w":"3-i",dir:2},{state:i&&t?o?"4-f":"4-se":i?"4-s":t?"4-e":"4-i",dir:2}]}function wn(s,e,i,t,r){if(t.kind==="area"||t.kind==="mob")return;let n=tt(r,t.path),a=Ka(t,n);if(a===0)return;let o=es(s,e,i,t,n,a,r);if((a&Ua)!==0&&(a&Mi)===0)return ts(o);let c=Za(t,n);if(c)return[{state:`${c}-${o}`,dir:2}]}var Ot=8,jt=16,er=8192,is=/^(.+)-(\d+)$/,rs=`#version 300 es
precision highp float;

layout(location = 0) in vec2 a_quad;
layout(location = 1) in vec4 a_worldSize;   // worldX, worldY, widthPx, heightPx
layout(location = 2) in vec4 a_offsetSlot;  // pixelOffX, pixelOffY, texSlot, flags
layout(location = 3) in vec4 a_uv;          // u0, v0, u1, v1
layout(location = 4) in vec4 a_color;       // r, g, b, a

uniform vec4 u_camera;    // camX, camY, tilePx, iconScale (tilePx / 32.0)
uniform vec2 u_viewport;  // backingW, backingH

out vec2 v_uv;
out vec4 v_color;
flat out int v_texSlot;

void main() {
  float tilePx = u_camera.z;
  float iconScale = u_camera.w;

  float tileLeft = u_viewport.x * 0.5 + (a_worldSize.x - u_camera.x - 0.5) * tilePx;
  float tileBottom = u_viewport.y * 0.5 + (u_camera.y - a_worldSize.y + 0.5) * tilePx;

  float drawW = a_worldSize.z * iconScale;
  float drawH = a_worldSize.w * iconScale;

  float left = tileLeft + a_offsetSlot.x * iconScale;
  float bottom = tileBottom - a_offsetSlot.y * iconScale;
  float top = bottom - drawH;

  float px = left + a_quad.x * drawW;
  float py = top + a_quad.y * drawH;

  float ndcX = (px / u_viewport.x) * 2.0 - 1.0;
  float ndcY = 1.0 - (py / u_viewport.y) * 2.0;

  gl_Position = vec4(ndcX, ndcY, 0.0, 1.0);
  v_uv = vec2(mix(a_uv.x, a_uv.z, a_quad.x), mix(a_uv.y, a_uv.w, a_quad.y));
  v_color = a_color;
  v_texSlot = int(floor(a_offsetSlot.z + 0.5));
}
`,ns=`#version 300 es
precision highp float;
precision highp int;
precision highp sampler2D;

in vec2 v_uv;
in vec4 v_color;
flat in int v_texSlot;

uniform sampler2D u_tex[${Ot}];

out vec4 outColor;

vec4 sampleSlot(int slot, vec2 uv) {
  switch (slot) {
    case 0: return texture(u_tex[0], uv);
    case 1: return texture(u_tex[1], uv);
    case 2: return texture(u_tex[2], uv);
    case 3: return texture(u_tex[3], uv);
    case 4: return texture(u_tex[4], uv);
    case 5: return texture(u_tex[5], uv);
    case 6: return texture(u_tex[6], uv);
    case 7: return texture(u_tex[7], uv);
    default: return vec4(1.0);
  }
}

void main() {
  if (v_texSlot < 0) {
    outColor = v_color;
    return;
  }
  vec4 tex = sampleSlot(v_texSlot, v_uv);
  if (tex.a <= 0.002) discard;
  outColor = tex * v_color;
}
`;function tr(s){let e=Math.round(Math.max(0,Math.min(1,s[0]))*255),i=Math.round(Math.max(0,Math.min(1,s[1]))*255),t=Math.round(Math.max(0,Math.min(1,s[2]))*255),r=Math.max(0,Math.min(1,s[3]));return`rgba(${e},${i},${t},${r})`}function as(s){return typeof HTMLImageElement<"u"&&s instanceof HTMLImageElement?{w:s.naturalWidth||s.width||1,h:s.naturalHeight||s.height||1}:{w:s.width||1,h:s.height||1}}function ss(s){let e=s.replace(/^\/area\/?/,"");if(!e)return"area";let i=e.split("/");return i.length<=2?i.join("/"):i.slice(-2).join("/")}function rr(s){return s==="/area/space"||s.startsWith("/area/space/")||s==="/area/template_noop"}function kn(s){switch(s){case"area":return 1;case"turf":return 2;case"decals":return 2.04;case"disposals":return 2.35;case"pipes":return 2.4;case"cables":return 2.44;case"objects":return 3;case"mobs":return 4;case"helpers":return 10}}function ir(s){switch(s){case"turf":return{w:32,h:32,ox:0,oy:0};case"decals":return{w:28,h:28,ox:2,oy:2};case"cables":return{w:12,h:12,ox:4,oy:10};case"pipes":return{w:12,h:12,ox:16,oy:10};case"disposals":return{w:14,h:14,ox:9,oy:9};case"helpers":return{w:12,h:12,ox:18,oy:18};case"mobs":return{w:20,h:24,ox:6,oy:4};default:return{w:22,h:22,ox:5,oy:5}}}function os(s){switch(s){case"pick":return[.24,.96,.52,.96];case"delete":return[1,.3,.36,.96];case"select":return[1,.78,.26,.96];default:return[1,1,1,.62]}}function ls(s){switch(s){case"error":return[.96,.24,.3,.95];case"warning":return[.98,.72,.16,.95];case"info":return[.24,.84,.98,.92]}}function Sn(s){if(!s||s.length===0)return[8,15,28,255];let e="",i="",t=!1,r=!1,n=!1,a=!1,o=!1,c=!1,l=!1,d=!1,u=!1,h=!1;for(let w=0;w<s.length;w++){let x=s[w],E=x.path||"",S=E.toLowerCase();if(x.kind==="area"||S.startsWith("/area")){e=E;continue}if(x.kind==="turf"||S.startsWith("/turf")){i=S,S.includes("space")||S.includes("openspace")||S.includes("open_space")?l=!0:S.includes("r_wall")||S.includes("reinforced")?(r=!0,t=!0):S.includes("wall")||S.includes("/closed/")?t=!0:S.includes("lava")?d=!0:S.includes("water")||S.includes("chasm")?u=!0:S.includes("plating")&&(h=!0);continue}if(x.kind==="mob"){c=!0;continue}S.includes("window")||S.includes("grille")?n=!0:S.includes("door")||S.includes("airlock")?a=!0:!S.includes("effect/")&&!S.includes("cable")&&!S.includes("pipe")&&(o=!0)}let m=52,v=66,y=86;if(r?(m=182,v=198,y=216):t?(m=142,v=162,y=186):a?(m=222,v=172,y=74):n?(m=88,v=192,y=236):d?(m=228,v=78,y=34):u?(m=34,v=82,y=138):l||!i?(m=10,v=18,y=34):h?(m=44,v=52,y=64):c?(m=96,v=220,y=140):o&&(m=84,v=108,y=134),e&&!l&&!t&&!a&&!n&&!rr(e)){let w=vt(e,1),x=.24;m=Math.round(m*(1-x)+w[0]*255*x),v=Math.round(v*(1-x)+w[1]*255*x),y=Math.round(y*(1-x)+w[2]*255*x)}return[m,v,y,255]}var Ti=class{constructor(e,i){this._canvas=e;this._atlas=i;this.initWebGL2()?this.backend="webgl2":(this.backend="canvas2d",this.ctx2d=this._canvas.getContext("2d")),typeof i?.onEvict=="function"&&(this.unsubscribeEvict=i.onEvict(t=>this.deleteTextureForSource(t))),this.backend==="webgl2"&&typeof e.addEventListener=="function"&&(this.onContextLostBound=t=>{t.preventDefault(),this.contextLost=!0},this.onContextRestoredBound=()=>{this.contextLost=!1,this.textures.clear(),this.initWebGL2()},e.addEventListener("webglcontextlost",this.onContextLostBound),e.addEventListener("webglcontextrestored",this.onContextRestoredBound))}_canvas;_atlas;backend;gl=null;ctx2d=null;program=null;vao=null;quadVbo=null;instanceVbo=null;uCamera=null;uViewport=null;uTex=null;whiteTex=null;textures=new Map;instanceData=new Float32Array(er*jt);instanceCount=0;batchTextures=[];currentLinearFilter=!1;contextLost=!1;drawList=[];areaLabels=new Map;tintCanvas=null;minimapCache=null;disposed=!1;unsubscribeEvict;onContextLostBound;onContextRestoredBound;initWebGL2(){let e=null;try{e=this._canvas.getContext("webgl2",{alpha:!1,antialias:!1,depth:!1,stencil:!1,powerPreference:"high-performance",preserveDrawingBuffer:!1})}catch{e=null}if(!e)return!1;let i=(h,m)=>{let v=e.createShader(h);return v?(e.shaderSource(v,m),e.compileShader(v),e.getShaderParameter(v,e.COMPILE_STATUS)?v:(e.deleteShader(v),null)):null},t=i(e.VERTEX_SHADER,rs),r=i(e.FRAGMENT_SHADER,ns);if(!t||!r)return t&&e.deleteShader(t),r&&e.deleteShader(r),!1;let n=e.createProgram();if(!n)return e.deleteShader(t),e.deleteShader(r),!1;if(e.attachShader(n,t),e.attachShader(n,r),e.linkProgram(n),e.deleteShader(t),e.deleteShader(r),!e.getProgramParameter(n,e.LINK_STATUS))return e.deleteProgram(n),!1;let a=e.createVertexArray(),o=e.createBuffer(),c=e.createBuffer();if(!a||!o||!c)return a&&e.deleteVertexArray(a),o&&e.deleteBuffer(o),c&&e.deleteBuffer(c),e.deleteProgram(n),!1;e.bindVertexArray(a),e.bindBuffer(e.ARRAY_BUFFER,o),e.bufferData(e.ARRAY_BUFFER,new Float32Array([0,0,1,0,0,1,1,1]),e.STATIC_DRAW),e.enableVertexAttribArray(0),e.vertexAttribPointer(0,2,e.FLOAT,!1,0,0),e.vertexAttribDivisor(0,0),e.bindBuffer(e.ARRAY_BUFFER,c),e.bufferData(e.ARRAY_BUFFER,this.instanceData.byteLength,e.STREAM_DRAW);let l=jt*4;for(let h=1;h<=4;h++)e.enableVertexAttribArray(h),e.vertexAttribPointer(h,4,e.FLOAT,!1,l,(h-1)*16),e.vertexAttribDivisor(h,1);e.bindVertexArray(null),e.bindBuffer(e.ARRAY_BUFFER,null),e.useProgram(n),this.uCamera=e.getUniformLocation(n,"u_camera"),this.uViewport=e.getUniformLocation(n,"u_viewport"),this.uTex=e.getUniformLocation(n,"u_tex[0]");let d=new Int32Array(Ot);for(let h=0;h<Ot;h++)d[h]=h;e.uniform1iv(this.uTex,d);let u=e.createTexture();return u&&(e.activeTexture(e.TEXTURE0),e.bindTexture(e.TEXTURE_2D,u),e.texParameteri(e.TEXTURE_2D,e.TEXTURE_MIN_FILTER,e.NEAREST),e.texParameteri(e.TEXTURE_2D,e.TEXTURE_MAG_FILTER,e.NEAREST),e.texParameteri(e.TEXTURE_2D,e.TEXTURE_WRAP_S,e.CLAMP_TO_EDGE),e.texParameteri(e.TEXTURE_2D,e.TEXTURE_WRAP_T,e.CLAMP_TO_EDGE),e.texImage2D(e.TEXTURE_2D,0,e.RGBA,1,1,0,e.RGBA,e.UNSIGNED_BYTE,new Uint8Array([255,255,255,255]))),this.whiteTex=u,e.disable(e.DEPTH_TEST),e.disable(e.CULL_FACE),e.enable(e.BLEND),e.blendEquation(e.FUNC_ADD),e.blendFuncSeparate(e.SRC_ALPHA,e.ONE_MINUS_SRC_ALPHA,e.ONE,e.ONE_MINUS_SRC_ALPHA),this.gl=e,this.program=n,this.vao=a,this.quadVbo=o,this.instanceVbo=c,!0}cssSize(){if(typeof this._canvas.getBoundingClientRect=="function"){let t=this._canvas.getBoundingClientRect();if(t&&t.width>0&&t.height>0)return{left:t.left,top:t.top,width:t.width,height:t.height}}let e=this._canvas.clientWidth||this._canvas.width||1,i=this._canvas.clientHeight||this._canvas.height||1;return{left:0,top:0,width:e,height:i}}sizeCanvas(){let e=this.cssSize(),i=(typeof window<"u"?window.devicePixelRatio:0)||this._canvas.ownerDocument?.defaultView?.devicePixelRatio||1,t=Math.min(Math.max(1,i),8192/Math.max(1,e.width,e.height),Math.sqrt(16e6/Math.max(1,e.width*e.height))),r=Math.max(1,Math.round(e.width*t)),n=Math.max(1,Math.round(e.height*t));return this._canvas.width!==r&&(this._canvas.width=r),this._canvas.height!==n&&(this._canvas.height=n),{cssW:e.width,cssH:e.height,backingW:r,backingH:n,dpr:r/Math.max(1,e.width)}}screenToTile(e,i,t){let{left:r,top:n,width:a,height:o}=this.cssSize(),c=Math.max(1,t.zoom),l=e-r,d=i-n,u=t.x+(l-a*.5)/c,h=t.y-(d-o*.5)/c;return{x:Math.floor(u+.5)||0,y:Math.ceil(h-.5)||0}}tileToScreen(e,i,t){let{width:r,height:n}=this.cssSize(),a=Math.max(1,t.zoom),o=r*.5+(e-t.x-.5)*a,c=n*.5+(t.y-i-.5)*a;return{left:o,top:c,size:a}}invalidateAll(){this.minimapCache=null}deleteTextureForSource(e){let i=this.textures.get(e);i&&(this.textures.delete(e),this.gl&&!this.gl.isContextLost()&&this.gl.deleteTexture(i.tex))}getOrUploadTexture(e,i){let t=this.gl;if(!t||this.contextLost)return null;let r=this.textures.get(e);if(r){if(r.filterLinear!==i){t.activeTexture(t.TEXTURE0),t.bindTexture(t.TEXTURE_2D,r.tex);let n=i?t.LINEAR:t.NEAREST;t.texParameteri(t.TEXTURE_2D,t.TEXTURE_MIN_FILTER,n),t.texParameteri(t.TEXTURE_2D,t.TEXTURE_MAG_FILTER,n),r.filterLinear=i}}else{let n=t.createTexture();if(!n)return null;let a=as(e);t.activeTexture(t.TEXTURE0),t.bindTexture(t.TEXTURE_2D,n),t.pixelStorei(t.UNPACK_FLIP_Y_WEBGL,!1),t.pixelStorei(t.UNPACK_PREMULTIPLY_ALPHA_WEBGL,!1);let o=i?t.LINEAR:t.NEAREST;t.texParameteri(t.TEXTURE_2D,t.TEXTURE_MIN_FILTER,o),t.texParameteri(t.TEXTURE_2D,t.TEXTURE_MAG_FILTER,o),t.texParameteri(t.TEXTURE_2D,t.TEXTURE_WRAP_S,t.CLAMP_TO_EDGE),t.texParameteri(t.TEXTURE_2D,t.TEXTURE_WRAP_T,t.CLAMP_TO_EDGE),t.texImage2D(t.TEXTURE_2D,0,t.RGBA,t.RGBA,t.UNSIGNED_BYTE,e),r={tex:n,width:a.w,height:a.h,filterLinear:i},this.textures.set(e,r)}return r}flushGLBatch(){let e=this.gl;if(!(!e||this.instanceCount===0)){for(let i=0;i<Ot;i++)e.activeTexture(e.TEXTURE0+i),e.bindTexture(e.TEXTURE_2D,i<this.batchTextures.length?this.batchTextures[i]:this.whiteTex);e.bindBuffer(e.ARRAY_BUFFER,this.instanceVbo),e.bufferData(e.ARRAY_BUFFER,this.instanceData.byteLength,e.STREAM_DRAW),e.bufferSubData(e.ARRAY_BUFFER,0,this.instanceData.subarray(0,this.instanceCount*jt)),e.drawArraysInstanced(e.TRIANGLE_STRIP,0,4,this.instanceCount),this.instanceCount=0,this.batchTextures.length=0}}pushGLSolid(e,i,t,r,n,a,o){this.instanceCount>=er&&this.flushGLBatch();let c=this.instanceCount*jt,l=this.instanceData;l[c]=e,l[c+1]=i,l[c+2]=t,l[c+3]=r,l[c+4]=n,l[c+5]=a,l[c+6]=-1,l[c+7]=0,l[c+8]=0,l[c+9]=0,l[c+10]=1,l[c+11]=1,l[c+12]=o[0],l[c+13]=o[1],l[c+14]=o[2],l[c+15]=o[3],this.instanceCount++}pushGLSprite(e,i,t,r,n,a,o,c){let l=this.getOrUploadTexture(o.source,this.currentLinearFilter);if(!l)return;let d=this.batchTextures.indexOf(l.tex);d<0&&(this.batchTextures.length>=Ot&&this.flushGLBatch(),d=this.batchTextures.length,this.batchTextures.push(l.tex)),this.instanceCount>=er&&(this.flushGLBatch(),d=0,this.batchTextures.push(l.tex));let u=o.u0??o.sx/l.width,h=o.v0??o.sy/l.height,m=o.u1??(o.sx+o.sw)/l.width,v=o.v1??(o.sy+o.sh)/l.height;if(this.currentLinearFilter&&(o.sw<l.width||o.sh<l.height)){let x=Math.min(.5/l.width,(m-u)*.25),E=Math.min(.5/l.height,(v-h)*.25);u+=x,m-=x,h+=E,v-=E}let y=this.instanceCount*jt,w=this.instanceData;w[y]=e,w[y+1]=i,w[y+2]=t,w[y+3]=r,w[y+4]=n,w[y+5]=a,w[y+6]=d,w[y+7]=0,w[y+8]=u,w[y+9]=h,w[y+10]=m,w[y+11]=v,w[y+12]=c[0],w[y+13]=c[1],w[y+14]=c[2],w[y+15]=c[3],this.instanceCount++}resolveSmoothedSprites(e,i,t,r,n){let a=this._atlas.getIndex();if(!n.gagsConfig&&n.icon){let o=wn(e,i,t,r,a);if(o&&o.length>0){if(o.length===1){let c=o[0],l=this._atlas.hasSheetState(n.icon,c.state);if(l===!0)return[{sprite:this._atlas.getSprite({...n,state:c.state,dir:c.dir}),dx:c.dx??0,dy:c.dy??0}];if(l===!1){let d=is.exec(c.state);if(d){let u=Number(d[2]),h=u&15;if(h!==u){let m=`${d[1]}-${h}`;if(this._atlas.hasSheetState(n.icon,m)===!0)return[{sprite:this._atlas.getSprite({...n,state:m,dir:c.dir}),dx:c.dx??0,dy:c.dy??0}]}}}}else if(this._atlas.hasSheetState(n.icon,o[0].state)===!0)return o.map(l=>({sprite:this._atlas.getSprite({...n,state:l.state,dir:l.dir}),dx:l.dx??0,dy:l.dy??0}))}}return[{sprite:this._atlas.getSprite(n),dx:0,dy:0}]}getAreaLabelTexture(e){let i=this.areaLabels.get(e);if(i)return i;let t=this._canvas.ownerDocument;if(!t||typeof t.createElement!="function")return null;let r=t.createElement("canvas"),n=r.getContext("2d");if(!n)return null;let a=ss(e);n.font="600 11px ui-monospace, SFMono-Regular, Menlo, monospace";let o=Math.ceil(n.measureText(a).width),c=Math.min(220,Math.max(36,o+14)),l=18;r.width=c,r.height=l,n.fillStyle="rgba(8, 16, 28, 0.78)",n.fillRect(0,0,c,l),n.strokeStyle=tr(vt(e,.85)),n.lineWidth=1,n.strokeRect(.5,.5,c-1,l-1),n.font="600 11px ui-monospace, SFMono-Regular, Menlo, monospace",n.fillStyle="#eef6ff",n.textBaseline="middle",n.textAlign="center",n.fillText(a,c*.5,l*.5+.5,c-8);let d={canvas:r,width:c,height:l};return this.areaLabels.set(e,d),d}render(e,i){if(this.disposed||this.contextLost)return;e.consumeDirty&&e.consumeDirty();let{camera:t,filter:r}=i;if(!(t.zoom>0))return;let{cssW:n,cssH:a,backingW:o,backingH:c,dpr:l}=this.sizeCanvas(),d=Math.max(1,t.zoom),u=d*l,h=u/32,m=n/d*.5,v=a/d*.5,y=Math.max(1,Math.floor(t.x-m)-2),w=Math.min(e.width,Math.ceil(t.x+m)+2),x=Math.max(1,Math.floor(t.y-v)-2),E=Math.min(e.height,Math.ceil(t.y+v)+2),S=this._atlas.getIndex(),T=this.drawList;T.length=0;let L=(r.areaTint||r.areaLabels)&&r.visible.area,M=L?new Map:null,k=r.areaLabels&&r.visible.area&&t.zoom>=10?new Map:null;for(let _=x;_<=E;_++)for(let O=y;O<=w;O++){let I=e.getStack(O,_);if(!(!I||I.length===0))for(let F=0;F<I.length;F++){let q=I[F],U=tt(S,q.path),Y=je(q,U);if(Y==="area"){if(L&&Oe(q,r,U)){let le=(_-1)*e.width+(O-1);if(M.set(le,q.path),k&&!rr(q.path)){let fe=k.get(q.path);fe||(fe={sx:0,sy:0,count:0},k.set(q.path,fe)),fe.sx+=O,fe.sy+=_,fe.count++}}continue}if(!Oe(q,r,U))continue;let Z=this._atlas.resolveVisual(q);if(Z){if(Z.color[3]<=.002)continue;let le=this.resolveSmoothedSprites(e,O,_,q,Z),fe=!1;for(let D=0;D<le.length;D++){let ee=le[D];ee.sprite&&(fe=!0,T.push({plane:Z.plane,layer:Z.layer,y:_,stackIndex:F,x:O,widthPx:ee.sprite.width,heightPx:ee.sprite.height,pixelOffX:Z.pixelX+ee.dx,pixelOffY:Z.pixelY+ee.dy,sprite:ee.sprite,color:Z.color}))}if(!fe){let D=ir(Y);T.push({plane:Z.plane,layer:Z.layer,y:_,stackIndex:F,x:O,widthPx:D.w,heightPx:D.h,pixelOffX:D.ox,pixelOffY:D.oy,color:vi(Y,q.path)})}}else{let le=ir(Y);T.push({plane:U?.plane??0,layer:U?.layer??kn(Y),y:_,stackIndex:F,x:O,widthPx:le.w,heightPx:le.h,pixelOffX:le.ox,pixelOffY:le.oy,color:vi(Y,q.path)})}}}T.sort((_,O)=>_.plane-O.plane||_.layer-O.layer||O.y-_.y||_.stackIndex-O.stackIndex);let B={source:e,opts:i,minX:y,maxX:w,minY:x,maxY:E,tilePx:u,iconScale:h,dpr:l,backingW:o,backingH:c,areaGrid:M,areaCentroids:k};this.backend==="webgl2"&&this.gl&&this.program&&this.vao?this.renderWebGL2(T,B):this.ctx2d&&this.renderCanvas2D(T,B)}renderWebGL2(e,i){let t=this.gl,{opts:r,tilePx:n,iconScale:a,backingW:o,backingH:c}=i,{camera:l}=r;t.viewport(0,0,o,c),r.lightTheme?t.clearColor(.84,.88,.93,1):t.clearColor(.03,.06,.11,1),t.clear(t.COLOR_BUFFER_BIT),t.useProgram(this.program),t.bindVertexArray(this.vao),t.uniform4f(this.uCamera,l.x,l.y,n,a),t.uniform2f(this.uViewport,o,c),this.currentLinearFilter=l.zoom<12,this.instanceCount=0,this.batchTextures.length=0;for(let d=0;d<e.length;d++){let u=e[d];u.sprite?this.pushGLSprite(u.x,u.y,u.widthPx,u.heightPx,u.pixelOffX,u.pixelOffY,u.sprite,u.color):this.pushGLSolid(u.x,u.y,u.widthPx,u.heightPx,u.pixelOffX,u.pixelOffY,u.color)}this.emitOverlays(i,{solid:(d,u,h,m,v,y,w)=>this.pushGLSolid(d,u,h,m,v,y,w),sprite:(d,u,h,m,v,y,w,x)=>this.pushGLSprite(d,u,h,m,v,y,w,x)}),this.flushGLBatch(),t.bindVertexArray(null)}drawTintedCanvas2D(e,i,t,r,n,a,o){let[c,l,d,u]=t;if(u<=.002)return;let h=e.globalAlpha;if(e.globalAlpha=u,c>=.996&&l>=.996&&d>=.996){e.drawImage(i.source,i.sx,i.sy,i.sw,i.sh,r,n,a,o),e.globalAlpha=h;return}if(!this.tintCanvas){let x=this._canvas.ownerDocument;x&&typeof x.createElement=="function"&&(this.tintCanvas=x.createElement("canvas"))}let m=this.tintCanvas,v=m?.getContext("2d");if(!m||!v){e.drawImage(i.source,i.sx,i.sy,i.sw,i.sh,r,n,a,o),e.globalAlpha=h;return}let y=Math.max(1,Math.round(i.sw)),w=Math.max(1,Math.round(i.sh));m.width!==y&&(m.width=y),m.height!==w&&(m.height=w),v.globalCompositeOperation="source-over",v.clearRect(0,0,y,w),v.drawImage(i.source,i.sx,i.sy,i.sw,i.sh,0,0,y,w),v.globalCompositeOperation="multiply",v.fillStyle=tr([c,l,d,1]),v.fillRect(0,0,y,w),v.globalCompositeOperation="destination-in",v.drawImage(i.source,i.sx,i.sy,i.sw,i.sh,0,0,y,w),v.globalCompositeOperation="source-over",e.drawImage(m,0,0,y,w,r,n,a,o),e.globalAlpha=h}renderCanvas2D(e,i){let t=this.ctx2d,{opts:r,tilePx:n,iconScale:a,backingW:o,backingH:c}=i,{camera:l}=r;t.save(),t.imageSmoothingEnabled=l.zoom<12,t.fillStyle=r.lightTheme?"#d6e0ed":"#08101c",t.fillRect(0,0,o,c);let d=(h,m,v,y,w,x,E)=>{if(E[3]<=.002)return;let S=o*.5+(h-l.x-.5)*n,T=c*.5+(l.y-m+.5)*n,L=v*a,M=y*a,k=S+w*a,B=T-x*a-M;t.fillStyle=tr(E),t.fillRect(k,B,L,M)},u=(h,m,v,y,w,x,E,S)=>{let T=o*.5+(h-l.x-.5)*n,L=c*.5+(l.y-m+.5)*n,M=v*a,k=y*a,B=T+w*a,_=L-x*a-k;this.drawTintedCanvas2D(t,E,S,B,_,M,k)};for(let h=0;h<e.length;h++){let m=e[h];m.sprite?u(m.x,m.y,m.widthPx,m.heightPx,m.pixelOffX,m.pixelOffY,m.sprite,m.color):d(m.x,m.y,m.widthPx,m.heightPx,m.pixelOffX,m.pixelOffY,m.color)}this.emitOverlays(i,{solid:d,sprite:u}),t.restore()}emitOverlays(e,i){let{source:t,opts:r,minX:n,maxX:a,minY:o,maxY:c,iconScale:l,dpr:d,areaGrid:u,areaCentroids:h}=e,{camera:m,filter:v}=r,y=d/Math.max(.01,l),w=1/Math.max(.01,l),x=(S,T,L,M,k,B)=>{let _=L*32,O=M*32,I=k;i.solid(S,T,_,I,0,0,B),i.solid(S,T,_,I,0,O-I,B),i.solid(S,T,I,O,0,0,B),i.solid(S,T,I,O,_-I,0,B)},E=(S,T,L,M,k,B,_)=>{let O=L*32,I=M*32,F=k,q=B*2;for(let U=0;U<O;U+=q){let Y=Math.min(B,O-U);i.solid(S,T,Y,F,U,0,_),i.solid(S,T,Y,F,U,I-F,_)}for(let U=0;U<I;U+=q){let Y=Math.min(B,I-U);i.solid(S,T,F,Y,0,U,_),i.solid(S,T,F,Y,O-F,U,_)}};if(v.areaTint&&u&&u.size>0){let S=Math.max(1.5*y,1.5);for(let[T,L]of u){let M=T%t.width+1,k=Math.floor(T/t.width)+1,B=rr(L);if(i.solid(M,k,32,32,0,0,vt(L,B?.08:.26)),!B){let _=vt(L,.85),O=k<t.height&&u.get(T+t.width)===L,I=k>1&&u.get(T-t.width)===L,F=M<t.width&&u.get(T+1)===L,q=M>1&&u.get(T-1)===L;O||i.solid(M,k,32,S,0,32-S,_),I||i.solid(M,k,32,S,0,0,_),F||i.solid(M,k,S,32,32-S,0,_),q||i.solid(M,k,S,32,0,0,_)}}}if(r.grid&&m.zoom>=8&&n<=a&&o<=c){let S=r.lightTheme?[.12,.18,.28,.18]:[.62,.9,1,.16],T=w,L=(a-n+1)*32,M=(c-o+1)*32;for(let k=n;k<=a+1;k++)i.solid(k,o,T,M,0,0,S);for(let k=o;k<=c+1;k++)i.solid(n,k,L,T,0,0,S)}if(t.width>0&&t.height>0&&x(1,1,t.width,t.height,Math.max(1.5*y,1),[.36,.74,.94,.56]),t.diffTiles&&t.diffTiles.size>0){let S=Math.max(1.5*y,1.5);for(let T of t.diffTiles){let L=T%t.width+1,M=Math.floor(T/t.width)+1;L<n||L>a||M<o||M>c||(i.solid(L,M,32,32,0,0,[.14,.88,.78,.26]),x(L,M,1,1,S,[.32,.98,.88,.88]))}}if(t.searchHighlights&&t.searchHighlights.size>0){let S=Math.max(2*y,2);for(let T of t.searchHighlights){let L=T%t.width+1,M=Math.floor(T/t.width)+1;L<n||L>a||M<o||M>c||(i.solid(L,M,32,32,0,0,[.96,.28,.86,.28]),x(L,M,1,1,S,[1,.84,.24,.96]))}}if(t.lintHighlights&&t.lintHighlights.size>0){let S=Math.max(1.5*y,1.5);for(let[T,L]of t.lintHighlights){let M=T%t.width+1,k=Math.floor(T/t.width)+1;if(M<n||M>a||k<o||k>c)continue;let B=ls(L);i.solid(M,k,32,32,0,0,[B[0],B[1],B[2],.2]),x(M,k,1,1,S,B),i.solid(M,k,9,9,22,22,[.04,.07,.12,.9]),i.solid(M,k,7,7,23,23,B)}}if(h&&h.size>0)for(let[S,T]of h){if(T.count===0)continue;let L=this.getAreaLabelTexture(S);if(!L)continue;let M=T.sx/T.count,k=T.sy/T.count,B=L.width*y,_=L.height*y,O={source:L.canvas,sx:0,sy:0,sw:L.width,sh:L.height,width:L.width,height:L.height,u0:0,v0:0,u1:1,v1:1};i.sprite(M,k,B,_,16-B*.5,16-_*.5,O,[1,1,1,.96])}if(r.ghost&&r.ghost.points.length>0&&this.emitGhostPreview(r.ghost,e,i,x),r.selection&&r.selection.width>0&&r.selection.height>0){let S=r.selection;i.solid(S.x,S.y,S.width*32,S.height*32,0,0,[.34,.8,1,.14]);let T=Math.max(3*y,2.5),L=Math.max(1.5*y,1.5);x(S.x,S.y,S.width,S.height,T,[.03,.08,.14,.85]),E(S.x,S.y,S.width,S.height,L,Math.max(6*y,4),[.46,.94,1,.98])}if(r.hover){let S=r.hover;if(S.x>=n&&S.x<=a&&S.y>=o&&S.y<=c){let T=os(S.color),L=Math.max(3*y,2.5),M=Math.max(1.5*y,1.5);x(S.x,S.y,1,1,L,[.03,.08,.14,.85]),x(S.x,S.y,1,1,M,T);let k=Math.max(4*y,4);i.solid(S.x,S.y,k,k,-k*.25,-k*.25,T),i.solid(S.x,S.y,k,k,32-k*.75,-k*.25,T),i.solid(S.x,S.y,k,k,-k*.25,32-k*.75,T),i.solid(S.x,S.y,k,k,32-k*.75,32-k*.75,T)}}t.player&&this.emitPlayerMarker(t.player,i)}emitGhostPreview(e,i,t,r){let{minX:n,maxX:a,minY:o,maxY:c,iconScale:l,dpr:d}=i,u=d/Math.max(.01,l),h=Math.max(1.5*u,1.5),m=e.valid?[.58,1,.72,.72]:[1,.44,.46,.72],v=e.valid?[.24,.94,.56,.2]:[.96,.24,.3,.26],y=e.valid?[.4,1,.66,.94]:[1,.44,.48,.96],w=(x,E,S)=>{if(x<n||x>a||E<o||E>c)return;let T=[];for(let L=0;L<S.length;L++){let M=S[L];if(M.kind==="area")continue;let k=this._atlas.resolveVisual(M);if(k){let I=this._atlas.getSprite(k);if(I){T.push({plane:k.plane,layer:k.layer,y:E,stackIndex:L,x,widthPx:I.width,heightPx:I.height,pixelOffX:k.pixelX,pixelOffY:k.pixelY,sprite:I,color:[k.color[0]*m[0],k.color[1]*m[1],k.color[2]*m[2],k.color[3]*m[3]]});continue}}let B=je(M),_=ir(B),O=vi(B,M.path);T.push({plane:0,layer:kn(B),y:E,stackIndex:L,x,widthPx:_.w,heightPx:_.h,pixelOffX:_.ox,pixelOffY:_.oy,color:[O[0]*m[0],O[1]*m[1],O[2]*m[2],.65]})}T.sort((L,M)=>L.plane-M.plane||L.layer-M.layer||L.stackIndex-M.stackIndex);for(let L=0;L<T.length;L++){let M=T[L];M.sprite?t.sprite(M.x,M.y,M.widthPx,M.heightPx,M.pixelOffX,M.pixelOffY,M.sprite,M.color):t.solid(M.x,M.y,M.widthPx,M.heightPx,M.pixelOffX,M.pixelOffY,M.color)}};if(e.block&&e.block.width>0&&e.block.height>0){let{width:x,height:E,tiles:S}=e.block;for(let T of e.points){for(let L=0;L<E;L++)for(let M=0;M<x;M++){let k=S[L*x+M],B=T.x+M,_=T.y+L;B<n||B>a||_<o||_>c||(k&&k.length>0&&w(B,_,k),t.solid(B,_,32,32,0,0,v))}r(T.x,T.y,x,E,h*1.4,y)}return}for(let x of e.points)if(!(x.x<n||x.x>a||x.y<o||x.y>c)){if(e.mode==="erase"){t.solid(x.x,x.y,32,32,0,0,[.95,.24,.34,.34]);for(let E=0;E<6;E++){let S=6+E*3.2;t.solid(x.x,x.y,4,4,S,S,[1,.78,.74,.92]),t.solid(x.x,x.y,4,4,28-S,S,[1,.78,.74,.92])}r(x.x,x.y,1,1,h,[1,.45,.52,.95]);continue}e.prefabs&&e.prefabs.length>0&&w(x.x,x.y,e.prefabs),t.solid(x.x,x.y,32,32,0,0,v),r(x.x,x.y,1,1,h,y)}}emitPlayerMarker(e,i){let{x:t,y:r,dir:n}=e;i.solid(t,r,18,18,7,7,[.03,.09,.16,.92]),i.solid(t,r,12,12,10,10,[.24,.95,.88,.98]),i.solid(t,r,6,6,13,13,[1,.9,.42,1]);let a=0,o=0;n&1&&(o+=1),n&2&&(o-=1),n&4&&(a+=1),n&8&&(a-=1),a===0&&o===0&&(o=-1),i.solid(t,r,8,8,12+a*10,12+o*10,[.03,.09,.16,.95]),i.solid(t,r,6,6,13+a*10,13+o*10,[1,.86,.3,1])}renderMinimap(e,i,t,r,n){if(this.disposed||i.width<=0||i.height<=0)return;let a=e.getContext("2d");if(!a)return;let o=e.width||e.clientWidth||180,c=e.height||e.clientHeight||180;if(e.width!==o&&(e.width=o),e.height!==c&&(e.height=c),!this.minimapCache||this.minimapCache.width!==i.width||this.minimapCache.height!==i.height||this.minimapCache.z!==i.z||this.minimapCache.revision!==i.revision){let M=e.ownerDocument??this._canvas.ownerDocument,k=this.minimapCache?.canvas;if(!k&&M&&typeof M.createElement=="function"&&(k=M.createElement("canvas")),k){k.width=i.width,k.height=i.height;let B=k.getContext("2d");if(B&&typeof B.createImageData=="function"){let _=B.createImageData(i.width,i.height),O=_.data;for(let I=1;I<=i.height;I++){let q=(i.height-I)*i.width;for(let U=1;U<=i.width;U++){let Y=Sn(i.getStack(U,I)),Z=(q+(U-1))*4;O[Z]=Y[0],O[Z+1]=Y[1],O[Z+2]=Y[2],O[Z+3]=Y[3]}}B.putImageData(_,0,0),this.minimapCache={canvas:k,width:i.width,height:i.height,z:i.z,revision:i.revision}}}}a.save(),a.fillStyle="#050b14",a.fillRect(0,0,o,c);let d=Math.min(o/i.width,c/i.height),u=i.width*d,h=i.height*d,m=(o-u)*.5,v=(c-h)*.5;if(a.imageSmoothingEnabled=!1,this.minimapCache)a.drawImage(this.minimapCache.canvas,m,v,u,h);else for(let M=1;M<=i.height;M++){let k=i.height-M;for(let B=1;B<=i.width;B++){let _=Sn(i.getStack(B,M));a.fillStyle=`rgb(${_[0]},${_[1]},${_[2]})`,a.fillRect(m+(B-1)*d,v+k*d,Math.ceil(d),Math.ceil(d))}}if(a.strokeStyle="rgba(110, 199, 232, 0.35)",a.lineWidth=1,a.strokeRect(m+.5,v+.5,u-1,h-1),i.player){let M=m+(i.player.x-.5)*d,k=v+(i.height-i.player.y+.5)*d;a.fillStyle="#ffe066",a.fillRect(M-2,k-2,4,4)}let y=Math.max(1,t.zoom),w=Math.max(1,r/y),x=Math.max(1,n/y),E=m+(t.x-.5-w*.5)*d,S=v+(i.height-t.y+.5-x*.5)*d,T=w*d,L=x*d;a.fillStyle="rgba(92, 242, 255, 0.14)",a.fillRect(E,S,T,L),a.strokeStyle="#5cf2ff",a.lineWidth=1.5,a.strokeRect(E,S,T,L),a.restore()}dispose(){if(this.disposed)return;this.disposed=!0,this.unsubscribeEvict&&(this.unsubscribeEvict(),this.unsubscribeEvict=void 0),this.onContextLostBound&&typeof this._canvas.removeEventListener=="function"&&this._canvas.removeEventListener("webglcontextlost",this.onContextLostBound),this.onContextRestoredBound&&typeof this._canvas.removeEventListener=="function"&&this._canvas.removeEventListener("webglcontextrestored",this.onContextRestoredBound);let e=this.gl;if(e&&!e.isContextLost()){for(let i of this.textures.values())e.deleteTexture(i.tex);this.whiteTex&&e.deleteTexture(this.whiteTex),this.quadVbo&&e.deleteBuffer(this.quadVbo),this.instanceVbo&&e.deleteBuffer(this.instanceVbo),this.vao&&e.deleteVertexArray(this.vao),this.program&&e.deleteProgram(this.program)}this.textures.clear(),this.batchTextures.length=0,this.drawList.length=0,this.areaLabels.clear(),this.minimapCache=null,this.tintCanvas=null,this.gl=null,this.ctx2d=null,this.program=null,this.vao=null,this.quadVbo=null,this.instanceVbo=null,this.whiteTex=null}};var cs=`station|曙光站|Dawn Station|曙光站|暁ステーション|새벽 기지|Станция «Заря»|Estación Aurora
untitled|新地图|New map|新地圖|新しいマップ|새 지도|Новая карта|Mapa nuevo
projectIcons|项目图标|Project icons|專案圖示|プロジェクトのアイコン|프로젝트 아이콘|Значки проекта|Iconos del proyecto
iconDetails|未显示的图标|Missing previews|未顯示的圖示|表示できないアイコン|표시되지 않은 아이콘|Недоступные значки|Imágenes no disponibles
iconReadError|无法读取图集|Could not read sheet|無法讀取圖集|シートを読めません|시트를 읽을 수 없음|Лист не читается|No se puede leer la hoja
iconShape|图格规格不支持|Unsupported sheet layout|不支援的圖格規格|非対応の画像形式|지원하지 않는 시트 규격|Формат не поддерживается|Formato incompatible
iconStateMiss|状态缺失或为空|Missing or empty state|狀態缺少或空白|状態なし、または空白|상태가 없거나 비어 있음|Нет состояния или оно пустое|Estado vacío o ausente
limitHelp|请缩小可见范围，再重新载入图像。|Zoom in, then reload the images.|請縮小可見範圍，再重新載入圖像。|拡大して画像を再読込してください。|확대 후 이미지를 다시 불러오세요.|Приблизьте карту и перезагрузите изображения.|Acerca el mapa y vuelve a cargar las imágenes.
catalog|类型库|Type browser|類型庫|タイプ一覧|유형 탐색기|Каталог типов|Catálogo de tipos
allTypes|全部类型|All types|全部類型|すべて|전체|Все типы|Todos
localTypes|当前区域|In this region|目前區域|この範囲|현재 구역|В этом участке|Zona actual
recent|最近选择|Recently picked|最近選取|最近の選択|최근 선택|Недавние|Recientes
catalogHint|按类型路径搜索|Search by type path|按類型路徑搜尋|パスで検索|경로로 검색|Поиск по пути|Buscar por ruta
catalogFilter|筛选|Filter|篩選|絞り込み|필터|Фильтр|Filtrar
catalogNote|点选类型作为笔刷。需要保留原格变量时，在图上按 P 整格取样。|Pick a type for the brush. Use P on the map to copy a tile with its variables.|點選類型作為筆刷。要保留原格變數，請在圖上按 P 複製整格。|選んだタイプをブラシに設定。変数も含める場合はマップ上で P を押してください。|유형을 선택해 브러시에 적용하세요. 변수까지 복사하려면 지도에서 P를 누르세요.|Выберите тип для кисти. Клавиша P на карте копирует клетку вместе с переменными.|Elige un tipo para pintar. Pulsa P en el mapa para copiar la casilla con sus variables.
catalogPrev|上一页|Previous|上一頁|前へ|이전|Назад|Anterior
catalogNext|下一页|Next|下一頁|次へ|다음|Далее|Siguiente
noMatchingTypes|没有匹配的类型|No matching types|沒有符合的類型|該当なし|일치하는 유형 없음|Нет совпадений|Sin coincidencias
iconGuide|在可信的工程副本里运行下方命令。把 game.dme 改成实际文件名。用对应工程根目录启动 Studio，再选择生成的索引。|Run this command in a trusted copy, replacing game.dme with your project. Open Studio at the project root and select the resulting index.|在可信的專案副本執行下方指令，將 game.dme 換成實際檔名。在專案根目錄啟動 Studio，再選取產生的索引。|信頼できるプロジェクトのコピーで game.dme を実際のファイル名に替えて実行してください。プロジェクトのルートで Studio を開き、作成した索引を選びます。|신뢰하는 프로젝트 복사본에서 game.dme를 실제 파일명으로 바꿔 실행하세요. 프로젝트 루트에서 Studio를 열고 생성된 색인을 선택하세요.|Выполните команду в проверенной копии проекта, заменив game.dme своим файлом. Откройте Studio в корне проекта и выберите полученный индекс.|Ejecuta el comando en una copia de confianza y sustituye game.dme por tu archivo. Abre Studio en la raíz del proyecto y selecciona el índice generado.
indexFile|图标索引 · JSON|Icon index · JSON|圖示索引 · JSON|アイコン索引 · JSON|아이콘 색인 · JSON|Индекс значков · JSON|Índice de iconos · JSON
iconBoundary|只预览方形 DMI 的静态首帧。缺失的图标和试玩中的互动开关使用内置图块。索引仅在本次编辑中有效，不改变碰撞或导出内容。|Preview the first static frame of square DMI sprites. Missing images and interactive controls during play use built-in tiles. The index only lasts for this editor session and does not affect collisions or exports.|只預覽方形 DMI 的靜態首格。缺失的圖示及試玩中的互動開關使用內建圖塊。索引只在本次編輯生效，不改變碰撞或匯出。|正方形 DMI の静止画の先頭フレームを表示します。画像がない場合と試遊中のスイッチには標準のタイルを使います。この編集画面だけの設定で、衝突判定や出力は変わりません。|정사각형 DMI의 첫 정지 프레임을 표시합니다. 이미지가 없거나 플레이 중 조작하는 스위치에는 기본 타일을 씁니다. 이 편집 화면에서만 적용되며 충돌과 내보내기는 바뀌지 않습니다.|Показан первый статичный кадр квадратного DMI. Для отсутствующих значков и переключателей во время игры используются стандартные плитки. Индекс действует только в этом сеансе и не меняет столкновения и экспорт.|Se muestra el primer fotograma estático de cada DMI cuadrado. Los iconos ausentes y los controles interactivos durante la prueba usan los gráficos incluidos. El índice solo dura esta sesión y no altera colisiones ni exportaciones.
iconTypes|类型|Types|類型|型|유형|Типы|Tipos
missingIcons|不可用|Unavailable|無法使用|利用不可|사용 불가|Недоступно|No disponibles
iconLimit|已达预览上限|Preview limit reached|已達預覽上限|プレビュー上限|미리 보기 한도 도달|Достигнут лимит|Límite de vista previa
reloadIcons|重新载入图像|Reload images|重新載入影像|画像を再読込|이미지 다시 불러오기|Обновить изображения|Recargar imágenes
clearIcons|移除索引|Remove index|移除索引|索引を解除|색인 제거|Убрать индекс|Quitar índice
badIcons|无法读取索引。请选择由 atelier-index 生成的 JSON 文件，最大 16 MiB。|Cannot read index. Choose a JSON file from atelier-index up to 16 MiB.|無法讀取索引。請選取由 atelier-index 產生的 JSON 檔，最大 16 MiB。|索引を読み取れません。atelier-index で作成した 16 MiB 以下の JSON を選択してください。|색인을 읽을 수 없습니다. atelier-index로 만든 16 MiB 이하 JSON을 선택하세요.|Не удалось прочесть индекс. Выберите JSON от atelier-index размером до 16 МиБ.|No se pudo leer el índice. Elige un JSON de atelier-index de hasta 16 MiB.
demoStation|载入示例站|Load example|載入範例站|サンプルを開く|예제 열기|Пример|Abrir ejemplo
new|新建|New|新增|新規|새로 만들기|Создать|Nuevo
displayMode|显示图层|Display layers|顯示圖層|表示レイヤー|표시 레이어|Слои карты|Capas visibles
structureView|建筑视图|Structure|建築檢視|建物|건축|Постройки|Edificios
allView|全部图层|All layers|全部圖層|全レイヤー|모든 레이어|Все слои|Todas las capas
terrainView|仅地形|Terrain only|僅地形|地形のみ|지형만|Только рельеф|Solo terreno
serviceView|管线与电缆|Pipes and cables|管線與電纜|配管と配線|배관 및 전선|Трубы и кабели|Tuberías y cables
areaView|区域分色|Area colors|區域分色|エリア別|구역 색상|Цвета зон|Zonas
routeView|通行情况|Passability|通行情況|通行可否|통행 가능 여부|Проходимость|Paso libre
displayHelp|建筑视图用金色角标标记未知物件。管线视图中蓝色是管道，橙色是电缆。通行视图中绿色可走，红色受阻。|Gold marks unknown objects. Blue marks pipes, orange marks cables. Green is walkable, red is blocked.|金色標記未知物件。藍色代表管道，橙色代表電纜。綠色可通行，紅色受阻。|金色は未分類、青は配管、橙は配線。緑は通行可、赤は不可。|금색은 미분류, 파랑은 배관, 주황은 케이블입니다. 초록은 통행 가능, 빨강은 차단입니다.|Золотой — неизвестный объект. Голубой — трубы, оранжевый — кабели. Зелёный — проход, красный — преграда.|Dorado indica objetos desconocidos. Azul para tuberías, naranja para cables. Verde para paso libre y rojo para obstáculos.
chooseRegion|点击地图选择区域，方向键微调，回车还原推荐区域|Click to center, use arrows to adjust and Enter to reset|點地圖選區，方向鍵微調，按 Enter 還原建議區域|地図をクリックして選択、矢印で調整、Enter で推奨範囲に戻す|클릭으로 영역 선택, 화살표로 조정, Enter로 추천 영역 복원|Выберите участок мышью, сдвигайте стрелками, Enter для сброса|Pulsa para centrar, usa las flechas para ajustar y Enter para restablecer
openMap|打开地图|Open map|開啟地圖|マップを開く|지도 열기|Открыть карту|Abrir mapa
mapFile|工作区地图|Workspace map|工作區地圖|マップ|작업 공간 지도|Карта проекта|Mapa del proyecto
capture|框选复制|Copy region|框選複製|範囲コピー|영역 복사|Копировать область|Copiar zona
paste|放置选区|Place region|放置選區|範囲を配置|영역 배치|Вставить область|Colocar zona
recentBlocks|最近复制|Recent copies|最近複製|最近のコピー|최근 복사|Фрагменты|Copias recientes
blockHint|拖动框选要复制的区域 · 仅复制蓝图，不复制角色或试玩状态|Drag to copy a rectangle of the plan. Actors and playtest state are excluded.|拖曳框選複製藍圖，不含角色或試玩狀態|範囲をドラッグして設計図だけをコピー|드래그하여 설계 영역만 복사|Выделите часть чертежа. Игроки и состояние игры не копируются|Arrastra para copiar el plano sin jugadores ni estado de prueba
pasteHint|左上角对齐 · R 旋转 · V 再用 · Esc 退出|Top left · R rotate · V reuse · Esc exit|左上角對齊 · R 旋轉 · V 再用 · Esc 離開|左上基準 · R 回転 · V 再利用 · Esc 終了|왼쪽 위 기준 · R 회전 · V 재사용 · Esc 종료|От левого верхнего угла · R поворот · V повторить · Esc выйти|Esquina superior izquierda · R girar · V repetir · Esc salir
blockBounds|选区超出边界或覆盖空洞，未放置|Region crosses a boundary or hole. Nothing placed|選區超出邊界或覆蓋空洞，未放置|範囲外または空白のため配置できません|범위 밖이나 빈 영역에는 배치할 수 없습니다|За краем или над пустотой. Ничего не вставлено|La zona cruza un borde o hueco. No se colocó nada
compare|对照改动|Compare edits|對照改動|変更を比較|변경 비교|Сравнить правки|Comparar cambios
compareBefore|原始布局|Original layout|原始配置|元の配置|원래 배치|Исходная карта|Plano original
compareAfter|当前布局|Current layout|目前配置|現在の配置|현재 배치|Текущая карта|Plano actual
changeCount|改动格数|Changed tiles|改動格數|変更マス数|변경된 칸|Изменено клеток|Casillas modificadas
noEdits|当前区域与原始布局一致。|This region matches its original layout.|目前區域與原始配置一致。|この範囲は元の配置と同じです。|이 구역은 원래 배치와 같습니다.|В этой области нет изменений.|Esta región coincide con el plano original.
compareHelp|青色标出改动，金色标出选中格。点按地图或用左右键切换。仅对照布局，不含试玩状态。|Teal marks edits and gold marks the selection. Tap a map or use ← →. Playtest state is excluded.|青色標出改動，金色標出選取格。點按地圖或用左右鍵切換。不含試玩狀態。|青緑は変更、金は選択中。マップをタップするか左右キーで選択します。テストプレイの状態は含みません。|청록색은 변경, 금색은 선택입니다. 지도를 누르거나 좌우 키로 이동하세요. 플레이 테스트 상태는 제외됩니다.|Бирюзовый цвет отмечает правки, золотой — выбор. Нажмите на карту или используйте ← →. Состояние теста не учитывается.|El turquesa marca cambios y el dorado la selección. Toca el mapa o usa ← →. Se excluye el estado de la prueba.
changePrev|上一处改动|Previous edit|上一處改動|前の変更|이전 변경|Предыдущая правка|Cambio anterior
changeNext|下一处改动|Next edit|下一處改動|次の変更|다음 변경|Следующая правка|Cambio siguiente
changeZoom|放大选中格|Zoom to tile|放大選取格|選択を拡大|선택 확대|Увеличить|Ampliar casilla
otherLayer|其他图层|Other layers|其他圖層|その他のレイヤー|다른 레이어|Другие слои|Otras capas
comparePng|保存对照图|Save comparison|儲存對照圖|比較画像を保存|비교 이미지 저장|Сохранить сравнение|Guardar comparación
checkMap|检查地图|Check map|檢查地圖|マップ検査|지도 점검|Проверить карту|Revisar mapa
checkNote|仅检查当前区域的初始布局。按四向步行，假设可操作的门能打开。|Checks the initial region on foot in four directions, assuming usable doors can open.|僅檢查目前區域的初始配置。以四向行走，假設可操作的門能開啟。|初期配置の範囲内で、操作可能な扉を開けて四方向に歩けるかを調べます。|초기 영역에서 조작 가능한 문을 열고 네 방향으로 걸어갈 수 있는지 확인합니다.|Проверка исходной области по четырём направлениям с открытием доступных дверей.|Se comprueba la zona inicial en cuatro direcciones abriendo las puertas accesibles.
reachable|从出生点可达|Reachable from spawn|從出生點可達|開始位置から到達可能|시작 지점에서 도달 가능|Доступно от старта|Accesible desde el inicio
noIssues|未发现通行或交互问题|No movement or interaction issues found|未發現通行或互動問題|移動や操作の問題なし|이동 및 상호 작용 문제 없음|Нет проблем с движением и взаимодействием|Sin problemas de movimiento o interacción
spawnFallback|缺少可用出生点，试玩将从首个空位开始|No usable spawn. Preview starts at the first free tile|缺少可用出生點，試玩將從首個空位開始|開始点がなく最初の空きマスから開始|유효한 시작 지점이 없어 첫 빈 칸에서 시작|Нет доступной точки старта. Выбрана первая свободная клетка|Sin inicio disponible. Se usará la primera casilla libre
spawnBlocked|出生点被挡住|Blocked spawn|出生點被擋住|開始地点が塞がれています|시작 지점이 막힘|Старт заблокирован|Inicio bloqueado
spawnMultiple|有多个出生点，试玩使用首个空位|Multiple spawns. Preview uses the first free one|有多個出生點，試玩使用首個空位|複数の開始点のうち最初の空き地点を使用|첫 번째 빈 시작 지점 사용|Несколько точек старта. Выбрана первая доступная|Varios inicios. Se usará el primero libre
coveredControl|有设施重叠，试玩仅操作最上层|Stacked controls. Only the top one can be used|設施重疊，試玩僅操作最上層|設備が重なり、一番上のみ操作可能|겹친 장치 중 맨 위만 조작 가능|Доступно только верхнее из наложенных устройств|Solo se activa el dispositivo superior de la pila
isolatedTile|步行不可达的地格|Unreachable tiles|步行無法到達的地格|歩いて行けないマス|도달할 수 없는 칸|Недоступные клетки|Casillas inaccesibles
isolatedControl|无法靠近操作的设施|Controls out of reach|無法靠近操作的設施|手が届かない設備|접근할 수 없는 장치|Недоступные устройства|Dispositivos fuera de alcance
customFixtures|自定义物件的行为需在目标游戏中验证|Check custom behavior in the target game|自訂物件行為需在目標遊戲驗證|独自オブジェクトの動作はゲーム内で確認|사용자 지정 동작은 게임에서 확인하세요|Проверьте поведение объектов в игре|Verifica el comportamiento en el juego
locate|定位|Locate|定位|移動|위치|Перейти|Localizar
export|导出|Export|匯出|書き出す|내보내기|Экспорт|Exportar
mapCopy|另存 DMM 副本|Download DMM copy|另存 DMM 副本|DMM のコピー|DMM 사본|Копия DMM|Copia DMM
playPack|下载可玩工程|Download playable project|下載可玩專案|ゲームを書き出す|플레이용 프로젝트|Игровой проект|Proyecto jugable
gameWelcome|用 WASD 移动。走近气闸、终端或灯具后点击它，或输入 use 操作面前的设施。|Move with WASD. Click a nearby door, console or lamp, or type use to interact straight ahead.|用 WASD 移動。靠近氣閘、終端或燈具後點擊，或輸入 use 操作面前的設施。|WASD で移動。近くのドア、端末、照明をクリックするか、use で正面の設備を操作できます。|WASD로 이동하세요. 근처의 문, 단말기, 조명을 클릭하거나 use를 입력해 앞의 시설을 조작하세요.|Движение — WASD. Нажмите на дверь, пульт или лампу рядом. Команда use активирует объект перед вами.|Muévete con WASD. Haz clic en una puerta, consola o luz cercana. Escribe use para interactuar con lo que tienes delante.
gameBuilder|建造员|Builder|建造員|建築担当|건축가|Строитель|Constructor
gameWorld|工坊试玩|Workshop playtest|工坊試玩|工房テスト|작업실 테스트|Испытание карты|Prueba del taller
samplePack|独立 ZIP 只包含所选区域、内置规则和原创图块。不会包含原服脚本。|The ZIP contains this region with built-in rules and original tiles. Server scripts are excluded.|ZIP 只含選取區域、內建規則和原創圖塊，不含原服腳本。|ZIP にはこの範囲と内蔵ルール、専用タイルが入ります。プロジェクトのスクリプトは含まれません。|ZIP에는 이 영역과 내장 규칙, 전용 타일만 포함합니다. 서버 스크립트는 제외됩니다.|В ZIP входят эта область, встроенные правила и собственная графика. Скрипты сервера не включены.|El ZIP incluye esta zona, reglas integradas y gráficos propios. Se excluyen los scripts del servidor.
intact|下载整张地图的副本。保留未改动的楼层、变量与自定义类型。|Download a copy of the full map with untouched levels, variables and custom types preserved.|下載完整地圖副本，保留未改動的樓層、變數及自訂類型。|未編集の階層、変数、独自型を保持したマップ全体のコピーを保存します。|다른 층과 변수, 사용자 지정 형식을 보존한 전체 맵 사본을 내려받습니다.|Скачать копию всей карты с сохранением нетронутых уровней, переменных и особых типов.|Descarga una copia del mapa completo con los niveles intactos, las variables y los tipos personalizados.
paths|DMM 使用下方的类型路径。导入原项目之前，请确认这些路径已在项目中定义。|DMM uses your type paths. Check that they exist in the target project before importing.|DMM 使用下方的型別路徑，匯入前請確認專案已有定義。|DMM は入力した型パスを使用します。取り込む前に対象プロジェクトの定義を確認してください。|DMM에는 지정한 경로를 씁니다. 가져오기 전에 대상 프로젝트에 해당 형식이 있는지 확인하세요.|В DMM используются ваши пути типов. До импорта проверьте, что они определены в проекте.|DMM usa las rutas indicadas. Antes de importar, verifica que existan en tu proyecto.
noChange|只读源文件 · 编辑副本|Source read-only · Editing a copy|原檔唯讀 · 編輯副本|原本は読み取り専用|원본 읽기 전용|Только копия|Editando una copia
width|宽度|Width|寬度|幅|너비|Ширина|Ancho
height|高度|Height|高度|高さ|높이|Высота|Alto
terrain|地形|Terrain|地形|地形|지형|Рельеф|Terreno
fixtures|设施|Objects|設施|設備|시설|Объекты|Objetos
area|区域|Area|區域|エリア|구역|Область|Área
space|太空|Space|太空|宇宙|우주|Космос|Espacio
floor|地板|Floor|地板|床|바닥|Пол|Suelo
plate|底板|Plating|底板|床板|강판|Настил|Placa
grate|格栅|Grate|格柵|格子|격자|Решётка|Rejilla
wall|舱壁|Wall|艙壁|壁|벽|Стена|Pared
window|舷窗|Window|舷窗|窓|창문|Окно|Ventana
water|水池|Water|水池|水|물|Вода|Agua
door|气闸|Airlock|氣閘|エアロック|에어록|Шлюз|Esclusa
lamp|灯具|Lamp|燈具|照明|조명|Лампа|Luz
crate|货箱|Crate|貨箱|木箱|상자|Ящик|Caja
console|终端|Console|終端|端末|단말기|Пульт|Consola
plant|绿植|Plant|綠植|植物|화분|Растение|Planta
chair|座椅|Chair|座椅|椅子|의자|Стул|Silla
table|桌子|Table|桌子|テーブル|탁자|Стол|Mesa
spawn|出生点|Spawn|出生點|開始点|시작점|Старт|Inicio
unknown|自定义|Custom|自訂|カスタム|사용자 지정|Другой|Otro
brush|画笔|Brush|畫筆|ブラシ|브러시|Кисть|Pincel
line|直线|Line|直線|直線|직선|Линия|Línea
rect|矩形|Box|矩形|矩形|사각형|Прямоуг.|Rectángulo
fill|填充|Fill|填滿|塗り潰し|채우기|Заливка|Rellenar
erase|橡皮|Erase|橡皮擦|消しゴム|지우개|Ластик|Borrar
inspect|检查|Inspect|檢查|調べる|검사|Осмотр|Inspección
pan|平移|Pan|平移|移動|이동|Сдвиг|Desplazar
undo|撤销|Undo|復原|元に戻す|실행 취소|Отменить|Deshacer
redo|重做|Redo|重做|やり直す|다시 실행|Повторить|Rehacer
rotate|旋转|Rotate|旋轉|回転|회전|Повернуть|Girar
unknownDirection|朝向由类型或脚本决定，保留原值|Direction comes from a type or script. Keeping the original.|方向由型別或腳本決定，保留原值|型またはスクリプトが決める向きを維持します|타입이나 스크립트가 정한 방향을 유지합니다|Направление задаёт тип или скрипт. Сохранено исходное значение.|El tipo o el script define la orientación. Se conserva el valor original.
fit|全图|Fit|全圖|全体|전체|Вписать|Ajustar
grid|网格|Grid|網格|グリッド|눈금|Сетка|Cuadrícula
zoomIn|放大|Zoom in|放大|拡大|확대|Крупнее|Ampliar
zoomOut|缩小|Zoom out|縮小|縮小|축소|Мельче|Reducir
expand|专注模式|Focus mode|專注模式|集中モード|집중 모드|На весь экран|Modo de enfoque
play|进入试玩|Playtest|進入試玩|テストプレイ|플레이 테스트|Играть|Probar
stop|结束试玩|Stop|結束試玩|終了|종료|Завершить|Terminar
pilot|操控|Control|操控|操作|조종|Управление|Control
place|放置角色|Place player|放置角色|プレイヤー配置|캐릭터 배치|Переместить|Colocar
use|互动|Use|互動|使う|상호 작용|Действие|Usar
follow|回到角色|Center player|回到角色|追従|캐릭터 중심|К игроку|Centrar
live|DM 试玩中|Live DM|DM 試玩中|DM 実行中|DM 실행 중|DM запущен|DM activo
offline|离线模拟|Offline simulation|離線模擬|オフライン|오프라인|Локальная модель|Simulación local
safe|独立试玩不运行项目脚本，也不修改原图。自定义类型、变量、斜向和碰撞以简化模型预览。|Playtests never run project scripts or write to your map. Custom types, variables, diagonal directions and collisions are approximations.|獨立試玩不執行專案腳本或修改原圖。自訂型別、變數、斜向與碰撞採簡化預覽。|元のマップは変更されず、プロジェクトのコードも実行されません。独自型、変数、斜め方向、衝突は簡易表示です。|원본과 프로젝트 코드를 건드리지 않습니다. 사용자 지정 형식, 변수, 대각선, 충돌은 근사 처리합니다.|Тест не запускает код проекта и не меняет исходную карту. Типы, переменные, диагонали и столкновения моделируются приближённо.|La prueba no ejecuta el código del proyecto ni modifica el original. Los tipos propios, variables, diagonales y colisiones se simulan de forma aproximada.
build|建造|Build|建造|建築|건축|Редактор|Construir
select|当前格|Selected tile|當前格|選択タイル|선택한 칸|Клетка|Casilla
tile|格子|Tile|格子|タイル|칸|Клетка|Casilla
stamp|复制整格|Copy tile|複製整格|タイルを複製|칸 복사|Копировать|Copiar
layers|图层|Layers|圖層|レイヤー|레이어|Слои|Capas
remove|移除|Remove|移除|削除|제거|Удалить|Quitar
eraserHint|仅移除当前层。设施逐个移除。|Erases the active layer. Objects are removed one at a time.|僅移除目前圖層，設施逐個移除。|選択レイヤーを消去 · オブジェクトは一つずつ削除|활성 레이어 지우기 · 물체는 한 번에 하나씩 삭제|Ластик стирает выбранный слой по одному объекту|Borra la capa activa. Los objetos se eliminan de uno en uno.
firstBrush|选图块，点地图建造|Choose a tile and tap the map|選圖塊，點地圖建造|タイルを選んでマップに配置|타일을 골라 지도에 배치|Выберите плитку и нажмите на карту|Elige una pieza y toca el mapa
touchHint|双指缩放、平移|Pinch or drag with two fingers|雙指縮放、平移|2 本指で拡大縮小・移動|두 손가락으로 확대·축소 및 이동|Масштаб и сдвиг двумя пальцами|Pellizca o mueve con dos dedos
moveLeft|向左移动|Move left|向左移動|左へ移動|왼쪽으로 이동|Влево|Mover a la izquierda
moveUp|向上移动|Move up|向上移動|上へ移動|위로 이동|Вверх|Mover arriba
moveDown|向下移动|Move down|向下移動|下へ移動|아래로 이동|Вниз|Mover abajo
moveRight|向右移动|Move right|向右移動|右へ移動|오른쪽으로 이동|Вправо|Mover a la derecha
paintHint|拖动绘制 · Shift 直线 · Ctrl 矩形 · P 取样 · R 旋转 · B 框选|Drag to paint · Shift line · Ctrl box · P sample · R rotate · B copy|拖曳繪製 · Shift 直線 · Ctrl 矩形 · P 取樣 · R 旋轉 · B 框選|ドラッグで描画 · Shift 直線 · Ctrl 矩形 · P 選択 · R 回転 · B 範囲コピー|드래그로 그리기 · Shift 선 · Ctrl 사각형 · P 추출 · R 회전 · B 복사|Рисовать мышью · Shift линия · Ctrl прямоугольник · P образец · R поворот · B копия|Arrastra para dibujar · Mayús línea · Ctrl rectángulo · P muestra · R girar · B copiar
walkHint|WASD 或方向键移动 · Alt 慢行 · E 操作面前设施|WASD or arrows to move · Alt to walk · E to use what's ahead|WASD 或方向鍵移動 · Alt 慢行 · E 操作面前設施|WASD または矢印で移動 · Alt で歩く · E で正面を操作|WASD 또는 방향키로 이동 · Alt 걷기 · E 앞의 장치 사용|WASD или стрелки — движение · Alt — шаг · E — действие перед собой|WASD o flechas para moverte · Alt para caminar · E para usar lo que tienes delante
pilotHint|点按相邻设施互动 · 选图块继续建造|Tap a nearby object to use it · Pick a tile to keep building|點按相鄰設施互動 · 選圖塊繼續建造|隣の設備をタップして操作 · タイルを選んで建築を再開|인접한 장치를 눌러 사용 · 타일을 골라 건설 계속|Нажмите на соседний объект для действия · Выберите плитку для стройки|Toca un objeto cercano para usarlo · Elige una pieza para seguir construyendo
placeHint|点按可通行的格子放置角色|Tap a walkable tile to place the player|點按可通行的格子放置角色|移動できるマスをタップしてキャラクターを配置|이동 가능한 칸을 눌러 캐릭터 배치|Нажмите на проходимую клетку, чтобы поставить персонажа|Toca una casilla transitable para colocar al personaje
liveEditHint|P 取样 · 空格落笔 · 指向格 → 选中格 → 角色脚下|P to sample · Space to paint · Pointer → selection → player tile|P 取樣 · 空格落筆 · 指向格 → 選取格 → 角色腳下|P で取得 · スペースで描画 · ポインター位置 → 選択マス → 足元|P 추출 · 스페이스 그리기 · 포인터 위치 → 선택한 칸 → 발밑|P — образец · Пробел — рисовать · Курсор → выбор → под ногами|P para copiar · Espacio para pintar · Puntero → selección → casilla del personaje
mouseHint|滚轮缩放 · 右键或中键平移 · 方向键选格 · 空格落笔 · Ctrl+Z / Y|Wheel to zoom · Right or middle drag to pan · Arrows select · Space paints · Ctrl+Z / Y|滾輪縮放 · 右鍵或中鍵平移 · 方向鍵選格 · 空格落筆 · Ctrl+Z / Y|ホイールで拡大縮小 · 右または中ドラッグで移動 · 矢印で選択 · 空白で描画 · Ctrl+Z / Y|휠 확대 · 우클릭이나 가운데 드래그로 이동 · 방향키 선택 · 스페이스 그리기 · Ctrl+Z / Y|Колесо меняет масштаб · Правая или средняя кнопка двигает карту · Стрелки выбирают · Пробел рисует · Ctrl+Z / Y|Rueda para ampliar · Arrastra con botón derecho o central · Flechas para elegir · Espacio para dibujar · Ctrl+Z / Y
pathHint|类型路径|Type path|型別路徑|型パス|타입 경로|Путь типа|Ruta del tipo
hole|此处没有原始地图格|No source tile here|這裡沒有原始地圖格|元のタイルがありません|원본 타일이 없음|Здесь нет исходной клетки|No hay casilla de origen
discard|当前有未导出的更改，仍要替换地图吗？|Replace the current map and discard unsaved edits?|目前有未匯出的變更，仍要替換地圖嗎？|未保存の変更を破棄し、別のマップに切り替えますか？|저장하지 않은 변경 사항을 버리고 지도를 바꿀까요?|Сменить карту и потерять несохранённые изменения?|¿Cambiar de mapa y descartar los cambios sin guardar?
loaded|已进入试玩|Playtest ready|已進入試玩|テスト準備完了|시험 준비 완료|К тесту всё готово|Prueba lista
blocked|通行受阻|Blocked|通行受阻|通行不可|통행 불가|Проход закрыт|Paso bloqueado
door_opened|气闸已开启|Airlock opened|氣閘已開啟|エアロック開放|에어록 열림|Шлюз открыт|Esclusa abierta
door_closed|气闸已关闭|Airlock closed|氣閘已關閉|エアロック閉鎖|에어록 닫힘|Шлюз закрыт|Esclusa cerrada
lamp_on|灯具已开启|Lamp on|燈具已開啟|照明オン|조명 켜짐|Свет включён|Luz encendida
lamp_off|灯具已关闭|Lamp off|燈具已關閉|照明オフ|조명 꺼짐|Свет выключен|Luz apagada
console_on|终端已接通周围灯具|Nearby lamps on|終端已接通附近燈具|周囲の照明オン|주변 조명 켜짐|Свет рядом включён|Luces cercanas encendidas
console_off|终端已关闭周围灯具|Nearby lamps off|終端已關閉附近燈具|周囲の照明オフ|주변 조명 꺼짐|Свет рядом выключен|Luces cercanas apagadas
occupied|门下有人|Doorway occupied|門下有人|出入口に人がいます|문에 사람이 있음|Проход занят|Entrada ocupada
nothing|此处无可用设施|Nothing to use|這裡沒有可用設施|操作対象がありません|상호 작용 대상이 없음|Здесь нечего использовать|No hay nada que usar
out_of_reach|距离太远，请靠近|Move closer|距離太遠，請靠近|近づいてください|더 가까이 이동하세요|Подойдите ближе|Acércate
placed|角色已移动|Player placed|角色已移動|キャラクター配置済み|캐릭터 배치됨|Игрок размещён|Personaje colocado
relocated|脚下被占用，已转移角色|Player relocated to a clear tile|腳下被占用，已轉移角色|空きマスに移動しました|빈 칸으로 이동됨|Игрок перемещён на свободную клетку|Personaje trasladado a una casilla libre
patched|改动已同步到试玩|Edit applied to playtest|改動已套用到試玩|テストに反映しました|시험에 변경 사항 반영됨|Изменение применено|Cambio aplicado a la prueba
invalid_path|请输入匹配当前图层的 DM 类型路径|Enter a valid DM path for this layer|請輸入符合目前圖層的 DM 型別路徑|このレイヤーに使える DM パスを入力してください|이 레이어에 맞는 DM 경로를 입력하세요|Укажите допустимый путь DM для слоя|Introduce una ruta DM válida para esta capa
invalid_stack|一格需要保留 1 到 256 层，包含地面、区域和原图的隐藏层|Keep 1 to 256 layers per tile, including turf, area and inherited layers|每格需保留 1 至 256 層，含地面、區域與隱藏層|地形、区域、継承分を含めて各マス 1〜256 層にしてください|지면, 구역, 상속을 포함해 한 칸에 1~256개 계층을 유지하세요|В клетке должно быть от 1 до 256 слоёв, включая пол, зону и наследуемые слои|Se permiten de 1 a 256 capas por casilla, incluidos el suelo, la zona y las capas heredadas
edit_budget|这次编辑超出 4 MiB 限制，尚未应用。请先保存已有改动，或改用较小的区域。|This edit would exceed 4 MiB and was not applied. Save your work or open a smaller region.|這次編輯會超過 4 MiB，尚未套用。請先儲存或改用較小區域。|4 MiB を超えるため変更できません。保存するか範囲を狭めてください。|4 MiB를 초과하여 변경하지 않았습니다. 저장하거나 더 작은 영역을 여세요.|Изменение не внесено из-за лимита в 4 МиБ. Сохраните работу или откройте меньшую область.|El cambio supera 4 MiB y no se aplicó. Guarda o abre una zona más pequeña.
invalid_size|宽高各为 1 到 128 格|Each side must be 1 to 128 tiles|寬高各為 1 到 128 格|各辺の長さは 1〜128 マスです|각 변은 1~128칸이어야 합니다|Размер каждой стороны от 1 до 128 клеток|Cada lado debe tener entre 1 y 128 casillas
no_walkable_tile|请先铺设至少一格可站立的地面|Place at least one walkable tile first|請先鋪設至少一格可站立的地面|先に移動できる床を 1 マス以上置いてください|먼저 걸을 수 있는 바닥을 한 칸 이상 놓으세요|Добавьте хотя бы одну проходимую клетку|Coloca al menos una casilla transitable
too_many_objects|试玩上限为每格 16 件、合计 65536 件。可缩小区域。|Playtest limit is 16 objects per tile and 65,536 total. Try a smaller region.|試玩上限為每格 16 件，合計 65536 件，可縮小區域。|テストは 1 マス 16 個、合計 65,536 個までです。範囲を狭めてください。|시험은 칸당 16개, 전체 65,536개 한도입니다. 영역을 줄이세요.|Лимит теста в клетке равен 16 объектам, всего 65 536. Уменьшите область.|La prueba admite 16 objetos por casilla y 65 536 en total. Reduce la zona.
preview_limit|试玩槽已满，结束其他试玩后再试|Close another playtest and try again|試玩已滿，請關閉其他試玩後再試|別のテストを閉じて再度お試しください|다른 시험을 닫고 다시 시도하세요|Закройте другой тест и повторите|Cierra otra prueba y vuelve a intentarlo
lost|试玩已停止，编辑内容仍保留。重新进入可重试。|Playtest stopped. Your edits are safe. Start a new playtest to retry.|試玩已停止，編輯內容仍保留。重新進入可重試。|テストを終了しました。編集は保持されます。再度開始してください。|시험이 중단되었습니다. 편집 내용은 유지됩니다. 다시 시작하세요.|Тест прерван. Правки на месте. Начните тест заново.|Prueba detenida. Tus cambios siguen aquí. Inicia otra prueba.
conflict|原图已经更新。已阻止导出，请保留草稿并重新打开原图。|Source changed. Export stopped. Keep your draft and reopen the map.|原圖已更新，已阻止匯出，請保留草稿並重新開啟。|元のマップが変更されたため書き出しを停止しました。下書きを保存し、元のマップを開き直してください。|원본이 바뀌어 내보내기를 중단했습니다. 초안을 보관하고 원본을 다시 여세요.|Исходная карта изменилась. Экспорт остановлен. Сохраните черновик и откройте карту заново.|El original cambió. Se detuvo la exportación. Conserva el borrador y vuelve a abrir el mapa.
draft|保存草稿|Save draft|儲存草稿|下書き保存|초안 저장|Черновик|Guardar borrador
resume|打开草稿|Open draft|開啟草稿|下書きを開く|초안 열기|Открыть черновик|Abrir borrador
invalid_draft|草稿无效或与当前原图不匹配|Invalid draft or source no longer matches|草稿無效或與原圖不符|下書きが無効か、元のマップが一致しません|초안이 잘못되었거나 원본과 일치하지 않습니다|Неверный черновик или изменилась исходная карта|Borrador no válido o el original ya no coincide
copyDraft|复制草稿|Copy draft|複製草稿|下書きコピー|초안 복사|Скопировать|Copiar borrador
pasteDraft|粘贴草稿|Paste draft|貼上草稿|下書き貼り付け|초안 붙여넣기|Вставить|Pegar borrador
received|我已保存副本|I saved the copy|已儲存副本|保存を確認|사본 저장 확인|Копия сохранена|Copia guardada
verify|请确认文件已保存。如果内嵌窗口不支持下载，可复制草稿并在浏览器粘贴打开。|Check the saved file. If downloads are unavailable, copy the draft and paste it into the browser editor.|請確認檔案已儲存。若無法下載，請複製草稿並至瀏覽器貼上。|保存したファイルを確認してください。ダウンロードできない場合は下書きをコピーしてブラウザーに貼り付けてください。|저장한 파일을 확인하세요. 내려받을 수 없으면 초안을 복사해 브라우저에 붙여 넣으세요.|Проверьте файл. Если скачивание недоступно, скопируйте черновик и вставьте в редактор в браузере.|Comprueba el archivo. Si no puedes descargarlo, copia el borrador y pégalo en el editor web.
draftHint|草稿只保留改动。来自现有地图的草稿需要同一版本原图才能打开。|Drafts store your changes. Imported regions require the same source revision to reopen.|草稿僅保留變更，來自現有地圖的草稿需要相同版本原圖才能開啟。|下書きには変更を保存します。取り込んだ範囲には同じ版の元マップが必要です。|초안은 변경 내용을 저장합니다. 가져온 영역을 열려면 같은 버전의 원본이 필요합니다.|В черновике хранятся правки. Для импортированной области нужна та же версия исходной карты.|El borrador guarda los cambios. Una zona importada requiere la misma versión del mapa original.
treeSearchPlaceholder|搜索类型路径、名称或描述…|Search type path, name or desc…|搜尋類型路徑、名稱或描述…|型パス・名前・説明で検索…|타입 경로, 이름 또는 설명 검색…|Поиск по пути, имени или описанию…|Buscar ruta, nombre o descripción…
catAll|全部|All|全部|すべて|전체|Все|Todos
catFavorites|收藏|Starred|收藏|お気に入り|즐겨찾기|Избранное|Favoritos
catRecent|最近|Recent|最近|最近|최근|Недавние|Recientes
toggleFavorite|收藏/取消收藏|Toggle favorite|收藏／取消收藏|お気に入り切替|즐겨찾기 전환|В избранное|Alternar favorito
pinHotbar|固定到快捷栏|Pin to hotbar|固定至快捷列|ホットバーに登録|단축바에 고정|Закрепить на панели|Fijar en barra rápida
tileInspector|地格检查器|Tile Inspector|地格檢查器|タイルインスペクタ|타일 검사기|Инспектор клетки|Inspector de casilla
selectTileHint|点击地图任意地格查看堆叠与变量|Click any tile to inspect its stack & vars|點選地圖任意地格檢視堆疊與變數|マップ上の任意のタイルをクリックして構成と変数を確認|지도에서 칸을 클릭해 스택과 변수를 확인하세요|Нажмите на любую клетку для просмотра состава и переменных|Haz clic en cualquier casilla para ver su pila y variables
editedBadge|已修改|Edited|已修改|編集済み|수정됨|Изменено|Editado
sanitizeTile|清洗整格|Sanitize tile|清洗整格|タイルを整理|칸 정리|Очистить клетку|Limpiar casilla
sanitizeTileTip|移除此格中与 .dme 默认值相同的冗余变量|Strip vars matching .dme defaults on this tile|移除此格中與 .dme 預設值相同的冗餘變數|このタイルの .dme 既定値と一致する冗長な変数を削除|이 칸에서 .dme 기본값과 같은 중복 변수를 제거|Удалить переменные, совпадающие со значениями .dme по умолчанию|Eliminar variables que coincidan con los valores por defecto del .dme
sanitizedCount|已清洗 {n} 个默认变量|Sanitized {n} default vars|已清洗 {n} 個預設變數|既定変数 {n} 件を整理しました|기본 변수 {n}개 정리됨|Очищено переменных по умолчанию: {n}|Limpiadas {n} variables por defecto
sanitizeNone|没有可清洗的变量|Nothing to sanitize|沒有可清洗的變數|整理対象の変数はありません|정리할 변수가 없습니다|Нет лишних переменных|Nada que limpiar
tileStack|地格堆叠|Tile Stack|地格堆疊|タイルスタック|타일 스택|Состав клетки|Pila de casilla
addAtom|添加 Atom|Add atom|新增 Atom|Atom を追加|Atom 추가|Добавить Atom|Añadir Atom
addAtomTip|将当前笔刷添加到此格堆叠|Append active brush atom to this tile|將目前筆刷新增至此格堆疊|現在のブラシの Atom をこのタイルに追加|현재 브러시 Atom을 이 칸에 추가|Добавить объект текущей кисти в клетку|Añadir el Atom del pincel activo a esta casilla
hiddenTag|隐藏|Hidden|隱藏|非表示|숨김|Скрыто|Oculto
pickAsBrush|设为当前笔刷|Pick as brush|設為目前筆刷|ブラシに設定|브러시로 선택|Выбрать как кисть|Usar como pincel
duplicateAtom|复制此对象|Duplicate atom|複製此物件|このオブジェクトを複製|이 객체 복제|Дублировать объект|Duplicar objeto
varEditor|变量编辑器|Var Editor|變數編輯器|変数エディタ|변수 편집기|Редактор переменных|Editor de variables
sanitizePrefab|清洗默认|Sanitize|清洗預設|既定を整理|기본 정리|Очистить|Limpiar
filterVars|筛选变量名…|Filter vars…|篩選變數名…|変数名で絞り込み…|변수명 필터…|Фильтр переменных…|Filtrar variables…
resetDefault|重置为默认值|Reset to default|重設為預設值|既定値に戻す|기본값으로 재설정|Сбросить по умолчанию|Restablecer por defecto
editedVars|已修改变量|Overridden Vars|已修改變數|上書きされた変数|수정된 변수|Переопределённые|Modificadas
inheritedVars|继承/声明变量|Declared & Inherited|繼承／宣告變數|宣言・継承された変数|선언 및 상속 변수|Объявленные и наследуемые|Declaradas y heredadas
moreVarsHint|还有 {n} 个变量，请输入关键词筛选|{n} more vars — type to filter|還有 {n} 個變數，請輸入關鍵字篩選|他 {n} 件の変数 — キーワードで絞り込み|변수 {n}개 더 있음 — 검색어로 필터링|Ещё {n} переменных — введите фильтр|{n} variables más — escribe para filtrar
noMatchingVars|没有匹配的变量|No matching vars|沒有符合的變數|一致する変数なし|일치하는 변수 없음|Нет совпадений|Sin variables coincidentes
varKey|变量名|var_name|變數名|変数名|변수명|имя_переменной|nombre_var
varValue|DM 字面值|DM literal|DM 字面值|DM リテラル|DM 리터럴|Литерал DM|Literal DM
addCustomVar|新增自定义变量|Add custom var|新增自訂變數|カスタム変数を追加|사용자 변수 추가|Добавить переменную|Añadir variable
invalidVarName|变量名须为有效 DM 标识符|Var name must be a valid DM identifier|變數名須為有效 DM 識別符|変数名は有効な DM 識別子である必要があります|변수명은 유효한 DM 식별자여야 합니다|Имя должно быть допустимым идентификатором DM|El nombre debe ser un identificador DM válido
hbCommon|常用|Common|常用|よく使う|자주 사용|Частые|Comunes
hbStructure|结构/门窗|Structure|結構／門窗|構造・扉窓|구조/문창|Конструкции|Estructura
hbAtmos|大气管网|Atmos|大氣管網|大気配管|대기 배관|Атмосфера|Atmósfera
hbPower|电力电缆|Power|電力電纜|電力ケーブル|전력 케이블|Электрика|Energía
prevPage|上一页|Previous page|上一頁|前のページ|이전 페이지|Предыдущая страница|Página anterior
nextPage|下一页|Next page|下一頁|次のページ|다음 페이지|Следующая страница|Página siguiente
storeSlot|存入槽位|Store|存入槽位|スロットに保存|슬롯에 저장|Сохранить|Guardar
storeSlotTip|将当前笔刷（含朝向与变量）存入快捷栏|Save active brush (with dir & vars) to hotbar|將目前筆刷（含朝向與變數）存入快捷列|現在のブラシ（向き・変数含む）をホットバーへ保存|현재 브러시(방향과 변수 포함)를 단축바에 저장|Сохранить кисть с направлением и переменными на панель|Guardar el pincel activo (con dirección y variables) en la barra
newHotbarPage|新建快捷栏页|New hotbar page|新增快捷列頁|新しいホットバーページ|새 단축바 페이지|Новая страница панели|Nueva página de barra
customPage|自定义页|Page|自訂頁|ページ|페이지|Страница|Página
slotSaved|已存入快捷栏槽位 {n}|Stored in slot {n}|已存入快捷列槽位 {n}|スロット {n} に保存しました|슬롯 {n}에 저장됨|Сохранено в слот {n}|Guardado en ranura {n}
rightClickClear|右键清空槽位|Right-click to clear|右鍵清空槽位|右クリックで消去|우클릭으로 비우기|ПКМ — очистить|Clic derecho para limpiar
rightClickRemovePage|右键删除此页|Right-click to delete page|右鍵刪除此頁|右クリックでページ削除|우클릭으로 페이지 삭제|ПКМ — удалить страницу|Clic derecho para borrar página
emptySlotTip|空槽位：点击存入当前笔刷，或从类型树拖入|Empty slot: click to store brush, or drag from Type Tree|空槽位：點擊存入目前筆刷，或從類型樹拖入|空きスロット：クリックで保存、またはツリーからドラッグ|빈 슬롯: 클릭해 저장하거나 타입 트리에서 드래그|Пустой слот: нажмите для сохранения или перетащите из дерева|Ranura vacía: haz clic para guardar o arrastra desde el árbol
globalSearchTitle|全局搜索与批量替换|Global Search & Batch Replace|全域搜尋與批次取代|全体検索と一括置換|전체 검색 및 일괄 바꾸기|Глобальный поиск и замена|Búsqueda global y reemplazo
matchContains|包含路径|Contains|包含路徑|部分一致|포함|Содержит|Contiene
matchSubtype|子类型前缀|Subtype|子類型前綴|サブタイプ|하위 타입|Подтип|Subtipo
matchExact|精确匹配|Exact|精確符合|完全一致|정확히 일치|Точно|Exacto
varKeyOptional|变量名（可选）|Var key (optional)|變數名（可選）|変数名（任意）|변수명(선택)|Переменная (необяз.)|Variable (opcional)
varValOptional|变量值包含（可选）|Var value contains (optional)|變數值包含（可選）|変数値に含む（任意）|변수값 포함(선택)|Значение содержит (необяз.)|Valor contiene (opcional)
searchAllZ|搜索所有已加载 Z 层|All loaded Z-levels|搜尋所有已載入 Z 層|読み込み済みの全 Z 階層|불러온 모든 Z 층|Все загруженные Z-уровни|Todos los niveles Z cargados
searchRun|搜索|Search|搜尋|検索|검색|Найти|Buscar
clearHighlight|清除高亮|Clear|清除醒目|ハイライト解除|강조 해제|Сбросить|Limpiar
searchReady|输入路径或变量条件开始搜索|Enter path or var filter to search|輸入路徑或變數條件開始搜尋|パスまたは変数条件を入力して検索|경로나 변수 조건을 입력해 검색|Введите путь или фильтр переменных|Introduce ruta o filtro para buscar
searchNoHits|未找到匹配的 Atom|No matching atoms found|未找到符合的 Atom|一致する Atom は見つかりません|일치하는 Atom 없음|Совпадающих Atom не найдено|No se encontraron Atoms
searchHitCount|找到 {n} 处匹配|{n} matches found|找到 {n} 處符合|{n} 件一致|{n}건 일치|Найдено совпадений: {n}|{n} coincidencias
batchReplaceTitle|批量替换（单步撤销）|Batch Replace (Single Undo)|批次取代（單步復原）|一括置換（1 回の元に戻す）|일괄 바꾸기(단일 실행 취소)|Массовая замена (один откат)|Reemplazo masivo (un deshacer)
replacePath|替换类型路径|Replace path|取代類型路徑|型パスを置換|타입 경로 바꾸기|Заменить путь|Reemplazar ruta
replaceSetVar|批量设置变量|Set var|批次設定變數|変数を設定|변수 설정|Задать переменную|Definir variable
replaceDelVar|批量删除变量|Delete var|批次刪除變數|変数を削除|변수 삭제|Удалить переменную|Eliminar variable
replaceDeleteAtom|批量删除对象|Delete atoms|批次刪除物件|オブジェクトを削除|객체 삭제|Удалить объекты|Eliminar objetos
batchReplaceBtn|执行批量替换|Apply to all matches|執行批次取代|すべての一致に適用|모든 일치 항목에 적용|Применить ко всем|Aplicar a todas
invalidReplacePath|请输入有效的 DM 路径（以 / 开头）|Enter a valid DM path starting with /|請輸入有效的 DM 路徑（以 / 開頭）|/ で始まる有効な DM パスを入力してください|/로 시작하는 유효한 DM 경로를 입력하세요|Введите корректный путь DM, начинающийся с /|Introduce una ruta DM válida que empiece por /
batchReplacedCount|已批量修改 {n} 个对象|Updated {n} atoms|已批次修改 {n} 個物件|{n} 個のオブジェクトを更新しました|{n}개 객체 수정됨|Обновлено объектов: {n}|Actualizados {n} objetos
saveMap|保存|Save|儲存|保存|저장|Сохранить|Guardar
saveSuccess|已保存 {path}（{n} 格改动）|Saved {path} ({n} tiles)|已儲存 {path}（{n} 格改動）|{path} を保存しました（{n} タイル変更）|{path} 저장됨({n}칸 변경)|Сохранено {path} (клеток: {n})|Guardado {path} ({n} casillas)
saveNoChanges|当前没有未保存的改动|No unsaved changes|目前沒有未儲存的改動|未保存の変更はありません|저장되지 않은 변경 없음|Нет несохранённых правок|Sin cambios sin guardar
saveConflict|磁盘上的原图已变更（SHA256 冲突），请另存副本或重新加载！|Source changed on disk (SHA256 conflict). Download copy or reload!|磁碟上的原圖已變更（SHA256 衝突），請另存副本或重新載入！|ディスク上の元ファイルが変更されました（SHA256 競合）。コピーを保存するか再読込してください！|디스크의 원본이 변경되었습니다(SHA256 충돌). 사본을 저장하거나 다시 불러오세요!|Файл на диске изменился (конфликт SHA256). Скачайте копию или перезагрузите!|El archivo en disco cambió (conflicto SHA256). Descarga una copia o recarga.
exportDmm|另存 DMM|Download DMM|另存 DMM|DMM を保存|DMM 다운로드|Скачать DMM|Descargar DMM
exportDraft|草稿 JSON|Draft JSON|草稿 JSON|下書き JSON|초안 JSON|Черновик JSON|Borrador JSON
reindexDme|重新索引 .dme|Reindex .dme|重新索引 .dme|.dme を再索引|.dme 다시 색인|Переиндексировать .dme|Reindexar .dme
dmeIndexing|正在索引 .dme…|Indexing .dme…|正在索引 .dme…|.dme を索引中…|.dme 색인 중…|Индексация .dme…|Indexando .dme…
dmeReady|{n} 类型 · {ms}ms|{n} types · {ms}ms|{n} 類型 · {ms}ms|{n} 型 · {ms}ms|{n}개 타입 · {ms}ms|{n} типов · {ms}мс|{n} tipos · {ms}ms
dmeFallback|无 .dme（地图内类型）|No .dme (map types)|無 .dme（地圖內類型）|.dme なし（マップ内型）|.dme 없음(지도 내 타입)|Нет .dme (типы карты)|Sin .dme (tipos del mapa)
rectOutline|空心矩形|Box outline|空心矩形|枠線矩形|빈 사각형|Контур|Contorno
smartReplace|智能替换|Smart Replace|智慧取代|スマート置換|스마트 교체|Умная замена|Reemplazo inteligente
smartReplaceTip|同类对象或同管层自动替换（SS14 风格）；关闭则为纯叠加|Auto-replace same category/pipe layer (SS14 style); off = pure stack add|同類物件或同管層自動取代（SS14 風格）；關閉則為純疊加|同カテゴリ・同配管層を自動置換（SS14 風）。オフで単純追加|같은 분류/배관층 자동 교체(SS14 스타일). 끄면 단순 누적|Автозамена той же категории/слоя труб (стиль SS14); выкл. = наложение|Reemplaza automáticamente la misma categoría/capa de tubería; desactivado = apilar
areaTint|区域着色|Area Tint|區域著色|エリア着色|구역 색상|Подсветка зон|Tinte de zonas
layerFilter|图层|Layers|圖層|レイヤー|레이어|Слои|Capas
layerPreset|视图预设|Presets|檢視預設|プリセット|프리셋|Пресеты|Preajustes
pipeLayersLabel|大气管层 (1-5)|Pipe Layers (1-5)|大氣管層 (1-5)|大気配管層 (1-5)|대기 배관층 (1-5)|Слои труб (1-5)|Capas de tubería (1-5)
visibleCol|显示|Vis|顯示|表示|표시|Вид|Ver
lockedCol|锁定|Lock|鎖定|ロック|잠금|Блок|Bloq
cat_area|区域 Area|Areas|區域 Area|エリア|구역 Area|Зоны Area|Áreas
cat_turf|地形 Turf|Turfs|地形 Turf|地形|지형 Turf|Рельеф Turf|Terrenos
cat_cables|电缆 Cables|Cables|電纜 Cables|ケーブル|케이블 Cables|Кабели Cables|Cables
cat_pipes|管道 Pipes|Pipes|管道 Pipes|配管|배관 Pipes|Трубы Pipes|Tuberías
cat_disposals|垃圾管 Disposals|Disposals|垃圾管 Disposals|廃棄管|폐기관 Disposals|Мусоропровод|Desechos
cat_decals|贴花 Decals|Decals|貼花 Decals|デカール|데칼 Decals|Декали Decals|Calcomanías
cat_objects|物件 Objects|Objects|物件 Objects|オブジェクト|객체 Objects|Объекты Objects|Objetos
cat_mobs|生物 Mobs|Mobs|生物 Mobs|モブ|몹 Mobs|Мобы Mobs|Mobs
cat_helpers|辅助 Helpers|Helpers|輔助 Helpers|ヘルパー|보조 Helpers|Помощники|Auxiliares
globalSearch|搜索|Search|搜尋|検索|검색|Поиск|Buscar
lintMap|体检|Lint|體檢|検査|점검|Проверка|Revisar
lintRunning|体检中…|Linting…|體檢中…|検査中…|점검 중…|Проверка…|Revisando…
lintClean|体检通过：未发现问题|Lint clean: 0 issues|體檢通過：未發現問題|問題なし：0 件|점검 통과: 문제 없음|Проблем не найдено: 0|Sin problemas: 0 hallazgos
lintSummary|{e} 错误 · {w} 警告 · {i} 提示|{e} errors · {w} warnings · {i} infos|{e} 錯誤 · {w} 警告 · {i} 提示|{e} エラー · {w} 警告 · {i} 情報|{e} 오류 · {w} 경고 · {i} 정보|Ошибок: {e} · Предупр.: {w} · Инфо: {i}|{e} errores · {w} avisos · {i} notas
tabTypes|类型树|Types|類型樹|型ツリー|타입 트리|Дерево типов|Tipos
tabPrefabs|蓝图库|Prefabs|藍圖庫|プレハブ|프리팹|Префабы|Prefabs
tabLint|体检|Lint|體檢|検査|점검|Проверка|Revisión
prefabsEmpty|暂无保存的蓝图。用框选工具 (S) 复制区域后可存入蓝图库。|No saved prefabs yet. Select a region (S) and save it here.|暫無儲存的藍圖。用框選工具 (S) 複製區域後可存入藍圖庫。|保存されたプレハブはありません。範囲選択 (S) でコピーして保存できます。|저장된 프리팹이 없습니다. 영역 선택(S)으로 복사 후 저장하세요.|Нет сохранённых префабов. Выделите область (S) и сохраните её здесь.|Aún no hay prefabs. Selecciona una zona (S) y guárdala aquí.
savePrefabBtn|将当前选区存为蓝图|Save Clipboard as Prefab|將目前選區存為藍圖|クリップボードをプレハブ保存|클립보드를 프리팹으로 저장|Сохранить буфер как префаб|Guardar portapapeles como prefab
prefabNamePrompt|输入蓝图名称|Prefab name|輸入藍圖名稱|プレハブ名|프리팹 이름|Имя префаба|Nombre del prefab
prefabSaved|蓝图已保存|Prefab saved|藍圖已儲存|プレハブを保存しました|프리팹 저장됨|Префаб сохранён|Prefab guardado
prefabDeleted|蓝图已删除|Prefab deleted|藍圖已刪除|プレハブを削除しました|프리팹 삭제됨|Префаб удалён|Prefab eliminado
mirrorH|水平镜像|Mirror H|水平鏡像|左右反転|좌우 반전|Отразить по гориз.|Espejo H
mirrorV|垂直镜像|Mirror V|垂直鏡像|上下反転|상하 반전|Отразить по верт.|Espejo V
pasteModeReplace|覆盖粘贴|Replace|覆蓋貼上|上書き|덮어쓰기|Заменить|Reemplazar
pasteModeOverlay|叠加粘贴|Overlay|疊加貼上|重ね貼り|겹쳐 붙이기|Наложить|Superponer
liveMode|实机模式|Live Mode|實機模式|ライブモード|라이브 모드|Живой режим|Modo en vivo
liveModeFallback|实时联动插件尚未就绪（Phase 2 接入点），请先在运维面板启动实例。|Live Mapping bridge not loaded yet (Phase 2 hook).|即時聯動外掛尚未就緒，請先在維運面板啟動實例。|ライブ連携ブリッジはまだ読み込まれていません。|라이브 매핑 브리지가 아직 준비되지 않았습니다.|Мост живого режима ещё не загружен.|El puente del modo en vivo aún no está listo.
newMapTitle|新建地图|New Map|新增地圖|新規マップ|새 지도|Новая карта|Nuevo mapa
saveToWorkspace|工作区 .dmm 路径（留空仅在内存中新建）|Workspace .dmm path (optional, blank = in-memory)|工作區 .dmm 路徑（留空僅在記憶體中新建）|ワークスペースの .dmm パス（空欄ならメモリ上）|작업 공간 .dmm 경로(비우면 메모리 생성)|Путь .dmm в проекте (пусто = в памяти)|Ruta .dmm del proyecto (vacío = en memoria)
zLevelsCount|Z 层数|Z-Levels|Z 層數|Z 階層数|Z 층 수|Уровни Z|Niveles Z
openMapFilter|筛选 .dmm 文件…|Filter .dmm files…|篩選 .dmm 檔案…|.dmm ファイルを絞り込み…|.dmm 파일 필터…|Фильтр .dmm файлов…|Filtrar archivos .dmm…
openFullMap|打开整张地图|Open full map|開啟整張地圖|マップ全体を開く|전체 지도 열기|Открыть всю карту|Abrir mapa completo
eyedropper|取样|Pick|取樣|スポイト|추출|Пипетка|Muestra
quickErase|快速擦除|Quick Erase|快速擦除|クイック消去|빠른 지우기|Быстрый ластик|Borrado rápido
toggleLeft|切换左侧栏|Toggle left sidebar|切換左側欄|左サイドバー切替|왼쪽 사이드바 전환|Левая панель|Panel izquierdo
toggleRight|切换右侧栏|Toggle right sidebar|切換右側欄|右サイドバー切替|오른쪽 사이드바 전환|Правая панель|Panel derecho
pasteSlot|粘贴选区|Paste|貼上選區|貼り付け|붙여넣기|Вставить|Pegar
selectBox|框选|Select|框選|範囲選択|영역 선택|Выделить|Seleccionar
sanitizeOnSave|保存时清洗默认变量|Sanitize defaults on save|儲存時清洗預設變數|保存時に既定変数を整理|저장 시 기본 변수 정리|Очищать значения по умолчанию при сохранении|Limpiar valores por defecto al guardar
pruneKeysOnSave|清理未使用的字典键|Prune unused DMM keys|清理未使用的字典鍵|未使用の DMM キーを削除|미사용 DMM 키 정리|Удалять неиспользуемые ключи DMM|Depurar claves DMM sin usar
clipboardReady|已复制 {w}×{h} 选区（V 粘贴 · R 旋转 · H/J 镜像）|Copied {w}×{h} region (V paste · R rotate · H/J mirror)|已複製 {w}×{h} 選區（V 貼上 · R 旋轉 · H/J 鏡像）|{w}×{h} 範囲をコピー（V 貼付 · R 回転 · H/J 反転）|{w}×{h} 영역 복사됨(V 붙여넣기 · R 회전 · H/J 반전)|Скопирована область {w}×{h} (V вставить · R поворот · H/J зеркало)|Copiada zona {w}×{h} (V pegar · R girar · H/J espejo)
draftRecovered|检测到上次未保存的本地恢复草稿，是否立即恢复？|Unsaved local recovery draft found. Restore it?|偵測到上次未儲存的本機復原草稿，是否立即復原？|未保存のローカル復旧用下書きが見つかりました。復元しますか？|저장되지 않은 로컬 복구 초안이 있습니다. 복원할까요?|Найден несохранённый черновик. Восстановить его?|Se encontró un borrador local sin guardar. ¿Restaurarlo?
preset_all|全部|All|全部|すべて|전체|Все|Todo
preset_structure|建筑|Structure|建築|構造|구조|Постройки|Estructura
preset_atmos|大气|Atmos|大氣|大気|대기|Атмосфера|Atmósfera
preset_power|电力|Power|電力|電力|전력|Электрика|Energía
preset_areas|区域|Areas|區域|エリア|구역|Зоны|Áreas
preset_playview|玩家视野|Playview|玩家視野|プレイヤー視点|플레이어 시야|Вид игрока|Vista jugador
createAndOpen|创建地图|Create Map|建立地圖|マップを作成|지도 만들기|Создать карту|Crear mapa
turfDefault|默认地板 Turf|Default Turf|預設地板 Turf|既定の地形 Turf|기본 지형 Turf|Пол по умолчанию|Terreno por defecto
areaDefault|默认区域 Area|Default Area|預設區域 Area|既定のエリア Area|기본 구역 Area|Зона по умолчанию|Área por defecto
importDraftJson|导入草稿 JSON|Import Draft JSON|匯入草稿 JSON|下書き JSON を読込|초안 JSON 가져오기|Импорт черновика JSON|Importar borrador JSON
liveBrushDir|朝向|Dir|朝向|向き|방향|Напр.|Dir
connectTool|智能管线/电缆|Smart Connect|智慧管線／電纜|スマート配線配管|스마트 배관/배선|Умная прокладка|Conexión inteligente
connectKindCable|电缆|Cable|電纜|ケーブル|케이블|Кабель|Cable
connectKindPipe|大气管|Atmos Pipe|大氣管|大気配管|대기 배관|Атмо-труба|Tubería atmos
connectKindDisposal|垃圾管|Disposal|垃圾管|廃棄管|폐기관|Мусоропровод|Desechos
connectPreset|预设|Preset|預設|プリセット|프리셋|Пресет|Preajuste
connectLayer|管层|Layer|管層|レイヤー|층|Слой|Capa
connectHint|拖动自动铺设管线/电缆并合并路口 · Shift 锁定折线 · Ctrl+Z 单步撤销|Drag to auto-route pipes/cables & merge junctions · Shift L-snap · Ctrl+Z single undo|拖曳自動鋪設管線／電纜並合併路口 · Shift 鎖定折線 · Ctrl+Z 單步復原|ドラッグで自動配管配線と分岐統合 · Shift で L 字固定 · Ctrl+Z で一括戻し|드래그로 자동 배관/배선 및 분기 병합 · Shift 직각 고정 · Ctrl+Z 단일 실행 취소|Тяните для автопрокладки труб/кабелей · Shift — прямой угол · Ctrl+Z — отмена|Arrastra para tender tuberías/cables y unir cruces · Mayús ángulo L · Ctrl+Z deshacer
connectApplied|已自动连接 {n} 格|Auto-connected {n} tiles|已自動連接 {n} 格|{n} タイルを自動接続しました|{n}칸 자동 연결됨|Автоподключено клеток: {n}|Conectadas {n} casillas
liveLaunchManaged|启动实机 Mapping Mode|Launch Live Mapping Mode|啟動實機 Mapping Mode|ライブマッピングを起動|라이브 매핑 모드 시작|Запустить живой режим|Iniciar modo en vivo
liveAttachLabel|或附加:|Or attach:|或附加：|または接続：|또는 연결:|Или подключить:|O adjuntar:
liveAttachBtn|附加到运行中实例|Attach Instance|附加至執行中實例|実行中インスタンスに接続|실행 중 인스턴스 연결|Подключить к серверу|Adjuntar instancia
liveAttachUrlHint|请输入本机实例地址（如 http://127.0.0.1:8380）|Enter a loopback instance URL (e.g. http://127.0.0.1:8380)|請輸入本機實例位址（如 http://127.0.0.1:8380）|ローカルインスタンスの URL を入力（例: http://127.0.0.1:8380）|로컬 인스턴스 URL 입력(예: http://127.0.0.1:8380)|Введите локальный URL сервера (напр. http://127.0.0.1:8380)|Introduce una URL local (ej. http://127.0.0.1:8380)
liveAdminTokenOpt|Admin Token (可选)|Admin token (optional)|Admin Token（可選）|Admin トークン（任意）|관리자 토큰(선택)|Токен админа (необяз.)|Token admin (opcional)
liveBooting|正在启动实机…|Booting live VM…|正在啟動實機…|ライブ VM を起動中…|라이브 VM 시작 중…|Запуск живой ВМ…|Iniciando VM en vivo…
liveBootingWait|正在编译并启动实机世界，请稍候…|Compiling and booting live world…|正在編譯並啟動實機世界，請稍候…|ライブワールドをコンパイル・起動しています…|라이브 월드를 컴파일하고 시작하는 중…|Компиляция и запуск мира…|Compilando e iniciando el mundo…
liveShowLogs|展开日志|Show logs|展開日誌|ログを表示|로그 표시|Показать логи|Ver registros
liveHideLogs|收起日志|Hide logs|收起日誌|ログを隠す|로그 숨기기|Скрыть логи|Ocultar registros
livePausedStatus|已暂停 · Tick #{tick}|Paused · Tick #{tick}|已暫停 · Tick #{tick}|一時停止 · Tick #{tick}|일시 정지 · Tick #{tick}|Пауза · Тик #{tick}|Pausado · Tick #{tick}
liveRunningStatus|模拟运行中 · Tick #{tick}|Running · Tick #{tick}|模擬執行中 · Tick #{tick}|実行中 · Tick #{tick}|실행 중 · Tick #{tick}|Работает · Тик #{tick}|Ejecutando · Tick #{tick}
livePause|暂停|Pause|暫停|一時停止|일시 정지|Пауза|Pausar
liveResume|运行模拟|Play|執行模擬|再開|재생|Пуск|Reanudar
liveStep1Tip|单步推进 1 Tick|Step +1 tick|單步推進 1 Tick|1 Tick 進める|1 Tick 진행|Шаг +1 тик|Avanzar +1 tick
liveStep10Tip|连续推进 10 Ticks|Step +10 ticks|連續推進 10 Ticks|10 Tick 進める|10 Tick 진행|Шаг +10 тиков|Avanzar +10 ticks
liveSaveCheckpoint|保存快照|Checkpoint|儲存快照|スナップショット|스냅샷 저장|Снимок|Punto de control
liveNoSnapshotsOpt|暂无快照|No checkpoints|暫無快照|スナップショットなし|스냅샷 없음|Нет снимков|Sin puntos
liveRewind|时间倒流|Rewind|時間倒流|巻き戻し|되감기|Откатить|Rebobinar
liveCheckpointSaved|已保存实机快照：{name}|Saved checkpoint: {name}|已儲存實機快照：{name}|スナップショットを保存：{name}|스냅샷 저장됨: {name}|Снимок сохранён: {name}|Punto guardado: {name}
liveRewound|已时间倒流至快照：{name}|Rewound to checkpoint: {name}|已時間倒流至快照：{name}|スナップショットへ巻き戻し：{name}|스냅샷으로 되감음: {name}|Откат к снимку: {name}|Rebobinado a: {name}
liveNoCheckpoint|请先保存至少一个快照|Save a checkpoint first|請先儲存至少一個快照|先にスナップショットを保存してください|먼저 스냅샷을 저장하세요|Сначала сохраните снимок|Guarda primero un punto de control
livePushMap|推送编辑到实机|Push to Live|推送編輯至實機|ライブへ送信|라이브로 전송|Отправить в ВМ|Enviar a vivo
livePushTip|将当前未保存改动（或选区）实时推送至实机 VM|Push dirty tiles (or selection) directly into live VM|將目前未儲存改動（或選區）即時推送至實機 VM|未保存の変更（または選択範囲）をライブ VM へ即時反映|수정된 칸(또는 선택 영역)을 라이브 VM에 즉시 반영|Отправить изменённые клетки (или выделение) в живую ВМ|Enviar casillas modificadas (o selección) a la VM en vivo
livePushedToast|已推送 {n} 格改动到实机 VM|Pushed {n} tiles to live VM|已推送 {n} 格改動至實機 VM|{n} タイルをライブ VM へ送信しました|{n}칸을 라이브 VM으로 전송함|Отправлено клеток в ВМ: {n}|Enviadas {n} casillas a la VM
liveNothingToPush|当前没有可推送的改动或选中格|No dirty tiles or selection to push|目前沒有可推送的改動或選中格|送信する変更や選択がありません|전송할 변경이나 선택이 없습니다|Нет правок или выделения для отправки|No hay cambios ni selección que enviar
liveCaptureMap|从实机拉回地图|Pull from Live|從實機拉回地圖|ライブから取得|라이브에서 가져오기|Забрать из ВМ|Traer de vivo
liveCaptureTip|拉回选区（或当前视口，上限 64×64）实机原子与变量至地图文档，支持单步撤销与 Ctrl+S 无损保存|Pull live atoms & vars from selection (or viewport, max 64×64) into map doc|拉回選區（或目前視口，上限 64×64）實機原子與變數至地圖文件，支援單步復原與 Ctrl+S 無損儲存|選択範囲（または表示領域、最大 64×64）の Atom と変数を取得（元に戻す・無損保存対応）|선택 영역(또는 뷰포트, 최대 64×64)의 라이브 Atom과 변수를 지도로 가져오기|Загрузить живые объекты и переменные из выделения (до 64×64) в карту|Traer átomos y variables de la selección (o vista, máx. 64×64) al mapa
liveCapturedToast|已从实机拉回 {n} 格（{w}×{h}），可直接 Ctrl+S 无损保存|Pulled {n} tiles ({w}×{h}) from live VM|已從實機拉回 {n} 格（{w}×{h}），可直接 Ctrl+S 無損儲存|ライブ VM から {n} タイル（{w}×{h}）を取得しました。Ctrl+S で無損保存できます|라이브 VM에서 {n}칸({w}×{h})을 가져왔습니다. Ctrl+S로 무손실 저장 가능|Загружено {n} клеток ({w}×{h}) из ВМ; сохраните по Ctrl+S|Traídas {n} casillas ({w}×{h}) desde la VM; pulsa Ctrl+S para guardar
liveSplitToggle|分屏显示实机|Split WebGPU|分割顯示實機|分割 WebGPU|분할 WebGPU|Разделить WebGPU|Dividir WebGPU
liveSplitClose|关闭分屏|Close split pane|關閉分割|分割を閉じる|분할 닫기|Закрыть панель|Cerrar panel
liveWebGpuView|实机 WebGPU 视口|Live WebGPU Viewport|實機 WebGPU 視口|ライブ WebGPU ビュー|라이브 WebGPU 뷰포트|Окно WebGPU|Vista WebGPU en vivo
liveReloadView|刷新实机视口|Reload viewport|重新整理實機視口|ビューを再読込|뷰포트 새로고침|Обновить вид|Recargar vista
liveOpenTab|新标签打开实机|Open in Tab|新分頁開啟實機|新しいタブで開く|새 탭에서 열기|Открыть во вкладке|Abrir en pestaña
liveStop|停止实机|Stop Live|停止實機|ライブ停止|라이브 중지|Остановить ВМ|Detener vivo
liveRetry|重试启动|Retry|重試啟動|再試行|다시 시도|Повторить|Reintentar
liveBackIdle|返回|Back|返回|戻る|뒤로|Назад|Volver
liveError|实机错误|Live Error|實機錯誤|ライブエラー|라이브 오류|Ошибка ВМ|Error en vivo
liveStartError|无法启动或连接实机实例|Failed to start or attach live instance|無法啟動或連線實機實例|ライブインスタンスの起動または接続に失敗|라이브 인스턴스를 시작하거나 연결할 수 없음|Не удалось запустить или подключиться к ВМ|No se pudo iniciar o adjuntar la instancia
liveStartedToast|正在启动暂停态实机 Mapping Mode…|Starting paused Live Mapping Mode…|正在啟動暫停態實機 Mapping Mode…|一時停止状態でライブマッピングを起動中…|일시 정지된 라이브 매핑 모드 시작 중…|Запуск живого режима на паузе…|Iniciando modo en vivo en pausa…
liveAttachedToast|已附加到运行中实机实例|Attached to running live instance|已附加至執行中實機實例|実行中のライブインスタンスに接続しました|실행 중 라이브 인스턴스에 연결됨|Подключено к работающей ВМ|Adjuntado a instancia en vivo
liveStoppedToast|实机会话已停止|Live session stopped|實機會話已停止|ライブセッションを停止しました|라이브 세션 중지됨|Сеанс живого режима остановлен|Sesión en vivo detenida
liveDemoUnavailable|演示模式下不可启动实机 VM，请连接本地 Studio 服务。|Live VM requires a connected Studio server (unavailable in demo mode).|演示模式下不可啟動實機 VM，請連線本機 Studio 服務。|デモモードではライブ VM を起動できません。ローカル Studio に接続してください。|데모 모드에서는 라이브 VM을 시작할 수 없습니다. 로컬 Studio에 연결하세요.|Живая ВМ недоступна в демо-режиме. Подключите локальный Studio.|La VM en vivo requiere un servidor Studio conectado (no disponible en demo).
liveOpenControls|打开实机控制栏|Open Live Controls|開啟實機控制列|ライブ操作バーを開く|라이브 제어 막대 열기|Открыть панель ВМ|Abrir controles en vivo
liveVvBtn|实时 VV|Live VV|即時 VV|ライブ VV|라이브 VV|Живой VV|VV en vivo
liveVvTitle|实时 VV 检查器|Live VV Inspector|即時 VV 檢查器|ライブ VV インスペクタ|라이브 VV 검사기|Инспектор Live VV|Inspector VV en vivo
liveVvInactiveHint|启动或附加实机模式后，点击地图地格即可实时查看与修改 VM 中的原子变量。|Start or attach Live Mode, then click any tile to inspect & edit live VM atoms and vars.|啟動或附加實機模式後，點選地圖地格即可即時檢視與修改 VM 中的原子變數。|ライブモードを起動または接続後、タイルをクリックして VM の Atom と変数を直接編集できます。|라이브 모드를 시작하거나 연결한 뒤 칸을 클릭해 VM의 Atom과 변수를 실시간 편집하세요.|Запустите или подключите живой режим, затем нажмите на клетку для правки переменных ВМ.|Inicia o adjunta el modo en vivo y haz clic en cualquier casilla para inspeccionar y editar variables de la VM.
liveVvRefresh|刷新实时数据|Refresh live data|重新整理即時資料|ライブデータを更新|라이브 데이터 새로고침|Обновить данные|Actualizar datos
liveVvSpawnBrush|生成当前笔刷|Spawn Brush|生成目前筆刷|ブラシを生成|브러시 생성|Создать кисть|Generar pincel
liveVvSpawned|已在实机生成 {path}|Spawned {path} live|已在實機生成 {path}|ライブ上に {path} を生成しました|라이브에 {path} 생성됨|Создано в ВМ: {path}|Generado {path} en vivo
liveVvDeleted|已在实机删除 #{id}|Deleted live atom #{id}|已在實機刪除 #{id}|ライブ上の #{id} を削除しました|라이브 Atom #{id} 삭제됨|Удалён объект #{id}|Eliminado Atom #{id}
liveVvDeleteTip|从实机 VM 删除此可移动对象|Delete this movable atom in live VM|從實機 VM 刪除此可移動物件|ライブ VM からこのオブジェクトを削除|라이브 VM에서 이 이동 객체 삭제|Удалить этот объект из живой ВМ|Eliminar este objeto móvil de la VM
liveVvAtoms|实机原子|Live Atoms|實機原子|ライブ Atom|라이브 Atom|Живые объекты|Átomos en vivo
liveVvVars|实时变量|Live Vars|即時變數|ライブ変数|라이브 변수|Живые переменные|Variables en vivo
liveVvOwnVars|实例变量 (Own)|Own Vars|實例變數 (Own)|固有変数 (Own)|고유 변수 (Own)|Собственные|Propias
liveVvDefaultVars|默认/继承变量|Default Vars|預設／繼承變數|既定・継承変数|기본/상속 변수|По умолчанию|Por defecto
liveVvSetVar|实时写入变量|Set var live|即時寫入變數|変数を即時書込|변수 실시간 적용|Записать в ВМ|Aplicar en vivo
liveVvClickTileHint|点击地图地格以加载实机原子|Click a map tile to load live atoms|點選地圖地格以載入實機原子|タイルをクリックしてライブ Atom を読込|지도 칸을 클릭해 라이브 Atom 불러오기|Нажмите на клетку для загрузки объектов|Haz clic en una casilla para cargar átomos
liveVvEmptyTile|此地格暂无实机原子|No live atoms on this tile|此地格暫無實機原子|このタイルにライブ Atom はありません|이 칸에 라이브 Atom이 없습니다|В клетке нет живых объектов|Sin átomos en esta casilla
liveVvPickAtomHint|从上方选择一个实机原子查看变量|Select a live atom above to inspect vars|從上方選擇一個實機原子檢視變數|上から Atom を選んで変数を確認|위에서 라이브 Atom을 선택해 변수 확인|Выберите объект выше для просмотра переменных|Selecciona un átomo arriba para ver variables
tabInspector|检查器|Inspector|檢查器|インスペクタ|검사기|Инспектор|Inspector
tabLiveVv|实时 VV|Live VV|即時 VV|ライブ VV|라이브 VV|Живой VV|VV en vivo
noDmeBannerTitle|未检测到 .dme 源码|No .dme source|未偵測到 .dme 原始碼|.dme ソース未検出|.dme 소스 미감지|Исходник .dme не найден|Sin código .dme
noDmeBannerBody|未在当前工作区检测到 .dme 源码：仍可直接打开并无损编辑 .dmm（简化占位预览）。要使用真实图集、完整类型树与实机建图，请使用 dmrun studio --workspace <SS13源码目录> 启动，或先打开内置模板 examples/station-starter 体验。|No .dme source detected in this workspace: you can still open and losslessly edit .dmm maps with placeholder previews. For real DMI sprites, full type tree, and Live Mapping Mode, launch with dmrun studio --workspace <SS13-source-dir> or try the built-in examples/station-starter template.|未在目前工作區偵測到 .dme 原始碼：仍可直接開啟並無損編輯 .dmm（簡化佔位預覽）。要使用真實圖集、完整類型樹與實機建圖，請以 dmrun studio --workspace <SS13原始碼目錄> 啟動，或先開啟內建範本 examples/station-starter 體驗。|このワークスペースに .dme が見つかりません。.dmm の無損編集はそのまま可能です（簡易プレビュー）。実 DMI スプライト・完全な型ツリー・ライブマッピングには dmrun studio --workspace <SS13ソース> を指定するか、内蔵テンプレート examples/station-starter をお試しください。|이 작업 공간에서 .dme 소스가 감지되지 않았습니다. .dmm 파일의 무손실 편집은 그대로 가능합니다(간이 미리 보기). 실제 DMI 스프라이트, 전체 타입 트리, 라이브 매핑을 쓰려면 dmrun studio --workspace <SS13소스>로 실행하거나 내장 examples/station-starter 템플릿을 열어보세요.|В проекте не найден файл .dme: вы всё равно можете редактировать карты .dmm без потерь (упрощённый предпросмотр). Для реальных спрайтов DMI, дерева типов и живого режима запустите dmrun studio --workspace <папка-SS13> или откройте встроенный шаблон examples/station-starter.|No se detectó un .dme en este espacio: aún puedes editar mapas .dmm sin pérdidas (vista simplificada). Para sprites DMI reales, árbol completo y modo en vivo, inicia con dmrun studio --workspace <carpeta-SS13> o prueba la plantilla integrada examples/station-starter.
noDmeBannerDismiss|关闭提示|Dismiss notice|關閉提示|閉じる|닫기|Скрыть|Cerrar aviso`,ds=new Map(cs.split(`
`).map(s=>{let[e,...i]=s.split("|");return[e,i]}));function b(s){let e=["zh-Hans","en","zh-Hant","ja","ko","ru","es"].indexOf(document.documentElement.lang),i=ds.get(s);return i?.[e]||i?.[e===2?0:1]||i?.[0]||$r(s)}var at=30,Pn=8,Mn="dmrun.world2.favorites",Tn="dmrun.world2.recent",Cn=60,Ci=["/turf","/obj","/mob","/area"];function st(s,e,i,t){let r=s.width||24,n=s.getContext("2d");if(!n)return;if(n.clearRect(0,0,r,r),n.imageSmoothingEnabled=!1,e&&e.sw>0&&e.sh>0){let l=Math.min(r/e.sw,r/e.sh),d=Math.max(1,Math.round(e.sw*l)),u=Math.max(1,Math.round(e.sh*l)),h=Math.floor((r-d)/2),m=Math.floor((r-u)/2);try{n.drawImage(e.source,e.sx,e.sy,e.sw,e.sh,h,m,d,u);return}catch{}}let a=t?.kind??xe(i),o=a==="area"?Bt(i,.55):a==="turf"?i.includes("wall")||i.includes("closed")?"#4a5c72":i.includes("space")?"#0b1424":"#2f4a5c":a==="mob"?"#7b4e8d":i.includes("cable")?"#d9822b":i.includes("pipe")||i.includes("atmospherics")?"#3694c9":i.includes("door")||i.includes("airlock")?"#4ca89b":"#3d5e7a";n.fillStyle=o,n.fillRect(2,2,r-4,r-4),n.strokeStyle="rgba(255,255,255,0.22)",n.lineWidth=1,n.strokeRect(2.5,2.5,r-5,r-5);let c=a==="turf"?"T":a==="obj"?"O":a==="mob"?"M":a==="area"?"A":"?";n.fillStyle="rgba(255,255,255,0.85)",n.font=`600 ${Math.max(9,Math.round(r*.45))}px ui-monospace, monospace`,n.textAlign="center",n.textBaseline="middle",n.fillText(c,r/2,r/2+.5)}function Ln(s){try{let e=localStorage.getItem(s);if(!e)return[];let i=JSON.parse(e);return Array.isArray(i)?i.filter(t=>typeof t=="string"):[]}catch{return[]}}function En(s,e){try{localStorage.setItem(s,JSON.stringify(Array.from(e)))}catch{}}var Li=class{constructor(e,i,t){this.atlas=e;this.callbacks=i;this.searchInput=re("","search"),this.searchInput.className="wb-tree-search",this.searchInput.placeholder=b("treeSearchPlaceholder"),this.searchInput.setAttribute("aria-label",b("treeSearchPlaceholder")),this.searchInput.spellcheck=!1,this.countLabel=p("span","wb-tree-count mono","0"),this.pillsRow=p("div","wb-tree-pills"),this.buildPills(),this.spacer=p("div","wb-tree-spacer"),this.content=p("div","wb-tree-items"),this.spacer.append(this.content),this.viewport=p("div","wb-tree-viewport",this.spacer),this.viewport.setAttribute("role","tree");let r=p("div","wb-tree-search-wrap",this.searchInput,this.countLabel);this.root=p("div","wb-tree-panel",r,this.pillsRow,this.viewport),this.searchInput.addEventListener("input",()=>{clearTimeout(this.searchTimer),this.searchTimer=window.setTimeout(()=>{this.query=this.searchInput.value.trim().toLowerCase(),this.recomputeVisible(),this.viewport.scrollTop=0,this.renderVisible()},90)},{signal:t}),this.viewport.addEventListener("scroll",()=>{this.scrollRaf||(this.scrollRaf=requestAnimationFrame(()=>{this.scrollRaf=0,this.renderVisible()}))},{passive:!0,signal:t});let n=new ResizeObserver(()=>this.renderVisible());n.observe(this.viewport),this.unwatchAtlas=this.atlas.watch(()=>{this.thumbRaf||(this.thumbRaf=requestAnimationFrame(()=>{this.thumbRaf=0,this.refreshVisibleThumbs()}))}),t.addEventListener("abort",()=>{clearTimeout(this.searchTimer),cancelAnimationFrame(this.scrollRaf),cancelAnimationFrame(this.thumbRaf),n.disconnect(),this.unwatchAtlas()},{once:!0})}atlas;callbacks;root;searchInput;countLabel;pillsRow;viewport;spacer;content;index;fallbackPaths=new Set;nodeMap=new Map;rootNodes=[];expanded=new Set(Ci);favorites=new Set(Ln(Mn));recent=Ln(Tn);category="all";query="";activePath="";rows=[];scrollRaf=0;thumbRaf=0;searchTimer=0;unwatchAtlas;buildPills(){let e=[["all",b("catAll")],["turf","Turf"],["obj","Obj"],["mob","Mob"],["area","Area"],["favorites",b("catFavorites")],["recent",b("catRecent")]];this.pillsRow.replaceChildren(...e.map(([i,t])=>{let r=p("button","wb-pill",t);return r.type="button",r.dataset.cat=i,r.setAttribute("aria-pressed",String(this.category===i)),r.onclick=()=>{this.category=i;for(let n of this.pillsRow.querySelectorAll("button"))n.setAttribute("aria-pressed",String(n.dataset.cat===i));this.recomputeVisible(),this.viewport.scrollTop=0,this.renderVisible()},r}))}setData(e,i){this.index=e,this.fallbackPaths=new Set(i),this.rebuildTree(),this.recomputeVisible(),this.renderVisible()}setActivePath(e,i=!1){if(this.activePath=e,i&&e){let t=this.recent.indexOf(e);t>=0&&this.recent.splice(t,1),this.recent.unshift(e),this.recent.length>Cn&&(this.recent.length=Cn),En(Tn,this.recent),this.category==="recent"&&this.recomputeVisible()}this.renderVisible()}revealPath(e){this.activePath=e;let i=this.nodeMap.get(e);if(!i)return;let t=i.parentPath;for(;t;)this.expanded.add(t),t=this.nodeMap.get(t)?.parentPath??null;let r=()=>this.rows.findIndex(a=>a.node.path===e),n=r();if(n<0){this.query="",this.searchInput.value="",this.category="all";for(let a of this.pillsRow.querySelectorAll("button"))a.setAttribute("aria-pressed",String(a.dataset.cat==="all"));this.recomputeVisible(),n=r()}else this.recomputeVisible(),n=r();if(n>=0){let a=Math.max(0,n*at-this.viewport.clientHeight/2+at/2);this.viewport.scrollTop=a}this.renderVisible()}rebuildTree(){this.nodeMap.clear();let e=new Set(Ci);if(this.index?.types)for(let t of Object.keys(this.index.types))t.startsWith("/")&&e.add(t);for(let t of this.fallbackPaths)t.startsWith("/")&&e.add(t);let i=t=>{let r=this.nodeMap.get(t);if(r)return r;let n=this.index?.types[t],a=n?.kind??xe(t),o=t.lastIndexOf("/"),c=o>=0?t.slice(o+1):t,l=null;Ci.includes(t)||(n?.parent&&n.parent.startsWith("/")&&n.parent!==t?l=n.parent:o>0&&(l=t.slice(0,o)));let d=(t+(n?.name?" "+n.name:"")+(n?.desc?" "+n.desc:"")).toLowerCase(),u={path:t,segment:c||t,kind:a,parentPath:l,meta:n,children:[],searchHaystack:d};return this.nodeMap.set(t,u),l&&i(l).children.push(u),u};for(let t of e)(t==="/turf"||t.startsWith("/turf/")||t==="/obj"||t.startsWith("/obj/")||t==="/mob"||t.startsWith("/mob/")||t==="/area"||t.startsWith("/area/"))&&i(t);for(let t of this.nodeMap.values())t.children.length>1&&t.children.sort((r,n)=>r.segment.localeCompare(n.segment));if(this.rootNodes=Ci.map(t=>this.nodeMap.get(t)).filter(t=>!!t),this.nodeMap.size<120)for(let t of this.rootNodes){this.expanded.add(t.path);for(let r of t.children)this.expanded.add(r.path)}}recomputeVisible(){let e=[],i=this.query;if(this.category==="favorites"){let t=Array.from(this.favorites).map(r=>this.nodeMap.get(r)).filter(r=>!!r&&(!i||r.searchHaystack.includes(i))).sort((r,n)=>r.path.localeCompare(n.path));for(let r of t)e.push({node:r,depth:0,hasChildren:!1,expanded:!1,flatMode:!0})}else if(this.category==="recent")for(let t of this.recent){let r=this.nodeMap.get(t);r&&(i&&!r.searchHaystack.includes(i)||e.push({node:r,depth:0,hasChildren:!1,expanded:!1,flatMode:!0}))}else if(i){let t=i.split(/\s+/).filter(Boolean),r=[];for(let n of this.nodeMap.values()){if(this.category!=="all"&&n.kind!==this.category)continue;let a=!0;for(let l=0;l<t.length;l++)if(!n.searchHaystack.includes(t[l])){a=!1;break}if(!a)continue;let o=0,c=n.segment.toLowerCase();c===i?o+=100:c.startsWith(i)?o+=60:c.includes(i)&&(o+=30),n.meta?.name?.toLowerCase().includes(i)&&(o+=20),this.favorites.has(n.path)&&(o+=15),r.push({node:n,score:o})}r.sort((n,a)=>a.score-n.score||n.node.path.length-a.node.path.length||n.node.path.localeCompare(a.node.path));for(let n=0;n<r.length;n++)e.push({node:r[n].node,depth:0,hasChildren:!1,expanded:!1,flatMode:!0})}else{let t=this.category==="all"?this.rootNodes:this.rootNodes.filter(n=>n.kind===this.category),r=(n,a)=>{let o=n.children.length>0,c=this.expanded.has(n.path);if(e.push({node:n,depth:a,hasChildren:o,expanded:c,flatMode:!1}),o&&c)for(let l=0;l<n.children.length;l++)r(n.children[l],a+1)};for(let n of t)r(n,0)}this.rows=e,this.countLabel.textContent=String(e.length),this.spacer.style.height=`${e.length*at}px`}renderVisible(){let e=this.rows.length;if(e===0){this.content.style.transform="translateY(0px)",this.content.replaceChildren(p("div","wb-tree-empty muted",b("noMatchingTypes")));return}let i=this.viewport.clientHeight||420,t=this.viewport.scrollTop,r=Math.max(0,Math.floor(t/at)-Pn),n=Math.min(e,Math.ceil((t+i)/at)+Pn);this.content.style.transform=`translateY(${r*at}px)`;let a=document.createDocumentFragment();for(let o=r;o<n;o++){let c=this.rows[o],{node:l}=c,d=p("div","wb-tree-row");if(d.setAttribute("role","treeitem"),d.dataset.path=l.path,d.dataset.kind=l.kind,l.path===this.activePath&&d.classList.add("is-selected"),d.style.height=`${at}px`,d.style.paddingInlineStart=`${c.flatMode?6:c.depth*13+4}px`,d.title=l.meta?.name?`${l.meta.name}
${l.path}${l.meta.desc?`
`+l.meta.desc:""}`:l.path,d.draggable=!0,d.addEventListener("dragstart",x=>{x.dataTransfer?.setData("application/x-dmrun-prefab",JSON.stringify({path:l.path})),x.dataTransfer?.setData("text/plain",l.path)}),!c.flatMode){let x=p("button","wb-tree-twisty",c.hasChildren?c.expanded?"▾":"▸":"");x.type="button",x.tabIndex=-1,c.hasChildren||(x.style.visibility="hidden"),x.onclick=E=>{E.stopPropagation(),this.expanded.has(l.path)?this.expanded.delete(l.path):this.expanded.add(l.path),this.recomputeVisible(),this.renderVisible()},d.append(x)}let u=p("canvas","wb-tree-thumb");u.width=24,u.height=24,u.dataset.thumbPath=l.path,st(u,this.atlas.getTypeThumbnail(l.path),l.path,l.meta);let h=p("div","wb-tree-label"),m=p("span","wb-tree-name",(c.flatMode,l.segment));if(h.append(m),c.flatMode){let x=p("span","wb-tree-sub mono",l.path);h.append(x)}else if(l.meta?.name&&l.meta.name.toLowerCase()!==l.segment.toLowerCase()){let x=p("span","wb-tree-sub",l.meta.name);h.append(x)}let v=this.favorites.has(l.path),y=p("button","wb-tree-act"+(v?" is-fav":""),v?"★":"☆");y.type="button",y.tabIndex=-1,y.title=b("toggleFavorite"),y.onclick=x=>{x.stopPropagation(),this.favorites.has(l.path)?this.favorites.delete(l.path):this.favorites.add(l.path),En(Mn,this.favorites),this.category==="favorites"&&this.recomputeVisible(),this.renderVisible()};let w=p("button","wb-tree-act","+");w.type="button",w.tabIndex=-1,w.title=b("pinHotbar"),w.onclick=x=>{x.stopPropagation(),this.callbacks.onPinToHotbar(l.path)},d.onclick=()=>{this.setActivePath(l.path,!0),this.callbacks.onSelect(l.path)},d.ondblclick=()=>{!c.flatMode&&c.hasChildren&&(this.expanded.has(l.path)?this.expanded.delete(l.path):this.expanded.add(l.path),this.recomputeVisible(),this.renderVisible())},d.append(u,h,y,w),a.append(d)}this.content.replaceChildren(a)}refreshVisibleThumbs(){let e=this.content.querySelectorAll("canvas[data-thumb-path]");for(let i of e){let t=i.dataset.thumbPath;t&&st(i,this.atlas.getTypeThumbnail(t),t,this.index?.types[t])}}};var ps=[[9,"↖","NW (9)"],[1,"↑","N (1)"],[5,"↗","NE (5)"],[8,"←","W (8)"],null,[4,"→","E (4)"],[10,"↙","SW (10)"],[2,"↓","S (2)"],[6,"↘","SE (6)"]];function In(s){let e=s.trim();return e.length>=2&&e.startsWith('"')&&e.endsWith('"')?e.slice(1,-1):e}function Ht(s){let e=s.trim();return e==="null"?"null":e.startsWith('"')&&e.endsWith('"')?e:`"${e.replace(/\\/g,"\\\\").replace(/"/g,'\\"')}"`}function us(s){if(!s)return"#ffffff";let e=In(s).trim();return/^#[0-9a-fA-F]{6}$/.test(e)?e.toLowerCase():/^#[0-9a-fA-F]{3}$/.test(e)?("#"+e[1]+e[1]+e[2]+e[2]+e[3]+e[3]).toLowerCase():/^#[0-9a-fA-F]{8}$/.test(e)?e.slice(0,7).toLowerCase():"#ffffff"}function An(s,e){let i=[{name:"name",default:e?.name?Ht(e.name):'""',declared_on:"/atom",val_type:"text"},{name:"desc",default:e?.desc?Ht(e.desc):"null",declared_on:"/atom",val_type:"text"},{name:"icon",default:e?.icon?`'${e.icon}'`:"null",declared_on:"/atom",val_type:"resource"},{name:"icon_state",default:e?.icon_state?Ht(e.icon_state):'""',declared_on:"/atom",val_type:"text"},{name:"dir",default:String(e?.dir??2),declared_on:"/atom",val_type:"dir"},{name:"color",default:e?.color?Ht(e.color):"null",declared_on:"/atom",val_type:"color"},{name:"alpha",default:String(e?.alpha??255),declared_on:"/atom",val_type:"number"},{name:"layer",default:String(e?.layer??2),declared_on:"/atom",val_type:"number"},{name:"plane",default:String(e?.plane??0),declared_on:"/atom",val_type:"number"},{name:"pixel_x",default:String(e?.pixel_x??0),declared_on:"/atom",val_type:"number"},{name:"pixel_y",default:String(e?.pixel_y??0),declared_on:"/atom",val_type:"number"},{name:"density",default:e?.density?"1":"0",declared_on:"/atom",val_type:"bool"},{name:"opacity",default:e?.opacity?"1":"0",declared_on:"/atom",val_type:"bool"},{name:"invisibility",default:String(e?.invisibility??0),declared_on:"/atom",val_type:"number"}];return(s.includes("atmospherics")||e?.piping_layer!=null)&&i.push({name:"piping_layer",default:String(e?.piping_layer??2),declared_on:"/obj/machinery/atmospherics",val_type:"number"}),i}var Ei=class{constructor(e,i,t){this.atlas=e;this.cb=i;this.signal=t;this.headerEl=p("div","wb-insp-head"),this.stackSection=p("div","wb-insp-stack"),this.varSection=p("div","wb-insp-vars"),this.root=p("div","wb-insp-panel",this.headerEl,this.stackSection,this.varSection),this.unwatchAtlas=this.atlas.watch(()=>{this.thumbRaf||(this.thumbRaf=requestAnimationFrame(()=>{this.thumbRaf=0,this.refreshThumbs()}))}),t.addEventListener("abort",()=>{cancelAnimationFrame(this.thumbRaf),this.unwatchAtlas()},{once:!0})}atlas;cb;signal;root;headerEl;stackSection;varSection;tile=null;selectedStackIdx=0;varFilter="";typeVarsCache=new Map;inflightVars=new Map;unwatchAtlas;thumbRaf=0;datalistSeq=0;clearTypeVarsCache(){this.typeVarsCache.clear(),this.inflightVars.clear()}setTile(e){let i=!this.tile||!e||this.tile.x!==e.x||this.tile.y!==e.y;this.tile=e?{x:e.x,y:e.y}:null,i&&(this.selectedStackIdx=0),this.render()}refresh(){this.render()}async ensureTypeVars(e){let i=this.typeVarsCache.get(e);if(i)return i;let t=this.inflightVars.get(e);if(t)return t;let r=this.cb.getIndex(),n=r?.types[e],a=(async()=>{if(!W.demo)try{let c=await W.request("atelier/project/types-vars",{method:"POST",body:{paths:[e],...r?.dme?{dme:r.dme}:{}},signal:this.signal}),l;if(c&&"vars"in c&&Array.isArray(c.vars)?l=c.vars:c&&"types"in c&&c.types&&c.types[e]?.vars&&(l=c.types[e].vars),l&&l.length>0)return this.typeVarsCache.set(e,l),l}catch{}let o=An(e,n);return this.typeVarsCache.set(e,o),o})();this.inflightVars.set(e,a);try{return await a}finally{this.inflightVars.delete(e)}}getDefaultsMap(e){let i=this.typeVarsCache.get(e);if(!i)return;let t={};for(let r of i)t[r.name]=r.default;return t}render(){let e=this.cb.getDoc();if(!this.tile||!e.contains(this.tile.x,this.tile.y)){this.headerEl.replaceChildren(p("div","wb-insp-title",p("strong","",b("tileInspector"))),de(b("selectTileHint"))),this.stackSection.replaceChildren(),this.varSection.replaceChildren();return}let{x:i,y:t}=this.tile,r=e.getStack(i,t),n=r?.find(d=>d.kind==="area"),a=e.diffTiles.has(e.tileIndex(i,t)),o=n?p("span","wb-area-badge mono",n.path.split("/").slice(-2).join("/")):null;o&&n&&(o.title=n.path,o.style.borderColor=Bt(n.path,.8),o.style.background=Bt(n.path,.2));let c=p("button","wb-mini-btn",b("stamp"));c.type="button",c.title=b("stamp")+" (Shift+Alt+Click)",c.onclick=()=>this.cb.onCopyTileStamp(i,t);let l=p("button","wb-mini-btn",b("sanitizeTile"));if(l.type="button",l.title=b("sanitizeTileTip"),l.onclick=async()=>{if(!r)return;await Promise.all(r.map(u=>this.ensureTypeVars(u.path)));let d=e.sanitizeTile(i,t,u=>this.getDefaultsMap(u));d>0?(this.cb.onMutated(),N(b("sanitizedCount").replace("{n}",String(d)))):N(b("sanitizeNone"))},this.headerEl.replaceChildren(p("div","wb-insp-head-top",p("strong","",b("tileInspector")),Ae(`(${i}, ${t}, Z${e.z})`),a?p("span","wb-dirty-pill",b("editedBadge")):null),p("div","wb-insp-head-meta",o,c,l)),!r||r.length===0){this.stackSection.replaceChildren(de(b("hole"))),this.varSection.replaceChildren();return}this.selectedStackIdx>=r.length&&(this.selectedStackIdx=Math.max(0,r.length-1)),this.renderStackList(i,t,r),this.renderVarEditor(i,t,r,this.selectedStackIdx)}renderStackList(e,i,t){let r=this.cb.getDoc(),n=this.cb.getFilter(),a=this.cb.getIndex(),o=p("button","wb-mini-btn primary-ghost","+ "+b("addAtom"));o.type="button",o.title=b("addAtomTip"),o.onclick=()=>{let u=this.cb.getActiveBrush();if(r.addStackItem(e,i,u)){let h=r.getStack(e,i);if(h){let m=h.findIndex(v=>v.path===u.path);m>=0&&(this.selectedStackIdx=m)}this.cb.onMutated()}};let c=re("","text");c.className="wb-insp-add-input mono",c.placeholder="/obj/...",c.spellcheck=!1,c.onkeydown=u=>{if(u.key==="Enter"){let h=c.value.trim();h.startsWith("/")&&r.addStackItem(e,i,H(h))&&(c.value="",this.cb.onMutated())}};let l=p("div","wb-stack-list"),d=[];for(let u=t.length-1;u>=0;u--)t[u].kind!=="turf"&&t[u].kind!=="area"&&d.push(u);for(let u=0;u<t.length;u++)t[u].kind==="turf"&&d.push(u);for(let u=0;u<t.length;u++)t[u].kind==="area"&&d.push(u);for(let u of d){let h=t[u],m=a?.types[h.path],v=Oe(h,n,m),y=Ye(h,n,m),w=u===this.selectedStackIdx,x=p("div","wb-stack-item"+(w?" is-selected":"")+(v?"":" is-hidden"));x.dataset.kind=h.kind;let E=p("canvas","wb-stack-thumb");E.width=24,E.height=24,E.dataset.stackIdx=String(u);let S=this.atlas.resolveVisual(h),T=S?this.atlas.getSprite(S):this.atlas.getTypeThumbnail(h.path);st(E,T,h.path,m);let L=h.path.slice(h.path.lastIndexOf("/")+1)||h.path,M=h.vars.length,k=p("div","wb-stack-info",p("div","wb-stack-name",p("span","wb-kind-tag",h.kind.slice(0,1).toUpperCase()),p("span","",m?.name||L),M>0?p("span","wb-var-count mono",`${M}v`):null,v?null:p("span","wb-vis-tag",b("hiddenTag")),y?p("span","wb-vis-tag","🔒"):null),p("div","wb-stack-path mono",h.path));k.title=h.path;let B=p("div","wb-stack-acts"),_=p("button","wb-icon-mini","◎");_.type="button",_.title=b("pickAsBrush"),_.onclick=U=>{U.stopPropagation(),this.cb.onPickPrefab(h)};let O=p("button","wb-icon-mini","↑");O.type="button",O.title=b("moveUp"),O.disabled=u>=t.length-1||h.kind==="turf"||h.kind==="area",O.onclick=U=>{U.stopPropagation(),r.reorderStack(e,i,u,u+1)&&(this.selectedStackIdx=u+1,this.cb.onMutated())};let I=p("button","wb-icon-mini","↓");I.type="button",I.title=b("moveDown"),I.disabled=u<=0||h.kind==="turf"||h.kind==="area",I.onclick=U=>{U.stopPropagation(),r.reorderStack(e,i,u,u-1)&&(this.selectedStackIdx=u-1,this.cb.onMutated())};let F=p("button","wb-icon-mini","⧉");F.type="button",F.title=b("duplicateAtom"),F.disabled=h.kind==="turf"||h.kind==="area",F.onclick=U=>{U.stopPropagation(),r.duplicateStackItem(e,i,u)&&(this.selectedStackIdx=u+1,this.cb.onMutated())};let q=p("button","wb-icon-mini danger","×");q.type="button",q.title=b("remove"),q.disabled=h.kind==="turf"&&t.filter(U=>U.kind==="turf").length<=1||h.kind==="area"&&t.filter(U=>U.kind==="area").length<=1,q.onclick=U=>{U.stopPropagation(),r.deleteStackItem(e,i,u)&&(this.selectedStackIdx=Math.max(0,Math.min(this.selectedStackIdx,t.length-2)),this.cb.onMutated())},B.append(_,O,I,F,q),x.append(E,k,B),x.onclick=()=>{this.selectedStackIdx=u,this.render()},l.append(x)}this.stackSection.replaceChildren(p("div","wb-section-bar",p("h3","",`${b("tileStack")} (${t.length})`),o),l,p("div","wb-insp-quick-add",c))}renderVarEditor(e,i,t,r){let n=this.cb.getDoc(),a=t[r];if(!a){this.varSection.replaceChildren();return}let c=this.cb.getIndex()?.types[a.path],l=this.typeVarsCache.get(a.path);if(!l){let I=a.path;this.ensureTypeVars(I).then(()=>{if(this.signal.aborted)return;let F=this.tile?n.getStack(this.tile.x,this.tile.y):null;F?.[this.selectedStackIdx]?.path===I&&this.renderVarEditor(this.tile.x,this.tile.y,F,this.selectedStackIdx)})}let d=l??An(a.path,c),u=new Map;for(let I of d)u.set(I.name,I);let h=new Map;for(let I of a.vars)h.set(I.key,I.value);let m=re(this.varFilter,"search");m.className="wb-var-filter",m.placeholder=b("filterVars"),m.oninput=()=>{this.varFilter=m.value,L()};let v=p("button","wb-mini-btn",b("sanitizePrefab"));v.type="button",v.disabled=a.vars.length===0,v.onclick=()=>{let I={};for(let q of d)I[q.name]=q.default;let F=n.sanitizePrefab(e,i,r,I);F>0?(this.cb.onMutated(),N(b("sanitizedCount").replace("{n}",String(F)))):N(b("sanitizeNone"))};let y=p("div","wb-var-rows"),w=(I,F)=>{n.mutateVar(e,i,r,I,F)&&this.cb.onMutated()},x=h.get("icon"),E=x?x.trim().replace(/^['"]|['"]$/g,""):c?.icon??void 0,S=E?this.atlas.getSheetStates(E):void 0,T=(I,F,q)=>{let U=F!==void 0,Y=F??q?.default??"",Z=p("div","wb-var-row"+(U?" is-edited":"")),le=p("button","wb-var-reset","↺");le.type="button",le.title=b("resetDefault"),le.hidden=!U,le.onclick=()=>w(I,null);let fe=p("div","wb-var-head",p("span","wb-var-name mono",I),q?p("span","wb-var-def mono",`= ${q.default}`):null,le);q?.declared_on&&(fe.title=`${I} (${q.val_type}) · ${q.declared_on}`);let D=p("div","wb-var-ctrl");if(I==="dir"||q?.val_type==="dir"){let ee=Number(Y.trim()),ie=p("div","wb-compass");for(let G of ps){if(!G){ie.append(p("span","wb-compass-mid mono",Number.isFinite(ee)?String(ee):"·"));continue}let[ae,z,Le]=G,Me=p("button","wb-compass-btn"+(ee===ae?" is-active":""),z);Me.type="button",Me.title=Le,Me.onclick=()=>w(I,String(ae)),ie.append(Me)}D.append(ie)}else if(I==="color"||q?.val_type==="color"){let ee=re(us(Y),"color");ee.className="wb-color-swatch";let ie=re(Y,"text");ie.className="mono",ee.oninput=()=>{ie.value=`"${ee.value}"`},ee.onchange=()=>w(I,`"${ee.value}"`),ie.onchange=()=>{let G=ie.value.trim();w(I,G===""?null:G)},D.append(p("div","wb-color-row",ee,ie))}else if(I==="piping_layer"){let ee=Number(Y.trim()),ie=p("div","wb-pipe-pills");for(let G of[1,2,3,4,5]){let ae=p("button","wb-pipe-pill"+(ee===G?" is-active":""),`L${G}`);ae.type="button",ae.onclick=()=>w(I,String(G)),ie.append(ae)}D.append(ie)}else if(I==="alpha"){let ee=Math.max(0,Math.min(255,Number(Y.trim())||255)),ie=re(String(ee),"range");ie.min="0",ie.max="255";let G=re(String(ee),"number");G.min="0",G.max="255",G.className="mono wb-alpha-num",ie.oninput=()=>{G.value=ie.value},ie.onchange=()=>w(I,ie.value),G.onchange=()=>{let ae=Math.max(0,Math.min(255,Math.round(Number(G.value)||0)));w(I,String(ae))},D.append(p("div","wb-alpha-row",ie,G))}else if(I==="icon_state"){let ee=`wb-icon-states-${++this.datalistSeq}`,ie=re(In(Y),"text");if(ie.className="mono",ie.spellcheck=!1,S&&S.length>0){let G=p("datalist");G.id=ee;for(let ae of S.slice(0,300))G.append(new Option(ae,ae));ie.setAttribute("list",ee),D.append(G)}ie.onchange=()=>{let G=ie.value.trim();G?w(I,Ht(G)):w(I,'""')},D.append(ie)}else if(q?.val_type==="bool"){let ee=Y.trim()==="1"||Y.trim().toLowerCase()==="true",ie=p("button","wb-pipe-pill"+(ee?"":" is-active"),"0 (FALSE)"),G=p("button","wb-pipe-pill"+(ee?" is-active":""),"1 (TRUE)");ie.type=G.type="button",ie.onclick=()=>w(I,"0"),G.onclick=()=>w(I,"1"),D.append(p("div","wb-pipe-pills",ie,G))}else{let ee=re(Y,"text");ee.className="mono",ee.spellcheck=!1,ee.onchange=()=>{let ie=ee.value.trim();w(I,ie===""?null:ie)},D.append(ee)}return Z.append(fe,D),Z},L=()=>{let I=this.varFilter.trim().toLowerCase(),F=document.createDocumentFragment(),U=Array.from(h.keys()).filter(Z=>!I||Z.toLowerCase().includes(I));if(U.length>0){F.append(p("div","wb-var-group-title",`${b("editedVars")} (${U.length})`));for(let Z of U)F.append(T(Z,h.get(Z),u.get(Z)))}let Y=d.filter(Z=>!h.has(Z.name)&&(!I||Z.name.toLowerCase().includes(I)||Z.default.toLowerCase().includes(I)));if(Y.length>0){F.append(p("div","wb-var-group-title",`${b("inheritedVars")} (${Y.length})`));let Z=Y.slice(0,120);for(let le of Z)F.append(T(le.name,void 0,le));Y.length>Z.length&&F.append(de(b("moreVarsHint").replace("{n}",String(Y.length-Z.length))))}!U.length&&!Y.length&&F.append(de(b("noMatchingVars"))),y.replaceChildren(F)};L();let M=re("","text");M.placeholder=b("varKey"),M.className="mono",M.spellcheck=!1;let k=re("","text");k.placeholder=b("varValue"),k.className="mono",k.spellcheck=!1;let B=p("button","wb-mini-btn","+");B.type="button",B.title=b("addCustomVar");let _=()=>{let I=M.value.trim(),F=k.value.trim();if(!/^[A-Za-z_]\w*$/.test(I)){N(b("invalidVarName"),!0);return}w(I,F||"null"),M.value="",k.value=""};B.onclick=_,k.onkeydown=I=>{I.key==="Enter"&&_()};let O=p("div","wb-var-target mono",a.path);O.title=a.path,this.varSection.replaceChildren(p("div","wb-section-bar",p("h3","",b("varEditor")),v),O,m,y,p("div","wb-var-add-row",M,k,B))}refreshThumbs(){if(!this.tile)return;let i=this.cb.getDoc().getStack(this.tile.x,this.tile.y);if(!i)return;let t=this.cb.getIndex(),r=this.stackSection.querySelectorAll("canvas[data-stack-idx]");for(let n of r){let a=Number(n.dataset.stackIdx),o=i[a];if(!o)continue;let c=this.atlas.resolveVisual(o),l=c?this.atlas.getSprite(c):this.atlas.getTypeThumbnail(o.path);st(n,l,o.path,t?.types[o.path])}}};var Rn="dmrun.world2.hotbar.v1",yt=9,Dn={1:"↑",2:"↓",4:"→",8:"←",5:"↗",6:"↘",9:"↖",10:"↙"},hs=[{id:"common",nameKey:"hbCommon",items:[{label:"Floor",candidates:["/turf/open/floor/iron","/turf/open/floor/plasteel","/turf/simulated/floor/plasteel"],fallbackPattern:/\/turf\/.*floor/},{label:"Plating",candidates:["/turf/open/floor/plating","/turf/simulated/floor/plating"],fallbackPattern:/\/turf\/.*plating/},{label:"Wall",candidates:["/turf/closed/wall","/turf/simulated/wall"],fallbackPattern:/\/turf\/.*wall$/},{label:"R-Wall",candidates:["/turf/closed/wall/r_wall","/turf/simulated/wall/r_wall"],fallbackPattern:/\/turf\/.*r_wall/},{label:"Space",candidates:["/turf/open/space","/turf/space"],fallbackPattern:/\/turf\/.*space/},{label:"Airlock",candidates:["/obj/machinery/door/airlock","/obj/machinery/door/airlock/public"],fallbackPattern:/\/obj\/machinery\/door\/airlock/},{label:"Light",candidates:["/obj/machinery/light","/obj/machinery/light/small"],fallbackPattern:/\/obj\/machinery\/light/},{label:"Table",candidates:["/obj/structure/table","/obj/structure/table/reinforced"],fallbackPattern:/\/obj\/structure\/table/},{label:"Chair",candidates:["/obj/structure/chair","/obj/structure/chair/office"],fallbackPattern:/\/obj\/structure\/chair/}]},{id:"structure",nameKey:"hbStructure",items:[{label:"Wall",candidates:["/turf/closed/wall","/turf/simulated/wall"],fallbackPattern:/\/turf\/.*wall$/},{label:"R-Wall",candidates:["/turf/closed/wall/r_wall","/turf/simulated/wall/r_wall"],fallbackPattern:/\/turf\/.*r_wall/},{label:"Window",candidates:["/obj/structure/window/reinforced/fulltile","/obj/structure/window/fulltile","/obj/structure/window"],fallbackPattern:/\/obj\/structure\/window/},{label:"Grille",candidates:["/obj/structure/grille"],fallbackPattern:/\/obj\/structure\/grille/},{label:"Airlock",candidates:["/obj/machinery/door/airlock"],fallbackPattern:/\/obj\/machinery\/door\/airlock$/},{label:"GlassDoor",candidates:["/obj/machinery/door/airlock/public/glass","/obj/machinery/door/airlock/glass"],fallbackPattern:/\/obj\/machinery\/door\/airlock.*glass/},{label:"Firelock",candidates:["/obj/machinery/door/firedoor"],fallbackPattern:/\/obj\/machinery\/door\/firedoor/},{label:"ExtLock",candidates:["/obj/machinery/door/airlock/external"],fallbackPattern:/\/obj\/machinery\/door\/airlock\/external/},{label:"Lattice",candidates:["/obj/structure/lattice","/obj/structure/lattice/catwalk"],fallbackPattern:/\/obj\/structure\/lattice/}]},{id:"atmos",nameKey:"hbAtmos",items:[{label:"Supply",candidates:["/obj/machinery/atmospherics/pipe/smart/manifold4w/supply/hidden/layer4","/obj/machinery/atmospherics/pipe/simple/supply/hidden"],fallbackPattern:/\/obj\/machinery\/atmospherics\/pipe.*supply/},{label:"Scrub",candidates:["/obj/machinery/atmospherics/pipe/smart/manifold4w/scrubbers/hidden/layer2","/obj/machinery/atmospherics/pipe/simple/scrubbers/hidden"],fallbackPattern:/\/obj\/machinery\/atmospherics\/pipe.*scrub/},{label:"Pipe",candidates:["/obj/machinery/atmospherics/pipe/smart/manifold4w/general/visible","/obj/machinery/atmospherics/pipe/simple/general/visible"],fallbackPattern:/\/obj\/machinery\/atmospherics\/pipe/},{label:"Vent",candidates:["/obj/machinery/atmospherics/components/unary/vent_pump/on/layer4","/obj/machinery/atmospherics/unary/vent_pump/on"],fallbackPattern:/vent_pump/},{label:"Scrubber",candidates:["/obj/machinery/atmospherics/components/unary/vent_scrubber/on/layer2","/obj/machinery/atmospherics/unary/vent_scrubber/on"],fallbackPattern:/vent_scrubber/},{label:"AirAlarm",candidates:["/obj/machinery/airalarm/directional/north","/obj/machinery/airalarm"],fallbackPattern:/airalarm/},{label:"Disposal",candidates:["/obj/structure/disposalpipe/segment"],fallbackPattern:/\/obj\/structure\/disposalpipe\/segment/},{label:"Trunk",candidates:["/obj/structure/disposalpipe/trunk"],fallbackPattern:/\/obj\/structure\/disposalpipe\/trunk/},{label:"Bin",candidates:["/obj/machinery/disposal/bin","/obj/machinery/disposal"],fallbackPattern:/\/obj\/machinery\/disposal/}]},{id:"power",nameKey:"hbPower",items:[{label:"Cable",candidates:["/obj/structure/cable","/obj/structure/cable/yellow"],fallbackPattern:/\/obj\/structure\/cable/},{label:"APC",candidates:["/obj/machinery/power/apc/auto_name/directional/north","/obj/machinery/power/apc"],fallbackPattern:/\/obj\/machinery\/power\/apc/},{label:"Terminal",candidates:["/obj/machinery/power/terminal"],fallbackPattern:/\/obj\/machinery\/power\/terminal/},{label:"SMES",candidates:["/obj/machinery/power/smes/engineering","/obj/machinery/power/smes"],fallbackPattern:/\/obj\/machinery\/power\/smes/},{label:"Light",candidates:["/obj/machinery/light"],fallbackPattern:/\/obj\/machinery\/light/},{label:"FireAlarm",candidates:["/obj/machinery/firealarm/directional/north","/obj/machinery/firealarm"],fallbackPattern:/firealarm/},{label:"Console",candidates:["/obj/machinery/computer/communications","/obj/machinery/computer"],fallbackPattern:/\/obj\/machinery\/computer/},{label:"Closet",candidates:["/obj/structure/closet","/obj/structure/closet/crate"],fallbackPattern:/\/obj\/structure\/closet/},{label:"Area",candidates:["/area/station/hallway/primary","/area/station/maintenance/department","/area/space"],fallbackPattern:/\/area\/station/}]}];function _n(s){let e=s.slice(s.lastIndexOf("/")+1)||s;return e.length>10?e.slice(0,9)+"…":e}function bs(s,e,i){for(let t of s)if(e.has(t))return t;if(i&&e.size>0){for(let t of e)if(i.test(t))return t}return s[0]}var Ai=class{constructor(e,i,t){this.atlas=e;this.cb=i;this.pageTabsEl=p("div","wb-hb-pages"),this.slotsEl=p("div","wb-hb-slots");let r=p("button","wb-hb-nav","‹");r.type="button",r.title=b("prevPage")+" ([)",r.onclick=()=>this.stepPage(-1);let n=p("button","wb-hb-nav","›");n.type="button",n.title=b("nextPage")+" (])",n.onclick=()=>this.stepPage(1);let a=p("button","wb-hb-store",b("storeSlot"));a.type="button",a.title=b("storeSlotTip"),a.onclick=()=>this.storeCurrentBrush();let o=p("button","wb-hb-nav","+");o.type="button",o.title=b("newHotbarPage"),o.onclick=()=>this.addCustomPage();let c=p("div","wb-hb-head",r,this.pageTabsEl,n,o,a);this.root=p("div","wb-hotbar",c,this.slotsEl),this.loadPages(),this.render(),this.unwatchAtlas=this.atlas.watch(()=>{this.thumbRaf||(this.thumbRaf=requestAnimationFrame(()=>{this.thumbRaf=0,this.refreshThumbs()}))}),t.addEventListener("abort",()=>{cancelAnimationFrame(this.thumbRaf),this.unwatchAtlas()},{once:!0})}atlas;cb;root;pageTabsEl;slotsEl;pages=[];activePageIdx=0;activeSlotIdx=-1;unwatchAtlas;thumbRaf=0;userCustomized=!1;buildDefaultPages(e){return hs.map(i=>({id:i.id,name:b(i.nameKey),builtin:!0,slots:i.items.slice(0,yt).map(t=>{let r=bs(t.candidates,e,t.fallbackPattern);return{kind:"prefab",prefab:H(r),label:t.label}})}))}loadPages(){try{let e=localStorage.getItem(Rn);if(e){let i=JSON.parse(e);if(Array.isArray(i)&&i.length>0){this.pages=i.map(t=>({id:String(t.id||Math.random()),name:String(t.name||"Page"),builtin:!!t.builtin,slots:Array.from({length:yt},(r,n)=>t.slots?.[n]??null)})),this.userCustomized=!0;return}}}catch{}this.pages=this.buildDefaultPages(new Set)}savePages(){this.userCustomized=!0;try{localStorage.setItem(Rn,JSON.stringify(this.pages))}catch{}}syncAvailablePaths(e){this.userCustomized||e.size===0||(this.pages=this.buildDefaultPages(e),this.render())}stepPage(e){this.pages.length!==0&&(this.activePageIdx=(this.activePageIdx+e+this.pages.length)%this.pages.length,this.activeSlotIdx=-1,this.render())}selectSlot(e){let i=this.pages[this.activePageIdx];if(!i||e<0||e>=yt)return;let t=i.slots[e];if(!t){i.slots[e]=this.cloneSlot(this.cb.captureCurrent()),this.activeSlotIdx=e,this.savePages(),this.render(),N(b("slotSaved").replace("{n}",String(e+1)));return}this.activeSlotIdx=e,this.cb.onActivateSlot(this.cloneSlot(t)),this.render()}pinPath(e){let i=this.pages[this.activePageIdx];if(!i)return;let t={kind:"prefab",prefab:H(e),label:_n(e)},r=i.slots.findIndex(a=>a===null),n=r>=0?r:this.activeSlotIdx>=0?this.activeSlotIdx:yt-1;i.slots[n]=t,this.activeSlotIdx=n,this.savePages(),this.render(),N(b("slotSaved").replace("{n}",String(n+1)))}storeCurrentBrush(){let e=this.pages[this.activePageIdx];if(!e)return;let i=this.cloneSlot(this.cb.captureCurrent()),t=e.slots.findIndex(n=>n===null),r=t>=0?t:this.activeSlotIdx>=0?this.activeSlotIdx:0;e.slots[r]=i,this.activeSlotIdx=r,this.savePages(),this.render(),N(b("slotSaved").replace("{n}",String(r+1)))}addCustomPage(){let e=this.pages.length+1,i={id:`custom-${Date.now()}`,name:`${b("customPage")} ${e}`,builtin:!1,slots:new Array(yt).fill(null)};this.pages.push(i),this.activePageIdx=this.pages.length-1,this.activeSlotIdx=-1,this.savePages(),this.render()}cloneSlot(e){return e.kind==="prefab"?{kind:"prefab",prefab:Q(e.prefab),label:e.label}:{kind:"stamp",stack:we(e.stack)??[],label:e.label}}render(){this.pageTabsEl.replaceChildren(...this.pages.map((r,n)=>{let a=p("button","wb-hb-tab"+(n===this.activePageIdx?" is-active":""),r.name);return a.type="button",a.onclick=()=>{this.activePageIdx=n,this.activeSlotIdx=-1,this.render()},r.builtin||(a.oncontextmenu=o=>{o.preventDefault(),this.pages.length>1&&(this.pages.splice(n,1),this.activePageIdx=Math.max(0,Math.min(this.activePageIdx,this.pages.length-1)),this.savePages(),this.render())},a.title=b("rightClickRemovePage")),a}));let e=this.pages[this.activePageIdx],i=this.cb.getIndex(),t=document.createDocumentFragment();for(let r=0;r<yt;r++){let n=e?.slots[r]??null,a=p("button","wb-hb-slot"+(r===this.activeSlotIdx?" is-active":"")+(n?"":" is-empty"));a.type="button",a.dataset.slot=String(r);let o=p("span","wb-hb-key mono",String(r+1));if(n){let c=p("canvas","wb-hb-thumb");c.width=28,c.height=28,c.dataset.hbSlot=String(r),this.paintSlotThumb(c,n,i);let l=p("span","wb-hb-label",n.label),d=null;if(n.kind==="prefab"){let u=ve(n.prefab,"dir");u&&Dn[u]&&(d=p("span","wb-hb-dir",Dn[u])),a.title=`${n.prefab.path} (${b("rightClickClear")})`}else d=p("span","wb-hb-dir","⧉"),a.title=`${n.label} · ${n.stack.length} atoms (${b("rightClickClear")})`;a.append(o),d&&a.append(d),a.append(c,l)}else a.title=b("emptySlotTip"),a.append(o,p("span","wb-hb-plus","+"));a.onclick=()=>this.selectSlot(r),a.oncontextmenu=c=>{c.preventDefault(),e&&e.slots[r]&&(e.slots[r]=null,this.activeSlotIdx===r&&(this.activeSlotIdx=-1),this.savePages(),this.render())},a.ondragover=c=>{c.preventDefault(),a.classList.add("is-drop")},a.ondragleave=()=>a.classList.remove("is-drop"),a.ondrop=c=>{c.preventDefault(),a.classList.remove("is-drop");let l=c.dataTransfer?.getData("application/x-dmrun-prefab");if(!(!l||!e))try{let d=JSON.parse(l);d.path&&d.path.startsWith("/")&&(e.slots[r]={kind:"prefab",prefab:H(d.path),label:_n(d.path)},this.activeSlotIdx=r,this.savePages(),this.render())}catch{}},t.append(a)}this.slotsEl.replaceChildren(t)}paintSlotThumb(e,i,t){let r=i.kind==="prefab"?i.prefab:i.stack.find(o=>o.kind==="obj"||o.kind==="mob")??i.stack.find(o=>o.kind==="turf")??i.stack[0];if(!r)return;let n=this.atlas.resolveVisual(r),a=n?this.atlas.getSprite(n):this.atlas.getTypeThumbnail(r.path);st(e,a,r.path,t?.types[r.path])}refreshThumbs(){let e=this.pages[this.activePageIdx];if(!e)return;let i=this.cb.getIndex(),t=this.slotsEl.querySelectorAll("canvas[data-hb-slot]");for(let r of t){let n=Number(r.dataset.hbSlot),a=e.slots[n];a&&this.paintSlotThumb(r,a,i)}}};var nr=100;function fs(s,e,i){return e?i==="exact"?s===e:i==="subtype"?s===e||s.startsWith(e+"/"):s.toLowerCase().includes(e.toLowerCase()):!0}function ms(s,e,i){if(!e&&!i)return!0;let t=e.toLowerCase(),r=i.toLowerCase();for(let n of s.vars){let a=!t||n.key.toLowerCase()===t,o=!r||n.value.toLowerCase().includes(r);if(a&&o)return!0}return!1}function gs(s,e,i=5e4){let t=e.pathQuery.trim(),r=e.varKey.trim(),n=e.varValue.trim();if(!t&&!r&&!n)return{hits:[],truncated:!1};let a=e.allLoadedZ?s.getLoadedZLevels():[s.z],o=[],c=!1;for(let l of a)for(let d=1;d<=s.height;d++)for(let u=1;u<=s.width;u++){let h=s.getStack(u,d,l);if(h)for(let m=0;m<h.length;m++){let v=h[m];if(fs(v.path,t,e.matchMode)&&ms(v,r,n)){if(o.length>=i)return c=!0,{hits:o,truncated:c};o.push({x:u,y:d,z:l,stackIdx:m,prefab:v})}}}return{hits:o,truncated:c}}var Ii=class{constructor(e,i){this.cb=e;this.pathInput=re("","search"),this.pathInput.className="mono",this.pathInput.placeholder="/obj/machinery/door/airlock",this.pathInput.spellcheck=!1,this.modeSelect=gt([["contains",b("matchContains")],["subtype",b("matchSubtype")],["exact",b("matchExact")]],"contains"),this.varKeyInput=re("","text"),this.varKeyInput.className="mono",this.varKeyInput.placeholder=b("varKeyOptional"),this.varKeyInput.spellcheck=!1,this.varValInput=re("","text"),this.varValInput.className="mono",this.varValInput.placeholder=b("varValOptional"),this.varValInput.spellcheck=!1,this.allZCheck=re("","checkbox");let t=p("label","check wb-srch-check",this.allZCheck,b("searchAllZ")),r=p("button","primary wb-mini-btn",b("searchRun"));r.type="button",r.onclick=()=>this.runSearch();let n=p("button","wb-mini-btn",b("clearHighlight"));n.type="button",n.onclick=()=>this.clearHighlights();let a=p("button","wb-icon-mini","×");a.type="button",a.title="Esc",a.onclick=()=>this.close(),this.replaceModeSelect=gt([["path",b("replacePath")],["set_var",b("replaceSetVar")],["del_var",b("replaceDelVar")],["delete",b("replaceDeleteAtom")]],"path"),this.replaceValA=re("","text"),this.replaceValA.className="mono",this.replaceValA.placeholder="/obj/...",this.replaceValA.spellcheck=!1,this.replaceValB=re("","text"),this.replaceValB.className="mono",this.replaceValB.placeholder=b("varValue"),this.replaceValB.spellcheck=!1,this.replaceValB.hidden=!0,this.replaceModeSelect.onchange=()=>this.updateReplaceInputs();let o=p("button","wb-mini-btn danger",b("batchReplaceBtn"));o.type="button",o.onclick=()=>this.runBatchReplace(),this.summaryEl=p("div","wb-srch-summary muted",b("searchReady")),this.resultsEl=p("div","wb-srch-results"),this.pagerEl=p("div","wb-srch-pager");let c=h=>{h.key==="Enter"?(h.preventDefault(),this.runSearch()):h.key==="Escape"&&(h.preventDefault(),this.close())};for(let h of[this.pathInput,this.varKeyInput,this.varValInput])h.addEventListener("keydown",c,{signal:i});let l=p("div","wb-srch-head",p("strong","",b("globalSearchTitle")),a),d=p("div","wb-srch-form",p("div","wb-srch-row",this.pathInput,this.modeSelect),p("div","wb-srch-row",this.varKeyInput,this.varValInput),p("div","wb-srch-row wb-srch-actions",t,n,r)),u=p("details","wb-srch-replace",p("summary","",b("batchReplaceTitle")),p("div","wb-srch-replace-body",this.replaceModeSelect,this.replaceValA,this.replaceValB,o));this.root=p("section","wb-search-modal",l,d,u,this.summaryEl,this.resultsEl,this.pagerEl),this.root.hidden=!0}cb;root;pathInput;modeSelect;varKeyInput;varValInput;allZCheck;replaceModeSelect;replaceValA;replaceValB;summaryEl;resultsEl;pagerEl;hits=[];truncated=!1;page=0;activeHitIdx=-1;get isOpen(){return!this.root.hidden}open(e){this.root.hidden=!1,e&&!this.pathInput.value&&(this.pathInput.value=e),this.pathInput.focus(),this.pathInput.select()}close(){this.root.hidden=!0}toggle(e){this.isOpen?this.close():this.open(e)}updateReplaceInputs(){let e=this.replaceModeSelect.value;e==="path"?(this.replaceValA.hidden=!1,this.replaceValA.placeholder="/turf/... or /obj/...",this.replaceValB.hidden=!0):e==="set_var"?(this.replaceValA.hidden=!1,this.replaceValA.placeholder=b("varKey"),this.replaceValB.hidden=!1,this.replaceValB.placeholder=b("varValue")):e==="del_var"?(this.replaceValA.hidden=!1,this.replaceValA.placeholder=b("varKey"),this.replaceValB.hidden=!0):(this.replaceValA.hidden=!0,this.replaceValB.hidden=!0)}clearHighlights(){this.cb.getDoc().searchHighlights.clear(),this.hits=[],this.page=0,this.activeHitIdx=-1,this.summaryEl.textContent=b("searchReady"),this.resultsEl.replaceChildren(),this.pagerEl.replaceChildren(),this.cb.onHighlightsChanged()}syncHighlightsForActiveZ(){let e=this.cb.getDoc();e.searchHighlights.clear();for(let i of this.hits)i.z===e.z&&e.searchHighlights.add(e.tileIndex(i.x,i.y));this.cb.onHighlightsChanged()}runSearch(){let e=this.cb.getDoc(),i={pathQuery:this.pathInput.value,matchMode:this.modeSelect.value,varKey:this.varKeyInput.value,varValue:this.varValInput.value,allLoadedZ:this.allZCheck.checked},{hits:t,truncated:r}=gs(e,i);this.hits=t,this.truncated=r,this.page=0,this.activeHitIdx=-1,this.syncHighlightsForActiveZ(),this.renderResults()}renderResults(){let e=this.hits.length;if(e===0){this.summaryEl.textContent=b("searchNoHits"),this.resultsEl.replaceChildren(de(b("searchNoHits"))),this.pagerEl.replaceChildren();return}let i=Math.ceil(e/nr);this.page=Math.max(0,Math.min(this.page,i-1));let t=this.page*nr,r=Math.min(e,t+nr);this.summaryEl.textContent=b("searchHitCount").replace("{n}",String(e))+(this.truncated?" (50,000+)":"");let n=document.createDocumentFragment();for(let a=t;a<r;a++){let o=this.hits[a],c=o.prefab.vars.length?o.prefab.vars.slice(0,3).map(d=>`${d.key}=${d.value}`).join("; ")+(o.prefab.vars.length>3?" …":""):"",l=p("button","wb-srch-hit"+(a===this.activeHitIdx?" is-active":""),Ae(`(${o.x},${o.y},Z${o.z})`),p("span","wb-srch-hit-path mono",o.prefab.path),c?p("span","wb-srch-hit-vars mono",c):null);l.type="button",l.title=o.prefab.path+(c?`
${c}`:""),l.onclick=()=>{this.activeHitIdx=a,this.cb.onJumpTo(o.x,o.y,o.z),this.renderResults()},n.append(l)}if(this.resultsEl.replaceChildren(n),i>1){let a=p("button","wb-mini-btn","‹");a.type="button",a.disabled=this.page<=0,a.onclick=()=>{this.page--,this.renderResults()};let o=p("button","wb-mini-btn","›");o.type="button",o.disabled=this.page>=i-1,o.onclick=()=>{this.page++,this.renderResults()},this.pagerEl.replaceChildren(a,Ae(`${this.page+1} / ${i}`),o)}else this.pagerEl.replaceChildren()}runBatchReplace(){if(this.hits.length===0){N(b("searchNoHits"),!0);return}let e=this.replaceModeSelect.value,i=this.replaceValA.value.trim(),t=this.replaceValB.value.trim();if(e==="path"&&!/^\/[A-Za-z_][\w/]*$/.test(i)){N(b("invalidReplacePath"),!0);return}if((e==="set_var"||e==="del_var")&&!/^[A-Za-z_]\w*$/.test(i)){N(b("invalidVarName"),!0);return}let r=this.cb.getDoc(),n=new Map;for(let o of this.hits){let c=`${o.z}:${o.x}:${o.y}`,l=n.get(c);l||(l=[],n.set(c,l)),l.push(o)}let a=0;r.beginBatch("batch_replace");for(let o of n.values()){let{x:c,y:l,z:d}=o[0],u=r.getStack(c,l,d);if(!u)continue;let h=u.map(v=>({kind:v.kind,path:v.path,vars:v.vars.map(y=>({key:y.key,value:y.value}))}));o.sort((v,y)=>y.stackIdx-v.stackIdx);let m=!1;for(let v of o){let y=v.stackIdx;if(y<0||y>=h.length)continue;let w=h[y];if(e==="path")h[y]={kind:xe(i),path:i,vars:w.vars},m=!0,a++;else if(e==="set_var")h[y]=ye(w,i,t||"null"),m=!0,a++;else if(e==="del_var")w.vars.some(x=>x.key===i)&&(h[y]=ye(w,i,null),m=!0,a++);else if(e==="delete"){if(w.kind==="turf"||w.kind==="area")continue;h.splice(y,1),m=!0,a++}}m&&r.setTileStack(c,l,h,d)}r.commitBatch(),a>0?(this.cb.onMutated(),this.runSearch(),N(b("batchReplacedCount").replace("{n}",String(a)))):N(b("sanitizeNone"))}};var ne=1,X=2,K=4,te=8,On=[{dir:ne,opp:X,dx:0,dy:1},{dir:X,opp:ne,dx:0,dy:-1},{dir:K,opp:te,dx:1,dy:0},{dir:te,opp:K,dx:-1,dy:0}],Hn=/^\/obj\/structure\/cable(?:\/|$)/,vs=/^\/obj\/machinery\/atmospherics\/(?:pipe|components|unary|binary|trinary)(?:\/|$)/,ys=/^\/obj\/machinery\/atmospherics\/pipe\/(?:smart|simple|manifold|manifold4w)(?:\/|$)/,xs=/^\/obj\/machinery\/atmospherics\/pipe\/smart(?:\/|$)/,ws=/^\/obj\/structure\/disposalpipe(?:\/|$)/,ks=/^\/obj\/structure\/disposalpipe\/(?:segment|junction)(?:\/|$)/,xt=/\/layer_?([1-5])$/i;function $e(s,e){return`${s},${e}`}function Nn(s){if(!s)return"";let e=s.trim();return e.length>=2&&(e.startsWith('"')&&e.endsWith('"')||e.startsWith("'")&&e.endsWith("'"))?e.slice(1,-1).replace(/\\(["'\\])/g,"$1"):e}function sr(s){let e=s.trim();return e==="null"?"null":e.length>=2&&e.startsWith('"')&&e.endsWith('"')?e:`"${e.replace(/\\/g,"\\\\").replace(/"/g,'\\"')}"`}function Ss(s){switch(s){case ne:return X;case X:return ne;case K:return te;case te:return K;default:return 0}}function ar(s){let e=[];return s&ne&&e.push(ne),s&X&&e.push(X),s&K&&e.push(K),s&te&&e.push(te),e}function Ps(s,e){return s<=e?`${s}-${e}`:`${e}-${s}`}function pr(s,e,i,t,r){let n=[{x:s,y:e}],a=i-s,o=t-e,c=r??Math.abs(a)>=Math.abs(o),l=s,d=e,u=()=>{let m=a>0?1:-1;for(;l!==i;)l+=m,n.push({x:l,y:d})},h=()=>{let m=o>0?1:-1;for(;d!==t;)d+=m,n.push({x:l,y:d})};return c?(u(),h()):(h(),u()),n}function $n(s,e,i){if(s.length===0)return[{x:e,y:i}];let t=s.slice(),r=t[t.length-1];if(r.x===e&&r.y===i)return t;if(t.length>=2){let a=t[t.length-2];if(a.x===e&&a.y===i)return t.pop(),t}let n=pr(r.x,r.y,e,i);for(let a=1;a<n.length;a++){let o=n[a];if(t.length>=2){let c=t[t.length-2];if(c.x===o.x&&c.y===o.y){t.pop();continue}}t.push(o)}return t}function or(s){switch(s&15){case 0:return["0-2"];case ne:return["0-1"];case X:return["0-2"];case K:return["0-4"];case te:return["0-8"];case ne|X:return["1-2"];case K|te:return["4-8"];case ne|K:return["1-4"];case ne|te:return["1-8"];case X|K:return["2-4"];case X|te:return["2-8"];case ne|X|K:return["1-2","2-4"];case ne|X|te:return["1-2","2-8"];case ne|K|te:return["4-8","1-4"];case X|K|te:return["4-8","2-4"];case 15:return["1-2","4-8"];default:return["0-2"]}}function Ms(s,e){let i=Nn(wi(s,"icon_state"))||(e?.types[s.path]?.icon_state??""),t=/^([01248])-([01248])$/.exec(i.trim());if(t){let a=Number(t[1]),o=Number(t[2]),c=Math.min(a,o),l=Math.max(a,o);if(l>0)return{d1:c,d2:l,state:`${c}-${l}`,prefab:s}}let r=ve(s,"d1"),n=ve(s,"d2");if(r!==void 0&&n!==void 0){let a=Math.min(r,n),o=Math.max(r,n);if(o>0)return{d1:a,d2:o,state:`${a}-${o}`,prefab:s}}return null}function Vn(s){return Nn(s).trim().toLowerCase()}function Ts(s){return Hn.test(s)}function Fn(s,e){if(!Ts(s.path))return!1;let i=Vn(wi(s,"color")),t=Vn(e.color);if(s.path===e.basePath)return!(i&&t&&i!==t);let r=s.path==="/obj/structure/cable",n=e.basePath==="/obj/structure/cable";return r||n?!(i&&t&&i!==t):!1}function lr(s,e){let i=[{key:"icon_state",value:sr(e)}];return s.color&&s.color.trim()&&i.push({key:"color",value:sr(s.color.trim())}),H(s.basePath,i)}function Bn(s,e,i,t){let r=[],n=[],a=[],o=new Set;for(let d of s){if(!Fn(d,i)){r.push(Q(d));continue}let u=Ms(d,t);if(!u){r.push(Q(d));continue}u.d1>0&&u.d2>0?o.has(u.state)||(o.add(u.state),n.push(u)):u.d1===0&&u.d2>0&&a.push(u)}let c=0;for(let d of a)c|=d.d2;let l=[];if(n.length===0){let d=(e|c)&15,u=or(d);for(let h of u)l.push(lr(i,h))}else{let d=0,u=new Map,h=(x,E)=>{u.has(x)||u.set(x,new Set),u.has(E)||u.set(E,new Set),u.get(x).add(E),u.get(E).add(x)};for(let x of n)l.push(Q(x.prefab)),d|=x.d1|x.d2,h(x.d1,x.d2);let m=(x,E)=>{let S=Ps(x,E);o.has(S)||(o.add(S),l.push(lr(i,S)),d|=x|E,h(x,E))},v=(e|c)&~d&15,y=ar(v);if(y.length===1){let x=y[0],E=Ss(x),S=0;d&E?S=E:(x===K||x===te)&&d&X?S=X:(x===ne||x===X)&&d&K?S=K:S=ar(d)[0]??0,S>0?m(x,S):m(0,x)}else if(y.length===2)m(y[0],y[1]);else if(y.length>=3)for(let x of or(v)){let[E,S]=x.split("-").map(Number);m(E,S)}let w=ar(e&d);if(w.length>=2){let x=S=>{let T=new Set([S]),L=[S];for(;L.length;){let M=L.shift();for(let k of u.get(M)??[])T.has(k)||(T.add(k),L.push(k))}return T},E=x(w[0]);for(let S=1;S<w.length;S++)E.has(w[S])||(m(w[0],w[S]),E=x(w[0]))}}return ur(r,l)}function Wn(s,e){let i=e?.types[s.path],t=Vt(s,i);return t!==void 0&&t>=1&&t<=5?t:2}function cr(s){return xs.test(s)}function Cs(s){return vs.test(s)}function Ls(s){return ys.test(s)}function Es(s){switch(s&15){case 0:case ne:case X:case ne|X:return{shape:"simple",dir:X};case K:case te:case K|te:return{shape:"simple",dir:K};case ne|K:return{shape:"simple",dir:5};case X|K:return{shape:"simple",dir:6};case ne|te:return{shape:"simple",dir:9};case X|te:return{shape:"simple",dir:10};case X|K|te:return{shape:"manifold",dir:ne};case ne|K|te:return{shape:"manifold",dir:X};case ne|X|te:return{shape:"manifold",dir:K};case ne|X|K:return{shape:"manifold",dir:te};case 15:return{shape:"manifold4w",dir:X};default:return{shape:"simple",dir:X}}}function As(s,e,i,t,r,n,a){let o=s.path,c=ve(s,"dir")??e?.types[o]?.dir??X;if(!cr(o)&&/\/manifold4w(?:\/|$)/.test(o))return 15;if(!cr(o)&&/\/manifold(?:\/|$)/.test(o))return c===ne||c===X||c===K||c===te?15&~c:15&~X;if(c===5||c===6||c===9||c===10)return c;let l=c===K||c===te,d=l?K:ne,u=l?te:X;if(i&&t!==void 0&&r!==void 0&&n){let h=l?[t+1,r]:[t,r+1],m=l?[t-1,r]:[t,r-1],v=!a?.has($e(h[0],h[1]))&&i.contains(h[0],h[1])&&dr(i.getStack(h[0],h[1]),n,e),y=!a?.has($e(m[0],m[1]))&&i.contains(m[0],m[1])&&dr(i.getStack(m[0],m[1]),n,e);if(v&&!y)return d;if(y&&!v)return u}return d|u}function Is(s,e,i){let t;if(/\/(?:simple|manifold4w|manifold)(?:\/|$)/.test(s)?t=s.replace(/\/(?:simple|manifold4w|manifold)(?=\/|$)/,`/${e}`):t=`${s.replace(/\/+$/,"")}/${e}`,!i||i.types[t])return t;let r=t.replace(xt,"");if(i.types[r])return r;let n=`/obj/machinery/atmospherics/pipe/${e}`;return i.types[n]?n:t}function Rs(s,e,i){let t=xt.exec(s);if(t){let r=s.slice(0,t.index),n=`${r}/layer${e}`;if(i?.types[n])return{path:n,pathEncodesLayer:!0};if(Number(t[1])===e)return{path:s,pathEncodesLayer:!0};if(!i||i.types[r])return{path:r,pathEncodesLayer:!1}}else if(i&&e!==2){let r=`${s}/layer${e}`;if(i.types[r])return{path:r,pathEncodesLayer:!0}}return{path:s,pathEncodesLayer:!1}}function Un(s,e,i,t){let r=t?.path??e.basePath,{shape:n,dir:a}=Es(s),o=cr(r),c,l=!1;if(o){let h=Rs(r,e.pipingLayer,i);c=h.path,l=h.pathEncodesLayer}else{let h=r,m=xt.exec(h);m&&Number(m[1])!==e.pipingLayer&&(h=h.slice(0,m.index)),c=Is(h,n,i)}let d=t?{kind:xe(c),path:c,vars:t.vars.map(h=>({key:h.key,value:h.value}))}:H(c);d=ye(d,"dir",String(a));let u=i?.types[c]?.piping_layer;return e.pipingLayer!==2?d=ye(d,"piping_layer",String(e.pipingLayer)):l||typeof u=="number"&&u!==2?d=ye(d,"piping_layer","2"):d=ye(d,"piping_layer",null),e.color&&e.color.trim()&&!t&&(d=ye(d,"pipe_color",sr(e.color.trim()))),d}function zn(s,e,i,t,r,n,a,o,c){let l=[],d,u=0;for(let v of s)Ls(v.path)&&Wn(v,r)===i.pipingLayer?(u|=As(v,r,n,a,o,i,c),d||(d=v)):l.push(Q(v));if(t&&!d)return s.map(Q);let h=(e|u)&15,m=Un(h,i,r,t?d:void 0);return ur(l,[m])}function Ds(s){return ws.test(s)}function _s(s){return ks.test(s)}function Vs(s,e){let i=s.replace(/\/(?:segment|junction|broken)(?:\/.*)?$/,"")||"/obj/structure/disposalpipe",t=s.includes("/segment")?s:e?.types[`${i}/segment`]?`${i}/segment`:"/obj/structure/disposalpipe/segment",r=e?.types[`${i}/junction`]?`${i}/junction`:"/obj/structure/disposalpipe/junction";return{segment:t,junction:r}}function Bs(s,e){let i=s.path,t=ve(s,"dir")??e?.types[i]?.dir??X;if(/\/junction(?:\/|$)/.test(i))switch(t){case ne:return ne|X|K;case X:return ne|X|te;case K:return K|te|X;case te:return K|te|ne;default:return ne|X|K}return t===5||t===6||t===9||t===10?t:t===K||t===te?K|te:ne|X}function Xn(s,e,i){let{segment:t,junction:r}=Vs(e.basePath,i);switch(s&15){case 0:case ne:case X:case ne|X:return[H(t,[{key:"dir",value:String(X)}])];case K:case te:case K|te:return[H(t,[{key:"dir",value:String(K)}])];case ne|K:return[H(t,[{key:"dir",value:"5"}])];case X|K:return[H(t,[{key:"dir",value:"6"}])];case ne|te:return[H(t,[{key:"dir",value:"9"}])];case X|te:return[H(t,[{key:"dir",value:"10"}])];case ne|X|K:return[H(r,[{key:"dir",value:String(ne)}])];case ne|X|te:return[H(r,[{key:"dir",value:String(X)}])];case K|te|X:return[H(r,[{key:"dir",value:String(K)}])];case K|te|ne:return[H(r,[{key:"dir",value:String(te)}])];case 15:return[H(t,[{key:"dir",value:String(X)}]),H(t,[{key:"dir",value:String(K)}])];default:return[H(t,[{key:"dir",value:String(X)}])]}}function jn(s,e,i,t,r){let n=[],a=!1,o=0;for(let d of s)_s(d.path)?(a=!0,o|=Bs(d,r)):n.push(Q(d));if(t&&!a)return s.map(Q);let c=(e|o)&15,l=Xn(c,i,r);return ur(n,l)}function ur(s,e){let i=s.slice(),t=i.findIndex(r=>r.kind==="turf"||r.kind==="area");return t>=0?i.splice(t,0,...e):i.push(...e),i}function dr(s,e,i){return s?e.kind==="cable"?s.some(t=>Fn(t,e)):e.kind==="pipe"?s.some(t=>Cs(t.path)&&Wn(t,i)===e.pipingLayer):s.some(t=>Ds(t.path)):!1}function Gn(s){let e=[],i=new Map,t=new Map;for(let r of s){let n=Math.round(r.x),a=Math.round(r.y),o=$e(n,a);if(!i.has(o)){let c={x:n,y:a};i.set(o,c),e.push(c),t.set(o,0)}}for(let r of e){let n=$e(r.x,r.y),a=t.get(n)??0;for(let o of On)i.has($e(r.x+o.dx,r.y+o.dy))&&(a|=o.dir);t.set(n,a)}return{ordered:e,byKey:i,masks:t}}function Ri(s,e){let i=s.startsWith(e)?s.slice(e.length).replace(/^\/+/,""):s;return i?i.replace(/\//g," · "):s.split("/").at(-1)||s}function hr(s){let e=[{kind:"cable",basePath:"/obj/structure/cable",pipingLayer:2,label:"Default Cable"},{kind:"cable",basePath:"/obj/structure/cable/yellow",pipingLayer:2,color:"#ffd447",label:"Yellow"},{kind:"cable",basePath:"/obj/structure/cable/red",pipingLayer:2,color:"#ff4d4d",label:"Red (HV)"},{kind:"cable",basePath:"/obj/structure/cable/blue",pipingLayer:2,color:"#4da6ff",label:"Blue"},{kind:"cable",basePath:"/obj/structure/cable/green",pipingLayer:2,color:"#4dff88",label:"Green"}],i=[{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/smart/manifold4w/supply/hidden",pipingLayer:4,color:"#0099ff",label:"Smart Supply (hidden)"},{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/smart/manifold4w/scrubbers/hidden",pipingLayer:2,color:"#ff3333",label:"Smart Scrubbers (hidden)"},{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/smart/manifold4w/general/visible",pipingLayer:3,label:"Smart General (visible)"},{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/simple/supply/hidden",pipingLayer:2,label:"Classic Supply (hidden)"},{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/simple/scrubbers/hidden",pipingLayer:2,label:"Classic Scrubbers (hidden)"},{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/simple/general/visible",pipingLayer:2,label:"Classic General (visible)"}],t=[{kind:"disposal",basePath:"/obj/structure/disposalpipe/segment",pipingLayer:2,label:"Disposal Segment"}];if(!s?.types)return{cable:e,pipe:i,disposal:t};let r=Object.keys(s.types),n=[],a=new Set,o=["/obj/structure/cable","/obj/structure/cable/yellow","/obj/structure/cable/red","/obj/structure/cable/blue","/obj/structure/cable/green","/obj/structure/cable/orange","/obj/structure/cable/cyan","/obj/structure/cable/white"],c=k=>{if(a.has(k)||!s.types[k])return;a.add(k);let B=s.types[k];n.push({kind:"cable",basePath:k,pipingLayer:2,color:B?.color??void 0,label:k==="/obj/structure/cable"?"cable (default)":Ri(k,"/obj/structure/cable")})};for(let k of o)c(k);for(let k of r){if(n.length>=12)break;if(!Hn.test(k))continue;let B=k.slice(20);!B||B.split("/").length>3||/\/(?:debug|abstract|broken|multiz|coil)/i.test(B)||c(k)}let l=[],d=new Set,u="/obj/machinery/atmospherics/pipe/smart/manifold4w",h=[`${u}/supply/hidden`,`${u}/scrubbers/hidden`,`${u}/general/hidden`,`${u}/general/visible`,`${u}/supply/visible`,`${u}/scrubbers/visible`,`${u}/cyan/hidden`,`${u}/orange/hidden`,`${u}/yellow/hidden`,`${u}/green/hidden`,`${u}/purple/hidden`,`${u}/dark/hidden`],m=k=>{let B=k.replace(xt,""),_=s.types[B]?B:k;if(d.has(_))return;d.add(_);let O=s.types[_],I=O?.piping_layer,F=xt.exec(_),q=typeof I=="number"&&I>=1&&I<=5?I:F?Number(F[1]):_.includes("/supply")?4:_.includes("/scrubbers")?2:3;l.push({kind:"pipe",basePath:_,pipingLayer:q,color:O?.color??void 0,label:`Smart · ${Ri(_,u)}`})};for(let k of h)s.types[k]&&m(k);for(let k of r){if(l.length>=14)break;(k===u||k.startsWith(`${u}/`))&&m(k)}let v=[],y=new Set,w="/obj/machinery/atmospherics/pipe/simple",x=[`${w}/supply/hidden`,`${w}/scrubbers/hidden`,`${w}/hidden/supply`,`${w}/hidden/scrubbers`,`${w}/general/hidden`,`${w}/general/visible`,`${w}/visible`,`${w}/hidden`,w],E=k=>{let B=k.replace(xt,""),_=s.types[B]?B:k;if(y.has(_)||!s.types[_])return;y.add(_);let O=s.types[_],I=O?.piping_layer,F=typeof I=="number"&&I>=1&&I<=5?I:2;v.push({kind:"pipe",basePath:_,pipingLayer:F,color:O?.color??void 0,label:`Classic · ${Ri(_,w)}`})};for(let k of x)E(k);for(let k of r){if(v.length>=10)break;if(k===w||k.startsWith(`${w}/`)){if(/\/(?:insulated|heat_exchanging|abstract|broken)/i.test(k))continue;E(k)}}let S=[...l,...v],T=[],L=new Set,M=["/obj/structure/disposalpipe/segment",...r.filter(k=>/^\/obj\/structure\/disposalpipe\/segment(?:\/|$)/.test(k))];for(let k of M)if(!(L.has(k)||!s.types[k])&&(L.add(k),T.push({kind:"disposal",basePath:k,pipingLayer:2,label:Ri(k,"/obj/structure/disposalpipe")}),T.length>=6))break;return{cable:n.length?n:e,pipe:S.length?S:i,disposal:T.length?T:t}}function Yn(s,e,i,t){let r=e.filter(h=>s.contains(Math.round(h.x),Math.round(h.y)));if(r.length===0)return 0;let{ordered:n,byKey:a,masks:o}=Gn(r),c=new Map;for(let h of n){let m=$e(h.x,h.y),v=o.get(m)??0;for(let y of On){let w=h.x+y.dx,x=h.y+y.dy;if(!s.contains(w,x))continue;let E=$e(w,x);if(a.has(E))continue;let S=s.getStack(w,x);if(dr(S,i,t)){v|=y.dir;let T=c.get(E);T?T.addMask|=y.opp:c.set(E,{x:w,y:x,addMask:y.opp})}}o.set(m,v)}let l=new Set(a.keys()),d=[];for(let h of n){let m=s.getStack(h.x,h.y);if(!m)continue;let v=o.get($e(h.x,h.y))??0,y;i.kind==="cable"?y=Bn(m,v,i,t):i.kind==="pipe"?y=zn(m,v,i,!1,t,s,h.x,h.y,l):y=jn(m,v,i,!1,t),d.push({x:h.x,y:h.y,nextStack:y})}for(let h of c.values()){let m=s.getStack(h.x,h.y);if(!m)continue;let v;i.kind==="cable"?v=Bn(m,h.addMask,i,t):i.kind==="pipe"?v=zn(m,h.addMask,i,!0,t,s,h.x,h.y,l):v=jn(m,h.addMask,i,!0,t),d.push({x:h.x,y:h.y,nextStack:v})}let u=0;s.beginBatch(`smart_${i.kind}`);try{for(let h of d)s.setTileStack(h.x,h.y,h.nextStack)&&u++}finally{s.commitBatch()}return u}function zs(s,e,i){if(!s.length)return[];let{ordered:t,masks:r}=Gn(s),n=[];for(let a of t){let o=r.get($e(a.x,a.y))??0,c;e.kind==="cable"?c=or(o).map(l=>lr(e,l)):e.kind==="pipe"?c=[Un(o,e,i)]:c=Xn(o,e,i),n.push({x:a.x,y:a.y,prefabs:c})}return n}function br(s,e,i){let t=zs(s,e,i),r=[];for(let n of t)for(let a of n.prefabs)r.push(a);return r}var js=1500,Di=64;function Os(s){if(!s||!s.trim())return"";try{let e=new URL(s.trim(),window.location.origin);if(e.protocol==="http:"||e.protocol==="https:")return e.href}catch{}return""}function Nt(s){if(s==null)return"null";if(typeof s=="string")return s;if(typeof s=="number"||typeof s=="boolean")return String(s);try{return JSON.stringify(s)}catch{return String(s)}}function qn(s){if(!s||typeof s!="object")return null;let e=s,i=typeof e.path=="string"?e.path:typeof e.type=="string"?e.type:typeof e.type_path=="string"?e.type_path:"";if(!i)return null;let t=[];if(Array.isArray(e.vars)){for(let r of e.vars)if(r&&typeof r=="object"){let n=r,a=typeof n.key=="string"?n.key:typeof n.name=="string"?n.name:"";a&&t.push({key:a,value:Nt(n.value)})}}else if(e.vars&&typeof e.vars=="object")for(let[r,n]of Object.entries(e.vars))t.push({key:r,value:Nt(n)});return{kind:typeof e.kind=="string"&&e.kind?e.kind:xe(i),path:i,vars:t}}function Hs(s){let e=[];if(Array.isArray(s))e=s;else if(s&&typeof s=="object"){let t=s,r=t.atoms??t.objects??t.items??t.contents;if(Array.isArray(r))e=r;else{let n=[];Array.isArray(t.movables)&&n.push(...t.movables),t.turf&&typeof t.turf=="object"&&n.push(t.turf),t.area&&typeof t.area=="object"&&n.push(t.area),e=n}}if(!Array.isArray(e))return[];let i=[];for(let t of e){if(!t||typeof t!="object")continue;let r=t,n=r.id??r.obj_id??r.ref;if(n==null)continue;let a=String(r.path??r.type??r.type_path??"/datum");i.push({id:typeof n=="number"||typeof n=="string"?n:String(n),path:a,name:typeof r.name=="string"?r.name:void 0,icon_state:typeof r.icon_state=="string"?r.icon_state:void 0,dir:typeof r.dir=="number"?r.dir:void 0,kind:typeof r.kind=="string"?r.kind:xe(a)})}return i}function Ns(s){let e=s&&typeof s=="object"?s:{},i=String(e.id??e.obj_id??""),t=String(e.path??e.type??e.type_path??""),r=typeof e.name=="string"?e.name:"",n=new Map,a=(c,l)=>{if(!(!c||typeof c!="object")){if(Array.isArray(c)){for(let d of c){if(!d||typeof d!="object")continue;let u=d,h=typeof u.name=="string"?u.name:typeof u.key=="string"?u.key:"";if(!h)continue;let m=Nt(u.value),v=u.default!==void 0?Nt(u.default):void 0,y=typeof u.is_own=="boolean"?u.is_own:typeof u.modified=="boolean"?u.modified:typeof u.overridden=="boolean"?u.overridden:l,w=n.get(h);n.set(h,{name:h,value:m,defaultValue:v??w?.defaultValue??(y?void 0:m),isOwn:y||!!w?.isOwn})}return}for(let[d,u]of Object.entries(c)){let h=Nt(u),m=n.get(d);l?n.set(d,{name:d,value:h,defaultValue:m?.defaultValue,isOwn:!0}):m?m.defaultValue=h:n.set(d,{name:d,value:h,defaultValue:h,isOwn:!1})}}};a(e.default_vars??e.defaults,!1),a(e.vars,!1),a(e.own_vars??e.overrides??e.modified_vars,!0);let o=Array.from(n.values()).sort((c,l)=>c.isOwn!==l.isOwn?c.isOwn?-1:1:c.name.localeCompare(l.name));return{id:i,path:t,name:r,vars:o}}var _i=class{constructor(e,i){this.cb=e;this.signal=i;this.barEl=p("div","wb-live-bar"),this.barEl.hidden=!0,this.splitUrlBadge=p("span","wb-live-split-url mono",""),this.splitOpenTabLink=p("a","wb-icon-mini","↗"),this.splitOpenTabLink.target="_blank",this.splitOpenTabLink.rel="noopener noreferrer",this.splitOpenTabLink.title=b("liveOpenTab");let t=p("button","wb-icon-mini","↻");t.type="button",t.title=b("liveReloadView"),t.onclick=()=>{if(this.iframeLoadedUrl){let a=this.iframeLoadedUrl;this.iframeEl.src="about:blank",requestAnimationFrame(()=>{!this.signal.aborted&&this.splitOpen&&(this.iframeEl.src=a)})}};let r=p("button","wb-icon-mini","×");r.type="button",r.title=b("liveSplitClose"),r.onclick=()=>{this.setSplitOpen(!1)},this.iframeEl=p("iframe","wb-live-iframe"),this.iframeEl.setAttribute("title",b("liveWebGpuView")),this.iframeEl.setAttribute("allow","fullscreen; pointer-lock");let n=p("div","wb-live-split-head",p("span","wb-live-split-title",b("liveWebGpuView")),this.splitUrlBadge,p("div","wb-live-split-acts",t,this.splitOpenTabLink,r));this.splitPaneEl=p("section","wb-live-split",n,this.iframeEl),this.splitPaneEl.hidden=!0,this.splitResizerEl=p("div","wb2-resizer wb-live-split-resizer"),this.splitResizerEl.hidden=!0,this.wireSplitResizer(),this.vvHeadEl=p("div","wb-insp-head wb-vv-head"),this.vvAtomsEl=p("div","wb-vv-atoms-sec"),this.vvVarsEl=p("div","wb-vv-vars-sec"),this.vvPanelEl=p("div","wb-vv-panel",this.vvHeadEl,this.vvAtomsEl,this.vvVarsEl),i.addEventListener("abort",()=>{this.stopPolling()},{once:!0}),this.renderBar(),this.renderVvPanel()}cb;signal;barEl;splitPaneEl;splitResizerEl;vvPanelEl;barOpen=!1;splitOpen=!1;logsExpanded=!1;phase="idle";paused=!0;tick=0;httpUrl="";errorMsg="";bootLogs=[];snapshots=[];selectedSnapshot="";checkpointSeq=1;busyAction=!1;checkedInitialStatus=!1;attachUrlValue="http://127.0.0.1:8380";attachTokenValue="";checkpointInputValue="";pollTimer=0;pollInFlight=!1;iframeEl;iframeLoadedUrl="";splitUrlBadge;splitOpenTabLink;vvTile=null;vvAtoms=[];vvSelectedId=null;vvSelectedObj=null;vvTileLoading=!1;vvObjLoading=!1;vvVarFilter="";vvError="";renderedPhase=null;statusPillEl=null;pushBtnEl=null;bootTailEl=null;bootLogsEl=null;vvHeadEl;vvAtomsEl;vvVarsEl;get isOpen(){return this.barOpen}get isActive(){return this.phase==="booting"||this.phase==="ready"}get isReady(){return this.phase==="ready"}get isSplitOpen(){return this.splitOpen&&this.phase==="ready"&&!!this.httpUrl}get currentPhase(){return this.phase}toggleBar(){this.barOpen=!this.barOpen,this.barEl.hidden=!this.barOpen,this.barOpen&&!this.checkedInitialStatus&&!W.demo&&(this.checkedInitialStatus=!0,this.fetchStatus(!0)),this.renderBar(),this.cb.onStateChanged()}openBar(){this.barOpen||(this.barOpen=!0,this.barEl.hidden=!1,!this.checkedInitialStatus&&!W.demo&&(this.checkedInitialStatus=!0,this.fetchStatus(!0)),this.renderBar(),this.cb.onStateChanged())}setSplitOpen(e){let i=e&&this.phase==="ready"&&!!this.httpUrl;this.splitOpen=i,this.splitPaneEl.hidden=!i,this.splitResizerEl.hidden=!i,i&&this.syncIframeUrl(),this.renderBar(),this.cb.onStateChanged()}notifyDocDirtyChanged(){this.barOpen&&this.phase==="ready"&&this.renderBar()}onTileSelected(e){if(!e)return;let i=this.cb.getDoc().z,t=!this.vvTile||this.vvTile.x!==e.x||this.vvTile.y!==e.y||this.vvTile.z!==i;this.vvTile={x:e.x,y:e.y,z:i},this.phase==="ready"&&t?this.inspectLiveTile(e.x,e.y,i):t&&this.renderVvPanel()}async inspectLiveTile(e,i,t=this.cb.getDoc().z){if(this.vvTile={x:e,y:i,z:t},this.phase!=="ready"){this.renderVvPanel();return}this.vvTileLoading=!0,this.vvError="",this.renderVvPanel();try{let r=await W.request("atelier/live/vv/tile",{query:{x:e,y:i,z:t},signal:this.signal});if(this.signal.aborted||!this.vvTile||this.vvTile.x!==e||this.vvTile.y!==i||this.vvTile.z!==t)return;if(this.vvAtoms=Hs(r),this.vvSelectedId&&this.vvAtoms.some(n=>String(n.id)===this.vvSelectedId))this.inspectLiveObj(this.vvSelectedId);else if(this.vvAtoms.length>0){let n=String(this.vvAtoms[0].id);this.vvSelectedId=n,this.inspectLiveObj(n)}else this.vvSelectedId=null,this.vvSelectedObj=null}catch(r){if(this.signal.aborted)return;this.vvError=r.message||b("error"),this.vvAtoms=[],this.vvSelectedId=null,this.vvSelectedObj=null}finally{this.vvTileLoading=!1,this.renderVvPanel()}}async inspectLiveObj(e){let i=String(e);if(this.vvSelectedId=i,this.phase==="ready"){this.vvObjLoading=!0,this.renderVvPanel();try{let t=await W.request("atelier/live/vv/obj",{query:{id:i},signal:this.signal});if(this.signal.aborted||this.vvSelectedId!==i)return;this.vvSelectedObj=Ns(t)}catch(t){if(this.signal.aborted)return;N(t.message||b("error"),!0)}finally{this.vvObjLoading=!1,this.renderVvPanel()}}}startPolling(){this.pollTimer||this.signal.aborted||(this.pollTimer=window.setInterval(()=>{if(this.signal.aborted){this.stopPolling();return}this.phase==="booting"||this.phase==="ready"?this.fetchStatus(!1):this.stopPolling()},js))}stopPolling(){this.pollTimer&&(clearInterval(this.pollTimer),this.pollTimer=0)}applyStatus(e){let i=(e.state??e.status??"").toLowerCase(),t=this.phase;i==="error"||i==="failed"||e.error?(this.phase="error",this.errorMsg=e.error||b("liveStartError"),this.stopPolling()):i==="starting"||i==="booting"||i==="compiling"?(this.phase="booting",this.errorMsg="",this.startPolling()):i==="ready"||i==="paused"||i==="running"||e.active===!0?(this.phase="ready",this.errorMsg="",this.startPolling()):(this.phase="idle",this.errorMsg="",this.stopPolling(),this.splitOpen&&(this.splitOpen=!1,this.splitPaneEl.hidden=!0,this.splitResizerEl.hidden=!0)),typeof e.paused=="boolean"?this.paused=e.paused:i==="paused"?this.paused=!0:(i==="running"||e.running===!0)&&(this.paused=!1),typeof e.tick=="number"&&Number.isFinite(e.tick)&&(this.tick=e.tick);let r=Os(e.http_url??e.target_url??e.url);r?this.httpUrl=r:this.phase==="idle"&&(this.httpUrl="",this.iframeLoadedUrl="",this.iframeEl.src="about:blank");let n=e.boot_logs??e.logs;Array.isArray(n)&&(this.bootLogs=n.slice(-200));let a=e.snapshots??e.checkpoints;if(Array.isArray(a)&&(this.snapshots=a,a.length>0&&!a.includes(this.selectedSnapshot)&&(this.selectedSnapshot=a[a.length-1])),this.splitOpen&&this.phase==="ready"&&this.httpUrl&&this.syncIframeUrl(),t!=="ready"&&this.phase==="ready"){let o=this.cb.getSelectedTile();o&&this.inspectLiveTile(o.x,o.y,this.cb.getDoc().z)}this.renderBar(t!==this.phase),t!==this.phase&&(this.renderVvPanel(),this.cb.onStateChanged())}syncIframeUrl(){this.httpUrl&&(this.splitUrlBadge.textContent=this.httpUrl,this.splitOpenTabLink.href=this.httpUrl,this.iframeLoadedUrl!==this.httpUrl&&(this.iframeLoadedUrl=this.httpUrl,this.iframeEl.src=this.httpUrl))}async fetchStatus(e=!1){if(!(this.pollInFlight||this.signal.aborted||W.demo)){this.pollInFlight=!0;try{let i=await W.request("atelier/live/status",{signal:this.signal});if(this.signal.aborted)return;this.applyStatus(i??{})}catch(i){if(this.signal.aborted)return;if(!e){let t=i.status;(t===404||t===501)&&this.stopPolling()}}finally{this.pollInFlight=!1}}}async startManaged(){if(!this.busyAction){if(W.demo){N(b("liveDemoUnavailable"),!0);return}this.busyAction=!0,this.errorMsg="",this.phase="booting",this.logsExpanded=!0,this.renderBar(),this.cb.onStateChanged();try{let e=this.cb.getDoc(),i=this.cb.getIndex(),t=await W.request("atelier/live/start",{method:"POST",body:{...i?.dme?{dme:i.dme}:{},...e.path?{map_path:e.path}:{},start_paused:!0},signal:this.signal});if(this.signal.aborted)return;this.applyStatus(t??{state:"booting"}),(this.phase==="booting"||this.phase==="ready")&&this.startPolling(),N(b("liveStartedToast"))}catch(e){if(this.signal.aborted)return;this.phase="error",this.errorMsg=e.message||b("liveStartError"),this.stopPolling(),N(this.errorMsg,!0)}finally{this.busyAction=!1,this.renderBar(),this.renderVvPanel(),this.cb.onStateChanged()}}}async attachExisting(){if(this.busyAction)return;if(W.demo){N(b("liveDemoUnavailable"),!0);return}let e=this.attachUrlValue.trim();if(!e){N(b("liveAttachUrlHint"),!0);return}this.busyAction=!0,this.errorMsg="",this.phase="booting",this.renderBar(),this.cb.onStateChanged();try{let i=await W.request("atelier/live/start",{method:"POST",body:{target_url:e,...this.attachTokenValue.trim()?{admin_token:this.attachTokenValue.trim()}:{}},signal:this.signal});if(this.signal.aborted)return;this.applyStatus(i??{state:"ready",http_url:e}),(this.phase==="booting"||this.phase==="ready")&&this.startPolling(),N(b("liveAttachedToast"))}catch(i){if(this.signal.aborted)return;this.phase="error",this.errorMsg=i.message||b("liveStartError"),this.stopPolling(),N(this.errorMsg,!0)}finally{this.busyAction=!1,this.renderBar(),this.renderVvPanel(),this.cb.onStateChanged()}}async stop(){this.stopPolling(),this.busyAction=!0,this.renderBar();try{W.demo||await W.request("atelier/live/stop",{method:"POST",body:{},signal:this.signal})}catch(e){this.signal.aborted||N(e.message||b("error"),!0)}finally{this.busyAction=!1,this.phase="idle",this.paused=!0,this.tick=0,this.httpUrl="",this.iframeLoadedUrl="",this.iframeEl.src="about:blank",this.bootLogs=[],this.errorMsg="",this.splitOpen=!1,this.splitPaneEl.hidden=!0,this.splitResizerEl.hidden=!0,this.vvAtoms=[],this.vvSelectedId=null,this.vvSelectedObj=null,this.renderBar(),this.renderVvPanel(),this.cb.onStateChanged(),N(b("liveStoppedToast"))}}async runLivePost(e,i={},t){if(!(this.busyAction||this.signal.aborted)){this.busyAction=!0,this.renderBar();try{let r=await W.request(e,{method:"POST",body:i,signal:this.signal});return this.signal.aborted?void 0:(r&&typeof r=="object"&&(typeof r.paused=="boolean"&&(this.paused=r.paused),typeof r.tick=="number"&&(this.tick=r.tick),Array.isArray(r.snapshots)&&(this.snapshots=r.snapshots)),t&&N(t),r)}catch(r){this.signal.aborted||N(r.message||b("error"),!0);return}finally{this.busyAction=!1,this.renderBar()}}}async togglePauseResume(){this.paused?await this.runLivePost("atelier/live/resume",{})!==void 0&&(this.paused=!1,this.renderBar()):await this.runLivePost("atelier/live/pause",{})!==void 0&&(this.paused=!0,this.renderBar())}async stepTicks(e){await this.runLivePost("atelier/live/step",{ticks:e})!==void 0&&(this.paused=!0,await this.fetchStatus(!0),this.vvTile&&this.inspectLiveTile(this.vvTile.x,this.vvTile.y,this.vvTile.z))}async saveCheckpoint(){let i=this.checkpointInputValue.trim()||`pre-test-${this.checkpointSeq++}`;await this.runLivePost("atelier/live/snapshot/save",{name:i},b("liveCheckpointSaved").replace("{name}",i))!==void 0&&(this.snapshots.includes(i)||(this.snapshots=[...this.snapshots,i]),this.selectedSnapshot=i,this.checkpointInputValue="",this.renderBar())}async rewindCheckpoint(){let e=this.selectedSnapshot||this.snapshots[this.snapshots.length-1];if(!e){N(b("liveNoCheckpoint"),!0);return}await this.runLivePost("atelier/live/snapshot/restore",{name:e},b("liveRewound").replace("{name}",e))!==void 0&&(this.paused=!0,await this.fetchStatus(!0),this.vvTile&&this.inspectLiveTile(this.vvTile.x,this.vvTile.y,this.vvTile.z))}async pushEditsToLive(){let e=this.cb.getDoc(),i=e.buildDiffEdits(!1);if(i.length===0){let r=this.cb.getSelectionRect();if(r){let n=Math.min(Di,r.width),a=Math.min(Di,r.height);for(let o=0;o<a;o++)for(let c=0;c<n;c++){let l=r.x+c,d=r.y+o,u=e.getStack(l,d);u&&i.push({x:l,y:d,z:e.z,stack:u.map(Q)})}}else{let n=this.cb.getSelectedTile();if(n){let a=e.getStack(n.x,n.y);a&&i.push({x:n.x,y:n.y,z:e.z,stack:a.map(Q)})}}}if(i.length===0){N(b("liveNothingToPush"));return}await this.runLivePost("atelier/live/patch",{edits:i},b("livePushedToast").replace("{n}",String(i.length)))!==void 0&&this.vvTile&&this.inspectLiveTile(this.vvTile.x,this.vvTile.y,this.vvTile.z)}async captureFromLive(){if(this.busyAction||this.signal.aborted)return;let e=this.cb.getDoc(),i=this.cb.getViewportCaptureBounds(),t=Math.max(1,Math.min(e.width,Math.round(i.x))),r=Math.max(1,Math.min(e.height,Math.round(i.y))),n=i.z||e.z,a=Math.max(1,Math.min(Di,e.width-t+1,Math.round(i.width))),o=Math.max(1,Math.min(Di,e.height-r+1,Math.round(i.height)));this.busyAction=!0,this.renderBar();try{let c=await W.request("atelier/live/capture",{method:"POST",body:{x:t,y:r,z:n,width:a,height:o},signal:this.signal});if(this.signal.aborted)return;let l=this.applyCaptureResponse(e,c,t,r,n,a,o);l>0&&this.cb.onDocMutated(),N(b("liveCapturedToast").replace("{n}",String(l)).replace("{w}",String(a)).replace("{h}",String(o)))}catch(c){this.signal.aborted||N(c.message||b("error"),!0)}finally{this.busyAction=!1,this.renderBar()}}applyCaptureResponse(e,i,t,r,n,a,o){if(!i||typeof i!="object")return 0;let c=0;e.beginBatch("live_capture");try{let l=Array.isArray(i.tiles)?i.tiles:Array.isArray(i.edits)?i.edits:null;if(l)for(let d=0;d<l.length;d++){let u=l[d];if(u){if(!Array.isArray(u)&&typeof u=="object"&&"stack"in u){let h=u,m=Number(h.x),v=Number(h.y),y=h.z!==void 0?Number(h.z):n,x=(Array.isArray(h.stack)?h.stack:[]).map(qn).filter(E=>E!==null);Number.isFinite(m)&&Number.isFinite(v)&&x.length>0&&e.hasZLoaded(y)&&e.setTileStack(m,v,x,y)&&c++;continue}if(Array.isArray(u)&&d<a*o){let h=d%a,m=Math.floor(d/a),v=t+h,y=r+m,w=u.map(qn).filter(x=>x!==null);w.length>0&&e.hasZLoaded(n)&&e.setTileStack(v,y,w,n)&&c++}}}}finally{e.commitBatch()}return c}async setLiveVar(e,i,t){if(i.trim())try{if(await W.request("atelier/live/vv/set",{method:"POST",body:{id:/^\d+$/.test(e)?Number(e):e,var:i.trim(),value:t},signal:this.signal}),this.signal.aborted)return;N(`VV ${i.trim()} = ${t}`),await this.inspectLiveObj(e)}catch(r){this.signal.aborted||N(r.message||b("error"),!0)}}async spawnActiveBrushLive(){if(!this.vvTile)return;let e=this.cb.getActiveBrush();try{if(await W.request("atelier/live/vv/spawn",{method:"POST",body:{path:e.path,x:this.vvTile.x,y:this.vvTile.y,z:this.vvTile.z,...e.vars.length?{vars:e.vars}:{}},signal:this.signal}),this.signal.aborted)return;N(b("liveVvSpawned").replace("{path}",e.path)),await this.inspectLiveTile(this.vvTile.x,this.vvTile.y,this.vvTile.z)}catch(i){this.signal.aborted||N(i.message||b("error"),!0)}}async deleteLiveAtom(e){try{if(await W.request("atelier/live/vv/delete",{method:"POST",body:{id:typeof e=="string"&&/^\d+$/.test(e)?Number(e):e},signal:this.signal}),this.signal.aborted)return;this.vvSelectedId===String(e)&&(this.vvSelectedId=null,this.vvSelectedObj=null),N(b("liveVvDeleted").replace("{id}",String(e))),this.vvTile&&await this.inspectLiveTile(this.vvTile.x,this.vvTile.y,this.vvTile.z)}catch(i){this.signal.aborted||N(i.message||b("error"),!0)}}renderBar(e=!0){if(!e&&this.renderedPhase===this.phase){let S=document.activeElement,T=S!==null&&this.barEl.contains(S)&&(S instanceof HTMLInputElement||S instanceof HTMLSelectElement);if(this.phase==="ready"&&T&&this.statusPillEl){let L=(this.paused?b("livePausedStatus"):b("liveRunningStatus")).replace("{tick}",String(this.tick));if(this.statusPillEl.textContent=L,this.statusPillEl.className=`wb-live-pill ${this.paused?"is-paused":"is-running"} mono`,this.pushBtnEl){let M=this.cb.getDoc().totalChangedTiles,k=M>0?`${b("livePushMap")} (${M})`:b("livePushMap");this.pushBtnEl.textContent="↑ "+k}return}if(this.phase==="booting"&&this.bootTailEl){this.bootTailEl.textContent=this.bootLogs[this.bootLogs.length-1]??"",this.bootLogsEl&&(this.bootLogsEl.textContent=this.bootLogs.length?this.bootLogs.join(`
`):b("liveBootingWait"),this.bootLogsEl.scrollTop=this.bootLogsEl.scrollHeight);return}}if(this.renderedPhase=this.phase,this.statusPillEl=null,this.pushBtnEl=null,this.bootTailEl=null,this.bootLogsEl=null,this.barEl.dataset.phase=this.phase,this.phase==="idle"){let S=p("button","wb-live-btn primary","▶ "+b("liveLaunchManaged"));S.type="button",S.disabled=this.busyAction,S.onclick=()=>{this.startManaged()};let T=re(this.attachUrlValue,"text");T.className="wb-live-url-inp mono",T.placeholder="http://127.0.0.1:8380",T.oninput=()=>{this.attachUrlValue=T.value};let L=re(this.attachTokenValue,"password");L.className="wb-live-tok-inp mono",L.placeholder=b("liveAdminTokenOpt"),L.oninput=()=>{this.attachTokenValue=L.value};let M=p("button","wb-live-btn",b("liveAttachBtn"));M.type="button",M.disabled=this.busyAction,M.onclick=()=>{this.attachExisting()},T.onkeydown=L.onkeydown=O=>{O.key==="Enter"&&(O.preventDefault(),this.attachExisting())};let k=p("button","wb-icon-mini","×");k.type="button",k.title=b("close"),k.onclick=()=>{this.barOpen=!1,this.barEl.hidden=!0,this.cb.onStateChanged()};let B=this.cb.getIndex()?.dme,_=B?p("span","wb-live-dme-hint mono",B.split(/[\\/]/).at(-1)||B):null;this.barEl.replaceChildren(p("div","wb-live-bar-row",p("span","wb-live-pill is-idle",b("liveMode")),S,_,p("span","wb2-sep"),p("span","wb-live-lbl",b("liveAttachLabel")),T,L,M,p("span","wb-live-spacer"),k));return}if(this.phase==="booting"){let S=p("button","wb-live-btn",this.logsExpanded?b("liveHideLogs"):b("liveShowLogs"));S.type="button",S.onclick=()=>{this.logsExpanded=!this.logsExpanded,this.renderBar()};let T=p("button","wb-live-btn danger",b("liveStop"));T.type="button",T.disabled=this.busyAction,T.onclick=()=>{this.stop()};let L=this.bootLogs.length?this.bootLogs.join(`
`):b("liveBootingWait"),M=p("span","wb-live-boot-tail mono",this.bootLogs[this.bootLogs.length-1]??""),k=this.logsExpanded?p("pre","wb-live-logs mono",L):null;this.bootTailEl=M,this.bootLogsEl=k;let B=p("div","wb-live-bar-row",p("span","wb-live-spinner"),p("span","wb-live-pill is-booting",b("liveBooting")),M,p("span","wb-live-spacer"),S,T);k?this.barEl.replaceChildren(B,k):this.barEl.replaceChildren(B),k&&(k.scrollTop=k.scrollHeight);return}if(this.phase==="error"){let S=p("button","wb-live-btn primary",b("liveRetry"));S.type="button",S.onclick=()=>{this.startManaged()};let T=p("button","wb-live-btn",b("liveBackIdle"));T.type="button",T.onclick=()=>{this.phase="idle",this.errorMsg="",this.renderBar(),this.cb.onStateChanged()};let L=this.bootLogs.length?p("pre","wb-live-logs mono",this.bootLogs.slice(-30).join(`
`)):null,M=p("div","wb-live-bar-row",p("span","wb-live-pill is-error",b("liveError")),p("span","wb-live-err-msg",this.errorMsg),p("span","wb-live-spacer"),S,T);L?this.barEl.replaceChildren(M,L):this.barEl.replaceChildren(M);return}let i=(this.paused?b("livePausedStatus"):b("liveRunningStatus")).replace("{tick}",String(this.tick)),t=p("span",`wb-live-pill ${this.paused?"is-paused":"is-running"} mono`,i);this.statusPillEl=t;let r=p("button",`wb-live-btn ${this.paused?"primary":""}`,this.paused?"▶ "+b("liveResume"):"⏸ "+b("livePause"));r.type="button",r.disabled=this.busyAction,r.onclick=()=>{this.togglePauseResume()};let n=p("button","wb-live-btn mono","+1");n.type="button",n.title=b("liveStep1Tip"),n.disabled=this.busyAction,n.onclick=()=>{this.stepTicks(1)};let a=p("button","wb-live-btn mono","+10");a.type="button",a.title=b("liveStep10Tip"),a.disabled=this.busyAction,a.onclick=()=>{this.stepTicks(10)};let o=re(this.checkpointInputValue,"text");o.className="wb-live-ck-inp mono",o.placeholder=`pre-test-${this.checkpointSeq}`,o.oninput=()=>{this.checkpointInputValue=o.value};let c=p("button","wb-live-btn",b("liveSaveCheckpoint"));c.type="button",c.disabled=this.busyAction,c.onclick=()=>{this.saveCheckpoint()};let l=p("select","wb-live-snap-sel mono");if(this.snapshots.length===0)l.add(new Option(b("liveNoSnapshotsOpt"),"")),l.disabled=!0;else{for(let S of this.snapshots)l.add(new Option(S,S));(!this.selectedSnapshot||!this.snapshots.includes(this.selectedSnapshot))&&(this.selectedSnapshot=this.snapshots[this.snapshots.length-1]),l.value=this.selectedSnapshot,l.onchange=()=>{this.selectedSnapshot=l.value}}let d=p("button","wb-live-btn wb-live-rewind","⏪ "+b("liveRewind"));d.type="button",d.disabled=this.busyAction||this.snapshots.length===0,d.onclick=()=>{this.rewindCheckpoint()};let u=this.cb.getDoc().totalChangedTiles,h=u>0?`${b("livePushMap")} (${u})`:b("livePushMap"),m=p("button","wb-live-btn","↑ "+h);m.type="button",m.title=b("livePushTip"),m.disabled=this.busyAction,m.onclick=()=>{this.pushEditsToLive()},this.pushBtnEl=m;let v=p("button","wb-live-btn","↓ "+b("liveCaptureMap"));v.type="button",v.title=b("liveCaptureTip"),v.disabled=this.busyAction,v.onclick=()=>{this.captureFromLive()};let y=p("button","wb-live-btn",b("liveSplitToggle"));y.type="button",y.setAttribute("aria-pressed",String(this.splitOpen)),y.disabled=!this.httpUrl,y.onclick=()=>this.setSplitOpen(!this.splitOpen);let w=p("a","wb-live-btn wb-live-link","↗ "+b("liveOpenTab"));this.httpUrl?(w.href=this.httpUrl,w.target="_blank",w.rel="noopener noreferrer"):w.setAttribute("aria-disabled","true");let x=p("button","wb-live-btn",b("liveVvBtn"));x.type="button",x.onclick=()=>{this.cb.onRequestVvFocus();let S=this.cb.getSelectedTile();S&&this.inspectLiveTile(S.x,S.y,this.cb.getDoc().z)};let E=p("button","wb-live-btn danger",b("liveStop"));E.type="button",E.disabled=this.busyAction,E.onclick=()=>{this.stop()},this.barEl.replaceChildren(p("div","wb-live-bar-row",t,p("div","wb-live-grp",r,n,a),p("span","wb2-sep"),p("div","wb-live-grp",o,c,l,d),p("span","wb2-sep"),p("div","wb-live-grp",m,v),p("span","wb2-sep"),p("div","wb-live-grp",y,w,x,E)))}renderVvPanel(){if(this.phase!=="ready"){let v=p("button","wb-mini-btn primary",b("liveOpenControls"));v.type="button",v.onclick=()=>this.openBar(),this.vvHeadEl.replaceChildren(p("div","wb-insp-head-top",p("strong","",b("liveVvTitle"))),de(b("liveVvInactiveHint"))),this.vvAtomsEl.replaceChildren(v),this.vvVarsEl.replaceChildren();return}let e=this.vvTile??(this.cb.getSelectedTile()?{...this.cb.getSelectedTile(),z:this.cb.getDoc().z}:null),i=p("button","wb-mini-btn","↻");i.type="button",i.title=b("liveVvRefresh"),i.disabled=!e||this.vvTileLoading,i.onclick=()=>{e&&this.inspectLiveTile(e.x,e.y,e.z)};let t=p("button","wb-mini-btn primary-ghost","+ "+b("liveVvSpawnBrush"));t.type="button",t.title=this.cb.getActiveBrush().path,t.disabled=!e,t.onclick=()=>{this.spawnActiveBrushLive()},this.vvHeadEl.replaceChildren(p("div","wb-insp-head-top",p("strong","",b("liveVvTitle")),e?Ae(`(${e.x}, ${e.y}, Z${e.z})`):de(b("selectTileHint"))),p("div","wb-insp-head-meta",i,t));let r=p("div","wb-stack-list wb-vv-atom-list");if(this.vvTileLoading)r.append(de(b("loading")));else if(this.vvError)r.append(p("div","wb-vv-err",this.vvError));else if(!e)r.append(de(b("liveVvClickTileHint")));else if(this.vvAtoms.length===0)r.append(de(b("liveVvEmptyTile")));else for(let v of this.vvAtoms){let y=String(v.id),w=v.path||v.type||"/datum",x=v.kind||xe(w),E=y===this.vvSelectedId,T=x!=="turf"&&x!=="area"?p("button","wb-icon-mini danger","×"):null;T&&(T.type="button",T.title=b("liveVvDeleteTip"),T.onclick=M=>{M.stopPropagation(),this.deleteLiveAtom(v.id)});let L=p("div","wb-stack-item wb-vv-atom"+(E?" is-selected":""),p("span","wb-vv-id mono",`#${y}`),p("div","wb-stack-info",p("div","wb-stack-name",v.name||w.split("/").at(-1)||w),p("div","wb-stack-path mono",w)),T);L.onclick=()=>{this.inspectLiveObj(y)},r.append(L)}if(this.vvAtomsEl.replaceChildren(p("div","wb-section-bar",p("h3","",`${b("liveVvAtoms")} (${this.vvAtoms.length})`)),r),!this.vvSelectedId){this.vvVarsEl.replaceChildren(de(b("liveVvPickAtomHint")));return}let n=this.vvSelectedObj,a=re(this.vvVarFilter,"search");a.className="wb-var-filter",a.placeholder=b("filterVars"),a.oninput=()=>{this.vvVarFilter=a.value,this.renderVvVarRows(c)};let o=p("button","wb-icon-mini","↻");o.type="button",o.title=b("liveVvRefresh"),o.onclick=()=>{this.vvSelectedId&&this.inspectLiveObj(this.vvSelectedId)};let c=p("div","wb-var-rows");this.vvObjLoading&&!n?c.append(de(b("loading"))):this.renderVvVarRows(c);let l=re("","text");l.className="mono",l.placeholder=b("varKey");let d=re("","text");d.className="mono",d.placeholder=b("varValue");let u=p("button","wb-mini-btn primary","✓");u.type="button",u.title=b("liveVvSetVar");let h=()=>{if(!this.vvSelectedId)return;let v=l.value.trim();if(!/^[A-Za-z_][A-Za-z0-9_]*$/.test(v)){N(b("invalidVarName"),!0);return}this.setLiveVar(this.vvSelectedId,v,d.value.trim()||"null"),l.value="",d.value=""};u.onclick=h,d.onkeydown=v=>{v.key==="Enter"&&(v.preventDefault(),h())};let m=[p("div","wb-section-bar",p("h3","",`${b("liveVvVars")} #${this.vvSelectedId}`),o)];n?.path&&m.push(p("div","wb-var-target mono",n.path)),m.push(a,c,p("div","wb-var-add-row",l,d,u)),this.vvVarsEl.replaceChildren(...m)}renderVvVarRows(e){let i=this.vvSelectedObj;if(!i){e.replaceChildren(de(b("loading")));return}let t=this.vvVarFilter.trim().toLowerCase(),r=t?i.vars.filter(l=>l.name.toLowerCase().includes(t)||l.value.toLowerCase().includes(t)):i.vars,n=r.filter(l=>l.isOwn),a=r.filter(l=>!l.isOwn),o=document.createDocumentFragment(),c=l=>{let d=re(l.value,"text");d.className="mono wb-vv-val-inp";let u=p("button","wb-icon-mini","✓");u.type="button",u.title=b("liveVvSetVar");let h=()=>{if(!this.vvSelectedId)return;let v=d.value.trim();v!==l.value&&this.setLiveVar(this.vvSelectedId,l.name,v||"null")};u.onclick=h,d.onkeydown=v=>{v.key==="Enter"&&(v.preventDefault(),h())};let m=p("div","wb-var-row"+(l.isOwn?" is-edited":""),p("div","wb-var-head",p("span","wb-var-name mono",l.name),l.defaultValue!==void 0&&l.isOwn?p("span","wb-var-def mono",`= ${l.defaultValue}`):null),p("div","wb-var-ctrl wb-vv-var-ctrl",d,u));o.append(m)};if(n.length>0){o.append(p("div","wb-var-group-title",`${b("liveVvOwnVars")} (${n.length})`));for(let l of n)c(l)}if(a.length>0){o.append(p("div","wb-var-group-title",`${b("liveVvDefaultVars")} (${a.length})`));let l=t?120:60;for(let d of a.slice(0,l))c(d);a.length>l&&o.append(de(b("moreVarsHint").replace("{n}",String(a.length-l))))}r.length===0&&o.append(de(b("noMatchingVars"))),e.replaceChildren(o)}wireSplitResizer(){let e=!1,i=0,t=0;this.splitResizerEl.addEventListener("pointerdown",n=>{n.button===0&&(e=!0,i=n.clientX,t=this.splitPaneEl.getBoundingClientRect().width||420,this.splitResizerEl.setPointerCapture(n.pointerId),this.splitResizerEl.classList.add("is-dragging"),this.iframeEl.style.pointerEvents="none")},{signal:this.signal}),this.splitResizerEl.addEventListener("pointermove",n=>{if(!e)return;let a=this.splitPaneEl.closest(".wb2");if(!a)return;let o=i-n.clientX,c=Math.max(320,Math.round(a.getBoundingClientRect().width*.65)),l=Math.max(260,Math.min(c,Math.round(t+o)));a.style.setProperty("--wb-live-w",`${l}px`)},{signal:this.signal});let r=()=>{e&&(e=!1,this.splitResizerEl.classList.remove("is-dragging"),this.iframeEl.style.pointerEvents="")};this.splitResizerEl.addEventListener("pointerup",r,{signal:this.signal}),this.splitResizerEl.addEventListener("pointercancel",r,{signal:this.signal})}};var Kn=`/* DMRun World Studio 2.0 — 3-Pane SS13 Map Editor Workbench */

.atelier-top { justify-content: space-between; gap: 10px; }
.atelier-top h1 { font-size: 23px; margin: 0; }
.main:has(.wb) { padding: 10px clamp(10px, 1.5vw, 24px) 14px; max-width: 2400px; }
.atelier:has(.wb) { gap: 10px; }
.world-root { min-width: 0; }

.wb.wb2 {
  --wb-left-w: 268px;
  --wb-right-w: 292px;
  --wb-live-w: 440px;
  --wb-h: clamp(540px, calc(100dvh - 146px), 1180px);
  display: flex;
  flex-direction: column;
  height: var(--wb-h);
  min-width: 0;
  isolation: isolate;
  border: 1px solid var(--bs);
  border-radius: 10px;
  background: var(--sf);
  overflow: hidden;
  box-shadow: 0 18px 48px rgba(0, 8, 20, 0.34);
  font-size: 12px;
}

[data-embed="1"] .wb.wb2 {
  --wb-h: clamp(480px, calc(100dvh - 96px), 1200px);
}

.wb.wb2.wb-focus {
  position: fixed;
  inset: 0;
  z-index: 30;
  height: 100dvh;
  border: 0;
  border-radius: 0;
}

body:has(.wb-focus) {
  overflow: hidden;
}

/* --- Top Command Bar --- */
.wb2-topbar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 6px 10px;
  background: var(--s2);
  border-bottom: 1px solid var(--bd);
  flex: none;
  min-width: 0;
  flex-wrap: wrap;
}

.wb2-top-left,
.wb2-top-right {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  flex-wrap: wrap;
}

.wb-title {
  max-width: 26vw;
  overflow: hidden;
  white-space: nowrap;
  text-overflow: ellipsis;
  font-size: 14px;
  font-weight: 680;
  letter-spacing: 0.01em;
  display: inline-flex;
  align-items: center;
}

.wb-title::before {
  content: "";
  display: inline-block;
  width: 8px;
  height: 8px;
  border-radius: 2.5px;
  border: 2px solid var(--tl);
  margin-right: 7px;
  flex: none;
}

.wb[data-dirty="true"] .wb-title::before {
  background: var(--ac);
  border-color: var(--ac);
}

.wb2-chip {
  padding: 2px 7px;
  border-radius: 4px;
  background: var(--sf);
  border: 1px solid var(--bd);
  color: var(--tm);
  font-size: 11px;
  white-space: nowrap;
}

.wb2-z-select {
  width: auto !important;
  min-width: 58px;
  padding: 3px 6px !important;
  font-size: 11px;
  min-height: 26px;
  background: var(--sf) !important;
  border-color: var(--bs) !important;
  color: var(--tl) !important;
  font-weight: 600;
}

.wb2-dme-badge {
  min-height: 26px;
  padding: 2px 8px;
  font-size: 11px;
  border-radius: 99px;
  background: var(--sf);
  border: 1px solid var(--bd);
  color: var(--tm);
  white-space: nowrap;
}

.wb2-dme-badge.is-ready {
  color: var(--tl);
  border-color: color-mix(in srgb, var(--tl) 35%, transparent);
  background: var(--ts);
}

.wb2-cmd {
  min-height: 28px;
  padding: 3px 9px;
  font-size: 12px;
  gap: 5px;
  border-radius: 6px;
  background: var(--sf);
  border: 1px solid var(--bs);
  color: var(--text);
}

.wb2-cmd.primary {
  background: var(--tl);
  color: var(--bg);
  border-color: transparent;
  font-weight: 700;
}

.wb2-cmd.primary.is-dirty {
  background: var(--ac);
  color: var(--bg);
}

.wb2-cmd.wb2-live-btn {
  border-color: color-mix(in srgb, var(--green) 50%, transparent);
  color: var(--green);
  background: color-mix(in srgb, var(--green) 12%, transparent);
}

.wb2-cmd.wb2-live-btn[aria-pressed="true"],
.wb2-cmd.wb2-live-btn.is-live-ready {
  background: var(--green);
  color: var(--bg);
  border-color: transparent;
  font-weight: 700;
}

.wb2-cmd.wb2-live-btn.is-live-booting {
  border-color: var(--ac);
  color: var(--ac);
  background: var(--as);
}

.wb2-icon-btn {
  min-height: 28px;
  min-width: 28px;
  padding: 4px;
  border-radius: 6px;
  background: transparent;
  border: 1px solid transparent;
  color: var(--tm);
}

.wb2-icon-btn:hover,
.wb2-icon-btn[aria-pressed="true"] {
  background: var(--sh);
  color: var(--text);
  border-color: var(--bd);
}

/* --- Tool & View Ribbon --- */
.wb2-toolbar {
  display: flex;
  align-items: center;
  gap: 4px;
  padding: 4px 10px;
  background: var(--sf);
  border-bottom: 1px solid var(--bd);
  flex: none;
  overflow-x: auto;
  scrollbar-width: thin;
}

.wb2-tgroup {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  flex: none;
}

.wb2-sep {
  width: 1px;
  height: 18px;
  background: var(--bd);
  margin: 0 4px;
  flex: none;
}

.wb2-tool-btn {
  min-width: 28px;
  min-height: 28px;
  padding: 4px;
  border-radius: 5px;
  background: transparent;
  border: 1px solid transparent;
  color: var(--tm);
}

.wb2-tool-btn:hover:enabled {
  background: var(--sh);
  color: var(--text);
  border-color: var(--bd);
}

.wb2-tool-btn[aria-pressed="true"] {
  background: var(--ts);
  color: var(--tl);
  border-color: color-mix(in srgb, var(--tl) 55%, transparent);
}

.wb2-tool-btn:disabled {
  opacity: 0.35;
}

.wb2-chip-btn {
  min-height: 28px;
  padding: 3px 8px;
  gap: 5px;
  font-size: 11.5px;
  border-radius: 5px;
  background: transparent;
  border: 1px solid transparent;
  color: var(--tm);
  white-space: nowrap;
}

.wb2-chip-btn:hover:enabled {
  background: var(--sh);
  color: var(--text);
  border-color: var(--bd);
}

.wb2-chip-btn[aria-pressed="true"] {
  background: var(--ts);
  color: var(--tl);
  border-color: color-mix(in srgb, var(--tl) 48%, transparent);
}

/* --- 3-Pane Workspace --- */
.wb2-workspace {
  display: flex;
  flex: 1;
  min-height: 0;
  min-width: 0;
  position: relative;
}

.wb2-left {
  width: var(--wb-left-w);
  flex: none;
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  background: var(--sf);
  border-right: 1px solid var(--bd);
}

.wb2-right {
  width: var(--wb-right-w);
  flex: none;
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  background: var(--sf);
  border-left: 1px solid var(--bd);
}

.wb2.wb2-left-collapsed .wb2-left,
.wb2.wb2-left-collapsed .wb2-left + .wb2-resizer {
  display: none;
}

.wb2.wb2-right-collapsed .wb2-right,
.wb2.wb2-right-collapsed .wb2-right-resizer {
  display: none;
}

.wb2-resizer {
  width: 4px;
  flex: none;
  cursor: col-resize;
  background: transparent;
  transition: background 0.12s;
  z-index: 3;
}

.wb2-resizer:hover,
.wb2-resizer.is-dragging {
  background: var(--tl);
}

/* --- Left Sidebar Tabs --- */
.wb2-side-tabs {
  display: flex;
  border-bottom: 1px solid var(--bd);
  background: var(--s2);
  flex: none;
}

.wb2-tab {
  flex: 1;
  min-height: 30px;
  padding: 4px 6px;
  border: 0;
  border-bottom: 2px solid transparent;
  border-radius: 0;
  background: transparent;
  color: var(--tm);
  font-size: 11.5px;
  font-weight: 600;
  gap: 5px;
}

.wb2-tab:hover {
  color: var(--text);
  background: var(--sh);
}

.wb2-tab.is-active {
  color: var(--tl);
  border-bottom-color: var(--tl);
  background: var(--sf);
}

.wb2-tab-badge {
  font-size: 10px;
  padding: 0 5px;
  border-radius: 99px;
  background: var(--as);
  color: var(--ac);
}

/* --- Type Tree Panel (Virtualized) --- */
.wb-tree-panel {
  display: flex;
  flex-direction: column;
  flex: 1;
  min-height: 0;
  min-width: 0;
}

.wb-tree-search-wrap {
  display: flex;
  align-items: center;
  gap: 5px;
  padding: 6px;
  border-bottom: 1px solid var(--bd);
  flex: none;
}

.wb-tree-search {
  padding: 4px 7px !important;
  font-size: 11.5px !important;
  min-height: 26px;
}

.wb-tree-count {
  font-size: 10.5px;
  color: var(--td);
  flex: none;
  padding: 0 3px;
}

.wb-tree-pills {
  display: flex;
  flex-wrap: wrap;
  gap: 3px;
  padding: 5px 6px;
  border-bottom: 1px solid var(--bd);
  flex: none;
}

.wb-pill {
  min-height: 22px;
  padding: 1px 6px;
  font-size: 10.5px;
  border-radius: 4px;
  background: var(--s2);
  border: 1px solid var(--bd);
  color: var(--tm);
}

.wb-pill[aria-pressed="true"] {
  background: var(--ts);
  border-color: color-mix(in srgb, var(--tl) 50%, transparent);
  color: var(--tl);
}

.wb-tree-viewport {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  overflow-x: hidden;
  position: relative;
  scrollbar-width: thin;
}

.wb-tree-spacer {
  position: relative;
  width: 100%;
}

.wb-tree-items {
  position: absolute;
  inset-inline: 0;
  top: 0;
  will-change: transform;
}

.wb-tree-row {
  display: flex;
  align-items: center;
  gap: 4px;
  padding-inline-end: 4px;
  cursor: pointer;
  user-select: none;
  border-bottom: 1px solid color-mix(in srgb, var(--bd) 30%, transparent);
  transition: background 0.08s;
}

.wb-tree-row:hover {
  background: var(--sh);
}

.wb-tree-row.is-selected {
  background: var(--ts);
  box-shadow: inset 2px 0 0 var(--tl);
}

.wb-tree-twisty {
  width: 16px;
  min-width: 16px;
  min-height: 22px;
  padding: 0;
  border: 0;
  background: transparent;
  color: var(--tm);
  font-size: 11px;
  flex: none;
}

.wb-tree-thumb {
  width: 22px;
  height: 22px;
  flex: none;
  border-radius: 3px;
  background: var(--bg);
  image-rendering: pixelated;
}

.wb-tree-label {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  line-height: 1.15;
  overflow: hidden;
}

.wb-tree-name {
  font-size: 11.5px;
  color: var(--text);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.wb-tree-sub {
  font-size: 9.5px;
  color: var(--td);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.wb-tree-act {
  min-width: 20px;
  min-height: 20px;
  padding: 0;
  border: 0;
  background: transparent;
  color: var(--td);
  font-size: 12px;
  opacity: 0;
  flex: none;
}

.wb-tree-row:hover .wb-tree-act,
.wb-tree-act.is-fav {
  opacity: 1;
}

.wb-tree-act.is-fav {
  color: var(--ac);
}

.wb-tree-empty {
  padding: 18px 10px;
  text-align: center;
}

/* --- Left Side Panes (Prefabs & Lint) --- */
.wb2-side-pane {
  display: flex;
  flex-direction: column;
  flex: 1;
  min-height: 0;
  padding: 8px;
  gap: 8px;
  overflow-y: auto;
  scrollbar-width: thin;
}

.wb2-pane-head {
  display: flex;
  gap: 6px;
  align-items: center;
  flex: none;
}

.wb2-prefab-list,
.wb2-lint-list {
  display: flex;
  flex-direction: column;
  gap: 5px;
}

.wb2-prefab-card {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
  padding: 7px 8px;
  border-radius: 6px;
  background: var(--s2);
  border: 1px solid var(--bd);
  cursor: pointer;
}

.wb2-prefab-card:hover {
  border-color: var(--tl);
  background: var(--sh);
}

.wb2-prefab-info {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.wb2-lint-summary {
  padding: 6px 8px;
  border-radius: 5px;
  background: var(--s2);
  border: 1px solid var(--bd);
  font-size: 11px;
  color: var(--tm);
}

.wb2-lint-item {
  display: flex;
  flex-direction: column;
  align-items: stretch;
  text-align: left;
  gap: 3px;
  padding: 6px 8px;
  border-radius: 5px;
  background: var(--s2);
  border: 1px solid var(--bd);
  border-inline-start-width: 3px;
  font-size: 11px;
}

.wb2-lint-item.sev-error { border-inline-start-color: var(--red); }
.wb2-lint-item.sev-warning { border-inline-start-color: var(--ac); }
.wb2-lint-item.sev-info { border-inline-start-color: var(--tl); }

.wb2-lint-top {
  display: flex;
  justify-content: space-between;
  gap: 6px;
  font-size: 10.5px;
  color: var(--tm);
}

.wb2-lint-msg {
  color: var(--text);
  line-height: 1.35;
  overflow-wrap: anywhere;
}

/* --- Center Viewport --- */
.wb2-viewport {
  flex: 1;
  min-width: 0;
  min-height: 0;
  position: relative;
  background: var(--bg);
  overflow: hidden;
}

.wb-canvas {
  display: block;
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  cursor: crosshair;
  touch-action: none;
  user-select: none;
  outline: none;
}

.wb2[data-tool="pan"] .wb-canvas,
.wb2.wb2-panning .wb-canvas {
  cursor: grab;
}

.wb2[data-tool="pan"] .wb-canvas:active,
.wb2.wb2-panning .wb-canvas:active {
  cursor: grabbing;
}

.wb2[data-mod="pick"] .wb-canvas {
  cursor: copy;
}

.wb2[data-mod="erase"] .wb-canvas {
  cursor: cell;
}

/* --- Floating Layer Filter Popover --- */
.wb2-layer-popover {
  position: absolute;
  top: 8px;
  left: 8px;
  z-index: 12;
  width: 264px;
  max-height: calc(100% - 96px);
  overflow-y: auto;
  padding: 10px;
  border-radius: 9px;
  background: color-mix(in srgb, var(--sf) 96%, transparent);
  border: 1px solid var(--bs);
  box-shadow: 0 12px 32px rgba(0, 6, 18, 0.45);
  backdrop-filter: blur(10px);
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.wb2-lp-top {
  display: flex;
  justify-content: space-between;
  align-items: center;
}

.wb2-lp-sec-label {
  font-size: 10.5px;
  font-weight: 600;
  color: var(--tm);
  text-transform: uppercase;
  letter-spacing: 0.04em;
}

.wb2-lp-presets {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
}

.wb2-lp-table {
  display: flex;
  flex-direction: column;
  gap: 3px;
}

.wb2-lp-head,
.wb2-lp-row {
  display: grid;
  grid-template-columns: 1fr 34px 34px;
  align-items: center;
  gap: 4px;
  font-size: 11.5px;
}

.wb2-lp-head {
  color: var(--td);
  font-size: 10.5px;
  padding-bottom: 3px;
  border-bottom: 1px solid var(--bd);
}

.wb2-lp-row input[type="checkbox"] {
  justify-self: center;
  margin: 0;
}

.wb2-lp-pipes {
  display: flex;
  gap: 4px;
}

/* --- Floating Minimap --- */
.wb2-minimap {
  position: absolute;
  right: 10px;
  bottom: 92px;
  z-index: 8;
  border-radius: 8px;
  overflow: hidden;
  border: 1px solid var(--bs);
  background: color-mix(in srgb, var(--sf) 90%, transparent);
  box-shadow: 0 8px 24px rgba(0, 6, 18, 0.4);
  backdrop-filter: blur(6px);
}

.wb2-minimap-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 2px 6px;
  background: var(--s2);
  border-bottom: 1px solid var(--bd);
  font-size: 10px;
  color: var(--tm);
}

.wb2-minimap-toggle {
  min-height: 18px;
  min-width: 18px;
  padding: 0;
  border: 0;
  background: transparent;
  color: var(--tm);
  font-size: 12px;
}

.wb2-minimap-canvas {
  display: block;
  width: 164px;
  height: 164px;
  cursor: crosshair;
  image-rendering: pixelated;
  background: #060d18;
}

/* --- Floating Mapping Hotbar (SS14-style) --- */
.wb-hotbar {
  position: absolute;
  left: 50%;
  bottom: 10px;
  transform: translateX(-50%);
  z-index: 9;
  max-width: calc(100% - 24px);
  padding: 5px 7px 6px;
  border-radius: 10px;
  background: color-mix(in srgb, var(--sf) 90%, transparent);
  border: 1px solid var(--bs);
  box-shadow: 0 10px 28px rgba(0, 6, 18, 0.44);
  backdrop-filter: blur(10px);
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.wb-hb-head {
  display: flex;
  align-items: center;
  gap: 3px;
}

.wb-hb-pages {
  display: flex;
  align-items: center;
  gap: 2px;
  overflow-x: auto;
  scrollbar-width: none;
}

.wb-hb-tab {
  min-height: 20px;
  padding: 1px 7px;
  font-size: 10.5px;
  border-radius: 4px;
  background: transparent;
  border: 1px solid transparent;
  color: var(--tm);
  white-space: nowrap;
}

.wb-hb-tab.is-active {
  background: var(--ts);
  color: var(--tl);
  border-color: color-mix(in srgb, var(--tl) 45%, transparent);
}

.wb-hb-nav {
  min-width: 20px;
  min-height: 20px;
  padding: 0;
  border-radius: 4px;
  background: var(--s2);
  border: 1px solid var(--bd);
  color: var(--tm);
  font-size: 12px;
}

.wb-hb-store {
  margin-left: auto;
  min-height: 20px;
  padding: 1px 7px;
  font-size: 10.5px;
  border-radius: 4px;
  background: var(--as);
  border: 1px solid color-mix(in srgb, var(--ac) 45%, transparent);
  color: var(--ac);
  white-space: nowrap;
}

.wb-hb-slots {
  display: grid;
  grid-template-columns: repeat(9, 48px);
  gap: 4px;
}

.wb-hb-slot {
  position: relative;
  width: 48px;
  height: 48px;
  min-height: 48px;
  padding: 3px 2px 2px;
  border-radius: 6px;
  background: var(--s2);
  border: 1px solid var(--bd);
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 1px;
  overflow: hidden;
}

.wb-hb-slot:hover {
  border-color: var(--tl);
  background: var(--sh);
}

.wb-hb-slot.is-active {
  border-color: var(--tl);
  background: var(--ts);
  box-shadow: 0 0 0 1px var(--tl);
}

.wb-hb-slot.is-drop {
  border-color: var(--ac);
  background: var(--as);
}

.wb-hb-key {
  position: absolute;
  top: 1px;
  left: 3px;
  font-size: 9px;
  color: var(--td);
  line-height: 1;
}

.wb-hb-dir {
  position: absolute;
  top: 1px;
  right: 3px;
  font-size: 9px;
  color: var(--ac);
  line-height: 1;
}

.wb-hb-thumb {
  width: 26px;
  height: 26px;
  image-rendering: pixelated;
}

.wb-hb-label {
  font-size: 9px;
  color: var(--tm);
  max-width: 100%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  line-height: 1.1;
}

.wb-hb-plus {
  font-size: 16px;
  color: var(--td);
  opacity: 0.55;
}

/* --- Floating Global Search & Batch Replace Panel --- */
.wb-search-modal {
  position: absolute;
  top: 10px;
  right: 10px;
  z-index: 14;
  width: min(372px, calc(100% - 20px));
  max-height: calc(100% - 108px);
  display: flex;
  flex-direction: column;
  gap: 7px;
  padding: 10px;
  border-radius: 10px;
  background: color-mix(in srgb, var(--sf) 96%, transparent);
  border: 1px solid var(--bs);
  box-shadow: 0 14px 38px rgba(0, 6, 18, 0.5);
  backdrop-filter: blur(10px);
}

.wb-srch-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
}

.wb-srch-form {
  display: flex;
  flex-direction: column;
  gap: 5px;
}

.wb-srch-row {
  display: flex;
  gap: 5px;
  align-items: center;
}

.wb-srch-row > input {
  flex: 1;
  padding: 4px 7px !important;
  font-size: 11.5px;
}

.wb-srch-row > select {
  width: 96px !important;
  padding: 4px 6px !important;
  font-size: 11px;
}

.wb-srch-actions {
  justify-content: space-between;
}

.wb-srch-check {
  font-size: 11px;
}

.wb-srch-replace {
  border-top: 1px solid var(--bd);
  padding-top: 6px;
  font-size: 11.5px;
}

.wb-srch-replace summary {
  cursor: pointer;
  color: var(--ac);
  font-weight: 600;
}

.wb-srch-replace-body {
  display: flex;
  flex-direction: column;
  gap: 5px;
  margin-top: 6px;
}

.wb-srch-replace-body input,
.wb-srch-replace-body select {
  padding: 4px 7px !important;
  font-size: 11.5px;
}

.wb-srch-summary {
  font-size: 11px;
}

.wb-srch-results {
  flex: 1;
  min-height: 0;
  max-height: 240px;
  overflow-y: auto;
  display: flex;
  flex-direction: column;
  gap: 3px;
  scrollbar-width: thin;
}

.wb-srch-hit {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  text-align: left;
  gap: 1px;
  padding: 5px 7px;
  min-height: 0;
  border-radius: 5px;
  background: var(--s2);
  border: 1px solid var(--bd);
  font-size: 11px;
}

.wb-srch-hit:hover,
.wb-srch-hit.is-active {
  border-color: var(--tl);
  background: var(--ts);
}

.wb-srch-hit-path {
  color: var(--text);
  font-size: 10.5px;
}

.wb-srch-hit-vars {
  color: var(--ac);
  font-size: 10px;
}

.wb-srch-pager {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 8px;
}

/* --- Right Sidebar: Tile Inspector & Var Editor --- */
.wb-insp-panel {
  display: flex;
  flex-direction: column;
  flex: 1;
  min-height: 0;
  overflow: hidden;
}

.wb-insp-head {
  padding: 8px 10px;
  border-bottom: 1px solid var(--bd);
  background: var(--s2);
  display: flex;
  flex-direction: column;
  gap: 5px;
  flex: none;
}

.wb-insp-head-top {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}

.wb-insp-head-meta {
  display: flex;
  align-items: center;
  gap: 5px;
  flex-wrap: wrap;
}

.wb-area-badge {
  padding: 1px 6px;
  border-radius: 4px;
  border: 1px solid var(--bd);
  font-size: 10px;
  color: var(--text);
  max-width: 140px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.wb-dirty-pill {
  font-size: 10px;
  padding: 1px 5px;
  border-radius: 99px;
  background: var(--as);
  color: var(--ac);
  margin-left: auto;
}

.wb-section-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
}

.wb-section-bar h3 {
  font-size: 11px;
  font-weight: 680;
  color: var(--tm);
  text-transform: uppercase;
  letter-spacing: 0.04em;
  margin: 0;
}

.wb-insp-stack {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 8px 10px;
  border-bottom: 1px solid var(--bd);
  max-height: 40%;
  min-height: 0;
  flex: none;
}

.wb-stack-list {
  display: flex;
  flex-direction: column;
  gap: 3px;
  overflow-y: auto;
  scrollbar-width: thin;
}

.wb-stack-item {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 4px 5px;
  border-radius: 5px;
  background: var(--s2);
  border: 1px solid var(--bd);
  cursor: pointer;
}

.wb-stack-item:hover {
  background: var(--sh);
}

.wb-stack-item.is-selected {
  border-color: var(--tl);
  background: var(--ts);
}

.wb-stack-item.is-hidden {
  opacity: 0.5;
}

.wb-stack-thumb {
  width: 24px;
  height: 24px;
  flex: none;
  border-radius: 3px;
  background: var(--bg);
  image-rendering: pixelated;
}

.wb-stack-info {
  flex: 1;
  min-width: 0;
}

.wb-stack-name {
  display: flex;
  align-items: center;
  gap: 4px;
  font-size: 11.5px;
  font-weight: 560;
  color: var(--text);
}

.wb-stack-path {
  font-size: 9.5px;
  color: var(--td);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.wb-kind-tag {
  width: 15px;
  height: 15px;
  display: inline-grid;
  place-items: center;
  border-radius: 3px;
  font-size: 9px;
  font-weight: 700;
  background: var(--sf);
  border: 1px solid var(--bs);
  color: var(--tl);
  flex: none;
}

.wb-var-count {
  font-size: 9.5px;
  padding: 0 4px;
  border-radius: 3px;
  background: var(--as);
  color: var(--ac);
}

.wb-vis-tag {
  font-size: 9.5px;
  color: var(--td);
}

.wb-stack-acts {
  display: flex;
  gap: 1px;
  flex: none;
}

.wb-insp-quick-add {
  display: flex;
}

.wb-insp-add-input {
  padding: 3px 7px !important;
  font-size: 11px !important;
  min-height: 24px;
}

/* --- Structured Var Editor --- */
.wb-insp-vars {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 8px 10px;
  flex: 1;
  min-height: 0;
}

.wb-var-target {
  font-size: 10.5px;
  color: var(--tl);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.wb-var-filter {
  padding: 4px 7px !important;
  font-size: 11px !important;
  flex: none;
}

.wb-var-rows {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  display: flex;
  flex-direction: column;
  gap: 5px;
  padding-right: 2px;
  scrollbar-width: thin;
}

.wb-var-group-title {
  font-size: 10px;
  font-weight: 700;
  color: var(--td);
  text-transform: uppercase;
  letter-spacing: 0.04em;
  margin-top: 4px;
}

.wb-var-row {
  display: flex;
  flex-direction: column;
  gap: 3px;
  padding: 5px 6px;
  border-radius: 5px;
  background: var(--s2);
  border: 1px solid var(--bd);
}

.wb-var-row.is-edited {
  border-color: color-mix(in srgb, var(--ac) 65%, transparent);
  background: color-mix(in srgb, var(--ac) 9%, var(--s2));
}

.wb-var-head {
  display: flex;
  align-items: center;
  gap: 5px;
  min-width: 0;
}

.wb-var-name {
  font-size: 11px;
  font-weight: 600;
  color: var(--text);
}

.wb-var-row.is-edited .wb-var-name {
  color: var(--ac);
}

.wb-var-def {
  font-size: 10px;
  color: var(--td);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  flex: 1;
}

.wb-var-reset {
  min-width: 20px;
  min-height: 20px;
  padding: 0;
  border: 1px solid var(--bd);
  border-radius: 4px;
  background: var(--sf);
  color: var(--ac);
  font-size: 11px;
  flex: none;
}

.wb-var-ctrl input[type="text"],
.wb-var-ctrl input[type="number"] {
  padding: 3px 6px !important;
  font-size: 11px !important;
  min-height: 24px;
}

/* 8-Way Compass Picker */
.wb-compass {
  display: grid;
  grid-template-columns: repeat(3, 28px);
  gap: 2px;
  width: fit-content;
}

.wb-compass-btn {
  min-width: 28px;
  min-height: 24px;
  padding: 0;
  font-size: 12px;
  border-radius: 4px;
  background: var(--sf);
  border: 1px solid var(--bd);
  color: var(--tm);
}

.wb-compass-btn.is-active {
  background: var(--tl);
  color: var(--bg);
  border-color: var(--tl);
  font-weight: 700;
}

.wb-compass-mid {
  display: grid;
  place-items: center;
  font-size: 10px;
  color: var(--td);
}

/* Color / Pipe / Alpha Controls */
.wb-color-row,
.wb-alpha-row {
  display: flex;
  align-items: center;
  gap: 6px;
}

.wb-color-swatch {
  width: 30px !important;
  height: 24px !important;
  padding: 1px !important;
  flex: none;
}

.wb-alpha-row input[type="range"] {
  flex: 1;
  width: auto;
}

.wb-alpha-num {
  width: 58px !important;
  flex: none;
}

.wb-pipe-pills {
  display: flex;
  gap: 4px;
  flex-wrap: wrap;
}

.wb-pipe-pill {
  min-height: 22px;
  padding: 1px 8px;
  font-size: 10.5px;
  border-radius: 4px;
  background: var(--sf);
  border: 1px solid var(--bd);
  color: var(--tm);
}

.wb-pipe-pill.is-active {
  background: var(--ts);
  border-color: var(--tl);
  color: var(--tl);
  font-weight: 650;
}

.wb-var-add-row {
  display: grid;
  grid-template-columns: 1fr 1fr 28px;
  gap: 4px;
  padding-top: 6px;
  border-top: 1px solid var(--bd);
  flex: none;
}

.wb-var-add-row input {
  padding: 3px 6px !important;
  font-size: 11px !important;
}

/* Shared Mini Buttons */
.wb-mini-btn {
  min-height: 24px;
  padding: 2px 7px;
  font-size: 11px;
  border-radius: 5px;
  background: var(--s2);
  border: 1px solid var(--bs);
  color: var(--text);
}

.wb-mini-btn.primary {
  background: var(--tl);
  color: var(--bg);
  border-color: transparent;
}

.wb-mini-btn.primary-ghost {
  border-color: color-mix(in srgb, var(--tl) 45%, transparent);
  color: var(--tl);
  background: var(--ts);
}

.wb-icon-mini {
  min-width: 21px;
  min-height: 21px;
  padding: 0;
  border-radius: 4px;
  background: transparent;
  border: 1px solid transparent;
  color: var(--tm);
  font-size: 11px;
}

.wb-icon-mini:hover:enabled {
  background: var(--sf);
  border-color: var(--bd);
  color: var(--text);
}

/* --- Bottom Status Bar --- */
.wb2-statusbar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 3px 10px;
  background: var(--s2);
  border-top: 1px solid var(--bd);
  font-size: 11px;
  color: var(--tm);
  flex: none;
  flex-wrap: wrap;
}

.wb2-stat-group {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
}

.wb2-stat {
  white-space: nowrap;
}

.wb2-stat.has-edits {
  color: var(--ac);
  font-weight: 600;
}

.wb2-backend {
  padding: 0 5px;
  border-radius: 3px;
  background: var(--ts);
  color: var(--tl);
  font-size: 10px;
}

.wb2-brush-stat {
  max-width: 34vw;
  overflow: hidden;
  text-overflow: ellipsis;
  color: var(--text);
}

.wb2-zoom-ctrl {
  display: inline-flex;
  align-items: center;
  gap: 2px;
}

.wb2-stat-btn {
  min-height: 20px;
  min-width: 22px;
  padding: 0 5px;
  font-size: 11px;
  border-radius: 4px;
  background: var(--sf);
  border: 1px solid var(--bd);
  color: var(--tm);
}

.wb2-mod-pill {
  padding: 1px 7px;
  border-radius: 99px;
  font-size: 10.5px;
  font-weight: 700;
}

.wb2-mod-pill.is-pick {
  background: color-mix(in srgb, var(--green) 22%, transparent);
  color: var(--green);
  border: 1px solid var(--green);
}

.wb2-mod-pill.is-erase {
  background: color-mix(in srgb, var(--red) 22%, transparent);
  color: var(--red);
  border: 1px solid var(--red);
}

/* --- Modals --- */
.wb2-open-dialog {
  max-width: min(760px, 94vw);
}

.wb2-open-grid {
  display: grid;
  grid-template-columns: minmax(0, 1.15fr) minmax(0, 1fr);
  gap: 14px;
  align-items: start;
}

.wb2-modal-list {
  max-height: 330px;
  overflow-y: auto;
  border: 1px solid var(--bd);
  border-radius: 6px;
  background: var(--bg);
  padding: 4px;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.wb2-modal-preview {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 6px;
  padding: 10px;
  border-radius: 8px;
  border: 1px solid var(--bd);
  background: var(--s2);
  min-height: 150px;
  justify-content: center;
}

.wb2-open-minimap {
  max-width: 100%;
  max-height: 210px;
  border-radius: 4px;
  image-rendering: pixelated;
  background: #08101c;
}

.wb2-hr {
  border: 0;
  border-top: 1px solid var(--bd);
  margin: 4px 0;
  width: 100%;
}

.wb-feedback {
  padding: 9px 11px;
  border: 1px solid var(--red);
  border-radius: 7px;
  color: var(--red);
  background: color-mix(in srgb, var(--red) 10%, transparent);
}

/* --- Smart Pipe/Cable Auto-Connect Sub-Bar --- */
.wb2-connect-bar {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 5px 10px;
  background: color-mix(in srgb, var(--ts) 55%, var(--s2));
  border-bottom: 1px solid var(--bd);
  flex: none;
  flex-wrap: wrap;
  font-size: 11.5px;
}

.wb2-connect-lbl {
  font-size: 11px;
  font-weight: 650;
  color: var(--tm);
  white-space: nowrap;
}

.wb2-connect-kinds {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  padding: 2px;
  border-radius: 6px;
  background: var(--sf);
  border: 1px solid var(--bd);
}

.wb2-connect-kind {
  min-height: 22px;
  padding: 1px 9px;
  border-radius: 4px;
  border: 1px solid transparent;
  background: transparent;
  color: var(--tm);
  font-size: 11px;
  font-weight: 600;
}

.wb2-connect-kind:hover {
  color: var(--text);
  background: var(--sh);
}

.wb2-connect-kind[aria-pressed="true"] {
  background: var(--tl);
  color: var(--bg);
  font-weight: 700;
}

.wb2-connect-preset {
  width: auto !important;
  min-width: 170px;
  max-width: 300px;
  min-height: 24px;
  padding: 2px 7px !important;
  font-size: 11px !important;
  background: var(--sf) !important;
  border-color: var(--bs) !important;
}

.wb2-connect-layers {
  display: inline-flex;
  align-items: center;
  gap: 4px;
}

.wb2-connect-hint {
  margin-left: auto;
  font-size: 10.5px;
  color: var(--td);
  white-space: nowrap;
}

/* --- Live Mapping Mode Control Bar --- */
.wb-live-bar {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 6px 10px;
  background: color-mix(in srgb, var(--s2) 92%, var(--green) 8%);
  border-bottom: 1px solid color-mix(in srgb, var(--green) 36%, var(--bd));
  flex: none;
  font-size: 11.5px;
}

.wb-live-bar[data-phase="idle"] {
  background: var(--s2);
  border-bottom-color: var(--bd);
}

.wb-live-bar[data-phase="booting"] {
  background: color-mix(in srgb, var(--s2) 90%, var(--ac) 10%);
  border-bottom-color: color-mix(in srgb, var(--ac) 42%, var(--bd));
}

.wb-live-bar[data-phase="error"] {
  background: color-mix(in srgb, var(--s2) 90%, var(--red) 10%);
  border-bottom-color: color-mix(in srgb, var(--red) 45%, var(--bd));
}

.wb-live-bar-row {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
  min-width: 0;
}

.wb-live-grp {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  flex-wrap: wrap;
}

.wb-live-spacer {
  flex: 1;
  min-width: 8px;
}

.wb-live-pill {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 2px 9px;
  border-radius: 99px;
  font-size: 11px;
  font-weight: 700;
  white-space: nowrap;
  border: 1px solid var(--bd);
  background: var(--sf);
  color: var(--tm);
}

.wb-live-pill.is-paused {
  border-color: color-mix(in srgb, var(--ac) 55%, transparent);
  background: var(--as);
  color: var(--ac);
}

.wb-live-pill.is-running {
  border-color: color-mix(in srgb, var(--green) 60%, transparent);
  background: color-mix(in srgb, var(--green) 18%, transparent);
  color: var(--green);
}

.wb-live-pill.is-running::before {
  content: "";
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: var(--green);
  animation: wb-live-pulse 1.3s ease-in-out infinite;
}

.wb-live-pill.is-booting {
  border-color: color-mix(in srgb, var(--ac) 55%, transparent);
  background: var(--as);
  color: var(--ac);
}

.wb-live-pill.is-error {
  border-color: color-mix(in srgb, var(--red) 60%, transparent);
  background: color-mix(in srgb, var(--red) 16%, transparent);
  color: var(--red);
}

@keyframes wb-live-pulse {
  0%, 100% { opacity: 1; transform: scale(1); }
  50% { opacity: 0.45; transform: scale(0.82); }
}

.wb-live-spinner {
  width: 14px;
  height: 14px;
  border-radius: 50%;
  border: 2px solid color-mix(in srgb, var(--ac) 28%, transparent);
  border-top-color: var(--ac);
  animation: wb-live-spin 0.8s linear infinite;
  flex: none;
}

@keyframes wb-live-spin {
  to { transform: rotate(360deg); }
}

.wb-live-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 4px;
  min-height: 25px;
  padding: 2px 8px;
  border-radius: 5px;
  border: 1px solid var(--bs);
  background: var(--sf);
  color: var(--text);
  font-size: 11px;
  font-weight: 600;
  text-decoration: none;
  white-space: nowrap;
  cursor: pointer;
}

.wb-live-btn:hover:not(:disabled):not([aria-disabled="true"]) {
  background: var(--sh);
  border-color: var(--tl);
}

.wb-live-btn.primary {
  background: var(--tl);
  color: var(--bg);
  border-color: transparent;
  font-weight: 700;
}

.wb-live-btn.primary:hover:not(:disabled) {
  filter: brightness(1.06);
}

.wb-live-btn[aria-pressed="true"] {
  background: var(--ts);
  color: var(--tl);
  border-color: var(--tl);
}

.wb-live-btn.wb-live-rewind {
  border-color: color-mix(in srgb, var(--ac) 55%, transparent);
  background: var(--as);
  color: var(--ac);
}

.wb-live-btn.danger {
  border-color: color-mix(in srgb, var(--red) 50%, transparent);
  color: var(--red);
  background: color-mix(in srgb, var(--red) 10%, var(--sf));
}

.wb-live-btn.danger:hover:not(:disabled) {
  background: color-mix(in srgb, var(--red) 20%, var(--sf));
  border-color: var(--red);
}

.wb-live-btn[aria-disabled="true"] {
  opacity: 0.4;
  pointer-events: none;
}

.wb-live-lbl {
  font-size: 11px;
  color: var(--tm);
  white-space: nowrap;
}

.wb-live-dme-hint {
  font-size: 10.5px;
  padding: 1px 6px;
  border-radius: 4px;
  background: var(--sf);
  border: 1px solid var(--bd);
  color: var(--tl);
}

.wb-live-url-inp {
  width: 175px !important;
  min-height: 25px;
  padding: 2px 7px !important;
  font-size: 11px !important;
  background: var(--sf) !important;
}

.wb-live-tok-inp {
  width: 126px !important;
  min-height: 25px;
  padding: 2px 7px !important;
  font-size: 11px !important;
  background: var(--sf) !important;
}

.wb-live-ck-inp {
  width: 102px !important;
  min-height: 25px;
  padding: 2px 6px !important;
  font-size: 11px !important;
  background: var(--sf) !important;
}

.wb-live-snap-sel {
  width: auto !important;
  min-width: 104px;
  max-width: 150px;
  min-height: 25px;
  padding: 2px 6px !important;
  font-size: 11px !important;
  background: var(--sf) !important;
}

.wb-live-boot-tail {
  font-size: 10.5px;
  color: var(--tm);
  max-width: 44vw;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.wb-live-err-msg {
  color: var(--red);
  font-weight: 560;
  font-size: 11.5px;
}

.wb-live-logs {
  margin: 0;
  padding: 7px 9px;
  max-height: 128px;
  overflow-y: auto;
  border-radius: 6px;
  border: 1px solid var(--bd);
  background: var(--bg);
  color: var(--tm);
  font-size: 10.5px;
  line-height: 1.4;
  white-space: pre-wrap;
  word-break: break-word;
  scrollbar-width: thin;
}

/* --- Split-Pane Live WebGPU Preview --- */
.wb-live-split {
  width: var(--wb-live-w);
  flex: none;
  display: flex;
  flex-direction: column;
  min-width: 240px;
  min-height: 0;
  background: var(--bg);
  border-left: 1px solid var(--bd);
}

.wb-live-split-head {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 4px 8px;
  background: var(--s2);
  border-bottom: 1px solid var(--bd);
  flex: none;
  min-width: 0;
}

.wb-live-split-title {
  font-size: 11px;
  font-weight: 700;
  color: var(--green);
  white-space: nowrap;
}

.wb-live-split-url {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 10px;
  color: var(--td);
}

.wb-live-split-acts {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  flex: none;
}

.wb-live-split-acts a.wb-icon-mini {
  display: inline-grid;
  place-items: center;
  text-decoration: none;
}

.wb-live-iframe {
  flex: 1;
  width: 100%;
  height: 100%;
  min-height: 0;
  border: 0;
  background: #060d18;
}

/* --- Right Sidebar: Live VV Inspector Panel --- */
.wb-vv-panel {
  display: flex;
  flex-direction: column;
  flex: 1;
  min-height: 0;
  overflow: hidden;
}

.wb-vv-atoms-sec {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 8px 10px;
  border-bottom: 1px solid var(--bd);
  max-height: 40%;
  min-height: 0;
  flex: none;
}

.wb-vv-vars-sec {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 8px 10px;
  flex: 1;
  min-height: 0;
}

.wb-vv-id {
  font-size: 10px;
  font-weight: 700;
  padding: 1px 5px;
  border-radius: 4px;
  background: var(--ts);
  color: var(--tl);
  border: 1px solid color-mix(in srgb, var(--tl) 35%, transparent);
  flex: none;
}

.wb-vv-var-ctrl {
  display: flex;
  align-items: center;
  gap: 4px;
}

.wb-vv-val-inp {
  flex: 1;
  min-width: 0;
}

.wb-vv-err {
  padding: 6px 8px;
  border-radius: 5px;
  font-size: 11px;
  color: var(--red);
  background: color-mix(in srgb, var(--red) 12%, transparent);
  border: 1px solid color-mix(in srgb, var(--red) 40%, transparent);
}

/* --- Non-Blocking No-.dme Workspace Info Banner --- */
.wb-nodme-banner {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 5px 10px;
  background: color-mix(in srgb, var(--ac) 11%, var(--s2));
  border-bottom: 1px solid color-mix(in srgb, var(--ac) 38%, var(--bd));
  color: var(--text);
  font-size: 11.5px;
  line-height: 1.4;
  flex: none;
  min-width: 0;
}

.wb-nodme-banner[hidden] {
  display: none;
}

.wb-nodme-pill {
  flex: none;
  padding: 1px 6px;
  border-radius: 99px;
  font-size: 10.5px;
  font-weight: 650;
  color: var(--ac);
  background: color-mix(in srgb, var(--ac) 16%, transparent);
  border: 1px solid color-mix(in srgb, var(--ac) 42%, transparent);
  white-space: nowrap;
}

.wb-nodme-msg {
  flex: 1;
  min-width: 0;
  color: var(--tm);
}

.wb-nodme-dismiss {
  flex: none;
  min-width: 22px;
  min-height: 22px;
  padding: 0;
  border-radius: 5px;
  border: 1px solid transparent;
  background: transparent;
  color: var(--tm);
  font-size: 14px;
  line-height: 1;
  cursor: pointer;
}

.wb-nodme-dismiss:hover {
  background: var(--sh);
  color: var(--text);
  border-color: var(--bd);
}

/* --- Responsive Fallback --- */
@media (max-width: 1020px) {
  .wb.wb2 {
    --wb-left-w: 224px;
    --wb-right-w: 248px;
  }
  .wb-hb-slots {
    grid-template-columns: repeat(9, 40px);
  }
  .wb-hb-slot {
    width: 40px;
    height: 42px;
    min-height: 42px;
  }
}

@media (max-width: 780px) {
  .wb.wb2 {
    height: auto;
    min-height: 82dvh;
  }
  .wb2-workspace {
    flex-direction: column;
  }
  .wb2-resizer {
    display: none;
  }
  .wb2-viewport {
    order: -1;
    min-height: 50dvh;
  }
  .wb2-left,
  .wb2-right,
  .wb-live-split {
    width: 100%;
    max-height: 38dvh;
    border: 0;
    border-top: 1px solid var(--bd);
  }
  .wb2-minimap {
    display: none;
  }
  .wb2-open-grid {
    grid-template-columns: 1fr;
  }
}
`;document.head.append(p("style","",Kn));var wt="dmrun.world2.autosave",fr="dmrun.world2.prefabs.local",Fs={1:"↑",2:"↓",4:"→",8:"←",5:"↗",6:"↘",9:"↖",10:"↙"},Zn={brush:"M19 3c2-1 3 0 2 2L11 16l-4-4z M7 12c-4 0-3 6-5 8 3 0 8 1 9-4",line:"M5 17 17 5 M3 17h4v4H3z M17 3h4v4h-4z",connect:"M4 6h7v6h2v6h7 M4 6m-2 0a2 2 0 1 0 4 0a2 2 0 1 0-4 0 M20 18m-2 0a2 2 0 1 0 4 0a2 2 0 1 0-4 0 M11 12h4",rect:"M3 5h18v14H3z",rect_outline:"M4 5h16v14H4z M8 9h8v6H8z",fill:"m3 12 9-9 9 9-9 9z M6 2l7 7 M6 14h12 M21 16v5",erase:"m3 14 11-11 7 7-11 11H8z M8 9l7 7 M9 21h12",select:"M3 6V3h3M10 3h4M18 3h3v3M3 10v4M21 10v4M3 18v3h3M10 21h4M18 21h3v-3",paste:"M9 9h12v12H9z M15 6V3H3v12h3",inspect:"M19 11a8 8 0 1 0-16 0 8 8 0 0 0 16 0ZM17 17l5 5M8 11h6M11 8v6",pan:"M12 2v20M2 12h20M9 5l3-3 3 3M19 9l3 3-3 3M9 19l3 3 3-3M5 9l-3 3 3 3",undo:"m8 4-6 6 6 6 M3 10h12a6 6 0 0 1 6 6v3",redo:"m16 4 6 6-6 6 M21 10H9a6 6 0 0 0-6 6v3",rotate:"M3 4v6h6 M3 10a9 9 0 1 1 3 9",mirrorH:"M12 3v18 M4 8l5 4-5 4z M20 8l-5 4 5 4z",mirrorV:"M3 12h18 M8 4l4 5 4-5z M8 20l4-5 4 5z",grid:"M3 3h18v18H3z M9 3v18M15 3v18M3 9h18M3 15h18",layers:"M12 3 2 8l10 5 10-5-10-5z M2 13l10 5 10-5 M2 18l10 5 10-5",search:"M11 19a8 8 0 1 0 0-16 8 8 0 0 0 0 16z M21 21l-4.3-4.3",lint:"M12 2 2 20h20L12 2z M12 9v5 M12 17h.01",fit:"M9 3H3v6 M15 3h6v6 M9 21H3v-6 M15 21h6v-6",expand:"M3 9V3h6M15 3h6v6M3 15v6h6M15 21h6v-6",open:"M3 19V5h7l3 3h7v3M3 19l3-8h16l-3 8z",new:"M4 12h16M12 4v16",save:"M5 3h11l5 5v13H3V3h2z M7 3v6h9V3 M7 21v-7h10v7",export:"M12 3v12 M7 10l5 5 5-5 M4 17v4h16v-4",play:"M6 4v16l14-8z",panelLeft:"M3 4h18v16H3z M9 4v16",panelRight:"M3 4h18v16H3z M15 4v16",smart:"M13 2 3 14h7l-1 8 10-12h-7l1-8z",areaTint:"M12 3a9 9 0 1 0 9 9c0-1.5-1-2.5-2.5-2.5H16a2 2 0 0 1 0-4h2"};function ue(s,e=16){let i=pi.services.svg;return i("svg",{viewBox:"0 0 24 24",width:String(e),height:String(e),stroke:"currentColor","stroke-width":"1.75","stroke-linecap":"round","stroke-linejoin":"round",fill:s==="play"?"currentColor":"none","aria-hidden":"true"},i("path",{d:Zn[s]??Zn.new}))}function vr(s,e){let i=typeof e=="string"?new Blob([e],{type:"application/octet-stream"}):e,t=URL.createObjectURL(i),r=p("a");r.download=s,r.href=t,document.body.append(r),r.click(),r.remove(),setTimeout(()=>URL.revokeObjectURL(t),6e4)}function yr(s){return s.path?s.path.split(/[\\/]/).at(-1)?.replace(/\.dmm$/i,"")??"map":"untitled"}function ea(s){let e=s.toDraftSnapshot();vr(`${yr(s)}.draft.json`,JSON.stringify(e,null,2))}function Jn(s,e){let i=[];for(let r=1;r<=s.height&&i.length<500;r++)for(let n=1;n<=s.width&&i.length<500;n++){let a=s.getStack(n,r);if(!a||a.length===0)continue;let o=0,c=0;for(let l of a)l.kind==="turf"&&o++,l.kind==="area"&&c++,e&&!e.types[l.path]&&l.path!=="/turf"&&l.path!=="/area"&&i.push({code:"unknown_type",severity:"warning",message:`Type not found in .dme index: ${l.path}`,x:n,y:r,z:s.z,path:l.path});o===0?i.push({code:"missing_turf",severity:"error",message:"Tile is missing a /turf",x:n,y:r,z:s.z}):o>1&&i.push({code:"duplicate_turf",severity:"warning",message:`Tile has ${o} /turf atoms`,x:n,y:r,z:s.z}),c===0?i.push({code:"missing_area",severity:"error",message:"Tile is missing an /area",x:n,y:r,z:s.z}):c>1&&i.push({code:"duplicate_area",severity:"warning",message:`Tile has ${c} /area atoms`,x:n,y:r,z:s.z})}return i}var Fe,mr,gr=!1;W.worldDraft={confirmSwitch:()=>!Fe?.dirty||confirm(b("discard")),forget:()=>{Fe=void 0,delete document.documentElement.dataset.worldDirty;try{sessionStorage.removeItem(wt)}catch{}},recovery:()=>Fe?.dirty?Dt(b("exportDraft"),()=>{Fe&&ea(Fe)}):void 0};window.addEventListener("beforeunload",s=>{Fe?.dirty&&(s.preventDefault(),s.returnValue=!0)});function Ws(s){if(!(s instanceof HTMLElement))return!1;let e=s.tagName;return e==="INPUT"||e==="TEXTAREA"||e==="SELECT"||s.isContentEditable}function ta(s,e,i){let t=Fe??Ne.createStarterStation();Fe=t;let r=mr,n=tn(),a="brush",o=!0,c=!1,l=!0,d=!1,u="replace",h=H("/turf/closed/wall"),m=null,v=null,y=null,w=null,x=null,E=!1,S=!1,T=!1,L=!1,M=!1,k="types",B="inspector",_=!1,O=[],I=[],F=!1,q=!1,U=hr(r),Y="cable",Z={cable:0,pipe:0,disposal:0},le=U.pipe[0]?.pipingLayer??2;function fe(){let f=U[Y],g=Math.max(0,Math.min(f.length-1,Z[Y]??0)),P=f[g]??f[0];return{...P,pipingLayer:Y==="pipe"?le:P.pipingLayer}}let D={x:t.width/2+.5,y:t.height/2+.5,zoom:32},ee=0,ie=0,G=p("canvas","wb-canvas wb-map");G.tabIndex=0,G.setAttribute("role","application");let ae=()=>G.focus({preventScroll:!0}),z=(f=!1)=>{ee||e.aborted||(ee=requestAnimationFrame(()=>{ee=0,!e.aborted&&xa()}))},Le=new gi(()=>z());r&&Le.setIndex(r);let Me=new Ti(G,Le),ia=()=>{clearTimeout(ie),ie=window.setTimeout(()=>{if(!t.dirty){try{sessionStorage.removeItem(wt)}catch{}return}try{let f=JSON.stringify(t.toDraftSnapshot());f.length<=262144&&sessionStorage.setItem(wt,f)}catch{}},1200)},qe=new Li(Le,{onSelect:f=>{m=null,h=H(f),a==="inspect"||a==="pan"||a==="paste"||a==="select"||a==="connect"?be("brush"):se(),ae()},onPinToHotbar:f=>{ot.pinPath(f)}},e),ke=new Ei(Le,{getDoc:()=>t,getFilter:()=>n,getIndex:()=>r,getActiveBrush:()=>Q(h),onMutated:()=>{pe()},onPickPrefab:f=>{m=null,h=Q(f),qe.revealPath(f.path),be("brush"),se(),ae()},onCopyTileStamp:(f,g)=>{let P=we(t.getStack(f,g));P&&(m=P,be("brush"),N(`${b("stamp")} (${f}, ${g})`),se(),ae())}},e),ot=new Ai(Le,{getIndex:()=>r,captureCurrent:()=>{if(m)return{kind:"stamp",stack:we(m)??[],label:`${b("stamp")}(${m.length})`};let f=h.path.slice(h.path.lastIndexOf("/")+1)||h.path;return{kind:"prefab",prefab:Q(h),label:f.length>10?f.slice(0,9)+"…":f}},onActivateSlot:f=>{f.kind==="prefab"?(m=null,h=Q(f.prefab),qe.setActivePath(h.path,!0)):m=we(f.stack),a==="inspect"||a==="pan"||a==="erase"||a==="paste"||a==="connect"?be("brush"):se(),ae()}},e),Ke=new Ii({getDoc:()=>t,onJumpTo:(f,g,P)=>{Rr(f,g,P)},onHighlightsChanged:()=>z(!0),onMutated:()=>pe()},e);function ra(){if(y)return{x:Math.max(1,Math.min(t.width,y.x)),y:Math.max(1,Math.min(t.height,y.y)),z:t.z,width:Math.max(1,Math.min(64,y.width)),height:Math.max(1,Math.min(64,y.height))};let f=G.getBoundingClientRect(),g=f.width||640,P=f.height||480,C=g/Math.max(4,D.zoom)*.5,A=P/Math.max(4,D.zoom)*.5,V=Math.max(1,Math.floor(D.x-C)),$=Math.min(t.width,Math.ceil(D.x+C)),j=Math.max(1,Math.floor(D.y-A)),J=Math.min(t.height,Math.ceil(D.y+A));if($-V+1>64){let ge=Math.max(1,Math.min(t.width,Math.round(D.x)));V=Math.max(1,Math.min(t.width-63,ge-32)),$=Math.min(t.width,V+63)}if(J-j+1>64){let ge=Math.max(1,Math.min(t.height,Math.round(D.y)));j=Math.max(1,Math.min(t.height-63,ge-32)),J=Math.min(t.height,j+63)}return{x:V,y:j,z:t.z,width:Math.max(1,Math.min(64,$-V+1)),height:Math.max(1,Math.min(64,J-j+1))}}let ce=new _i({getDoc:()=>t,getIndex:()=>r,getActiveBrush:()=>Q(h),getSelectedTile:()=>w?{...w}:null,getSelectionRect:()=>y?{...y}:null,getViewportCaptureBounds:()=>ra(),onDocMutated:()=>pe(),onStateChanged:()=>{se(),z(!0)},onRequestVvFocus:()=>{M&&(M=!1,me.classList.remove("wb2-right-collapsed"),lt.setAttribute("aria-pressed","true")),zi("live_vv")}},e),me=p("section","wb wb2"),Vi=p("strong","wb-title"),xr=p("span","wb2-chip mono"),Ie=gt([["1","Z1"]],"1");Ie.className="wb2-z-select mono",Ie.setAttribute("aria-label","Z-Level"),Ie.onchange=()=>{let f=Number(Ie.value);Number.isFinite(f)&&Ir(f)};let Se=p("button","wb2-dme-badge mono",b("dmeIndexing"));Se.type="button",Se.title=b("reindexDme"),Se.onclick=()=>{Ar(!0)};let We=p("button","wb2-cmd primary",ue("save",15),p("span","",b("saveMap")));We.type="button",We.dataset.action="save",We.title=`${b("saveMap")} (Ctrl+S)`,We.onclick=()=>{Dr()};let kt=p("button","wb2-cmd",ue("open",15),p("span","",b("openMap")));kt.type="button",kt.dataset.action="openMap",kt.title=`${b("openMap")} (Ctrl+O)`,kt.onclick=()=>_r();let $t=p("button","wb2-cmd",ue("new",15),p("span","",b("new")));$t.type="button",$t.dataset.action="newMap",$t.onclick=()=>ga();let Ft=p("button","wb2-cmd",ue("export",15),p("span","",b("exportDmm")));Ft.type="button",Ft.dataset.action="export",Ft.onclick=()=>$i();let Ze=p("button","wb2-cmd wb2-live-btn",ue("play",14),p("span","",b("liveMode")));Ze.type="button",Ze.dataset.action="live",Ze.onclick=()=>va();let Je=p("button","wb2-icon-btn",ue("expand",16));Je.type="button",Je.dataset.action="expand",Je.title=b("expand"),Je.onclick=()=>{me.classList.toggle("wb-focus"),Je.setAttribute("aria-pressed",String(me.classList.contains("wb-focus"))),z(!1),ae()};let St=p("button","wb2-icon-btn",ue("panelLeft",16));St.type="button",St.title=b("toggleLeft"),St.onclick=()=>{L=!L,me.classList.toggle("wb2-left-collapsed",L),St.setAttribute("aria-pressed",String(!L)),z(!1)};let lt=p("button","wb2-icon-btn",ue("panelRight",16));lt.type="button",lt.title=b("toggleRight"),lt.onclick=()=>{M=!M,me.classList.toggle("wb2-right-collapsed",M),lt.setAttribute("aria-pressed",String(!M)),z(!1)};let na=p("header","wb2-topbar",p("div","wb2-top-left",St,Vi,xr,Ie,Se),p("div","wb2-top-right",kt,$t,We,Ft,Ze,Je,lt)),aa=[{id:"brush",icon:"brush",labelKey:"brush",key:"B"},{id:"line",icon:"line",labelKey:"line",key:"L"},{id:"connect",icon:"connect",labelKey:"connectTool",key:"C"},{id:"rect",icon:"rect",labelKey:"rect",key:"R"},{id:"rect_outline",icon:"rect_outline",labelKey:"rectOutline",key:""},{id:"fill",icon:"fill",labelKey:"fill",key:"F"},{id:"erase",icon:"erase",labelKey:"erase",key:"E"},{id:"select",icon:"select",labelKey:"selectBox",key:"S"},{id:"paste",icon:"paste",labelKey:"pasteSlot",key:"V"},{id:"inspect",icon:"inspect",labelKey:"inspect",key:"I"},{id:"pan",icon:"pan",labelKey:"pan",key:"Space"}],wr=new Map,kr=p("div","wb2-tgroup");for(let f of aa){let g=p("button","wb2-tool-btn",ue(f.icon,15));g.type="button",g.dataset.tool=f.id,g.title=`${b(f.labelKey)}${f.key?` (${f.key})`:""}`,g.setAttribute("aria-label",b(f.labelKey)),g.onclick=()=>{if(f.id==="paste"&&!v){N(b("blockHint"));return}be(f.id),ae()},wr.set(f.id,g),kr.append(g)}let ct=p("button","wb2-tool-btn",ue("undo",15));ct.type="button",ct.dataset.action="undo",ct.title=`${b("undo")} (Ctrl+Z)`,ct.onclick=()=>{t.undo()&&pe(),ae()};let dt=p("button","wb2-tool-btn",ue("redo",15));dt.type="button",dt.dataset.action="redo",dt.title=`${b("redo")} (Ctrl+Y)`,dt.onclick=()=>{t.redo()&&pe(),ae()};let Wt=p("button","wb2-tool-btn",ue("rotate",15));Wt.type="button",Wt.title=`${b("rotate")} (Q / R)`,Wt.onclick=()=>{Wi(),ae()};let Ut=p("button","wb2-tool-btn",ue("mirrorH",15));Ut.type="button",Ut.title=`${b("mirrorH")} (H)`,Ut.onclick=()=>{di("h"),ae()};let Xt=p("button","wb2-tool-btn",ue("mirrorV",15));Xt.type="button",Xt.title=`${b("mirrorV")} (J)`,Xt.onclick=()=>{di("v"),ae()};let pt=p("button","wb2-chip-btn",b("pasteModeReplace"));pt.type="button",pt.hidden=!0,pt.onclick=()=>{u=u==="replace"?"overlay":"replace",se()};let Pt=p("button","wb2-chip-btn",ue("smart",14),p("span","",b("smartReplace")));Pt.type="button",Pt.title=b("smartReplaceTip"),Pt.onclick=()=>{o=!o,se(),ae()};let Mt=p("button","wb2-chip-btn",ue("grid",14),p("span","",b("grid")));Mt.type="button",Mt.title=`${b("grid")} (G)`,Mt.onclick=()=>{c=!c,se(),z(!1),ae()};let Gt=p("button","wb2-chip-btn",ue("areaTint",14),p("span","",b("areaTint")));Gt.type="button",Gt.onclick=()=>{n.areaTint=!n.areaTint,n.areaLabels=n.areaTint,se(),li(),z(!1),ae()};let Te=p("div","wb2-layer-popover");Te.hidden=!0;let Ue=p("button","wb2-chip-btn",ue("layers",14),p("span","",b("layerFilter")));Ue.type="button",Ue.onclick=f=>{f.stopPropagation(),Te.hidden=!Te.hidden,Ue.setAttribute("aria-pressed",String(!Te.hidden)),Te.hidden||li()};let Yt=p("button","wb2-chip-btn",ue("search",14),p("span","",b("globalSearch")));Yt.type="button",Yt.title=`${b("globalSearch")} (Ctrl+F)`,Yt.onclick=()=>{Ke.toggle(h.path)};let qt=p("button","wb2-chip-btn",ue("lint",14),p("span","",b("lintMap")));qt.type="button",qt.dataset.action="lint",qt.onclick=()=>{Er()};let Tt=p("button","wb2-tool-btn",ue("fit",15));Tt.type="button",Tt.dataset.action="fit",Tt.title=`${b("fit")} (0)`,Tt.onclick=()=>{ft(),ae()};let sa=p("div","wb2-toolbar",kr,p("span","wb2-sep"),p("div","wb2-tgroup",ct,dt),p("span","wb2-sep"),p("div","wb2-tgroup",Wt,Ut,Xt,pt),p("span","wb2-sep"),p("div","wb2-tgroup",Pt,Mt,Gt,Ue,Yt,qt,Tt)),Kt=p("div","wb2-connect-bar");Kt.hidden=!0;function ut(){let f=[{id:"cable",labelKey:"connectKindCable"},{id:"pipe",labelKey:"connectKindPipe"},{id:"disposal",labelKey:"connectKindDisposal"}],g=p("div","wb2-connect-kinds");for(let j of f){let J=p("button","wb2-connect-kind",b(j.labelKey));J.type="button",J.setAttribute("aria-pressed",String(Y===j.id)),J.onclick=()=>{Y=j.id,ut(),Pe(),z(!1),ae()},g.append(J)}let P=U[Y],C=Math.max(0,Math.min(P.length-1,Z[Y]??0));Z[Y]=C;let A=p("select","wb2-connect-preset mono");A.setAttribute("aria-label",b("connectPreset")),P.forEach((j,J)=>{let ge=j.label?`${j.label} (${j.basePath.split("/").slice(-2).join("/")})`:j.basePath;A.add(new Option(ge,String(J)))}),A.value=String(C),A.onchange=()=>{let j=Number(A.value)||0;Z[Y]=j;let J=P[j];Y==="pipe"&&J?.pipingLayer&&(le=J.pipingLayer),ut(),Pe(),z(!1),ae()};let V=null;if(Y==="pipe"){V=p("div","wb2-connect-layers",p("span","wb2-connect-lbl",b("connectLayer")));for(let j of[1,2,3,4,5]){let J=p("button","wb-pipe-pill"+(le===j?" is-active":""),`L${j}`);J.type="button",J.onclick=()=>{le=j,ut(),Pe(),z(!1),ae()},V.append(J)}}let $=[p("span","wb2-connect-lbl",b("connectTool")),g,A];V&&$.push(V),$.push(p("span","wb2-connect-hint",b("connectHint"))),Kt.replaceChildren(...$)}ut();let ht=p("span","wb2-tab-badge mono","");ht.hidden=!0;let Zt=p("button","wb2-tab is-active",b("tabTypes")),Jt=p("button","wb2-tab",b("tabPrefabs")),Qt=p("button","wb2-tab",b("tabLint"),ht);Zt.type=Jt.type=Qt.type="button";let ei=p("div","wb2-side-pane wb2-prefabs-pane"),ti=p("div","wb2-side-pane wb2-lint-pane");ei.hidden=!0,ti.hidden=!0;let ii=f=>{k=f,Zt.classList.toggle("is-active",f==="types"),Jt.classList.toggle("is-active",f==="prefabs"),Qt.classList.toggle("is-active",f==="lint"),qe.root.hidden=f!=="types",ei.hidden=f!=="prefabs",ti.hidden=f!=="lint",f==="prefabs"&&bt(),f==="lint"&&ci()};Zt.onclick=()=>ii("types"),Jt.onclick=()=>{ii("prefabs"),ha()},Qt.onclick=()=>ii("lint");let oa=p("aside","wb2-left",p("div","wb2-side-tabs",Zt,Jt,Qt),qe.root,ei,ti),Sr=p("div","wb2-resizer"),Pr=p("div","wb2-resizer wb2-right-resizer");Qn(Sr,"--wb-left-w",210,460,1,e),Qn(Pr,"--wb-right-w",240,480,-1,e);let Ce=p("canvas","wb2-minimap-canvas");Ce.width=164,Ce.height=164;let Ct=p("button","wb2-minimap-toggle","−");Ct.type="button",Ct.title="Minimap";let la=p("div","wb2-minimap",p("div","wb2-minimap-bar",p("span","mono","MAP"),Ct),Ce);Ct.onclick=()=>{_=!_,Ce.hidden=_,Ct.textContent=_?"+":"−",_||z(!0)};let ri=!1,Mr=f=>{let g=Ce.getBoundingClientRect();if(g.width<=0||g.height<=0)return;let P=Math.min(g.width/t.width,g.height/t.height),C=t.width*P,A=t.height*P,V=(g.width-C)*.5,$=(g.height-A)*.5,j=Math.max(0,Math.min(1,(f.clientX-g.left-V)/Math.max(1,C))),J=Math.max(0,Math.min(1,(f.clientY-g.top-$)/Math.max(1,A)));D.x=1+j*Math.max(0,t.width-1),D.y=1+(1-J)*Math.max(0,t.height-1),z(!1)};Ce.addEventListener("pointerdown",f=>{f.button===0&&(ri=!0,Ce.setPointerCapture(f.pointerId),Mr(f))},{signal:e}),Ce.addEventListener("pointermove",f=>{ri&&Mr(f)},{signal:e}),Ce.addEventListener("pointerup",()=>{ri=!1},{signal:e}),Ce.addEventListener("pointercancel",()=>{ri=!1},{signal:e});let ca=p("div","wb2-viewport",G,Te,Ke.root,la,ot.root),ni=p("button","wb2-tab is-active",b("tabInspector")),Bi=p("span","wb2-tab-badge mono","LIVE");Bi.hidden=!0;let ai=p("button","wb2-tab",b("tabLiveVv"),Bi);ni.type=ai.type="button",ce.vvPanelEl.hidden=!0;function zi(f){B=f,ni.classList.toggle("is-active",f==="inspector"),ai.classList.toggle("is-active",f==="live_vv"),ke.root.hidden=f!=="inspector",ce.vvPanelEl.hidden=f!=="live_vv",f==="live_vv"&&w&&ce.isReady&&ce.inspectLiveTile(w.x,w.y,t.z)}ni.onclick=()=>zi("inspector"),ai.onclick=()=>zi("live_vv");let da=p("aside","wb2-right",p("div","wb2-side-tabs",ni,ai),ke.root,ce.vvPanelEl),pa=p("div","wb2-workspace",oa,Sr,ca,ce.splitResizerEl,ce.splitPaneEl,Pr,da),Tr=p("span","wb2-stat mono","X 1 Y 1 Z 1"),ji=p("button","wb2-stat-btn","−"),si=p("button","wb2-stat-btn mono","100%"),Oi=p("button","wb2-stat-btn","+");ji.type=si.type=Oi.type="button",ji.onclick=()=>Fi(1/1.25),Oi.onclick=()=>Fi(1.25),si.onclick=()=>{D.zoom=32,Pe(),z(!1)};let Cr=p("span","wb2-stat wb2-backend mono",Me.backend.toUpperCase()),oi=p("span","wb2-stat wb2-brush-stat mono",""),Re=p("span","wb2-mod-pill","");Re.hidden=!0;let Hi=p("span","wb2-stat mono",""),Lr=p("span","wb2-stat mono",""),ua=p("footer","wb2-statusbar",p("div","wb2-stat-group",Tr,p("div","wb2-zoom-ctrl",ji,si,Oi),Cr),p("div","wb2-stat-group",Re,oi),p("div","wb2-stat-group",Hi,Lr)),De=p("div","wb-nodme-banner");De.setAttribute("role","status"),De.hidden=!0;let Lt=p("button","wb-nodme-dismiss","×");Lt.type="button",Lt.title=b("noDmeBannerDismiss"),Lt.setAttribute("aria-label",b("noDmeBannerDismiss")),Lt.onclick=()=>{gr=!0,De.hidden=!0,z(!1)},De.append(p("span","wb-nodme-pill mono",b("noDmeBannerTitle")),p("span","wb-nodme-msg",b("noDmeBannerBody")),Lt),me.append(na,sa,Kt,ce.barEl,De,pa,ua),s.replaceChildren(me);function li(){let f=p("div","wb2-lp-presets"),g=["all","structure","atmos","power","areas","playview"];for(let V of g){let $=p("button","wb-mini-btn",b(`preset_${V}`));$.type="button",$.onclick=()=>{n=rn(V,n),li(),se(),z(!0)},f.append($)}let P=p("div","wb2-lp-table");P.append(p("div","wb2-lp-head",p("span","",b("layerFilter")),p("span","",b("visibleCol")),p("span","",b("lockedCol"))));for(let V of en){let $=re("","checkbox");$.checked=n.visible[V],$.onchange=()=>{n.visible[V]=$.checked,z(!0),ke.refresh()};let j=re("","checkbox");j.checked=n.locked[V],j.onchange=()=>{n.locked[V]=j.checked,ke.refresh()},P.append(p("div","wb2-lp-row",p("span","",b(`cat_${V}`)),$,j))}let C=p("div","wb2-lp-pipes");for(let V of[1,2,3,4,5]){let $=p("button","wb-pipe-pill"+(n.pipeLayers[V]?" is-active":""),`L${V}`);$.type="button",$.onclick=()=>{n.pipeLayers[V]=!n.pipeLayers[V],li(),z(!1)},C.append($)}let A=p("button","wb-icon-mini","×");A.type="button",A.onclick=()=>{Te.hidden=!0,Ue.setAttribute("aria-pressed","false")},Te.replaceChildren(p("div","wb2-lp-top",p("strong","",b("layerFilter")),A),p("div","wb2-lp-sec-label",b("layerPreset")),f,P,p("div","wb2-lp-sec-label",b("pipeLayersLabel")),C)}document.addEventListener("pointerdown",f=>{!Te.hidden&&!Te.contains(f.target)&&!Ue.contains(f.target)&&(Te.hidden=!0,Ue.setAttribute("aria-pressed","false"))},{signal:e});async function ha(){if(!W.demo)try{let f=await W.request("atelier/prefabs/list",{signal:e}),g=Array.isArray(f)?f:f?.prefabs;if(Array.isArray(g)){O=g,bt();return}}catch{}try{let f=localStorage.getItem(fr);O=f?JSON.parse(f):[]}catch{O=[]}bt()}async function ba(){if(!v){N(b("blockHint"),!0);return}let f=prompt(b("prefabNamePrompt"),v.label||`Prefab ${v.width}x${v.height}`);if(!f||!f.trim())return;let g={id:`pf-${Date.now()}-${Math.random().toString(36).slice(2,7)}`,name:f.trim(),width:v.width,height:v.height,created_at:Date.now(),tiles:v.tiles.map(C=>we(C))},P=!1;if(!W.demo)try{let C=await W.request("atelier/prefabs/save",{method:"POST",body:{id:g.id,name:g.name,width:g.width,height:g.height,tiles:g.tiles},signal:e}),A=C&&"prefab"in C&&C.prefab?C.prefab:C;A?.id&&(g.id=A.id,g.created_at=A.created_at??g.created_at),P=!0}catch{}if(O.unshift(g),!P)try{localStorage.setItem(fr,JSON.stringify(O.slice(0,50)))}catch{}N(b("prefabSaved")),bt()}async function fa(f){if(!W.demo)try{await W.request("atelier/prefabs/delete",{method:"POST",body:{id:f},signal:e})}catch{}O=O.filter(g=>g.id!==f);try{localStorage.setItem(fr,JSON.stringify(O.slice(0,50)))}catch{}N(b("prefabDeleted")),bt()}function bt(){let f=p("button","primary wb-mini-btn","+ "+b("savePrefabBtn"));f.type="button",f.disabled=!v,f.onclick=()=>{ba()};let g=p("div","wb2-prefab-list");if(!O.length)g.append(de(b("prefabsEmpty")));else for(let P of O){let C=p("button","wb-icon-mini danger","×");C.type="button",C.title=b("remove"),C.onclick=V=>{V.stopPropagation(),fa(P.id)};let A=p("div","wb2-prefab-card",p("div","wb2-prefab-info",p("strong","",P.name),Ae(`${P.width}×${P.height}`)),C);A.onclick=()=>{v={width:P.width,height:P.height,tiles:P.tiles.map(V=>we(V)),label:P.name},be("paste"),ae()},g.append(A)}ei.replaceChildren(p("div","wb2-pane-head",f),g)}async function Er(){if(!F){F=!0,ii("lint"),L&&(L=!1,me.classList.remove("wb2-left-collapsed")),ci();try{if(!W.demo&&t.path)try{I=(await W.request("atelier/dmm/lint",{method:"POST",body:{path:t.path,z:t.z,...r?.dme?{dme:r.dme}:{},max_issues:500},signal:e})).issues??[]}catch{I=Jn(t,r)}else I=Jn(t,r);Ni()}finally{F=!1,ci()}}}function Ni(){t.lintHighlights.clear();let f={info:1,warning:2,error:3};for(let g of I){if(g.z!==t.z||!t.contains(g.x,g.y))continue;let P=t.tileIndex(g.x,g.y),C=t.lintHighlights.get(P),A=g.severity==="error"||g.severity==="warning"?g.severity:"info";(!C||f[A]>f[C])&&t.lintHighlights.set(P,A)}I.length>0?(ht.textContent=String(I.length),ht.hidden=!1):ht.hidden=!0,z(!0)}function ci(){let f=p("button","primary wb-mini-btn",F?b("lintRunning"):b("lintMap"));f.type="button",f.disabled=F,f.onclick=()=>{Er()};let g=p("button","wb-mini-btn",b("clearHighlight"));g.type="button",g.disabled=I.length===0,g.onclick=()=>{I=[],Ni(),ci()};let P=0,C=0,A=0;for(let j of I)j.severity==="error"?P++:j.severity==="warning"?C++:A++;let V=I.length===0?b("lintClean"):b("lintSummary").replace("{e}",String(P)).replace("{w}",String(C)).replace("{i}",String(A)),$=p("div","wb2-lint-list");for(let j of I.slice(0,300)){let J=p("button",`wb2-lint-item sev-${j.severity}`,p("div","wb2-lint-top",Ae(`(${j.x},${j.y},Z${j.z})`),p("span","mono",j.code)),p("div","wb2-lint-msg",j.message));J.type="button",J.onclick=()=>{Rr(j.x,j.y,j.z)},$.append(J)}ti.replaceChildren(p("div","wb2-pane-head",f,g),p("div","wb2-lint-summary mono",V),$)}async function Ar(f=!1){if(W.demo){De.hidden=!0,Se.textContent=b("dmeFallback"),Qe();return}f&&(gr=!1),Se.textContent=b("dmeIndexing");try{let g=await W.request("atelier/project/dmes",{signal:e});if(e.aborted)return;if(Array.isArray(g?.dmes)&&g.dmes.length===0){r=void 0,mr=void 0,Se.textContent=b("dmeFallback"),Se.title=b("reindexDme"),Se.classList.remove("is-ready"),De.hidden=gr,Qe(),z(!1);return}De.hidden=!0}catch{}try{let g=await W.request("atelier/project/index",{query:f?{refresh:1}:void 0,signal:e});if(e.aborted)return;if(g&&g.types&&typeof g.types=="object"){r=g,mr=g,De.hidden=!0,Le.setIndex(g),ke.clearTypeVarsCache(),Se.textContent=b("dmeReady").replace("{n}",String(g.type_count??Object.keys(g.types).length)).replace("{ms}",String(g.parse_ms??0)),Se.title=`${g.dme||".dme"} · ${b("reindexDme")}`,Se.classList.add("is-ready"),U=hr(g),Z.cable=Math.min(Z.cable,Math.max(0,U.cable.length-1)),Z.pipe=Math.min(Z.pipe,Math.max(0,U.pipe.length-1)),Z.disposal=Math.min(Z.disposal,Math.max(0,U.disposal.length-1)),le=U.pipe[Z.pipe]?.pipingLayer??le,ut(),Qe(),Me.invalidateAll(),z(!0);return}}catch{}e.aborted||(Se.textContent=b("dmeFallback"),Se.classList.remove("is-ready"),Qe())}function Qe(){let f=t.collectAllPaths();qe.setData(r,f),qe.setActivePath(h.path);let g=new Set(f);if(r?.types)for(let P of Object.keys(r.types))g.add(P);ot.syncAvailablePaths(g)}async function Et(f,g=1,P){let C=await W.request("atelier/dmm/map",{method:"POST",body:{path:f,z:g},signal:e});e.aborted||(At(Ne.fromFullMap(C)),P?(D.x=Math.max(1,Math.min(t.width,P.centerX)),D.y=Math.max(1,Math.min(t.height,P.centerY)),D.zoom=P.zoom??32,z(!0)):ft(),N(`${f} (${t.width}×${t.height} · Z${t.z})`))}async function Ir(f){if(t.hasZLoaded(f))t.switchZ(f);else if(t.path&&!W.demo)try{let g=await W.request("atelier/dmm/map",{method:"POST",body:{path:t.path,z:f},signal:e});if(e.aborted)return;t.loadZLevel(g)}catch(g){N(g.message||b("error"),!0),Ie.value=String(t.z);return}else return;Ke.syncHighlightsForActiveZ(),Ni(),Qe(),ke.refresh(),ce.onTileSelected(w),se(),z(!0)}function At(f){t=f,Fe=f,y=null,w={x:Math.ceil(t.width/2),y:Math.ceil(t.height/2)},I=[],ht.hidden=!0,Ke.clearHighlights(),Me.invalidateAll(),Qe(),ke.setTile(w),ce.onTileSelected(w),se(),z(!0)}async function Rr(f,g,P){P!==t.z&&await Ir(P),D.x=f,D.y=g,D.zoom=Math.max(D.zoom,32),w={x:f,y:g},ke.setTile(w),ce.onTileSelected(w),Pe(),z(!0)}async function Dr(){if(!q){if(!t.path||!t.sha256||W.demo){$i();return}if(!t.dirty){N(b("saveNoChanges"));return}q=!0,We.disabled=!0;try{let f=t.buildSavePayload({sanitize:l,pruneUnusedKeys:d,dme:r?.dme}),g=await W.request("atelier/dmm/save",{method:"POST",body:f,signal:e});if(e.aborted)return;t.markSaved(g.sha256);try{sessionStorage.removeItem(wt)}catch{}se(),ke.refresh(),z(!0),N(b("saveSuccess").replace("{path}",g.path).replace("{n}",String(g.edited_tiles)))}catch(f){f.status===409?(N(b("saveConflict"),!0),$i(b("saveConflict"))):N(f.message||b("error"),!0)}finally{q=!1,We.disabled=!1}}}async function ma(){if(W.demo||!t.path||!t.sha256){vr(`${yr(t)}.dmm`,t.exportToTgmString());return}let f=t.buildExportFullPayload({sanitize:l,pruneUnusedKeys:d,dme:r?.dme}),g=await fetch("/api/v1/atelier/dmm/export-full",{method:"POST",cache:"no-store",credentials:"same-origin",signal:e,body:JSON.stringify(f),headers:{"Content-Type":"application/json",Accept:"application/octet-stream",...W.token&&{Authorization:"Bearer "+W.token},...W.bridgeToken&&{"X-DMRun-Token":W.bridgeToken}}});if(g.status===401&&W.onUnauthorized(),g.status===409)throw new Error(b("saveConflict"));if(!g.ok){let C=await g.json().catch(()=>({}));throw new Error(C.error??`HTTP ${g.status}`)}let P=await g.blob();vr(`${yr(t)}.dmm`,P)}function _r(){let f=re("","search");f.placeholder=b("openMapFilter");let g=p("div","wb2-modal-list"),P=p("div","wb2-modal-preview muted",b("loading")),C=gt([["1","Z1"]],"1"),A=p("button","primary",b("openFullMap"));A.type="button",A.disabled=!0;let V="",$=0,j=re("","file");j.accept=".json";let J=ui(b("openMap"),p("div","wb2-open-grid",p("div","stack",f,g),p("div","stack",P,Be("Z-Level",C),A,p("hr","wb2-hr"),Be(b("importDraftJson"),j))));J.classList.add("wb-dialog","wb2-open-dialog");let ge=async he=>{V=he,A.disabled=!0,P.textContent=b("loading");try{let oe=await W.request("atelier/dmm/summary",{query:{path:he,z:1},wrap:"summary",signal:e});if(!J.open||V!==he)return;C.replaceChildren(...oe.z_levels.map(Rt=>new Option(`Z${Rt}`,String(Rt))));let Ee=p("img","wb2-open-minimap");Ee.src=`data:image/png;base64,${oe.minimap_png_base64}`,P.replaceChildren(Ee,p("div","mono",`${oe.width} × ${oe.height} · ${oe.z_levels.length} Z`)),A.disabled=!1}catch(oe){P.textContent=oe.message||b("error")}},et=async()=>{if(W.demo){g.replaceChildren(de(b("noAssets")));return}try{let he=await W.request("atelier/dmm/list",{query:{q:f.value.trim(),limit:500},wrap:"files",signal:e});if(!J.open)return;if(!he.length){g.replaceChildren(de(b("noMatchingTypes")));return}g.replaceChildren(...he.map(oe=>{let Ee=p("button","file-choice"+(oe.path===V?" current":""),oe.path);return Ee.type="button",Ee.onclick=()=>{for(let Rt of g.querySelectorAll("button"))Rt.classList.toggle("current",Rt===Ee);ge(oe.path)},Ee.ondblclick=()=>{V||(V=oe.path),A.click()},Ee})),!V&&he[0]&&(g.querySelector("button")?.classList.add("current"),ge(he[0].path))}catch(he){g.replaceChildren(de(he.message||b("error")))}};f.oninput=()=>{clearTimeout($),$=window.setTimeout(()=>{et()},150)},A.onclick=async()=>{if(V&&!(t.dirty&&!confirm(b("discard")))){A.disabled=!0;try{await Et(V,Number(C.value)||1),J.close()}catch(he){N(he.message||b("error"),!0),A.disabled=!1}}},j.onchange=async()=>{let he=j.files?.[0];if(he)try{let oe=JSON.parse(await he.text());if(oe.format!=="dmrun-world-doc-v2")throw new Error(b("invalid_draft"));if(t.dirty&&!confirm(b("discard")))return;oe.path&&!W.demo?await Et(oe.path,oe.z||1):At(Ne.createBlank(oe.width,oe.height,oe.z_levels?.length||1));let Ee=t.applyDraftSnapshot(oe);pe(),N(`${b("resume")} (${Ee})`),J.close()}catch(oe){N(oe.message||b("invalid_draft"),!0)}},J.addEventListener("close",()=>clearTimeout($),{once:!0}),et()}function ga(){let f=hi(64,1,512),g=hi(64,1,512),P=hi(1,1,16),C=re("/turf/open/space"),A=re("/area/space"),V=re("");V.placeholder="maps/custom_station.dmm",C.className=A.className=V.className="mono";let $=ui(b("newMapTitle"),Hr(b("createAndOpen"),[Ui(Be(b("width"),f),Be(b("height"),g)),Be(b("zLevelsCount"),P),Ui(Be(b("turfDefault"),C),Be(b("areaDefault"),A)),!W.demo&&Be(b("saveToWorkspace"),V)],async()=>{if(t.dirty&&!confirm(b("discard")))return;let j=Math.max(1,Math.min(512,Math.floor(f.valueAsNumber||32))),J=Math.max(1,Math.min(512,Math.floor(g.valueAsNumber||32))),ge=Math.max(1,Math.min(16,Math.floor(P.valueAsNumber||1))),et=C.value.trim()||"/turf/open/space",he=A.value.trim()||"/area/space",oe=V.value.trim();oe&&!W.demo?(await W.request("atelier/dmm/create",{method:"POST",body:{path:oe,width:j,height:J,z_levels:ge,turf:et,area:he,tgm:!0},signal:e}),await Et(oe,1)):(At(Ne.createBlank(j,J,ge,et,he)),ft()),$.close()}),Dt(b("demoStation"),()=>{t.dirty&&!confirm(b("discard"))||(At(Ne.createStarterStation()),ft(),$.close())}));$.classList.add("wb-dialog")}function $i(f){let g=re("","checkbox");g.checked=l,g.onchange=()=>{l=g.checked};let P=re("","checkbox");P.checked=d,P.onchange=()=>{d=P.checked};let C=ui(b("export"),f?p("div","wb-feedback",f):null,p("label","check",g,b("sanitizeOnSave")),p("label","check",P,b("pruneKeysOnSave")),Nr(Dt(b("exportDmm"),async()=>{await ma(),C.close()},"primary"),Dt(b("exportDraft"),()=>{ea(t),C.close()})));C.classList.add("wb-dialog")}function va(){let f=window.__dmrunLiveMapping;if(f?.open){f.open({doc:t,camera:D});return}ce.toggleBar()}function ft(){let f=G.getBoundingClientRect(),g=f.width||640,P=f.height||480;D.x=t.width/2+.5,D.y=t.height/2+.5;let C=Math.min(g*.92/t.width,P*.92/t.height);D.zoom=Math.max(4,Math.min(64,C)),Pe(),z(!0)}function Fi(f,g,P){let C=G.getBoundingClientRect(),A=Math.max(4,Math.min(192,D.zoom*f));if(A!==D.zoom){if(g!==void 0&&P!==void 0&&C.width>0&&C.height>0){let V=g-(C.left+C.width/2),$=P-(C.top+C.height/2),j=D.x+V/D.zoom,J=D.y-$/D.zoom;D.zoom=A,D.x=j-V/A,D.y=J+$/A}else D.zoom=A;Pe(),z(!1)}}function be(f){a=f,me.dataset.tool=f,Kt.hidden=f!=="connect",f==="connect"&&ut(),se(),z(!1)}function Wi(){if(a==="paste"&&v){v=on(v,r),z(!1),se();return}if(m){m=m.map(P=>Zi(P,r)),se(),z(!1);return}let f=ve(h,"dir")??r?.types[h.path]?.dir??2,g={1:4,4:2,2:8,8:1,5:6,6:10,10:9,9:5}[f]??2;h={...Q(h),vars:[...h.vars.filter(P=>P.key!=="dir"),{key:"dir",value:String(g)}]},se(),z(!1)}function di(f){if(a==="paste"&&v){v=f==="h"?ln(v,r):cn(v,r),z(!1),se();return}if(m){m=m.map(g=>f==="h"?ki(g,r):Si(g,r)),se(),z(!1);return}h=f==="h"?ki(h,r):Si(h,r),se(),z(!1)}function It(f,g){return t.contains(f,g)?m?t.setTileStack(f,g,m):t.paintPrefab(f,g,h,o?"replace_same":"add",r,n):!1}function Vr(f,g,P){if(t.contains(f,g)){if(P){let C=we(t.getStack(f,g));if(!C)return;m=C,N(`${b("stamp")} (${f}, ${g})`)}else{let C=t.pickTopVisible(f,g,n,r);if(!C)return;m=null,h=C,qe.revealPath(C.path)}a==="erase"||a==="inspect"||a==="pan"||a==="paste"||a==="connect"?be("brush"):se(),z(!1)}}function pe(){se(),ke.refresh(),ce.notifyDocDirtyChanged(),ia(),z(!0)}let R=null,_e=new Map,Ve=null;function Br(f,g){let P=Me.screenToTile(f,g,D),C=G.getBoundingClientRect();if(P.x===1&&P.y===1&&C.width>0&&C.height>0&&Math.hypot(D.x-1,D.y-1)>1.5){let A=(f-(C.left+C.width/2))/D.zoom,V=(C.top+C.height/2-g)/D.zoom;return{x:Math.floor(D.x+A+.5),y:Math.floor(D.y+V+.5)}}return P}G.addEventListener("contextmenu",f=>f.preventDefault(),{signal:e}),G.addEventListener("wheel",f=>{f.preventDefault();let g=Math.pow(1.0018,-f.deltaY);Fi(g,f.clientX,f.clientY)},{passive:!1,signal:e}),G.addEventListener("pointerdown",f=>{if(ae(),_e.set(f.pointerId,f),_e.size===2){R&&((R.kind==="brush"||R.kind==="erase_free")&&t.commitBatch(),R=null);let[C,A]=Array.from(_e.values());Ve={dist:Math.hypot(C.clientX-A.clientX,C.clientY-A.clientY)||1,zoom:D.zoom,midX:(C.clientX+A.clientX)/2,midY:(C.clientY+A.clientY)/2};return}G.setPointerCapture(f.pointerId);let g=Br(f.clientX,f.clientY);if(x=t.contains(g.x,g.y)?g:null,f.button===1||f.button===2||f.button===0&&(T||a==="pan")){R={pointerId:f.pointerId,kind:"pan",startX:g.x,startY:g.y,lastX:g.x,lastY:g.y,startClientX:f.clientX,startClientY:f.clientY,startCamX:D.x,startCamY:D.y,moved:!1};return}if(f.button!==0)return;if(E||f.altKey){Vr(g.x,g.y,f.shiftKey);return}if(S){f.ctrlKey||f.metaKey?R={pointerId:f.pointerId,kind:"erase_rect",startX:g.x,startY:g.y,lastX:g.x,lastY:g.y,startClientX:f.clientX,startClientY:f.clientY,startCamX:D.x,startCamY:D.y,moved:!1}:(t.beginBatch("quick_erase"),t.eraseTopVisible(g.x,g.y,n,r)&&pe(),R={pointerId:f.pointerId,kind:"erase_free",startX:g.x,startY:g.y,lastX:g.x,lastY:g.y,startClientX:f.clientX,startClientY:f.clientY,startCamX:D.x,startCamY:D.y,moved:!1}),z(!1);return}if(a==="inspect"){t.contains(g.x,g.y)&&(w={x:g.x,y:g.y},ke.setTile(w),ce.onTileSelected(w),z(!1));return}if(a==="connect"){R={pointerId:f.pointerId,kind:"connect",startX:g.x,startY:g.y,lastX:g.x,lastY:g.y,startClientX:f.clientX,startClientY:f.clientY,startCamX:D.x,startCamY:D.y,moved:!1,connectPoints:t.contains(g.x,g.y)?[{x:g.x,y:g.y}]:[]},z(!1);return}if(a==="paste"){v&&t.contains(g.x,g.y)&&t.pasteBlock(g.x,g.y,v,u,r)>0&&pe();return}if(a==="fill"){if(!t.contains(g.x,g.y))return;let C=t.getStack(g.x,g.y);if(!C)return;let A=m?"turf":h.kind,V=A==="area"?C.find(j=>j.kind==="area")?.path:C.find(j=>j.kind==="turf")?.path,$=dn(t,g.x,g.y,j=>j?(A==="area"?j.find(ge=>ge.kind==="area")?.path:j.find(ge=>ge.kind==="turf")?.path)===V:!1);if($.length>0){t.beginBatch("fill");let j=0;for(let J of $)It(J.x,J.y)&&j++;t.commitBatch(),j>0&&pe()}return}if(a==="select"){R={pointerId:f.pointerId,kind:"select",startX:g.x,startY:g.y,lastX:g.x,lastY:g.y,startClientX:f.clientX,startClientY:f.clientY,startCamX:D.x,startCamY:D.y,moved:!1},y={x:g.x,y:g.y,width:1,height:1},z(!1);return}if(a==="erase"){R={pointerId:f.pointerId,kind:"erase_rect",startX:g.x,startY:g.y,lastX:g.x,lastY:g.y,startClientX:f.clientX,startClientY:f.clientY,startCamX:D.x,startCamY:D.y,moved:!1},z(!1);return}let P=a==="line"||a==="brush"&&f.shiftKey?"line":a==="rect"||a==="brush"&&(f.ctrlKey||f.metaKey)?"rect":a==="rect_outline"?"rect_outline":"brush";P==="brush"&&(t.beginBatch("paint"),It(g.x,g.y)&&(w={x:g.x,y:g.y},ce.onTileSelected(w),pe())),R={pointerId:f.pointerId,kind:P,startX:g.x,startY:g.y,lastX:g.x,lastY:g.y,startClientX:f.clientX,startClientY:f.clientY,startCamX:D.x,startCamY:D.y,moved:!1},z(!1)},{signal:e}),G.addEventListener("pointermove",f=>{if(_e.has(f.pointerId)&&_e.set(f.pointerId,f),Ve&&_e.size===2){let[A,V]=Array.from(_e.values()),$=Math.hypot(A.clientX-V.clientX,A.clientY-V.clientY)||1,j=(A.clientX+V.clientX)/2,J=(A.clientY+V.clientY)/2,ge=Math.max(4,Math.min(192,Ve.zoom*($/Ve.dist))),et=j-Ve.midX,he=J-Ve.midY;D.zoom=ge,D.x-=et/D.zoom,D.y+=he/D.zoom,Ve.midX=j,Ve.midY=J,Pe(),z(!1);return}let g=Br(f.clientX,f.clientY),P=t.contains(g.x,g.y)?g:null,C=x?.x!==P?.x||x?.y!==P?.y;if(x=P,!R||R.pointerId!==f.pointerId){C&&(Pe(),z(!1));return}if(Math.hypot(f.clientX-R.startClientX,f.clientY-R.startClientY)>4&&(R.moved=!0),R.kind==="pan"){D.x=R.startCamX-(f.clientX-R.startClientX)/D.zoom,D.y=R.startCamY+(f.clientY-R.startClientY)/D.zoom,z(!1);return}if(!(g.x===R.lastX&&g.y===R.lastY)){if(R.kind==="brush"){let A=zt(R.lastX,R.lastY,g.x,g.y),V=!1;for(let $ of A)It($.x,$.y)&&(V=!0);R.lastX=g.x,R.lastY=g.y,V?pe():z(!1);return}if(R.kind==="erase_free"){let A=zt(R.lastX,R.lastY,g.x,g.y),V=!1;for(let $ of A)t.eraseTopVisible($.x,$.y,n,r)&&(V=!0);R.lastX=g.x,R.lastY=g.y,V?pe():z(!1);return}if(R.lastX=g.x,R.lastY=g.y,R.kind==="connect"){if(R.connectHorizFirst===void 0&&(g.x!==R.startX||g.y!==R.startY)&&(R.connectHorizFirst=Math.abs(g.x-R.startX)>=Math.abs(g.y-R.startY)),f.shiftKey)R.connectPoints=pr(R.startX,R.startY,g.x,g.y,R.connectHorizFirst).filter(A=>t.contains(A.x,A.y));else{let A=R.connectPoints?.length?R.connectPoints:[{x:R.startX,y:R.startY}];R.connectPoints=$n(A,g.x,g.y).filter(V=>t.contains(V.x,V.y))}Pe(),z(!1);return}if(R.kind==="select"){let A=Math.max(1,Math.min(R.startX,R.lastX)),V=Math.min(t.width,Math.max(R.startX,R.lastX)),$=Math.max(1,Math.min(R.startY,R.lastY)),j=Math.min(t.height,Math.max(R.startY,R.lastY));y={x:A,y:$,width:V-A+1,height:j-$+1}}Pe(),z(!1)}},{signal:e});let zr=(f,g)=>{if(_e.delete(f.pointerId),_e.size<2&&(Ve=null),!R||R.pointerId!==f.pointerId)return;let P=R;if(R=null,g){(P.kind==="brush"||P.kind==="erase_free")&&(t.commitBatch(),se()),z(!1);return}if(P.kind==="pan"){f.button===2&&!P.moved&&a==="paste"&&be("brush");return}if(P.kind==="brush"||P.kind==="erase_free"){t.commitBatch(),se(),z(!0);return}if(P.kind==="line"){let C=zt(P.startX,P.startY,P.lastX,P.lastY);t.beginBatch("line");let A=0;for(let V of C)It(V.x,V.y)&&A++;t.commitBatch(),A>0?pe():z(!1);return}if(P.kind==="connect"){let C=P.connectPoints?.length?P.connectPoints:[{x:P.startX,y:P.startY}],A=fe();Yn(t,C,A,r)>0?(w={x:C[C.length-1].x,y:C[C.length-1].y},ke.setTile(w),ce.onTileSelected(w),pe()):z(!1);return}if(P.kind==="rect"||P.kind==="rect_outline"){let C=Pi(P.startX,P.startY,P.lastX,P.lastY,P.kind==="rect");t.beginBatch(P.kind);let A=0;for(let V of C)It(V.x,V.y)&&A++;t.commitBatch(),A>0?pe():z(!1);return}if(P.kind==="erase_rect"){t.eraseRect(P.startX,P.startY,P.lastX,P.lastY,n,r)>0?pe():z(!1);return}if(P.kind==="select"&&y){let C=y.x,A=y.y,V=y.x+y.width-1,$=y.y+y.height-1;v=t.copyRegion(C,A,V,$),w={x:C,y:A},ke.setTile(w),ce.onTileSelected(w),se(),k==="prefabs"&&bt(),N(b("clipboardReady").replace("{w}",String(v.width)).replace("{h}",String(v.height))),z(!1)}};G.addEventListener("pointerup",f=>zr(f,!1),{signal:e}),G.addEventListener("pointercancel",f=>zr(f,!0),{signal:e}),G.addEventListener("pointerleave",()=>{R||(x=null,Pe(),z(!1))},{signal:e}),window.addEventListener("keydown",f=>{let g=f.ctrlKey||f.metaKey;if(g&&f.key.toLowerCase()==="s"){f.preventDefault(),Dr();return}if(g&&f.key.toLowerCase()==="f"){f.preventDefault(),Ke.open(h.path);return}if(g&&f.key.toLowerCase()==="o"){f.preventDefault(),_r();return}if(!Ws(f.target)){if(f.key==="Alt"){E||(E=!0,mt(),z(!1));return}if(f.code==="Space"){f.preventDefault(),T||(T=!0,me.classList.add("wb2-panning"));return}if(!g&&f.key.toLowerCase()==="x"&&!f.repeat){S=!0,mt(),z(!1);return}if(g){let P=f.key.toLowerCase();if(P==="z"&&!f.shiftKey)f.preventDefault(),t.undo()&&pe();else if(P==="y"||P==="z"&&f.shiftKey)f.preventDefault(),t.redo()&&pe();else if(P==="c")f.preventDefault(),y?(v=t.copyRegion(y.x,y.y,y.x+y.width-1,y.y+y.height-1),N(b("clipboardReady").replace("{w}",String(v.width)).replace("{h}",String(v.height))),se()):w&&(v=t.copyRegion(w.x,w.y,w.x,w.y),se());else if(P==="x"){if(f.preventDefault(),y){let C=y.x,A=y.y,V=C+y.width-1,$=A+y.height-1;v=t.copyRegion(C,A,V,$),t.eraseRect(C,A,V,$,n,r),pe()}}else P==="v"&&v&&(f.preventDefault(),be("paste"));return}if(f.key>="1"&&f.key<="9"){f.preventDefault(),ot.selectSlot(Number(f.key)-1);return}if(f.key==="["){f.preventDefault(),ot.stepPage(-1);return}if(f.key==="]"){f.preventDefault(),ot.stepPage(1);return}switch(f.key.toLowerCase()){case"b":be("brush");break;case"l":be("line");break;case"c":be("connect");break;case"r":a==="paste"||f.shiftKey?Wi():be("rect");break;case"f":be("fill");break;case"e":be("erase");break;case"s":be("select");break;case"v":v&&be("paste");break;case"i":be("inspect");break;case"p":{let P=x??w;P&&Vr(P.x,P.y,f.shiftKey);break}case"q":Wi();break;case"h":di("h");break;case"j":di("v");break;case"g":c=!c,se(),z(!1);break;case"0":ft();break;case"delete":case"backspace":y&&(f.preventDefault(),t.eraseRect(y.x,y.y,y.x+y.width-1,y.y+y.height-1,n,r)>0&&pe());break;case"escape":R?((R.kind==="brush"||R.kind==="erase_free")&&t.commitBatch(),R=null):Ke.isOpen?Ke.close():Te.hidden?a==="paste"?be("brush"):y?y=null:me.classList.contains("wb-focus")&&Je.click():(Te.hidden=!0,Ue.setAttribute("aria-pressed","false")),z(!1);break}}},{signal:e}),window.addEventListener("keyup",f=>{f.key==="Alt"?(E=!1,mt(),z(!1)):f.code==="Space"?(T=!1,me.classList.remove("wb2-panning")):f.key.toLowerCase()==="x"&&(S=!1,mt(),z(!1))},{signal:e}),window.addEventListener("blur",()=>{E=!1,S=!1,T=!1,me.classList.remove("wb2-panning"),mt(),z(!1)},{signal:e});function ya(){if(!x&&!R)return{hover:null,ghost:null};if(E&&x)return{hover:{x:x.x,y:x.y,color:"pick"},ghost:{points:[x],valid:!0,mode:"pick"}};if(R){if(R.kind==="line"){let f=zt(R.startX,R.startY,R.lastX,R.lastY);return{hover:x?{x:x.x,y:x.y,color:"hover"}:null,ghost:{points:f,valid:!0,mode:"line",prefabs:m??[h]}}}if(R.kind==="connect"){let f=R.connectPoints?.length?R.connectPoints:[{x:R.startX,y:R.startY}],g=fe(),P=br(f,g,r),C=P.length?[P[Math.floor(P.length/2)]]:void 0;return{hover:x?{x:x.x,y:x.y,color:"hover"}:null,ghost:{points:f,valid:!0,mode:"line",prefabs:C}}}if(R.kind==="rect"||R.kind==="rect_outline"){let f=Pi(R.startX,R.startY,R.lastX,R.lastY,R.kind==="rect");return{hover:x?{x:x.x,y:x.y,color:"hover"}:null,ghost:{points:f,valid:!0,mode:"rect",prefabs:m??[h]}}}if(R.kind==="erase_rect"){let f=Pi(R.startX,R.startY,R.lastX,R.lastY,!0);return{hover:x?{x:x.x,y:x.y,color:"delete"}:null,ghost:{points:f,valid:!0,mode:"erase"}}}if(R.kind==="select")return{hover:x?{x:x.x,y:x.y,color:"select"}:null,ghost:null}}if(!x)return{hover:null,ghost:null};if(S||a==="erase")return{hover:{x:x.x,y:x.y,color:"delete"},ghost:{points:[x],valid:!0,mode:"erase"}};if(a==="paste"&&v)return{hover:{x:x.x,y:x.y,color:"hover"},ghost:{points:[x],valid:!0,mode:"paste",block:{width:v.width,height:v.height,tiles:v.tiles}}};if(a==="connect"){let f=fe(),g=br([x],f,r);return{hover:{x:x.x,y:x.y,color:"hover"},ghost:{points:[x],valid:!0,mode:"place",prefabs:g.length?[g[0]]:void 0}}}return a==="brush"||a==="line"||a==="rect"||a==="rect_outline"?{hover:{x:x.x,y:x.y,color:"hover"},ghost:{points:[x],valid:!0,mode:"place",prefabs:m??[h]}}:{hover:{x:x.x,y:x.y,color:a==="inspect"?"select":"hover"},ghost:null}}function xa(){let f=document.documentElement.dataset.theme==="light",{hover:g,ghost:P}=ya(),C=y??(w?{x:w.x,y:w.y,width:1,height:1}:null);if(Me.render(t,{camera:D,filter:n,grid:c,lightTheme:f,selection:C,hover:g,ghost:P}),!_){let A=G.getBoundingClientRect();Me.renderMinimap(Ce,t,D,A.width||640,A.height||480)}Pe()}function mt(){E?(Re.hidden=!1,Re.className="wb2-mod-pill is-pick",Re.textContent=`ALT · ${b("eyedropper")}`,me.dataset.mod="pick"):S?(Re.hidden=!1,Re.className="wb2-mod-pill is-erase",Re.textContent=`X · ${b("quickErase")}`,me.dataset.mod="erase"):(Re.hidden=!0,delete me.dataset.mod)}function Pe(){let f=x??w;if(Tr.textContent=f?`X ${f.x}  Y ${f.y}  Z ${t.z}`:`${t.width}×${t.height} Z${t.z}`,si.textContent=`${Math.round(D.zoom/32*100)}%`,Cr.textContent=Me.backend.toUpperCase(),a==="connect"){let C=fe(),A=C.kind==="pipe"?` · L${C.pipingLayer}`:"";oi.textContent=`CONNECT(${C.kind.toUpperCase()}) · ${C.basePath}${A}`}else if(m)oi.textContent=`${b("stamp")} (${m.length} atoms)`;else{let C=ve(h,"dir")??r?.types[h.path]?.dir??2,A=Fs[C]??"";oi.textContent=`${h.path}${A?` ${A}`:""} · ${o?"SMART":"ADD"}`}let g=t.totalChangedTiles;Hi.textContent=g>0?`${g} Δ`:b("editedBadge")+": 0",Hi.classList.toggle("has-edits",g>0);let P=Le.getStats();Lr.textContent=`${P.sheetsLoaded} DMI · ${P.spritesCached} spr${P.pending?` · ${P.pending}…`:""}`}function se(){let f=t.dirty;document.documentElement.dataset.worldDirty=me.dataset.dirty=String(f),Vi.textContent=t.path?t.path.split(/[\\/]/).at(-1):b("untitled"),Vi.title=t.path??b("untitled"),xr.textContent=`${t.width}×${t.height}`;let g=t.zLevels.map(C=>String(C)),P=Array.from(Ie.options).map(C=>C.value);g.join(",")!==P.join(",")&&Ie.replaceChildren(...t.zLevels.map(C=>new Option(`Z${C}`,String(C)))),Ie.value=String(t.z),ct.disabled=!t.canUndo,dt.disabled=!t.canRedo;for(let[C,A]of wr)A.setAttribute("aria-pressed",String(C===a)),C==="paste"&&(A.disabled=!v);Pt.setAttribute("aria-pressed",String(o)),Mt.setAttribute("aria-pressed",String(c)),Gt.setAttribute("aria-pressed",String(n.areaTint)),pt.hidden=!v,pt.textContent=u==="replace"?b("pasteModeReplace"):b("pasteModeOverlay"),We.classList.toggle("is-dirty",f),Ze.setAttribute("aria-pressed",String(ce.isOpen||ce.isActive)),Ze.classList.toggle("is-live-ready",ce.isReady),Ze.classList.toggle("is-live-booting",ce.currentPhase==="booting"),Bi.hidden=!ce.isReady,mt(),Pe()}let jr=new ResizeObserver(()=>z(!0));jr.observe(G);let Or=new MutationObserver(()=>z(!1));if(Or.observe(document.documentElement,{attributes:!0,attributeFilter:["data-theme"]}),e.addEventListener("abort",()=>{clearTimeout(ie),cancelAnimationFrame(ee),jr.disconnect(),Or.disconnect(),Me.dispose(),Le.dispose()},{once:!0}),Qe(),w={x:Math.ceil(t.width/2),y:Math.ceil(t.height/2)},ke.setTile(w),ce.onTileSelected(w),se(),!i&&!t.dirty)try{let f=sessionStorage.getItem(wt);if(f){let g=JSON.parse(f);g.format==="dmrun-world-doc-v2"&&g.edits?.length>0&&confirm(b("draftRecovered"))?g.path&&!W.demo?Xi(async()=>{await Et(g.path,g.z||1),t.applyDraftSnapshot(g),pe()}):(At(Ne.createBlank(g.width,g.height,g.z_levels?.length||1)),t.applyDraftSnapshot(g),pe()):sessionStorage.removeItem(wt)}}catch{}Ar(!1),i&&!W.demo?Xi(()=>Et(i.path,i.z,{centerX:i.x+i.width/2,centerY:i.y+i.height/2,zoom:32})):requestAnimationFrame(()=>ft())}function Qn(s,e,i,t,r,n){let a=0,o=0,c=null,l=!1;s.addEventListener("pointerdown",u=>{if(u.button!==0||(c=s.closest(".wb2"),!c))return;l=!0,a=u.clientX;let h=r===1?s.previousElementSibling:s.nextElementSibling;o=h?h.getBoundingClientRect().width:260,s.setPointerCapture(u.pointerId),s.classList.add("is-dragging")},{signal:n}),s.addEventListener("pointermove",u=>{if(!l||!c)return;let h=(u.clientX-a)*r,m=Math.max(i,Math.min(t,Math.round(o+h)));c.style.setProperty(e,`${m}px`)},{signal:n});let d=()=>{l=!1,s.classList.remove("is-dragging")};s.addEventListener("pointerup",d,{signal:n}),s.addEventListener("pointercancel",d,{signal:n})}pi.mount=ta;typeof window<"u"&&(window.__dmrunWorld={mount:ta});})();
